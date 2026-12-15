package dev.nilk.plugins.toast

import com.google.android.material.snackbar.Snackbar
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost
import java.util.LinkedList

/**
 * nilk-toast on Android: a Nilk-drawn Snackbar-style overlay.
 *
 * Uses Material [Snackbar] so it supports styling and an action button.
 * New toasts queue behind the current one; swipe or waiting dismisses.
 */
class ToastPlugin : NilkPlugin {
    override val channel = "nilk.toast"
    private var host: NilkPluginHost? = null
    private val queue: LinkedList<Map<String, Any?>> = LinkedList()
    private var current: Snackbar? = null

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        when (call.method) {
            "show" -> {
                val args = call.args as? Map<*, *> ?: return call.success()
                val msg = args["message"] as? String ?: ""
                val durationSecs = (args["duration_secs"] as? Number)?.toInt() ?: 3
                val actionLabel = args["action_label"] as? String
                val actionId = (args["action_id"] as? Number)?.toLong()

                @Suppress("UNCHECKED_CAST")
                queue.add(mapOf(
                    "message" to msg,
                    "duration_secs" to durationSecs,
                    "action_label" to actionLabel,
                    "action_id" to actionId,
                ))
                call.success()
                showNext()
            }
            "dismiss" -> {
                current?.dismiss()
                call.success()
            }
            else -> call.error("unimplemented", "unknown method: ${call.method}")
        }
    }

    private fun showNext() {
        if (current?.isShownOrQueued == true || queue.isEmpty()) return
        val item = queue.poll() ?: return
        val activity = host?.activity ?: return

        val msg = item["message"] as? String ?: ""
        val durationSecs = item["duration_secs"] as? Int ?: 3
        val actionLabel = item["action_label"] as? String
        val actionId = item["action_id"] as? Long

        val rootView = activity.window.decorView.rootView
        val snackbar = Snackbar.make(
            rootView,
            msg,
            if (durationSecs == 0) Snackbar.LENGTH_INDEFINITE
            else (durationSecs * 1000),
        )

        if (actionLabel != null && actionId != null) {
            snackbar.setAction(actionLabel) {
                host?.emit(channel, "action_tapped", actionId)
            }
        }

        snackbar.addCallback(object : Snackbar.Callback() {
            override fun onDismissed(sb: Snackbar, event: Int) {
                current = null
                showNext()
            }
        })

        current = snackbar
        snackbar.show()
    }
}
