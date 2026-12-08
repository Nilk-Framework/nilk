package dev.nilk.plugins.clipboard

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/** nilk-clipboard on Android. */
class ClipboardPlugin : NilkPlugin {
    override val channel = "nilk.clipboard"
    private lateinit var host: NilkPluginHost

    private val clipboard
        get() = host.context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        when (call.method) {
            "get_text" -> {
                val clip = clipboard.primaryClip
                val text = if (clip != null && clip.itemCount > 0) {
                    clip.getItemAt(0).coerceToText(host.context)?.toString()
                } else null
                call.success(text)
            }
            "set_text" -> {
                clipboard.setPrimaryClip(ClipData.newPlainText("text", call.args as String))
                call.success()
            }
            else -> call.error("unimplemented", "nilk.clipboard has no ${call.method}")
        }
    }
}
