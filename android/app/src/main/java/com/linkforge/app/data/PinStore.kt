package com.linkforge.app.data

import android.content.Context
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import uniffi.linkforge_core.SessionInfo

/** A desktop this phone trusts. The fingerprint is the identity. */
data class Pin(
    val deviceId: String,
    val name: String,
    val fingerprint: String,
    val tierAtPair: String,
    val pairedAtEpochMs: Long,
    val lastAddress: String,
    val lastPort: Int,
)

/** Pin store backed by SharedPreferences. Pins are public data, not secrets. */
class PinStore(context: Context) {

    private val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun all(): List<Pin> = read().sortedBy { it.name.lowercase() }

    fun get(fingerprint: String): Pin? = read().firstOrNull { it.fingerprint == fingerprint }

    fun upsert(pin: Pin) {
        val pins = read().filterNot { it.fingerprint == pin.fingerprint }.toMutableList()
        pins.add(pin)
        write(pins)
    }

    fun remove(fingerprint: String) {
        write(read().filterNot { it.fingerprint == fingerprint })
    }

    private fun read(): List<Pin> {
        val raw = prefs.getString(KEY, null) ?: return emptyList()
        return try {
            val array = JSONArray(raw)
            buildList {
                for (index in 0 until array.length()) {
                    val item = array.getJSONObject(index)
                    add(
                        Pin(
                            deviceId = item.getString("deviceId"),
                            name = item.getString("name"),
                            fingerprint = item.getString("fingerprint"),
                            tierAtPair = item.optString("tier", "base"),
                            pairedAtEpochMs = item.optLong("pairedAt", 0L),
                            lastAddress = item.optString("lastAddress", ""),
                            lastPort = item.optInt("lastPort", 0),
                        ),
                    )
                }
            }
        } catch (error: JSONException) {
            emptyList()
        }
    }

    private fun write(pins: List<Pin>) {
        val array = JSONArray()
        for (pin in pins) {
            array.put(
                JSONObject()
                    .put("deviceId", pin.deviceId)
                    .put("name", pin.name)
                    .put("fingerprint", pin.fingerprint)
                    .put("tier", pin.tierAtPair)
                    .put("pairedAt", pin.pairedAtEpochMs)
                    .put("lastAddress", pin.lastAddress)
                    .put("lastPort", pin.lastPort),
            )
        }
        prefs.edit().putString(KEY, array.toString()).apply()
    }

    private companion object {
        const val PREFS = "linkforge_pins"
        const val KEY = "pins"
    }
}

/** Build a pin from a live session. */
fun SessionInfo.toPin(address: String, port: Int, nowMs: Long): Pin = Pin(
    deviceId = peerDeviceId,
    name = peerName,
    fingerprint = peerFingerprint,
    tierAtPair = tier,
    pairedAtEpochMs = nowMs,
    lastAddress = address,
    lastPort = port,
)
