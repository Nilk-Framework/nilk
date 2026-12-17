package dev.nilk.plugins.datepicker

import android.app.DatePickerDialog
import android.app.TimePickerDialog
import android.text.format.DateFormat
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost
import java.util.Calendar
import kotlin.math.roundToInt

/**
 * nilk-date-picker on Android: the platform's DatePickerDialog and
 * TimePickerDialog, in the app's theme. Material's pickers need AndroidX and
 * a FragmentActivity; NilkActivity is a plain Activity.
 *
 * Dates cross as `{year, month, day}` (month from 1) and times as
 * `{hour, minute}`, in the device's time zone. A cancelled picker answers
 * nothing.
 */
class DatePickerPlugin : NilkPlugin {
    override val channel = "nilk.date_picker"
    private lateinit var host: NilkPluginHost

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    // Calls arrive on the main thread, where dialogs are shown.
    override fun onCall(call: NilkCall) {
        when (call.method) {
            "pick_date" -> pickDate(call)
            "pick_time" -> pickTime(call)
            "today" -> {
                val now = Calendar.getInstance()
                call.success(date(now))
            }
            "now" -> {
                val now = Calendar.getInstance()
                call.success(mapOf("hour" to now.get(Calendar.HOUR_OF_DAY), "minute" to now.get(Calendar.MINUTE)))
            }
            else -> call.error("unimplemented", "nilk.date_picker has no method ${call.method}")
        }
    }

    private fun pickDate(call: NilkCall) {
        val args = call.args as? Map<*, *> ?: emptyMap<Any, Any>()
        val activity = host.activity
        if (activity == null || activity.isFinishing) {
            call.success(null)
            return
        }
        val min = calendar(args["min"])
        val max = calendar(args["max"])
        // Opens on the day asked for, or today, held within the bounds.
        val start = calendar(args["initial"]) ?: Calendar.getInstance()
        if (min != null && start.before(min)) start.timeInMillis = min.timeInMillis
        if (max != null && start.after(max)) start.timeInMillis = max.timeInMillis

        var answered = false
        val dialog = DatePickerDialog(
            activity,
            { _, year, month, day ->
                if (!answered) {
                    answered = true
                    call.success(mapOf("year" to year, "month" to month + 1, "day" to day))
                }
            },
            start.get(Calendar.YEAR),
            start.get(Calendar.MONTH),
            start.get(Calendar.DAY_OF_MONTH),
        )
        // The picker compares instants: the first bound from the start of its
        // day, the last up to the end of its day.
        min?.let { dialog.datePicker.minDate = it.timeInMillis }
        max?.let {
            it.set(Calendar.HOUR_OF_DAY, 23)
            it.set(Calendar.MINUTE, 59)
            it.set(Calendar.SECOND, 59)
            dialog.datePicker.maxDate = it.timeInMillis
        }
        dialog.setOnDismissListener {
            if (!answered) {
                answered = true
                call.success(null)
            }
        }
        dialog.show()
    }

    private fun pickTime(call: NilkCall) {
        val args = call.args as? Map<*, *> ?: emptyMap<Any, Any>()
        val activity = host.activity
        if (activity == null || activity.isFinishing) {
            call.success(null)
            return
        }
        val initial = args["initial"] as? Map<*, *>
        val now = Calendar.getInstance()
        val hour = (initial?.get("hour") as? Number)?.toInt() ?: now.get(Calendar.HOUR_OF_DAY)
        val minute = (initial?.get("minute") as? Number)?.toInt() ?: now.get(Calendar.MINUTE)
        val hour24 = args["hour24"] as? Boolean ?: DateFormat.is24HourFormat(activity)
        val step = (args["minute_interval"] as? Number)?.toInt()?.takeIf { it in 1..30 && 60 % it == 0 } ?: 1

        var answered = false
        val dialog = TimePickerDialog(
            activity,
            { _, h, m ->
                if (!answered) {
                    answered = true
                    call.success(mapOf("hour" to h, "minute" to snap(m, step)))
                }
            },
            hour,
            snap(minute, step),
            hour24,
        )
        dialog.setOnDismissListener {
            if (!answered) {
                answered = true
                call.success(null)
            }
        }
        dialog.show()
    }

    /** `minute` rounded to the nearest step, without leaving its hour. */
    private fun snap(minute: Int, step: Int): Int {
        if (step <= 1) return minute
        val rounded = (minute.toDouble() / step).roundToInt() * step
        return if (rounded >= 60) 60 - step else rounded
    }

    private fun date(c: Calendar): Map<String, Int> = mapOf(
        "year" to c.get(Calendar.YEAR),
        "month" to c.get(Calendar.MONTH) + 1,
        "day" to c.get(Calendar.DAY_OF_MONTH),
    )

    /** A `{year, month, day}` map as the start of that day, here. */
    private fun calendar(value: Any?): Calendar? {
        val map = value as? Map<*, *> ?: return null
        val year = (map["year"] as? Number)?.toInt() ?: return null
        val month = (map["month"] as? Number)?.toInt() ?: return null
        val day = (map["day"] as? Number)?.toInt() ?: return null
        val c = Calendar.getInstance()
        c.clear()
        c.set(year, month - 1, day, 0, 0, 0)
        return c
    }
}
