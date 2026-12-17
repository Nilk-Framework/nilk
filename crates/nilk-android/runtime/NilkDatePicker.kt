package dev.nilk

import android.app.DatePickerDialog
import android.app.TimePickerDialog
import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.DatePicker
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.NumberPicker
import android.widget.TextView
import android.widget.TimePicker
import java.text.DateFormat
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Locale
import kotlin.math.roundToInt

/**
 * A `DatePicker`: the platform's pickers, inline in a layout.
 *
 * `display` picks what it holds: 0 compact (fields that open
 * DatePickerDialog / TimePickerDialog), 1 inline (the calendar and the clock
 * face), 2 wheels (the DatePicker's spinners, and NumberPickers for the
 * time: the platform's spinner TimePicker has no public style). `mode` is 0
 * date, 1 time, 2 both. Android fixes a DatePicker's calendar or spinner
 * mode when it is made, so changing either rebuilds the content.
 *
 * Props: `date`, `min`, `max` (yyyymmdd), `time` (minutes since midnight),
 * `hour24`, `minute_interval`, `enabled`. What the user picks goes to Rust
 * as DATE_CHANGED (year, month, day) and TIME_CHANGED (hour, minute); a
 * value Rust sets is never reported back.
 */
class NilkDatePicker(ctx: Context) : FrameLayout(ctx) {
    var node = 0L
    var listenDate = false
    var listenTime = false

    private var mode = 0
    private var display = 0
    private var date: Int? = null
    private var time: Int? = null
    private var min: Int? = null
    private var max: Int? = null
    private var hour24: Boolean? = null
    private var step = 1

    /** Set while Rust's values are applied: the pickers' listeners stay quiet. */
    private var applying = false

    private var datePicker: DatePicker? = null
    private var timePicker: TimePicker? = null
    private var wheels: TimeWheels? = null
    private var dateField: TextView? = null
    private var timeField: TextView? = null

    private val hasDate get() = mode != 1
    private val hasTime get() = mode != 0

    init {
        rebuild()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        // The calendar's month pager keeps the page offset of the width it
        // was first laid out at: a calendar that changes width is made
        // again, at its new width.
        if (datePicker != null && display == 1 && w != oldw) post { rebuild() }
    }

    fun setProp(name: String, unset: Boolean, i: Long, b: Boolean) {
        when (name) {
            "mode" -> { mode = if (unset) 0 else i.toInt(); rebuild() }
            "display" -> { display = if (unset) 0 else i.toInt(); rebuild() }
            "date" -> { date = if (unset) null else i.toInt(); apply() }
            "time" -> { time = if (unset) null else i.toInt(); apply() }
            "min" -> { min = if (unset) null else i.toInt(); apply() }
            "max" -> { max = if (unset) null else i.toInt(); apply() }
            "hour24" -> { hour24 = if (unset) null else b; apply() }
            "minute_interval" -> { step = if (unset) 1 else i.toInt().coerceIn(1, 30); wheels?.show() }
            "enabled" -> { isEnabled = unset || b; applyEnabled() }
        }
    }

    private fun rebuild() {
        removeAllViews()
        datePicker = null
        timePicker = null
        wheels = null
        dateField = null
        timeField = null
        val row = LinearLayout(context)
        row.orientation = if (display == 0) LinearLayout.HORIZONTAL else LinearLayout.VERTICAL
        if (display == 0) {
            if (hasDate) dateField = field { openDateDialog() }.also { row.addView(it) }
            if (hasTime) timeField = field { openTimeDialog() }.also {
                if (hasDate) (it.layoutParams as? LinearLayout.LayoutParams)?.marginStart = dp(8f)
                row.addView(it)
            }
        } else {
            // The calendar sizes its month grid from an exact width: inline
            // pickers fill the picker's width (it takes all it may).
            val fill = LinearLayout.LayoutParams(
                if (display == 1) ViewGroup.LayoutParams.MATCH_PARENT else ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
            if (hasDate) datePicker = newDatePicker().also { row.addView(it, LinearLayout.LayoutParams(fill)) }
            if (hasTime && display == 2) {
                wheels = TimeWheels().also { row.addView(it.view) }
            } else if (hasTime) {
                timePicker = newTimePicker().also { row.addView(it, LinearLayout.LayoutParams(fill)) }
            }
        }
        addView(row, LayoutParams(
            if (display == 1) ViewGroup.LayoutParams.MATCH_PARENT else ViewGroup.LayoutParams.WRAP_CONTENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
            Gravity.START or Gravity.CENTER_VERTICAL,
        ))
        apply()
        applyEnabled()
    }

    private fun newDatePicker(): DatePicker {
        // Without `datePickerMode` in its style, a DatePicker is spinners.
        val picker = if (display == 2) {
            DatePicker(context, null, 0, android.R.style.Widget_DatePicker).also {
                @Suppress("DEPRECATION")
                it.calendarViewShown = false
            }
        } else {
            DatePicker(context)
        }
        val start = shownDate()
        picker.init(start.get(Calendar.YEAR), start.get(Calendar.MONTH), start.get(Calendar.DAY_OF_MONTH)) {
                _, y, m, d ->
            if (!applying) report(y, m + 1, d)
        }
        return picker
    }

    private fun newTimePicker(): TimePicker {
        val picker = TimePicker(context)
        picker.setOnTimeChangedListener { p, h, m ->
            if (applying) return@setOnTimeChangedListener
            val snapped = snap(m)
            if (snapped != m) {
                applying = true
                p.minute = snapped
                applying = false
            }
            reportTime(h, snapped)
        }
        return picker
    }

    /** A compact field: the value, on a rounded background; [open] on tap. */
    private fun field(open: () -> Unit): TextView {
        val tv = TextView(context)
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
        tv.setPadding(dp(12f), dp(8f), dp(12f), dp(8f))
        tv.minHeight = dp(40f)
        tv.gravity = Gravity.CENTER
        val tint = TypedValue()
        context.theme.resolveAttribute(android.R.attr.colorControlHighlight, tint, true)
        tv.background = GradientDrawable().apply {
            cornerRadius = dp(8f).toFloat()
            setColor(if (tint.type >= TypedValue.TYPE_FIRST_COLOR_INT) tint.data else 0x1F888888)
        }
        tv.isClickable = true
        tv.isFocusable = true
        tv.setOnClickListener { if (isEnabled) open() }
        tv.layoutParams = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        return tv
    }

    private fun openDateDialog() {
        val start = shownDate()
        val dialog = DatePickerDialog(context, { _, y, m, d ->
            // Shown at once; Rust puts back a day it rejects.
            date = y * 10000 + (m + 1) * 100 + d
            apply()
            report(y, m + 1, d)
        }, start.get(Calendar.YEAR), start.get(Calendar.MONTH), start.get(Calendar.DAY_OF_MONTH))
        min?.let { dialog.datePicker.minDate = calendar(it).timeInMillis }
        max?.let { dialog.datePicker.maxDate = calendar(it).timeInMillis + DAY - 1 }
        dialog.show()
    }

    private fun openTimeDialog() {
        val (h, m) = shownTime()
        TimePickerDialog(context, { _, hour, minute ->
            val snapped = snap(minute)
            time = hour * 60 + snapped
            apply()
            reportTime(hour, snapped)
        }, h, m, is24()).show()
    }

    /** Shows Rust's values (or today and now) without reporting them. */
    private fun apply() {
        applying = true
        try {
            datePicker?.let { p ->
                // Bounds first: they clamp the day.
                p.minDate = min?.let { calendar(it).timeInMillis } ?: MIN_DATE
                p.maxDate = max?.let { calendar(it).timeInMillis + DAY - 1 } ?: MAX_DATE
                date?.let { d ->
                    val c = calendar(d)
                    val y = c.get(Calendar.YEAR)
                    val mo = c.get(Calendar.MONTH)
                    val day = c.get(Calendar.DAY_OF_MONTH)
                    if (p.year != y || p.month != mo || p.dayOfMonth != day) p.updateDate(y, mo, day)
                }
            }
            wheels?.show()
            timePicker?.let { p ->
                p.setIs24HourView(is24())
                time?.let { t ->
                    if (p.hour != t / 60) p.hour = t / 60
                    if (p.minute != t % 60) p.minute = t % 60
                }
            }
            dateField?.text = DateFormat.getDateInstance(DateFormat.MEDIUM).format(shownDate().time)
            timeField?.text = timeFormat().format(Calendar.getInstance().apply {
                val (h, m) = shownTime()
                set(Calendar.HOUR_OF_DAY, h)
                set(Calendar.MINUTE, m)
            }.time)
        } finally {
            applying = false
        }
    }

    private fun applyEnabled() {
        for (v in listOf<View?>(datePicker, timePicker, wheels?.view, dateField, timeField)) {
            v?.isEnabled = isEnabled
            v?.alpha = if (isEnabled) 1f else 0.5f
        }
    }

    // What the user picks is what the picker shows from now on: Rust doesn't
    // send it back (it only sends a value it rejects or changes).
    private fun report(y: Int, m: Int, d: Int) {
        date = y * 10000 + m * 100 + d
        if (listenDate) NilkEvents.send(node, NilkEvents.DATE_CHANGED, y.toFloat(), m.toFloat(), d.toFloat())
    }

    private fun reportTime(h: Int, m: Int) {
        time = h * 60 + m
        if (listenTime) NilkEvents.send(node, NilkEvents.TIME_CHANGED, h.toFloat(), m.toFloat())
    }

    /** `minute` rounded to the nearest step, without leaving its hour. */
    private fun snap(minute: Int): Int {
        if (step <= 1) return minute
        val rounded = (minute.toDouble() / step).roundToInt() * step
        return if (rounded >= 60) 60 - step else rounded
    }

    private fun is24(): Boolean = hour24 ?: android.text.format.DateFormat.is24HourFormat(context)

    private fun timeFormat(): DateFormat = when (hour24) {
        true -> SimpleDateFormat("HH:mm", Locale.getDefault())
        false -> SimpleDateFormat("h:mm a", Locale.getDefault())
        null -> android.text.format.DateFormat.getTimeFormat(context)
    }

    /** The day shown: Rust's, or today, held within the bounds. */
    private fun shownDate(): Calendar {
        val c = date?.let { calendar(it) } ?: Calendar.getInstance()
        min?.let { if (c.before(calendar(it))) c.timeInMillis = calendar(it).timeInMillis }
        max?.let { if (c.after(calendar(it))) c.timeInMillis = calendar(it).timeInMillis }
        return c
    }

    private fun shownTime(): Pair<Int, Int> {
        time?.let { return Pair(it / 60, it % 60) }
        val now = Calendar.getInstance()
        return Pair(now.get(Calendar.HOUR_OF_DAY), snap(now.get(Calendar.MINUTE)))
    }

    /** A yyyymmdd day as the start of that day, here. */
    private fun calendar(ymd: Int): Calendar {
        val c = Calendar.getInstance()
        c.clear()
        c.set(ymd / 10000, ymd / 100 % 100 - 1, ymd % 100, 0, 0, 0)
        return c
    }

    private fun dp(v: Float): Int =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v, resources.displayMetrics).toInt()

    /**
     * Time wheels: hour, minute (in steps) and, on a 12-hour clock, AM/PM.
     */
    private inner class TimeWheels {
        val view = LinearLayout(context)
        private val hours = NumberPicker(context)
        private val minutes = NumberPicker(context)
        private val halves = NumberPicker(context)

        init {
            view.orientation = LinearLayout.HORIZONTAL
            view.gravity = Gravity.CENTER_VERTICAL
            for (p in listOf(hours, minutes, halves)) {
                p.descendantFocusability = NumberPicker.FOCUS_BLOCK_DESCENDANTS
                p.setOnValueChangedListener { _, _, _ -> if (!applying) changed() }
                view.addView(p)
            }
            val colon = TextView(context)
            colon.text = ":"
            colon.setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f)
            colon.setPadding(dp(4f), 0, dp(4f), 0)
            view.addView(colon, 1)
            // A gap between the minutes' and AM/PM's divider lines.
            (halves.layoutParams as LinearLayout.LayoutParams).marginStart = dp(12f)
        }

        /** Shows Rust's time (or now) on wheels for the current clock and step. */
        fun show() {
            applying = true
            try {
                val h24 = is24()
                val (h, m) = shownTime()
                hours.displayedValues = null
                if (h24) {
                    hours.minValue = 0
                    hours.maxValue = 23
                    hours.setFormatter { "%02d".format(it) }
                    hours.value = h
                } else {
                    hours.minValue = 1
                    hours.maxValue = 12
                    hours.setFormatter(null)
                    hours.value = if (h % 12 == 0) 12 else h % 12
                }
                halves.visibility = if (h24) View.GONE else View.VISIBLE
                halves.minValue = 0
                halves.maxValue = 1
                halves.displayedValues = arrayOf(
                    java.text.DateFormatSymbols.getInstance().amPmStrings[0],
                    java.text.DateFormatSymbols.getInstance().amPmStrings[1],
                )
                halves.value = if (h < 12) 0 else 1
                // Only the minutes in the step.
                minutes.displayedValues = null
                minutes.minValue = 0
                minutes.maxValue = 60 / step - 1
                minutes.displayedValues = Array(60 / step) { "%02d".format(it * step) }
                minutes.value = snap(m) / step
            } finally {
                applying = false
            }
        }

        private fun changed() {
            val hour = if (is24()) {
                hours.value
            } else {
                hours.value % 12 + 12 * halves.value
            }
            val minute = minutes.value * step
            time = hour * 60 + minute
            reportTime(hour, minute)
        }
    }

    private companion object {
        const val DAY = 24L * 60 * 60 * 1000
        // DatePicker's own defaults: 1900-01-01 to 2100-12-31.
        val MIN_DATE: Long = Calendar.getInstance().apply { clear(); set(1900, 0, 1) }.timeInMillis
        val MAX_DATE: Long = Calendar.getInstance().apply { clear(); set(2100, 11, 31, 23, 59, 59) }.timeInMillis
    }
}
