package dev.nilk.plugins.embeddedwallet

import android.app.KeyguardManager
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import android.view.WindowManager
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.util.Arrays
import java.util.concurrent.Executors
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * nilk-embedded-wallet on Android: an AES-256-GCM key in the Android
 * Keystore (StrongBox when the device has one) wraps the wallet's data key.
 * The key is bound to the user: every use needs a fresh BiometricPrompt
 * (platform API, Android 9+), through a CryptoObject, so the Keystore
 * itself checks the authentication.
 *
 * - Biometrics enrolled: the key needs a strong biometric and is
 *   invalidated when biometrics are added or removed.
 * - No biometrics, Android 11+ with a screen lock: the key needs the
 *   device credential (PIN, pattern, password) for each use.
 * - Otherwise, or below Android 9: no key ("no_authentication",
 *   "unsupported").
 *
 * Rust decrypts the seed; this side only ever sees the 32-byte data key,
 * and zeroes its copies. Nothing secret is logged.
 */
class EmbeddedWalletPlugin : NilkPlugin {
    override val channel = "nilk.embedded_wallet"
    private lateinit var host: NilkPluginHost

    /** Keystore calls can take a while: off the main thread, in order. */
    private val worker = Executors.newSingleThreadExecutor()

    private val prefs
        get() = host.context.getSharedPreferences("nilk.embedded_wallet", Context.MODE_PRIVATE)

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        if (call.method == "secure_screen") {
            // Window flags: on the main thread, where calls arrive.
            val window = host.activity?.window ?: return call.error("no_activity", "no activity")
            if (call.args as Boolean) {
                window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
            } else {
                window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
            }
            return call.success()
        }
        worker.execute {
            try {
                answer(call)
            } catch (e: KeyPermanentlyInvalidatedException) {
                call.error(KEY_INVALIDATED, "the wallet key was invalidated by a biometric or lock change")
            } catch (e: GeneralSecurityException) {
                // The class only: messages can carry key material on some devices.
                call.error("keystore", e.javaClass.simpleName)
            }
        }
    }

    private fun answer(call: NilkCall) {
        when (call.method) {
            "status" -> call.success(status(call.arg("alias")))
            "create_key" -> {
                if (Build.VERSION.SDK_INT < 28) {
                    return call.error(UNSUPPORTED, "the embedded wallet needs Android 9 or later")
                }
                createKey(call.arg("alias"), call)
            }
            "wrap" -> {
                val alias: String = call.arg("alias")
                val key = key(alias) ?: return call.error(KEY_MISSING, "no wallet key on this device")
                val cipher = Cipher.getInstance(TRANSFORMATION)
                cipher.init(Cipher.ENCRYPT_MODE, key)
                val data: ByteArray = call.arg("data")
                authenticate(call, alias, cipher) { authed ->
                    try {
                        val sealed = authed.doFinal(data)
                        call.success(authed.iv + sealed)
                    } finally {
                        Arrays.fill(data, 0)
                    }
                }
            }
            "unwrap" -> {
                val alias: String = call.arg("alias")
                val key = key(alias) ?: return call.error(KEY_MISSING, "no wallet key on this device")
                val wrapped: ByteArray = call.arg("data")
                if (wrapped.size <= IV_SIZE) return call.error("invalid", "the wrapped key is too short")
                val cipher = Cipher.getInstance(TRANSFORMATION)
                cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, wrapped, 0, IV_SIZE))
                authenticate(call, alias, cipher) { authed ->
                    val plain = authed.doFinal(wrapped, IV_SIZE, wrapped.size - IV_SIZE)
                    // The bridge encodes the reply before success() returns.
                    call.success(plain)
                    Arrays.fill(plain, 0)
                }
            }
            "delete_key" -> {
                val alias: String = call.arg("alias")
                keystore().deleteEntry(alias)
                prefs.edit().remove(modeKey(alias)).apply()
                call.success()
            }
            else -> call.error("unimplemented", "nilk.embedded_wallet has no ${call.method}")
        }
    }

    private fun status(alias: String): Map<String, Any> = mapOf(
        "supported" to (Build.VERSION.SDK_INT >= 28),
        "secure_element" to (Build.VERSION.SDK_INT >= 28 &&
            host.context.packageManager.hasSystemFeature(PackageManager.FEATURE_STRONGBOX_KEYSTORE)),
        "biometrics" to hasBiometrics(),
        "device_secure" to deviceSecure(),
        "has_key" to (key(alias) != null),
    )

    private fun deviceSecure(): Boolean =
        (host.context.getSystemService(Context.KEYGUARD_SERVICE) as KeyguardManager).isDeviceSecure

    /** Strong biometrics enrolled and usable. */
    private fun hasBiometrics(): Boolean = when {
        Build.VERSION.SDK_INT >= 30 -> host.context.getSystemService(BiometricManager::class.java)
            .canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG) == BiometricManager.BIOMETRIC_SUCCESS
        Build.VERSION.SDK_INT >= 29 -> @Suppress("DEPRECATION")
            host.context.getSystemService(BiometricManager::class.java)
                .canAuthenticate() == BiometricManager.BIOMETRIC_SUCCESS
        Build.VERSION.SDK_INT >= 28 -> @Suppress("DEPRECATION")
            (host.context.getSystemService(Context.FINGERPRINT_SERVICE)
                as? android.hardware.fingerprint.FingerprintManager)?.hasEnrolledFingerprints() == true
        else -> false
    }

    private fun createKey(alias: String, call: NilkCall) {
        val mode = when {
            hasBiometrics() -> MODE_BIOMETRIC
            Build.VERSION.SDK_INT >= 30 && deviceSecure() -> MODE_CREDENTIAL
            else -> return call.error(
                NO_AUTHENTICATION,
                "set up a fingerprint or face unlock (or, on Android 11+, a screen lock) first",
            )
        }
        keystore().deleteEntry(alias)
        val strongBox = host.context.packageManager.hasSystemFeature(PackageManager.FEATURE_STRONGBOX_KEYSTORE)
        try {
            generate(alias, mode, strongBox)
        } catch (e: StrongBoxUnavailableException) {
            generate(alias, mode, false)
        }
        prefs.edit().putString(modeKey(alias), mode).apply()
        call.success()
    }

    private fun generate(alias: String, mode: String, strongBox: Boolean) {
        val spec = KeyGenParameterSpec.Builder(
            alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setUserAuthenticationRequired(true)
        if (Build.VERSION.SDK_INT >= 30) {
            // 0 seconds: every use needs its own authentication.
            spec.setUserAuthenticationParameters(
                0,
                if (mode == MODE_BIOMETRIC) KeyProperties.AUTH_BIOMETRIC_STRONG
                else KeyProperties.AUTH_DEVICE_CREDENTIAL,
            )
        }
        // Below 30 the default (no validity duration) already means
        // biometric authentication for each use.
        if (mode == MODE_BIOMETRIC) spec.setInvalidatedByBiometricEnrollment(true)
        if (strongBox) spec.setIsStrongBoxBacked(true)
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(spec.build())
        generator.generateKey()
    }

    /**
     * Shows the system prompt for [cipher]; on success runs [then] on the
     * worker with the authenticated cipher.
     */
    private fun authenticate(call: NilkCall, alias: String, cipher: Cipher, then: (Cipher) -> Unit) {
        val prompt: Map<Any?, Any?> = call.arg("prompt")
        val title = prompt["title"] as? String ?: "Unlock your wallet"
        val subtitle = prompt["subtitle"] as? String
        val cancel = prompt["cancel"] as? String ?: "Cancel"
        val mode = prefs.getString(modeKey(alias), MODE_BIOMETRIC)
        host.activity?.runOnUiThread {
            val activity = host.activity ?: return@runOnUiThread call.error("no_activity", "no activity")
            val builder = BiometricPrompt.Builder(activity).setTitle(title)
            if (subtitle != null) builder.setSubtitle(subtitle)
            if (Build.VERSION.SDK_INT >= 30 && mode == MODE_CREDENTIAL) {
                // No negative button with the device credential: its own UI cancels.
                builder.setAllowedAuthenticators(BiometricManager.Authenticators.DEVICE_CREDENTIAL)
            } else {
                if (Build.VERSION.SDK_INT >= 30) {
                    builder.setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
                }
                builder.setNegativeButton(cancel, activity.mainExecutor) { _, _ ->
                    call.error("user_rejected", "the user cancelled")
                }
            }
            builder.build().authenticate(
                BiometricPrompt.CryptoObject(cipher),
                CancellationSignal(),
                activity.mainExecutor,
                object : BiometricPrompt.AuthenticationCallback() {
                    override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                        val authed = result.cryptoObject?.cipher
                            ?: return call.error("keystore", "no cipher after authentication")
                        worker.execute {
                            try {
                                then(authed)
                            } catch (e: GeneralSecurityException) {
                                call.error("keystore", e.javaClass.simpleName)
                            }
                        }
                    }

                    override fun onAuthenticationError(code: Int, message: CharSequence) {
                        when (code) {
                            BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED,
                            BiometricPrompt.BIOMETRIC_ERROR_CANCELED,
                            BiometricPrompt.BIOMETRIC_ERROR_NEGATIVE_BUTTON ->
                                call.error("user_rejected", "the user cancelled")
                            BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT,
                            BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT_PERMANENT ->
                                call.error("locked_out", message.toString())
                            BiometricPrompt.BIOMETRIC_ERROR_NO_BIOMETRICS,
                            BiometricPrompt.BIOMETRIC_ERROR_HW_NOT_PRESENT,
                            BiometricPrompt.BIOMETRIC_ERROR_HW_UNAVAILABLE ->
                                call.error(NO_AUTHENTICATION, message.toString())
                            else -> call.error("biometric", message.toString())
                        }
                    }

                    // A failed attempt (wrong finger) keeps the prompt open.
                    override fun onAuthenticationFailed() {}
                },
            )
        } ?: call.error("no_activity", "no activity to show the prompt in")
    }

    private fun keystore(): KeyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }

    private fun key(alias: String): SecretKey? = keystore().getKey(alias, null) as SecretKey?

    private fun modeKey(alias: String) = "$alias.mode"

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_SIZE = 12
        const val MODE_BIOMETRIC = "biometric"
        const val MODE_CREDENTIAL = "credential"
        const val KEY_INVALIDATED = "key_invalidated"
        const val KEY_MISSING = "key_missing"
        const val NO_AUTHENTICATION = "no_authentication"
        const val UNSUPPORTED = "unsupported"
    }
}
