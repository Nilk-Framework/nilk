package dev.nilk.plugins.calendar

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.provider.CalendarContract
import android.provider.CalendarContract.Events
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost
import java.util.Calendar
import java.util.GregorianCalendar
import java.util.TimeZone

/** nilk-calendar on Android: the calendar app's editor, through ACTION_INSERT. */
class CalendarPlugin : NilkPlugin {
    override val channel = "nilk.calendar"
    private lateinit var host: NilkPluginHost

    /** The call waiting for the editor to close. */
    private var waiting: NilkCall? = null

    /** The activity that opened the editor. */
    private var opener: Activity? = null

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        if (call.method != "open_editor") {
            return call.error("unimplemented", "nilk.calendar has no ${call.method}")
        }
        // A calendar app that crashes takes the opener with it: no result comes.
        if (opener?.isDestroyed == true) finish("unknown")
        if (waiting != null) return call.error("busy", "an event editor is already showing")
        val activity = host.activity ?: return call.error("no_activity", "no activity to show it from")

        val allDay = call.arg<Boolean>("all_day")
        val zoneName = call.arg<String?>("time_zone").takeUnless { allDay }
        if (zoneName != null && zoneName !in TimeZone.getAvailableIDs()) {
            return call.error("unknown_time_zone", "no time zone named $zoneName")
        }
        // All-day events run from midnight to midnight UTC, the end excluded.
        val zone = when {
            allDay -> TimeZone.getTimeZone("UTC")
            zoneName != null -> TimeZone.getTimeZone(zoneName)
            else -> TimeZone.getDefault()
        }
        val start = calendar(call.arg("start"), zone)
        val end = calendar(call.arg("end"), zone)
        if (allDay) end.add(Calendar.DAY_OF_MONTH, 1)

        val intent = Intent(Intent.ACTION_INSERT, Events.CONTENT_URI).apply {
            putExtra(Events.TITLE, call.arg<String>("title"))
            putExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, start.timeInMillis)
            putExtra(CalendarContract.EXTRA_EVENT_END_TIME, end.timeInMillis)
            putExtra(CalendarContract.EXTRA_EVENT_ALL_DAY, allDay)
            call.arg<String?>("location")?.let { putExtra(Events.EVENT_LOCATION, it) }
            call.arg<String?>("notes")?.let { putExtra(Events.DESCRIPTION, it) }
            zoneName?.let { putExtra(Events.EVENT_TIMEZONE, it) }
        }
        waiting = call
        opener = activity
        try {
            activity.startActivityForResult(intent, REQUEST)
        } catch (e: ActivityNotFoundException) {
            waiting = null
            opener = null
            call.error("no_calendar_app", "no app to add the event with")
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode != REQUEST) return false
        // Calendar apps answer RESULT_CANCELED after a save too.
        finish(if (resultCode == Activity.RESULT_OK) "saved" else "unknown")
        return true
    }

    private fun finish(result: String) {
        waiting?.success(result)
        waiting = null
        opener = null
    }

    /** A `{date, time}` map as that moment in [zone]. */
    private fun calendar(moment: Map<String, Map<String, Number>>, zone: TimeZone): Calendar {
        val date = moment.getValue("date")
        val time = moment.getValue("time")
        return GregorianCalendar(zone).apply {
            clear()
            set(
                date.getValue("year").toInt(),
                date.getValue("month").toInt() - 1,
                date.getValue("day").toInt(),
                time.getValue("hour").toInt(),
                time.getValue("minute").toInt(),
            )
        }
    }

    private companion object {
        const val REQUEST = 0x4e43 // "NC"
    }
}
