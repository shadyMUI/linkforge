package com.linkforge.app.data

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Log
import uniffi.linkforge_core.StoredIdentity
import java.io.File
import java.nio.ByteBuffer
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Persists the Ed25519 identity as an AES-GCM blob.
 *
 * The AES-256 key lives in the Android Keystore (alias `linkforge_identity_v1`)
 * and never leaves it. If the key is lost the stored identity cannot be read,
 * so the next launch creates a new identity and needs a fresh QR pairing.
 */
class IdentityStore(context: Context) {

    private val file = File(context.filesDir, FILE_NAME)

    /** Read the stored identity, or `null` if none exists or it cannot be read. */
    fun load(): StoredIdentity? {
        if (!file.exists()) {
            return null
        }
        return try {
            val blob = file.readBytes()
            if (blob.size <= IV_SIZE) {
                return null
            }
            val iv = blob.copyOfRange(0, IV_SIZE)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, entryKey(), GCMParameterSpec(TAG_BITS, iv))
            decode(cipher.doFinal(blob, IV_SIZE, blob.size - IV_SIZE))
        } catch (error: Exception) {
            Log.e(TAG, "Stored identity is unreadable; generating a new one", error)
            clear()
            null
        }
    }

    /** Encrypt and store the identity. */
    fun save(identity: StoredIdentity) {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, entryKey())
        val sealed = cipher.doFinal(encode(identity))
        val out = ByteArray(IV_SIZE + sealed.size)
        System.arraycopy(cipher.iv, 0, out, 0, IV_SIZE)
        System.arraycopy(sealed, 0, out, IV_SIZE, sealed.size)
        file.writeBytes(out)
    }

    /** Delete both the blob and its Keystore key. */
    fun clear() {
        if (file.exists()) {
            file.delete()
        }
        val store = KeyStore.getInstance(ANDROID_KEYSTORE)
        store.load(null)
        if (store.containsAlias(KEY_ALIAS)) {
            store.deleteEntry(KEY_ALIAS)
        }
    }

    private fun entryKey(): SecretKey {
        val store = KeyStore.getInstance(ANDROID_KEYSTORE)
        store.load(null)
        (store.getEntry(KEY_ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }

        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setUserAuthenticationRequired(false)
            .build()
        generator.init(spec)
        return generator.generateKey()
    }

    private fun encode(identity: StoredIdentity): ByteArray {
        val buffer = ByteBuffer.allocate(Int.SIZE_BYTES + identity.pkcs8.size + identity.cert.size)
        buffer.putInt(identity.pkcs8.size)
        buffer.put(identity.pkcs8)
        buffer.put(identity.cert)
        return buffer.array()
    }

    private fun decode(clear: ByteArray): StoredIdentity? {
        if (clear.size < Int.SIZE_BYTES) {
            return null
        }
        val buffer = ByteBuffer.wrap(clear)
        val keyLength = buffer.int
        if (keyLength <= 0 || keyLength > buffer.remaining()) {
            return null
        }
        val pkcs8 = ByteArray(keyLength)
        buffer.get(pkcs8)
        val cert = ByteArray(buffer.remaining())
        buffer.get(cert)
        if (cert.isEmpty()) {
            return null
        }
        return StoredIdentity(pkcs8, cert)
    }

    private companion object {
        const val TAG = "LinkForgeIdentity"
        const val KEY_ALIAS = "linkforge_identity_v1"
        const val FILE_NAME = "identity.bin"
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_SIZE = 12
        const val TAG_BITS = 128
    }
}
