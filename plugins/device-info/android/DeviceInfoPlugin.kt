package dev.nilk.plugins.deviceinfo

import android.os.Build
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin

/** nilk-device-info on Android. */
class DeviceInfoPlugin : NilkPlugin {
    override val channel = "nilk.device_info"

    override fun onCall(call: NilkCall) {
        if (call.method != "get") return call.error("unimplemented", "nilk.device_info has no ${call.method}")
        val emulator = Build.FINGERPRINT.startsWith("generic") ||
            Build.FINGERPRINT.contains("emulator") ||
            Build.HARDWARE.contains("goldfish") || Build.HARDWARE.contains("ranchu") ||
            Build.PRODUCT.contains("sdk")
        call.success(mapOf(
            "os" to "android",
            "os_version" to Build.VERSION.RELEASE,
            "sdk_int" to Build.VERSION.SDK_INT,
            "model" to Build.MODEL,
            "manufacturer" to Build.MANUFACTURER,
            "is_physical_device" to !emulator,
        ))
    }
}
