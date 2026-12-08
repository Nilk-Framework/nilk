package dev.nilk.plugins.storage

import android.content.Context
import android.util.Base64
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/** nilk-storage on Android: SharedPreferences, values as Base64 CBOR. */
class StoragePlugin : NilkPlugin {
    override val channel = "nilk.storage"
    private lateinit var host: NilkPluginHost

    private val prefs
        get() = host.context.getSharedPreferences("nilk.storage", Context.MODE_PRIVATE)

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        when (call.method) {
            "get" -> {
                val stored = prefs.getString(call.args as String, null)
                call.success(stored?.let { Base64.decode(it, Base64.NO_WRAP) })
            }
            "set" -> {
                val value = call.arg<ByteArray>("value")
                prefs.edit()
                    .putString(call.arg<String>("key"), Base64.encodeToString(value, Base64.NO_WRAP))
                    .apply()
                call.success()
            }
            "remove" -> { prefs.edit().remove(call.args as String).apply(); call.success() }
            "keys" -> call.success(prefs.all.keys.toList())
            "clear" -> { prefs.edit().clear().apply(); call.success() }
            else -> call.error("unimplemented", "nilk.storage has no ${call.method}")
        }
    }
}
