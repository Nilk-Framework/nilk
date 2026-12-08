package dev.nilk.plugins.notifications

import android.Manifest
import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost
import org.json.JSONObject

/**
 * nilk-notifications on Android. Scheduled notifications are kept in
 * SharedPreferences and set as inexact alarms ([AlarmReceiver] shows
 * them); [BootReceiver] sets them again after a restart. A tap opens the
 * app with the notification's id and payload in the intent.
 */
class NotificationsPlugin : NilkPlugin {
    override val channel = "nilk.notifications"
    private lateinit var host: NilkPluginHost

    /** Taps that came before Rust listened: the one that launched the app. */
    private val early = ArrayList<Map<String, Any?>>()
    private var listening = false

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        val ctx = host.context
        when (call.method) {
            "show", "schedule" -> {
                if (!Notifier.allowed(ctx)) {
                    return call.error("not_allowed", "the user hasn't allowed notifications")
                }
                if (call.method == "show") {
                    Notifier.post(ctx, Notifier.Item.from(call.args as Map<*, *>))
                } else {
                    val item = Notifier.Item.from(call.arg<Map<*, *>>("notification"))
                    Notifier.schedule(ctx, item, call.arg<Long>("at"))
                }
                call.success()
            }
            "cancel" -> { Notifier.cancel(ctx, (call.args as Long).toInt()); call.success() }
            "cancel_all" -> { Notifier.cancelAll(ctx); call.success() }
            "pending" -> call.success(Notifier.pending(ctx).keys.map { it.toLong() })
            else -> call.error("unimplemented", "nilk.notifications has no ${call.method}")
        }
    }

    override fun onNewIntent(intent: Intent): Boolean {
        if (!intent.hasExtra(Notifier.EXTRA_ID)) return false
        val tap = mapOf(
            "id" to intent.getIntExtra(Notifier.EXTRA_ID, 0).toLong(),
            "payload" to intent.getStringExtra(Notifier.EXTRA_PAYLOAD),
        )
        // Seen: not again if the activity is recreated with this intent.
        intent.removeExtra(Notifier.EXTRA_ID)
        intent.removeExtra(Notifier.EXTRA_PAYLOAD)
        if (listening) host.emit(channel, "tap", tap) else early.add(tap)
        return true
    }

    override fun onListen(event: String) {
        if (event != "tap") return
        listening = true
        for (tap in early) host.emit(channel, "tap", tap)
        early.clear()
    }

    override fun onCancel(event: String) {
        if (event == "tap") listening = false
    }
}

/** Posting and scheduling, also from the receivers, without an activity. */
object Notifier {
    const val EXTRA_ID = "dev.nilk.notifications.id"
    const val EXTRA_PAYLOAD = "dev.nilk.notifications.payload"
    private const val CHANNEL_ID = "nilk.default"
    private const val PREFS = "nilk.notifications"

    class Item(val id: Int, val title: String, val body: String, val payload: String?) {
        fun json(at: Long): String = JSONObject()
            .put("id", id).put("title", title).put("body", body)
            .put("payload", payload ?: JSONObject.NULL).put("at", at)
            .toString()

        companion object {
            fun from(map: Map<*, *>) = Item(
                (map["id"] as Long).toInt(),
                map["title"] as String,
                map["body"] as String,
                map["payload"] as String?,
            )

            fun fromJson(text: String): Pair<Item, Long> {
                val o = JSONObject(text)
                val payload = if (o.isNull("payload")) null else o.getString("payload")
                return Item(o.getInt("id"), o.getString("title"), o.getString("body"), payload) to
                    o.getLong("at")
            }
        }
    }

    fun allowed(ctx: Context): Boolean {
        if (Build.VERSION.SDK_INT >= 33 &&
            ctx.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) return false
        return manager(ctx).areNotificationsEnabled()
    }

    fun post(ctx: Context, item: Item) {
        val manager = manager(ctx)
        if (Build.VERSION.SDK_INT >= 26 && manager.getNotificationChannel(CHANNEL_ID) == null) {
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL_ID, "Notifications", NotificationManager.IMPORTANCE_DEFAULT)
            )
        }
        val open = ctx.packageManager.getLaunchIntentForPackage(ctx.packageName)!!.apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            putExtra(EXTRA_ID, item.id)
            putExtra(EXTRA_PAYLOAD, item.payload)
        }
        val tap = PendingIntent.getActivity(
            ctx, item.id, open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        @Suppress("DEPRECATION")
        val builder = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(ctx, CHANNEL_ID)
            else Notification.Builder(ctx)
        val notification = builder
            // The app's icon; a system one if it has none.
            .setSmallIcon(ctx.applicationInfo.icon.takeIf { it != 0 } ?: android.R.drawable.ic_popup_reminder)
            .setContentTitle(item.title)
            .setContentText(item.body)
            .setStyle(Notification.BigTextStyle().bigText(item.body))
            .setContentIntent(tap)
            .setAutoCancel(true)
            .build()
        manager.notify(item.id, notification)
    }

    fun schedule(ctx: Context, item: Item, at: Long) {
        prefs(ctx).edit().putString(item.id.toString(), item.json(at)).apply()
        setAlarm(ctx, item.id, at)
    }

    /** Sets the alarms again (after a restart). */
    fun restore(ctx: Context) {
        for ((id, json) in pending(ctx)) setAlarm(ctx, id, Item.fromJson(json).second)
    }

    /** Called by the alarm: shows notification [id] and forgets it. */
    fun fire(ctx: Context, id: Int) {
        val json = pending(ctx)[id] ?: return
        prefs(ctx).edit().remove(id.toString()).apply()
        if (allowed(ctx)) post(ctx, Item.fromJson(json).first)
    }

    fun cancel(ctx: Context, id: Int) {
        alarms(ctx).cancel(alarm(ctx, id))
        prefs(ctx).edit().remove(id.toString()).apply()
        manager(ctx).cancel(id)
    }

    fun cancelAll(ctx: Context) {
        for (id in pending(ctx).keys) alarms(ctx).cancel(alarm(ctx, id))
        prefs(ctx).edit().clear().apply()
        manager(ctx).cancelAll()
    }

    fun pending(ctx: Context): Map<Int, String> =
        prefs(ctx).all.mapNotNull { (k, v) -> k.toIntOrNull()?.let { it to v as String } }.toMap()

    private fun setAlarm(ctx: Context, id: Int, at: Long) {
        // Inexact: exact alarms need a permission the user grants in settings.
        alarms(ctx).setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, alarm(ctx, id))
    }

    private fun alarm(ctx: Context, id: Int): PendingIntent = PendingIntent.getBroadcast(
        ctx, id,
        Intent(ctx, AlarmReceiver::class.java).putExtra(EXTRA_ID, id),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    private fun manager(ctx: Context) =
        ctx.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    private fun alarms(ctx: Context) = ctx.getSystemService(Context.ALARM_SERVICE) as AlarmManager

    private fun prefs(ctx: Context) = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
}

/** Shows a scheduled notification when its alarm goes off. */
class AlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        Notifier.fire(context, intent.getIntExtra(Notifier.EXTRA_ID, 0))
    }
}

/** Alarms don't survive a restart: sets them again. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_BOOT_COMPLETED) Notifier.restore(context)
    }
}
