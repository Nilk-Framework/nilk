package dev.nilk.plugins.securestorage

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.util.concurrent.Executors
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * nilk-secure-storage on Android: values encrypted with AES-GCM under a key
 * that never leaves the Android Keystore, stored as Base64 in
 * SharedPreferences. The entry's name is authenticated with its value, so
 * values can't be swapped between names.
 *
 * Auto Backup may copy the encrypted values to a new device, but never the
 * key: there they don't decrypt, and read as missing.
 */
class SecureStoragePlugin : NilkPlugin {
    override val channel = "nilk.secure_storage"
    private lateinit var host: NilkPluginHost

    /** Keystore calls can take a while: off the main thread, in order. */
    private val worker = Executors.newSingleThreadExecutor()

    private val prefs
        get() = host.context.getSharedPreferences("nilk.secure_storage", Context.MODE_PRIVATE)

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        worker.execute {
            try {
                answer(call)
            } catch (e: GeneralSecurityException) {
                call.error("keystore", e.toString())
            }
        }
    }

    private fun answer(call: NilkCall) {
        when (call.method) {
            "get" -> {
                val name = call.args as String
                val stored = prefs.getString(name, null) ?: return call.success(null)
                val value = try {
                    decrypt(name, Base64.decode(stored, Base64.NO_WRAP))
                } catch (e: GeneralSecurityException) {
                    // Not from this device's key (restored from a backup): gone.
                    prefs.edit().remove(name).apply()
                    null
                } catch (e: IllegalArgumentException) {
                    prefs.edit().remove(name).apply()
                    null
                }
                call.success(value)
            }
            "set" -> {
                val name = call.arg<String>("key")
                val sealed = encrypt(name, call.arg<ByteArray>("value"))
                prefs.edit().putString(name, Base64.encodeToString(sealed, Base64.NO_WRAP)).apply()
                call.success()
            }
            "remove" -> { prefs.edit().remove(call.args as String).apply(); call.success() }
            "keys" -> call.success(prefs.all.keys.toList())
            "clear" -> { prefs.edit().clear().apply(); call.success() }
            else -> call.error("unimplemented", "nilk.secure_storage has no ${call.method}")
        }
    }

    /** The IV, then the ciphertext and tag. */
    private fun encrypt(name: String, value: ByteArray): ByteArray {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        cipher.updateAAD(name.toByteArray())
        return cipher.iv + cipher.doFinal(value)
    }

    private fun decrypt(name: String, sealed: ByteArray): ByteArray {
        if (sealed.size < IV_SIZE) throw IllegalArgumentException("too short")
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, IV_SIZE))
        cipher.updateAAD(name.toByteArray())
        return cipher.doFinal(sealed, IV_SIZE, sealed.size - IV_SIZE)
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (store.getKey(ALIAS, null) as SecretKey?)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build()
        )
        return generator.generateKey()
    }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "nilk.secure_storage"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_SIZE = 12
    }
}
