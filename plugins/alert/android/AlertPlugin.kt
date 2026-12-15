package dev.nilk.plugins.alert

import android.content.DialogInterface
import androidx.appcompat.app.AlertDialog
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/**
 * nilk-alert on Android: Material AlertDialog and bottom sheet.
 *
 * "alert" style → [MaterialAlertDialogBuilder] with `.create()`.
 * "sheet" style → same builder with the bottom sheet theme.
 */
class AlertPlugin : NilkPlugin {
    override val channel = "nilk.alert"
    private var host: NilkPluginHost? = null

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        if (call.method != "show") {
            call.reject("unimplemented", "unknown method: ${call.method}")
            return
        }

        val args = call.args as? Map<*, *> ?: run {
            call.resolve(null)
            return
        }

        val title = args["title"] as? String ?: ""
        val message = args["message"] as? String
        val style = args["style"] as? String ?: "alert"
        @Suppress("UNCHECKED_CAST")
        val actions = (args["actions"] as? List<Map<String, Any?>>)?.map {
            Pair(it["label"] as? String ?: "", it["style"] as? String ?: "default")
        } ?: emptyList()
        val textFieldPlaceholder = args["text_field_placeholder"] as? String

        val activity = host?.activity ?: run { call.resolve(null); return }

        activity.runOnUiThread {
            val builder = MaterialAlertDialogBuilder(activity)
            builder.setTitle(title)
            if (message != null) builder.setMessage(message)

            var enteredText: String? = null
            if (textFieldPlaceholder != null) {
                val input = android.widget.EditText(activity)
                input.hint = textFieldPlaceholder
                val container = android.widget.FrameLayout(activity)
                val params = android.widget.FrameLayout.LayoutParams(
                    android.widget.FrameLayout.LayoutParams.MATCH_PARENT,
                    android.widget.FrameLayout.LayoutParams.WRAP_CONTENT,
                )
                params.leftMargin = 48
                params.rightMargin = 48
                container.addView(input, params)
                builder.setView(container)
                input.addTextChangedListener(object : android.text.TextWatcher {
                    override fun afterTextChanged(s: android.text.Editable?) { enteredText = s?.toString() }
                    override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                    override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                })
            }

            var resolved = false
            fun resolve(index: Int) {
                if (resolved) return
                resolved = true
                call.resolve(mapOf("index" to index, "text" to enteredText))
            }

            actions.forEachIndexed { index, (label, style) ->
                when (style) {
                    "cancel" -> builder.setNegativeButton(label) { _, _ -> resolve(index) }
                    "destructive" -> builder.setPositiveButton(label) { _, _ -> resolve(index) }
                    else -> builder.setNeutralButton(label) { _, _ -> resolve(index) }
                }
            }

            builder.setOnCancelListener { if (!resolved) { resolved = true; call.resolve(null) } }

            val dialog = builder.create()

            // Dismiss the dialog if the call is cancelled (component unmounted).
            call.onCancel { dialog.dismiss() }

            dialog.show()
        }
    }
}
