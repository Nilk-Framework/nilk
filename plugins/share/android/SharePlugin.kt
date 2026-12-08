package dev.nilk.plugins.share

import android.content.Intent
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/** nilk-share on Android: an ACTION_SEND chooser. */
class SharePlugin : NilkPlugin {
    override val channel = "nilk.share"
    private lateinit var host: NilkPluginHost

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        if (call.method != "text") return call.error("unimplemented", "nilk.share has no ${call.method}")
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_TEXT, call.arg<String>("text"))
            call.arg<String?>("subject")?.let { putExtra(Intent.EXTRA_SUBJECT, it) }
        }
        val chooser = Intent.createChooser(send, null)
        val activity = host.activity
        if (activity == null) chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        (activity ?: host.context).startActivity(chooser)
        call.success()
    }
}
