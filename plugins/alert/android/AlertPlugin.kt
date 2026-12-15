package dev.nilk.plugins.alert

import android.app.Activity
import android.app.AlertDialog
import android.content.DialogInterface
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.util.TypedValue
import android.view.Gravity
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/**
 * nilk-alert on Android: the platform's AlertDialog, themed by the app's
 * Material theme. It needs neither AndroidX nor Material: NilkActivity is a
 * plain Activity.
 *
 * An alert whose actions fit the dialog's three buttons (at most one Cancel,
 * at most two others) uses them: Cancel on the negative button, the last
 * other action on the positive one. Any other alert, and every sheet, lists
 * its actions instead; a sheet sits at the bottom of the screen.
 *
 * The answer is `{index, text}` for a tapped action, or nothing when the
 * dialog is cancelled with Back or a tap outside.
 */
class AlertPlugin : NilkPlugin {
    override val channel = "nilk.alert"
    private lateinit var host: NilkPluginHost

    private class Action(val label: String, val style: String)

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    // Calls arrive on the main thread, where dialogs are shown.
    override fun onCall(call: NilkCall) {
        if (call.method != "show") {
            call.error("unimplemented", "nilk.alert has no method ${call.method}")
            return
        }
        val args = call.args as? Map<*, *>
        if (args == null) {
            call.error("decode", "show takes an alert")
            return
        }
        val activity = host.activity
        if (activity == null || activity.isFinishing) {
            call.success(null)
            return
        }

        val title = args["title"] as? String ?: ""
        val message = args["message"] as? String
        val sheet = args["style"] == "sheet"
        val placeholder = args["text_field_placeholder"] as? String
        val actions = (args["actions"] as? List<*>).orEmpty().mapNotNull {
            val a = it as? Map<*, *> ?: return@mapNotNull null
            Action(a["label"] as? String ?: "", a["style"] as? String ?: "default")
        }

        // Answer once, whichever way the dialog closes.
        var answered = false
        var input: EditText? = null
        fun answer(index: Int?) {
            if (answered) return
            answered = true
            call.success(index?.let { mapOf("index" to it, "text" to input?.text?.toString()) })
        }

        val builder = AlertDialog.Builder(activity)
        if (title.isNotEmpty()) builder.setTitle(title)
        builder.setOnCancelListener { answer(null) }
        builder.setOnDismissListener { answer(null) }

        val cancels = actions.indices.filter { actions[it].style == "cancel" }
        val others = actions.indices.filter { actions[it].style != "cancel" }
        val buttons = !sheet && cancels.size <= 1 && others.size <= 2

        lateinit var dialog: AlertDialog
        if (buttons) {
            if (message != null) builder.setMessage(message)
            placeholder?.let {
                input = field(activity, it)
                builder.setView(padded(activity, input!!))
            }
            cancels.firstOrNull()?.let { i ->
                builder.setNegativeButton(actions[i].label) { _, _ -> answer(i) }
            }
            others.lastOrNull()?.let { i ->
                builder.setPositiveButton(actions[i].label) { _, _ -> answer(i) }
            }
            if (others.size == 2) {
                val i = others.first()
                builder.setNeutralButton(actions[i].label) { _, _ -> answer(i) }
            }
            // An alert with no actions still needs a way out.
            if (actions.isEmpty()) builder.setPositiveButton(android.R.string.ok, null)
            dialog = builder.create()
            dialog.setOnShowListener {
                for ((which, i) in listOf(
                    DialogInterface.BUTTON_NEGATIVE to cancels.firstOrNull(),
                    DialogInterface.BUTTON_POSITIVE to others.lastOrNull(),
                    DialogInterface.BUTTON_NEUTRAL to others.takeIf { it.size == 2 }?.first(),
                )) {
                    if (i != null && actions[i].style == "destructive") {
                        dialog.getButton(which)?.setTextColor(DESTRUCTIVE)
                    }
                }
            }
        } else {
            val column = LinearLayout(activity)
            column.orientation = LinearLayout.VERTICAL
            val side = dp(activity, 24f)
            column.setPadding(0, dp(activity, if (title.isEmpty()) 16f else 4f), 0, dp(activity, 8f))
            if (message != null) {
                val text = TextView(activity)
                text.text = message
                text.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
                text.setPadding(side, 0, side, dp(activity, 12f))
                column.addView(text)
            }
            placeholder?.let {
                input = field(activity, it)
                column.addView(padded(activity, input!!))
            }
            actions.forEachIndexed { i, action ->
                val button = Button(activity, null, android.R.attr.borderlessButtonStyle)
                button.text = action.label
                button.isAllCaps = false
                button.gravity = Gravity.CENTER_VERTICAL or Gravity.START
                button.setPadding(side, 0, side, 0)
                button.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
                if (action.style == "destructive") button.setTextColor(DESTRUCTIVE)
                button.setOnClickListener {
                    answer(i)
                    dialog.dismiss()
                }
                column.addView(
                    button,
                    LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(activity, 52f)),
                )
            }
            val scroll = ScrollView(activity)
            scroll.addView(column)
            builder.setView(scroll)
            dialog = builder.create()
            if (sheet) dialog.window?.setGravity(Gravity.BOTTOM)
        }

        if (input != null) {
            dialog.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE)
        }
        dialog.show()
        if (sheet) dialog.window?.let { w ->
            // Edge to edge along the bottom, with rounded top corners, in the
            // dialog's own colour. The size only holds once it is showing.
            val surface = TypedValue()
            val color = if (dialog.context.theme.resolveAttribute(android.R.attr.colorBackground, surface, true) &&
                surface.type >= TypedValue.TYPE_FIRST_COLOR_INT && surface.type <= TypedValue.TYPE_LAST_COLOR_INT
            ) surface.data else Color.DKGRAY
            val r = dp(activity, 16f).toFloat()
            w.setBackgroundDrawable(GradientDrawable().apply {
                setColor(color)
                cornerRadii = floatArrayOf(r, r, r, r, 0f, 0f, 0f, 0f)
            })
            w.decorView.setPadding(0, 0, 0, 0)
            w.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        }
        input?.requestFocus()
    }

    private fun field(activity: Activity, placeholder: String): EditText {
        val input = EditText(activity)
        input.hint = placeholder
        input.isSingleLine = true
        return input
    }

    private fun padded(activity: Activity, input: EditText): LinearLayout {
        val box = LinearLayout(activity)
        val side = dp(activity, 20f)
        box.setPadding(side, dp(activity, 8f), side, 0)
        box.addView(
            input,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )
        return box
    }

    private fun dp(activity: Activity, value: Float): Int =
        TypedValue.applyDimension(
            TypedValue.COMPLEX_UNIT_DIP, value, activity.resources.displayMetrics
        ).toInt()

    companion object {
        private val DESTRUCTIVE = Color.rgb(0xD3, 0x2F, 0x2F)
    }
}
