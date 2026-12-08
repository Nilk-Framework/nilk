package dev.nilk

import android.app.Activity
import android.content.Intent
import android.os.Handler
import android.os.Looper

/**
 * The native half of a Nilk plugin. `cargo nilk` creates one instance per
 * process, of the class named in the plugin crate's
 * `[package.metadata.nilk.plugin.android]`, and calls it on the main
 * thread.
 */
interface NilkPlugin {
    /** The channel name the plugin's Rust code calls, like "nilk.storage". */
    val channel: String

    /**
     * Called once, before any call. [host] gives the current activity (it
     * changes when Android recreates it) and sends events.
     */
    fun attach(host: NilkPluginHost) {}

    /** Answers a call from Rust: exactly once, with [NilkCall.success] or [NilkCall.error]. */
    fun onCall(call: NilkCall)

    /** Rust started listening to [event]. */
    fun onListen(event: String) {}

    /** Rust stopped listening to [event]. */
    fun onCancel(event: String) {}

    /** An activity result; `true` if it was this plugin's request. */
    fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean = false

    /** A permission request's result; `true` if it was this plugin's request. */
    fun onRequestPermissionsResult(
        requestCode: Int, permissions: Array<out String>, grantResults: IntArray
    ): Boolean = false

    /**
     * An intent for the activity: the one that launched it (not again when
     * Android recreates it), then any that reach it while it runs (a
     * notification tap, a link). `true` if it was for this plugin.
     */
    fun onNewIntent(intent: Intent): Boolean = false
}

/** What plugins get from Nilk. */
class NilkPluginHost internal constructor() {
    /** The activity showing the app (null while there is none). */
    var activity: Activity? = null
        internal set

    /** The application context. */
    val context: android.content.Context
        get() = NilkPlugins.appContext!!

    /** Sends event [event] of [channel] with [value] to Rust. Any thread. */
    fun emit(channel: String, event: String, value: Any?) {
        NilkPlugins.emit(channel, event, value)
    }
}

/** One call from Rust. Answer it once, from any thread. */
class NilkCall internal constructor(
    val method: String,
    /** The arguments, decoded: a Map for a Rust struct, a List for a tuple, .. */
    val args: Any?,
    private val id: Long,
) {
    @Volatile private var answered = false

    /** The argument [key] of a struct (map) argument. */
    @Suppress("UNCHECKED_CAST")
    fun <T> arg(key: String): T = (args as Map<Any?, Any?>)[key] as T

    fun success(value: Any? = null) = answer(true, value)

    /** Fails the call: Rust gets a `PluginError` with [code] and [message]. */
    fun error(code: String, message: String) = answer(false, listOf(code, message))

    private fun answer(ok: Boolean, value: Any?) {
        if (answered) return
        answered = true
        val bytes = try {
            NilkCbor.encode(value)
        } catch (e: IllegalArgumentException) {
            return NilkPlugins.reply(id, false, NilkCbor.encode(listOf("encode", e.message ?: "")))
        }
        NilkPlugins.reply(id, ok, bytes)
    }
}

/** Routes calls between Rust and the plugins. */
object NilkPlugins {
    private val main = Handler(Looper.getMainLooper())
    private val plugins = HashMap<String, NilkPlugin>()
    private val host = NilkPluginHost()
    internal var appContext: android.content.Context? = null

    /** Called by NilkActivity.onCreate, before Rust starts. */
    fun attach(activity: Activity) {
        appContext = activity.applicationContext
        host.activity = activity
        if (plugins.isEmpty()) {
            for (p in dev.nilk.generated.NilkGeneratedPlugins.create()) {
                plugins[p.channel] = p
                p.attach(host)
            }
        }
    }

    fun detach(activity: Activity) {
        if (host.activity === activity) host.activity = null
    }

    fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean =
        plugins.values.any { it.onActivityResult(requestCode, resultCode, data) }

    fun onRequestPermissionsResult(
        requestCode: Int, permissions: Array<out String>, grantResults: IntArray
    ): Boolean = plugins.values.any {
        it.onRequestPermissionsResult(requestCode, permissions, grantResults)
    }

    fun onNewIntent(intent: Intent): Boolean = plugins.values.any { it.onNewIntent(intent) }

    /** Called from Rust, on any thread. */
    @JvmStatic
    fun invoke(channel: String, method: String, id: Long, args: ByteArray) {
        main.post {
            val plugin = plugins[channel]
            try {
                val decoded = NilkCbor.decode(args)
                when {
                    method == "_listen" -> plugin?.onListen(decoded as String)
                    method == "_cancel" -> plugin?.onCancel(decoded as String)
                    plugin == null -> NilkCall(method, decoded, id).error(
                        "unimplemented", "no plugin answers channel $channel on Android")
                    else -> plugin.onCall(NilkCall(method, decoded, id))
                }
            } catch (e: Exception) {
                android.util.Log.e("nilk", "plugin $channel.$method failed", e)
                if (id != 0L) NilkCall(method, null, id).error("exception", e.toString())
            }
        }
    }

    internal fun reply(id: Long, ok: Boolean, bytes: ByteArray) {
        if (id != 0L) nativeReply(id, ok, bytes)
    }

    internal fun emit(channel: String, event: String, value: Any?) {
        nativeEmit(channel, event, NilkCbor.encode(value))
    }

    @JvmStatic private external fun nativeReply(id: Long, ok: Boolean, payload: ByteArray)
    @JvmStatic private external fun nativeEmit(channel: String, event: String, payload: ByteArray)
}
