package dev.nilk.plugins.permissions

import android.Manifest
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/**
 * nilk-permissions on Android: runtime permissions. Android doesn't say
 * whether the user has been asked, so the plugin remembers it, to tell
 * "undetermined" from "blocked" (denied with "don't ask again").
 */
class PermissionsPlugin : NilkPlugin {
    override val channel = "nilk.permissions"
    private lateinit var host: NilkPluginHost

    /** Requests wait their turn: Android shows one prompt at a time. */
    private val queue = ArrayDeque<Pair<NilkCall, String>>()
    private var asking: Pair<NilkCall, String>? = null

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        when (call.method) {
            "check" -> {
                val name = call.args as String
                val perms = declared(name, call) ?: return
                call.success(status(name, perms))
            }
            "request" -> {
                val name = call.args as String
                declared(name, call) ?: return
                queue.addLast(call to name)
                next()
            }
            "open_settings" -> {
                val intent = Intent(
                    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.fromParts("package", host.context.packageName, null),
                )
                val activity = host.activity
                if (activity == null) intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                try {
                    (activity ?: host.context).startActivity(intent)
                    call.success(true)
                } catch (e: Exception) {
                    call.success(false)
                }
            }
            else -> call.error("unimplemented", "nilk.permissions has no ${call.method}")
        }
    }

    private fun next() {
        if (asking != null) return
        val (call, name) = queue.removeFirstOrNull() ?: return
        val perms = permissions(name).orEmpty().filter { it in manifest }
        val now = status(name, perms)
        // Nothing to ask: granted, blocked, or notifications before API 33.
        if (now == "granted" || now == "limited" || now == "blocked" || perms.isEmpty()) {
            call.success(now)
            return next()
        }
        val activity = host.activity
            ?: return call.error("no_activity", "no activity to ask from").also { next() }
        asking = call to name
        prefs.edit().putBoolean(name, true).apply()
        activity.requestPermissions(perms.toTypedArray(), REQUEST)
    }

    override fun onRequestPermissionsResult(
        requestCode: Int, permissions: Array<out String>, grantResults: IntArray
    ): Boolean {
        if (requestCode != REQUEST) return false
        val (call, name) = asking ?: return true
        asking = null
        call.success(status(name, permissions(name).orEmpty().filter { it in manifest }))
        next()
        return true
    }

    /** The manifest permissions of [name] the app declares, or null after failing [call]. */
    private fun declared(name: String, call: NilkCall): List<String>? {
        val all = permissions(name)
            ?: return null.also { call.error("unimplemented", "unknown permission $name") }
        val declared = all.filter { it in manifest }
        if (all.isNotEmpty() && declared.isEmpty()) {
            call.error(
                "not_declared",
                "$name needs ${all.joinToString(" or ")}: add it to permissions under " +
                    "[android] in Nilk.toml",
            )
            return null
        }
        return declared
    }

    /** The manifest permissions behind [name] on this device (empty: none needed). */
    private fun permissions(name: String): List<String>? = when (name) {
        "camera" -> listOf(Manifest.permission.CAMERA)
        "microphone" -> listOf(Manifest.permission.RECORD_AUDIO)
        "photos" ->
            if (Build.VERSION.SDK_INT >= 33) listOf(Manifest.permission.READ_MEDIA_IMAGES)
            else listOf(Manifest.permission.READ_EXTERNAL_STORAGE)
        "location" -> listOf(
            Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION,
        )
        "notifications" ->
            if (Build.VERSION.SDK_INT >= 33) listOf(Manifest.permission.POST_NOTIFICATIONS)
            else emptyList()
        else -> null
    }

    private fun status(name: String, perms: List<String>): String {
        val ctx = host.context
        val granted = perms.filter {
            ctx.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED
        }
        if (name == "notifications") {
            val enabled = (ctx.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager)
                .areNotificationsEnabled()
            if (perms.isEmpty() || granted.isNotEmpty()) return if (enabled) "granted" else "blocked"
        }
        if (name == "location" && granted.isNotEmpty()) {
            return if (Manifest.permission.ACCESS_FINE_LOCATION in granted) "granted" else "limited"
        }
        if (perms.isNotEmpty() && granted.size == perms.size) return "granted"
        if (!prefs.getBoolean(name, false)) return "undetermined"
        // Asked before. Android shows the prompt again only while it wants a
        // rationale; after a second "no" it stops.
        val activity = host.activity ?: return "denied"
        val rationale = perms.any { activity.shouldShowRequestPermissionRationale(it) }
        return if (rationale) "denied" else "blocked"
    }

    private val manifest: Set<String> by lazy {
        val ctx = host.context
        val info = ctx.packageManager.getPackageInfo(ctx.packageName, PackageManager.GET_PERMISSIONS)
        info.requestedPermissions?.toSet() ?: emptySet()
    }

    private val prefs by lazy {
        host.context.getSharedPreferences("nilk.permissions", Context.MODE_PRIVATE)
    }

    private companion object {
        const val REQUEST = 0x4e50 // "NP"
    }
}
