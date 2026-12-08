package {{kotlin_package}}

import android.os.Build
import android.os.Handler
import android.os.Looper
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/** The Android side of {{crate_name}}. Nilk calls it on the main thread. */
class {{class}} : NilkPlugin {
    override val channel = "{{channel}}"

    private lateinit var host: NilkPluginHost
    private val main = Handler(Looper.getMainLooper())
    private var ticks = 0L
    private val tick = object : Runnable {
        override fun run() {
            host.emit(channel, "tick", ++ticks)
            main.postDelayed(this, 1000)
        }
    }

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        when (call.method) {
            // A Rust struct arrives as a map, and goes back as one.
            "platform" -> call.success(mapOf("os" to "Android", "version" to Build.VERSION.RELEASE))
            "greet" -> call.success("Hello, ${call.args}, from Kotlin")
            else -> call.error("unimplemented", "no method ${call.method}")
        }
    }

    override fun onListen(event: String) {
        if (event == "tick") main.postDelayed(tick, 1000)
    }

    override fun onCancel(event: String) {
        if (event == "tick") main.removeCallbacks(tick)
    }
}
