package dev.nilk.plugins.mcpauth

import android.content.Intent
import android.net.Uri
import androidx.browser.customtabs.CustomTabsIntent
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/**
 * nilk-mcp OAuth on Android: opens the authorization URL in a Chrome Custom
 * Tab and intercepts the redirect back to the app via [onNewIntent].
 *
 * The app's AndroidManifest.xml must declare an intent filter for the redirect
 * scheme so Android routes the redirect back to [NilkActivity]:
 *
 * ```xml
 * <intent-filter>
 *   <action android:name="android.intent.action.VIEW" />
 *   <category android:name="android.intent.category.DEFAULT" />
 *   <category android:name="android.intent.category.BROWSABLE" />
 *   <data android:scheme="nilk-mcp" />
 * </intent-filter>
 * ```
 *
 * The access token is never logged or included in any error message.
 */
class McpAuthPlugin : NilkPlugin {
    override val channel = "nilk.mcp_auth"
    private lateinit var host: NilkPluginHost

    /** The pending call waiting for the redirect; at most one at a time. */
    @Volatile private var pending: NilkCall? = null

    /** The redirect scheme registered for the current sign-in attempt. */
    @Volatile private var redirectScheme: String? = null

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        when (call.method) {
            "open_for_code" -> openForCode(call)
            else -> call.error("unimplemented", "nilk.mcp_auth has no ${call.method}")
        }
    }

    private fun openForCode(call: NilkCall) {
        if (pending != null) {
            return call.error("busy", "an OAuth session is already in progress")
        }
        val url = call.arg<String>("url")
        val scheme = call.arg<String>("redirect_scheme")
        val uri = runCatching { Uri.parse(url) }.getOrElse {
            return call.error("invalid_url", "not a valid URL: $url")
        }

        redirectScheme = scheme
        pending = call

        CustomTabsIntent.Builder()
            .setShareState(CustomTabsIntent.SHARE_STATE_OFF)
            .build()
            .launchUrl(host.context, uri)
    }

    /**
     * Called by [NilkActivity.onNewIntent] for every incoming intent.
     * Returns true when the intent carries the OAuth redirect so the activity
     * does not forward it to Rust's URL handler.
     */
    override fun onNewIntent(intent: Intent): Boolean {
        val uri = intent.data ?: return false
        val scheme = redirectScheme ?: return false
        if (!uri.scheme.equals(scheme, ignoreCase = true)) return false

        val call = pending ?: return true
        pending = null
        redirectScheme = null
        call.success(uri.toString())
        return true
    }
}
