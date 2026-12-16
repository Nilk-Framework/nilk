package com.example.nilk_battery

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/** The Android side of nilk-battery. Nilk calls it on the main thread. */
class NilkBatteryPlugin : NilkPlugin {
    override val channel = "nilk_battery"

    private lateinit var host: NilkPluginHost
    private val filter = IntentFilter(Intent.ACTION_BATTERY_CHANGED)
    // ACTION_BATTERY_CHANGED also comes for temperature and voltage: Rust
    // only hears about the level and the charging state.
    private var last: Map<String, Any>? = null
    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val state = mapOf("level" to level(intent), "charging" to charging(intent))
            if (state != last) {
                last = state
                host.emit(channel, "change", state)
            }
        }
    }

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        // The broadcast is sticky: registering with no receiver returns the
        // latest one.
        val intent = host.context.registerReceiver(null, filter)
            ?: return call.error("unavailable", "no battery status")
        when (call.method) {
            "level" -> call.success(level(intent))
            "is_charging" -> call.success(charging(intent))
            else -> call.error("unimplemented", "no method ${call.method}")
        }
    }

    // Registering also delivers the latest broadcast at once, so a new
    // listener gets the state without waiting for a change.
    override fun onListen(event: String) {
        if (event == "change") host.context.registerReceiver(receiver, filter)
    }

    override fun onCancel(event: String) {
        if (event == "change") {
            host.context.unregisterReceiver(receiver)
            last = null
        }
    }

    private fun level(intent: Intent): Double {
        val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
        val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
        return if (level < 0 || scale <= 0) 0.0 else level.toDouble() / scale
    }

    private fun charging(intent: Intent): Boolean {
        val status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
        val plugged = intent.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0
        return status == BatteryManager.BATTERY_STATUS_CHARGING ||
            (status == BatteryManager.BATTERY_STATUS_FULL && plugged)
    }
}
