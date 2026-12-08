package dev.nilk.plugins.haptics

import android.os.Build
import android.view.HapticFeedbackConstants
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/** nilk-haptics on Android: the system's haptic feedback on the window. */
class HapticsPlugin : NilkPlugin {
    override val channel = "nilk.haptics"
    private lateinit var host: NilkPluginHost

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        val newer = Build.VERSION.SDK_INT >= 30
        val constant = when (call.method) {
            "impact" -> when (call.args as String) {
                "light" -> HapticFeedbackConstants.KEYBOARD_TAP
                "heavy" -> HapticFeedbackConstants.LONG_PRESS
                else -> HapticFeedbackConstants.VIRTUAL_KEY
            }
            "selection" -> HapticFeedbackConstants.CLOCK_TICK
            "notification" -> when (call.args as String) {
                "success" -> if (newer) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.VIRTUAL_KEY
                "error" -> if (newer) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS
                else -> HapticFeedbackConstants.LONG_PRESS
            }
            else -> return call.error("unimplemented", "nilk.haptics has no ${call.method}")
        }
        val view = host.activity?.window?.decorView
            ?: return call.error("no_activity", "no window to give feedback through")
        view.performHapticFeedback(constant)
        call.success()
    }
}
