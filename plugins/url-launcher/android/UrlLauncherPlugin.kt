package dev.nilk.plugins.urllauncher

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/** nilk-url-launcher on Android: an ACTION_VIEW intent. */
class UrlLauncherPlugin : NilkPlugin {
    override val channel = "nilk.url_launcher"
    private lateinit var host: NilkPluginHost

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        when (call.method) {
            "launch" -> launch(call)
            "can_open" -> canOpen(call)
            else -> call.error("unimplemented", "nilk.url_launcher has no ${call.method}")
        }
    }

    /** Whether an app handles the URL. Apps outside the caller's
     *  `<queries>` are invisible on Android 11+ and count as missing. */
    private fun canOpen(call: NilkCall) {
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(call.args as String))
        call.success(intent.resolveActivity(host.context.packageManager) != null)
    }

    private fun launch(call: NilkCall) {
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(call.args as String))
        val activity = host.activity
        if (activity == null) intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            (activity ?: host.context).startActivity(intent)
            call.success(true)
        } catch (e: ActivityNotFoundException) {
            call.success(false)
        }
    }
}
