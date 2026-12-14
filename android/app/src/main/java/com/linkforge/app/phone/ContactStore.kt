package com.linkforge.app.phone

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.ContactsContract.CommonDataKinds.Phone
import android.provider.ContactsContract.PhoneLookup
import android.util.Log
import android.util.LruCache
import androidx.core.content.ContextCompat
import uniffi.linkforge_core.PhoneContact

/** Finds names for numbers and numbers for names in the address book. */
class ContactStore(context: Context) {

    private val appContext = context.applicationContext
    private val names = LruCache<String, String>(CACHE_SIZE)

    fun hasPermission(): Boolean = hasPermission(appContext)

    /** Contact name of a number; empty when unknown or not permitted. */
    fun nameOf(number: String): String {
        if (number.isBlank() || !hasPermission()) {
            return ""
        }
        names.get(number)?.let { return it }
        val name = try {
            appContext.contentResolver.query(
                Uri.withAppendedPath(PhoneLookup.CONTENT_FILTER_URI, Uri.encode(number)),
                arrayOf(PhoneLookup.DISPLAY_NAME),
                null,
                null,
                null,
            )?.use { cursor ->
                if (cursor.moveToFirst()) cursor.getString(0).orEmpty() else ""
            }.orEmpty()
        } catch (error: RuntimeException) {
            Log.w(TAG, "name lookup failed", error)
            ""
        }
        names.put(number, name)
        return name
    }

    /** Contacts whose name or number matches; the first ones for an empty text. */
    fun search(query: String, limit: Int): List<PhoneContact> {
        // The user may have edited a contact since the last search.
        names.evictAll()
        val uri = if (query.isBlank()) {
            Phone.CONTENT_URI
        } else {
            Uri.withAppendedPath(Phone.CONTENT_FILTER_URI, Uri.encode(query.trim()))
        }
        val found = ArrayList<PhoneContact>()
        val seen = HashSet<String>()
        appContext.contentResolver.query(
            uri,
            arrayOf(Phone.DISPLAY_NAME, Phone.NUMBER, Phone.TYPE, Phone.LABEL),
            null,
            null,
            "${Phone.DISPLAY_NAME} COLLATE LOCALIZED ASC",
        )?.use { cursor ->
            while (cursor.moveToNext() && found.size < limit) {
                val name = cursor.getString(0).orEmpty()
                val number = cursor.getString(1).orEmpty()
                // Chat apps add the same number again with other spaces.
                val key = "$name|${number.filter { it.isDigit() || it == '+' }}"
                if (number.isBlank() || !seen.add(key)) {
                    continue
                }
                found.add(
                    PhoneContact(
                        name = name,
                        number = number,
                        label = Phone.getTypeLabel(
                            appContext.resources,
                            cursor.getInt(2),
                            cursor.getString(3).orEmpty(),
                        ).toString(),
                    ),
                )
            }
        }
        return found
    }

    companion object {
        private const val TAG = "LinkForgeContacts"
        private const val CACHE_SIZE = 500

        fun hasPermission(context: Context): Boolean =
            ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CONTACTS) ==
                PackageManager.PERMISSION_GRANTED
    }
}
