package dev.nilk.plugins.localauth

import android.app.Activity
import android.app.KeyguardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.hardware.fingerprint.FingerprintManager
import android.os.Build
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * nilk-local-auth on Android: the platform's BiometricPrompt (Android 9+),
 * with strong (class 3) biometrics only. The device credential is offered
 * through the prompt where it can (Android 10+), and through the keyguard's
 * "confirm your PIN" screen otherwise.
 *
 * The prompt is the platform's, not AndroidX's: NilkActivity is a plain
 * Activity, and AndroidX's prompt needs a FragmentActivity.
 *
 * Protected values are AES-GCM encrypted under a Keystore key of their
 * own that needs user authentication for every use (strong biometrics,
 * and the device credential if the app allowed it), and is invalidated
 * when biometrics are enrolled or removed. The cipher is unlocked by the
 * prompt through a CryptoObject, so the value can't be read without it.
 * Stored in SharedPreferences as Base64 of: a flags byte, the key's id
 * (8 bytes, part of its alias), the IV, the ciphertext and tag; the
 * entry's name is authenticated with it. A new value gets a new key, and
 * the old one goes only once the new value is stored, so a cancelled
 * set_protected leaves the old value readable.
 */
class LocalAuthPlugin : NilkPlugin {
    override val channel = "nilk.local_auth"
    private lateinit var host: NilkPluginHost

    /** The authenticate call being answered. */
    private var waiting: NilkCall? = null

    private val keyguard
        get() = host.context.getSystemService(Context.KEYGUARD_SERVICE) as KeyguardManager

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    // Calls arrive on the main thread, where the prompt must be shown.
    override fun onCall(call: NilkCall) {
        when (call.method) {
            "capabilities" -> call.success(
                mapOf(
                    "biometrics" to sensors(),
                    "enrolled" to (strongStatus() == Status.READY),
                    "device_credential" to keyguard.isDeviceSecure,
                )
            )
            "authenticate" -> authenticate(call)
            "set_protected" -> setProtected(call)
            "get_protected" -> getProtected(call)
            "remove_protected" -> {
                forget(call.args as String)
                call.success()
            }
            else -> call.error("unimplemented", "nilk.local_auth has no ${call.method}")
        }
    }

    private fun sensors(): List<String> {
        val pm = host.context.packageManager
        val out = mutableListOf<String>()
        if (pm.hasSystemFeature(PackageManager.FEATURE_FINGERPRINT)) out += "fingerprint"
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            if (pm.hasSystemFeature(PackageManager.FEATURE_FACE)) out += "face"
            if (pm.hasSystemFeature(PackageManager.FEATURE_IRIS)) out += "iris"
        }
        return out
    }

    private enum class Status { READY, NOT_ENROLLED, NO_HARDWARE }

    /** Whether a strong biometric can be used now. */
    private fun strongStatus(): Status {
        val ctx = host.context
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val bm = ctx.getSystemService(BiometricManager::class.java) ?: return Status.NO_HARDWARE
            return when (bm.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG)) {
                BiometricManager.BIOMETRIC_SUCCESS -> Status.READY
                BiometricManager.BIOMETRIC_ERROR_NONE_ENROLLED -> Status.NOT_ENROLLED
                else -> Status.NO_HARDWARE
            }
        }
        if (Build.VERSION.SDK_INT == Build.VERSION_CODES.Q) {
            // Android 10's BiometricPrompt only takes strong biometrics.
            val bm = ctx.getSystemService(BiometricManager::class.java) ?: return Status.NO_HARDWARE
            @Suppress("DEPRECATION")
            return when (bm.canAuthenticate()) {
                BiometricManager.BIOMETRIC_SUCCESS -> Status.READY
                BiometricManager.BIOMETRIC_ERROR_NONE_ENROLLED -> Status.NOT_ENROLLED
                else -> Status.NO_HARDWARE
            }
        }
        if (Build.VERSION.SDK_INT == Build.VERSION_CODES.P) {
            // Android 9's prompt is for fingerprints.
            @Suppress("DEPRECATION")
            val fm = ctx.getSystemService(FingerprintManager::class.java) ?: return Status.NO_HARDWARE
            @Suppress("DEPRECATION")
            return when {
                !fm.isHardwareDetected -> Status.NO_HARDWARE
                !fm.hasEnrolledFingerprints() -> Status.NOT_ENROLLED
                else -> Status.READY
            }
        }
        // Before Android 9 there is no system prompt to use.
        return Status.NO_HARDWARE
    }

    private fun authenticate(call: NilkCall) {
        if (waiting != null) return call.error("busy", "a prompt is already showing")
        val activity = host.activity ?: return call.error("unavailable", "no activity to show it from")
        val title = call.arg<String>("title")
        val subtitle = call.arg<String?>("subtitle")
        val cancelLabel = call.arg<String?>("cancel_label") ?: "Cancel"
        val allowCredential = call.arg<Boolean>("allow_device_credential")
        val secure = keyguard.isDeviceSecure
        val status = strongStatus()

        when {
            status == Status.READY && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P ->
                showPrompt(call, activity, title, subtitle, cancelLabel, allowCredential && secure, biometric = true)
            allowCredential && secure && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R ->
                showPrompt(call, activity, title, subtitle, cancelLabel, credential = true, biometric = false)
            allowCredential && secure -> confirmCredential(call, activity, title, subtitle)
            status == Status.NOT_ENROLLED -> call.error("not_enrolled", "no biometric enrolled")
            // No usable biometric hardware, and no credential to fall back to.
            allowCredential -> call.error("not_enrolled", "no PIN, pattern or password set")
            else -> call.error("unavailable", "no strong biometric on this device")
        }
    }

    private fun showPrompt(
        call: NilkCall,
        activity: Activity,
        title: String,
        subtitle: String?,
        cancelLabel: String,
        credential: Boolean,
        biometric: Boolean,
        crypto: BiometricPrompt.CryptoObject? = null,
        onFail: () -> Unit = {},
        onSuccess: (BiometricPrompt.AuthenticationResult, NilkCall) -> Unit = { _, c -> c.success() },
    ) {
        val executor = activity.mainExecutor
        val builder = BiometricPrompt.Builder(activity).setTitle(title)
        if (subtitle != null) builder.setSubtitle(subtitle)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            var allowed = 0
            if (biometric) allowed = allowed or BiometricManager.Authenticators.BIOMETRIC_STRONG
            if (credential) allowed = allowed or BiometricManager.Authenticators.DEVICE_CREDENTIAL
            builder.setAllowedAuthenticators(allowed)
        } else if (credential && Build.VERSION.SDK_INT == Build.VERSION_CODES.Q) {
            @Suppress("DEPRECATION")
            builder.setDeviceCredentialAllowed(true)
        }
        // With the device credential the system shows its own button; a
        // negative button is then not allowed.
        val ownButton = credential && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q
        if (!ownButton) {
            builder.setNegativeButton(cancelLabel, executor) { _, _ ->
                onFail()
                finish { it.error("cancelled", "the user cancelled") }
            }
        }
        waiting = call
        try {
            // The system cancels the prompt itself when the app leaves the screen.
            val callback = object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                    finish { onSuccess(result, it) }
                }

                override fun onAuthenticationError(code: Int, message: CharSequence) {
                    onFail()
                    finish { it.error(errorCode(code), message.toString()) }
                }
                // onAuthenticationFailed: one wrong finger or face; the
                // prompt stays up for another try.
            }
            val prompt = builder.build()
            if (crypto != null) prompt.authenticate(crypto, CancellationSignal(), executor, callback)
            else prompt.authenticate(CancellationSignal(), executor, callback)
        } catch (e: RuntimeException) {
            // A builder the device rejects (an OEM quirk): nothing showed.
            onFail()
            finish { it.error("unavailable", e.toString()) }
        }
    }

    /** The keyguard's own "confirm your PIN" screen, before Android 11. */
    private fun confirmCredential(call: NilkCall, activity: Activity, title: String, subtitle: String?) {
        @Suppress("DEPRECATION")
        val intent = keyguard.createConfirmDeviceCredentialIntent(title, subtitle)
            ?: return call.error("not_enrolled", "no PIN, pattern or password set")
        waiting = call
        activity.startActivityForResult(intent, REQUEST)
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode != REQUEST) return false
        finish {
            if (resultCode == Activity.RESULT_OK) it.success()
            else it.error("cancelled", "the user cancelled")
        }
        return true
    }

    private fun finish(answer: (NilkCall) -> Unit) {
        val call = waiting ?: return
        waiting = null
        answer(call)
    }

    // Protected values.

    private val prefs
        get() = host.context.getSharedPreferences("nilk.local_auth", Context.MODE_PRIVATE)

    private fun keystore(): KeyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }

    private fun alias(name: String, id: Long) = "nilk.local_auth/$name/${java.lang.Long.toHexString(id)}"

    /** The stored record of [name]: flags, key id, IV, ciphertext; null if none or unreadable. */
    private fun record(name: String): java.nio.ByteBuffer? {
        val stored = prefs.getString(name, null) ?: return null
        val bytes = try {
            Base64.decode(stored, Base64.NO_WRAP)
        } catch (e: IllegalArgumentException) {
            return null
        }
        return if (bytes.size < HEADER) null else java.nio.ByteBuffer.wrap(bytes)
    }

    /** Fails [call] (and returns true) if protected values can't be used now. */
    private fun protectedUnsupported(call: NilkCall, credential: Boolean): Boolean {
        if (waiting != null) {
            call.error("busy", "a prompt is already showing")
            return true
        }
        if (host.activity == null) {
            call.error("unavailable", "no activity to show it from")
            return true
        }
        when (strongStatus()) {
            Status.READY -> {}
            Status.NOT_ENROLLED -> {
                call.error("not_enrolled", "no biometric enrolled")
                return true
            }
            Status.NO_HARDWARE -> {
                call.error("unavailable", "no strong biometric on this device")
                return true
            }
        }
        if (credential && Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            // Keys that accept the device credential per use need Android 11.
            call.error("unavailable", "the device credential needs Android 11 for protected values")
            return true
        }
        return false
    }

    private fun setProtected(call: NilkCall) {
        val name = call.arg<String>("key")
        val value = call.arg<ByteArray>("value")
        @Suppress("UNCHECKED_CAST")
        val prompt = call.arg<Map<Any?, Any?>>("prompt")
        val credential = prompt["allow_device_credential"] as Boolean
        if (protectedUnsupported(call, credential)) return
        // A new key each time: its rules are this prompt's.
        val id = java.security.SecureRandom().nextLong()
        val cipher = try {
            val key = newKey(alias(name, id), credential)
            Cipher.getInstance(TRANSFORMATION).apply { init(Cipher.ENCRYPT_MODE, key) }
        } catch (e: GeneralSecurityException) {
            dropKey(alias(name, id))
            return call.error("keystore", e.toString())
        } catch (e: IllegalStateException) {
            // "At least one biometric must be enrolled", "Secure lock screen must be enabled"
            dropKey(alias(name, id))
            return call.error("not_enrolled", e.toString())
        }
        val old = record(name)?.let { alias(name, it.getLong(1)) }
        showCryptoPrompt(call, prompt, credential, cipher, onFail = { dropKey(alias(name, id)) }) { result, c ->
            try {
                val unlocked = result.cryptoObject!!.cipher!!
                unlocked.updateAAD(name.toByteArray())
                val sealed = java.nio.ByteBuffer.allocate(1 + 8)
                    .put(if (credential) FLAG_CREDENTIAL else 0).putLong(id).array() +
                    unlocked.iv + unlocked.doFinal(value)
                prefs.edit().putString(name, Base64.encodeToString(sealed, Base64.NO_WRAP)).apply()
                if (old != null) dropKey(old)
                c.success()
            } catch (e: GeneralSecurityException) {
                dropKey(alias(name, id))
                c.error("keystore", e.toString())
            }
        }
    }

    private fun getProtected(call: NilkCall) {
        val name = call.arg<String>("key")
        @Suppress("UNCHECKED_CAST")
        val prompt = call.arg<Map<Any?, Any?>>("prompt")
        if (prefs.getString(name, null) == null) return call.success(null)
        val record = record(name)
        if (record == null) {
            forget(name)
            return call.success(null)
        }
        val sealed = record.array()
        val credential = sealed[0] == FLAG_CREDENTIAL
        val keyAlias = alias(name, record.getLong(1))
        if (protectedUnsupported(call, credential)) return
        val cipher = try {
            val key = keystore().getKey(keyAlias, null) as SecretKey?
            if (key == null) {
                // Restored from a backup onto another device: the key stayed behind.
                forget(name)
                return call.success(null)
            }
            Cipher.getInstance(TRANSFORMATION).apply {
                init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, sealed, 1 + 8, IV_SIZE))
            }
        } catch (e: KeyPermanentlyInvalidatedException) {
            forget(name)
            return call.error("invalidated", "biometrics changed since the value was stored")
        } catch (e: GeneralSecurityException) {
            return call.error("keystore", e.toString())
        }
        showCryptoPrompt(call, prompt, credential, cipher) { result, c ->
            try {
                val unlocked = result.cryptoObject!!.cipher!!
                unlocked.updateAAD(name.toByteArray())
                c.success(unlocked.doFinal(sealed, HEADER, sealed.size - HEADER))
            } catch (e: GeneralSecurityException) {
                c.error("keystore", e.toString())
            }
        }
    }

    private fun showCryptoPrompt(
        call: NilkCall,
        prompt: Map<Any?, Any?>,
        credential: Boolean,
        cipher: Cipher,
        onFail: () -> Unit = {},
        onSuccess: (BiometricPrompt.AuthenticationResult, NilkCall) -> Unit,
    ) {
        showPrompt(
            call,
            host.activity!!,
            prompt["title"] as String,
            prompt["subtitle"] as String?,
            prompt["cancel_label"] as String? ?: "Cancel",
            credential = credential,
            biometric = true,
            crypto = BiometricPrompt.CryptoObject(cipher),
            onFail = onFail,
            onSuccess = onSuccess,
        )
    }

    private fun newKey(keyAlias: String, credential: Boolean): SecretKey {
        val spec = KeyGenParameterSpec.Builder(
            keyAlias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setUserAuthenticationRequired(true)
            .setInvalidatedByBiometricEnrollment(true)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            var types = KeyProperties.AUTH_BIOMETRIC_STRONG
            if (credential) types = types or KeyProperties.AUTH_DEVICE_CREDENTIAL
            // 0: every use needs its own authentication.
            spec.setUserAuthenticationParameters(0, types)
        }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(spec.build())
        return generator.generateKey()
    }

    /** Removes [name]'s value and its key. */
    private fun forget(name: String) {
        val keyAlias = record(name)?.let { alias(name, it.getLong(1)) }
        prefs.edit().remove(name).apply()
        if (keyAlias != null) dropKey(keyAlias)
    }

    private fun dropKey(keyAlias: String) {
        try {
            keystore().deleteEntry(keyAlias)
        } catch (e: GeneralSecurityException) {
            // Gone either way.
        }
    }

    private fun errorCode(code: Int): String = when (code) {
        BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED,
        BiometricPrompt.BIOMETRIC_ERROR_CANCELED -> "cancelled"
        BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT -> "lockout"
        BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT_PERMANENT -> "lockout_permanent"
        BiometricPrompt.BIOMETRIC_ERROR_NO_BIOMETRICS,
        BiometricPrompt.BIOMETRIC_ERROR_NO_DEVICE_CREDENTIAL -> "not_enrolled"
        BiometricPrompt.BIOMETRIC_ERROR_HW_NOT_PRESENT,
        BiometricPrompt.BIOMETRIC_ERROR_HW_UNAVAILABLE,
        BiometricPrompt.BIOMETRIC_ERROR_SECURITY_UPDATE_REQUIRED -> "unavailable"
        else -> "failed" // timeout, unable to process, vendor errors
    }

    private companion object {
        const val REQUEST = 0x4e4c // "NL"
        const val KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_SIZE = 12
        /** Flags, key id, IV. */
        const val HEADER = 1 + 8 + IV_SIZE
        const val FLAG_CREDENTIAL: Byte = 1
    }
}
