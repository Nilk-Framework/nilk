package dev.nilk.plugins.solanamwa

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import com.solana.mobilewalletadapter.clientlib.protocol.JsonRpc20Client
import com.solana.mobilewalletadapter.clientlib.protocol.MobileWalletAdapterClient
import com.solana.mobilewalletadapter.clientlib.scenario.LocalAssociationIntentCreator
import com.solana.mobilewalletadapter.clientlib.scenario.LocalAssociationScenario
import com.solana.mobilewalletadapter.clientlib.scenario.Scenario
import com.solana.mobilewalletadapter.common.ProtocolContract
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost
import java.util.concurrent.CancellationException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutionException
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

/**
 * nilk-solana-mwa on Android: Solana Mobile Wallet Adapter through the
 * MWA client library (not clientlib-ktx: NilkActivity is a plain Activity).
 *
 * Each call is one association: start the wallet with an association
 * intent, open the local session ([LocalAssociationScenario.start]),
 * authorize (again, with the token, before signing), sign, close. The
 * blocking futures run on one worker thread, so calls run in order.
 *
 * The auth token goes back to Rust, which keeps it in secure storage. It
 * is never logged.
 */
class SolanaMwaPlugin : NilkPlugin {
    override val channel = "nilk.solana_mwa"
    private lateinit var host: NilkPluginHost
    private val main = Handler(Looper.getMainLooper())
    private val worker: ExecutorService = Executors.newSingleThreadExecutor()

    /** The last token a wallet handed out; Rust's copy wins when it sends one. */
    @Volatile private var authToken: String? = null

    /** No app answers `solana-wallet:` intents. */
    private class NoWallet : Exception("no Mobile Wallet Adapter wallet is installed")

    /** There is no activity to start the wallet from. */
    private class NoActivity : Exception("there is no activity to open the wallet from")

    /** The wallet refused a token it handed out before. */
    private class AuthFailed : Exception("the wallet no longer accepts this app's authorization")

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        when (call.method) {
            "available" -> call.success(
                LocalAssociationIntentCreator.isWalletEndpointAvailable(host.context.packageManager))
            "authorize" -> transact(call) { client ->
                authorization(authorize(client, call.args as Map<*, *>))
            }
            "deauthorize" -> transact(call) { client ->
                val token = call.arg<String>("auth_token")
                client.deauthorize(token).get()
                if (authToken == token) authToken = null
                null
            }
            "sign_transactions" -> transact(call) { client ->
                val auth = reauthorize(client, call.arg("auth"))
                @Suppress("DEPRECATION")
                val signed = client.signTransactions(payloads(call.arg("payloads"))).get()
                mapOf("auth" to authorization(auth), "payloads" to signed.signedPayloads.toList())
            }
            "sign_and_send_transactions" -> transact(call) { client ->
                val auth = reauthorize(client, call.arg("auth"))
                val sent = client.signAndSendTransactions(
                    payloads(call.arg("payloads")), null, null, null, null, null).get()
                mapOf("auth" to authorization(auth), "payloads" to sent.signatures.toList())
            }
            "sign_messages" -> transact(call) { client ->
                val auth = reauthorize(client, call.arg("auth"))
                val signed = client.signMessagesDetached(
                    payloads(call.arg("payloads")), payloads(call.arg("addresses"))).get()
                val signatures = signed.messages.map {
                    it.signatures.firstOrNull() ?: throw IllegalStateException("the wallet sent no signature")
                }
                mapOf("auth" to authorization(auth), "payloads" to signatures)
            }
            else -> call.error("unimplemented", "nilk.solana_mwa has no ${call.method}")
        }
    }

    /** Runs [block] with a wallet session, on the worker, and answers [call]. */
    private fun transact(call: NilkCall, block: (MobileWalletAdapterClient) -> Any?) {
        worker.execute {
            val result = try {
                Result.success(withWallet(block))
            } catch (e: Throwable) {
                Result.failure(e)
            }
            result.fold({ call.success(it) }, { fail(call, it) })
        }
    }

    /** Starts the wallet, opens a session with it, runs [block], and closes the session. */
    private fun <T> withWallet(block: (MobileWalletAdapterClient) -> T): T {
        val activity = host.activity ?: throw NoActivity()
        if (!LocalAssociationIntentCreator.isWalletEndpointAvailable(activity.packageManager)) {
            throw NoWallet()
        }
        val scenario = LocalAssociationScenario(Scenario.DEFAULT_CLIENT_TIMEOUT_MS)
        try {
            val intent = LocalAssociationIntentCreator.createAssociationIntent(
                null, scenario.port, scenario.session)
            launch(activity, intent)
            val client = scenario.start().get(START_TIMEOUT_S, TimeUnit.SECONDS)
            return block(client)
        } finally {
            try {
                scenario.close().get(CLOSE_TIMEOUT_S, TimeUnit.SECONDS)
            } catch (e: Exception) {
                // Closing is best effort: the wallet may have gone already.
            }
        }
    }

    /** Starts the wallet from the main thread and waits until it has been asked to. */
    private fun launch(activity: Activity, intent: Intent) {
        val launched = CountDownLatch(1)
        var error: Exception? = null
        main.post {
            try {
                activity.startActivity(intent)
            } catch (e: ActivityNotFoundException) {
                error = NoWallet()
            } catch (e: Exception) {
                error = e
            }
            launched.countDown()
        }
        launched.await()
        error?.let { throw it }
    }

    /** `authorize`, with the token Rust kept if it sent one. */
    private fun authorize(
        client: MobileWalletAdapterClient, auth: Map<*, *>,
    ): MobileWalletAdapterClient.AuthorizationResult {
        val token = auth["auth_token"] as String?
        return authorizeWith(client, auth, token)
    }

    /** `authorize` with the session's token, before a sign call. */
    private fun reauthorize(
        client: MobileWalletAdapterClient, auth: Map<*, *>,
    ): MobileWalletAdapterClient.AuthorizationResult {
        val token = auth["auth_token"] as String? ?: authToken ?: throw AuthFailed()
        return authorizeWith(client, auth, token)
    }

    private fun authorizeWith(
        client: MobileWalletAdapterClient, auth: Map<*, *>, token: String?,
    ): MobileWalletAdapterClient.AuthorizationResult {
        val identity = auth["identity"] as Map<*, *>
        val future = client.authorize(
            (identity["uri"] as String?)?.let { Uri.parse(it) },
            (identity["icon"] as String?)?.let { Uri.parse(it) },
            identity["name"] as String?,
            auth["chain"] as String,
            token,
            null,
            null,
            null,
        )
        val result = try {
            future.get()
        } catch (e: ExecutionException) {
            val cause = e.cause
            if (token != null && cause is JsonRpc20Client.JsonRpc20RemoteException &&
                cause.code == ProtocolContract.ERROR_AUTHORIZATION_FAILED) {
                if (authToken == token) authToken = null
                throw AuthFailed()
            }
            throw e
        }
        authToken = result.authToken
        return result
    }

    private fun authorization(r: MobileWalletAdapterClient.AuthorizationResult): Map<String, Any?> =
        mapOf(
            "auth_token" to r.authToken,
            "accounts" to r.accounts.map {
                mapOf(
                    "public_key" to it.publicKey,
                    "label" to it.accountLabel,
                    "chains" to it.chains?.toList(),
                )
            },
            "wallet_uri_base" to r.walletUriBase?.toString(),
            "wallet_icon" to r.walletIcon?.toString(),
        )

    private fun payloads(value: Any?): Array<ByteArray> =
        (value as List<*>).map { it as ByteArray }.toTypedArray()

    /** Answers [call] with the error code Rust maps (see `code` in the crate). */
    private fun fail(call: NilkCall, error: Throwable) {
        val e = if (error is ExecutionException) error.cause ?: error else error
        val code = when (e) {
            is NoWallet -> "wallet_not_installed"
            is NoActivity -> "no_activity"
            is AuthFailed -> "auth_failed"
            is JsonRpc20Client.JsonRpc20RemoteException -> when (e.code) {
                ProtocolContract.ERROR_AUTHORIZATION_FAILED,
                ProtocolContract.ERROR_NOT_SIGNED -> "user_rejected"
                ProtocolContract.ERROR_CLUSTER_NOT_SUPPORTED -> "chain_not_supported"
                ProtocolContract.ERROR_INVALID_PAYLOADS -> "invalid_payloads"
                ProtocolContract.ERROR_NOT_SUBMITTED -> "not_submitted"
                ProtocolContract.ERROR_TOO_MANY_PAYLOADS -> "too_many_payloads"
                else -> "wallet_error"
            }
            is TimeoutException -> "timeout"
            is LocalAssociationScenario.ConnectionFailedException,
            is CancellationException,
            is InterruptedException -> "cancelled"
            else -> "wallet_error"
        }
        // The message never holds the token: the wallet's error text, or
        // the exception's class for anything else.
        val message = when (e) {
            is JsonRpc20Client.JsonRpc20RemoteException -> "${e.code}: ${e.message ?: ""}"
            is NoWallet, is NoActivity, is AuthFailed -> e.message ?: ""
            else -> e.javaClass.simpleName + (e.message?.let { ": $it" } ?: "")
        }
        call.error(code, message)
    }

    private companion object {
        /** How long to wait for the wallet to open its session (the user may pick one first). */
        const val START_TIMEOUT_S = 60L
        const val CLOSE_TIMEOUT_S = 5L
    }
}
