package com.exponential.app.data.api

import android.util.Log
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.SessionInvalidator
import com.exponential.app.data.net.NetworkStatus
import com.exponential.app.domain.TransportErrors
import io.ktor.client.HttpClient
import io.ktor.client.request.get
import io.ktor.client.request.header
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.HttpStatusCode
import io.ktor.http.contentType
import io.ktor.http.isSuccess
import java.net.URLEncoder
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject

/**
 * The message is user-presentable — many surfaces render it directly, so
 * TrpcClient sanitizes at the throw site (EXP-219) and raw response bodies
 * only go to logcat.
 */
class TrpcException(
    message: String,
    val status: HttpStatusCode? = null,
    /** The server's tRPC error code (`error.data.code`), when the body carried one. */
    val code: String? = null,
    /**
     * This failure IS a server cap (team storage, owned teams), decided on the
     * RAW body (code + message prefix) before the message was replaced.
     */
    val isPlanLimit: Boolean = false,
) : RuntimeException(message)

/**
 * Prefix every cap throw in the server's lib/billing.ts uses: kept in sync
 * with the web's `PLAN_LIMIT_MESSAGE_PREFIX` (apps/web/src/lib/plan-limit-error.ts).
 */
const val PLAN_LIMIT_MESSAGE_PREFIX = "Your plan allows"

/** A full team storage, on every path that can meet it (tRPC and uploads). */
const val STORAGE_FULL_MESSAGE = "Team storage is full."

/** Any other cap (the owned teams): the app names no plan. */
const val LIMIT_NEUTRAL_MESSAGE = "You've reached the limit."

/**
 * Whether [error] is a transport failure: the request never got an answer,
 * which says nothing about WHY ([transportKind] does).
 *
 * A [TrpcException] is NEVER one: it is thrown only after a response came
 * back, which proves the server was reachable.
 */
fun isTransportError(error: Throwable?): Boolean = transportFailure(error) != null

/** How the request died; walks the cause chain, since ktor wraps engine exceptions. */
private fun transportFailure(error: Throwable?): TransportErrors.Failure? {
    var t: Throwable? = error
    var depth = 0
    while (t != null && depth < 16) {
        if (t is TrpcException) return null
        val failure = when (t) {
            is java.nio.channels.UnresolvedAddressException,
            is java.net.UnknownHostException,
            -> TransportErrors.Failure.Dns
            // Never connected: ktor's ConnectTimeoutException is a ConnectException too.
            is java.net.ConnectException,
            is java.net.NoRouteToHostException,
            is java.net.PortUnreachableException,
            is io.ktor.client.network.sockets.ConnectTimeoutException,
            -> TransportErrors.Failure.Refused
            // ktor's SocketTimeoutException is a JVM typealias for java.net's.
            is java.net.SocketTimeoutException,
            is io.ktor.client.plugins.HttpRequestTimeoutException,
            -> TransportErrors.Failure.Timeout
            // Everything else the engine can raise on a dead radio, a dropped
            // VPN or a closed socket mid-body is an IOException.
            is java.io.IOException -> TransportErrors.Failure.Dropped
            else -> null
        }
        if (failure != null) return failure
        val next = t.cause
        t = if (next === t) null else next
        depth++
    }
    return null
}

/** #EXP-2937: why [error] got no answer (`Offline` only while the phone has
 *  no network); null = not a transport failure. */
fun transportKind(error: Throwable?): TransportErrors.Kind? =
    transportFailure(error)?.let { TransportErrors.kind(it, online = NetworkStatus.online) }

/** [message] is one of the transport sentences (a call that hands on text alone). */
fun isTransportMessage(message: String?): Boolean = TransportErrors.Kind.entries.any { it.copy == message }

/**
 * The tRPC failure's user-presentable message, or [fallback] for anything
 * that isn't a [TrpcException]. Sanitization (server `message` extraction +
 * the caps' neutral copy) happens at the throw site in TrpcClient
 * (EXP-219), so the exception message is already safe to render.
 *
 * A transport failure answers its own sentence ([transportKind]) before
 * anything else: its `message` is the engine's text, never presentable.
 */
fun trpcErrorMessage(error: Throwable, fallback: String): String {
    transportKind(error)?.let { return it.copy }
    return (error as? TrpcException)?.message?.takeIf { it.isNotBlank() } ?: fallback
}

/**
 * Extract the user-presentable `message` from a tRPC error body
 * (`{"error":{"message":…}}`, tolerating the nested `error.json` payload).
 * Cap messages are replaced with neutral copy. Null when nothing extractable.
 */
fun trpcUserMessageFromBody(body: String): String? = trpcErrorInfoFromBody(body).message

/**
 * What a tRPC error body says, BEFORE and AFTER sanitization: the presentable
 * [message] (see [trpcUserMessageFromBody]), the server's `error.data.code`,
 * and whether this was a cap.
 */
data class TrpcErrorInfo(
    val message: String?,
    val code: String?,
    val isPlanLimit: Boolean,
)

/**
 * Parse a tRPC error body (`{"error":{"message":…,"data":{"code":…}}}`,
 * tolerating the nested `error.json` payload) into its presentable message,
 * its code, and the cap flag.
 *
 * The flag tells a caller a refusal was a cap (a team create shows it under
 * its field). It is decided on the raw pair (PRECONDITION_FAILED + the shared
 * prefix), never on the rewritten text.
 */
fun trpcErrorInfoFromBody(body: String): TrpcErrorInfo {
    val payload = runCatching {
        val err = Json.parseToJsonElement(body).jsonObject["error"]?.jsonObject
        (err?.get("json") as? JsonObject) ?: err
    }.getOrNull()
    val raw = (payload?.get("message") as? JsonPrimitive)?.contentOrNull
    val code = runCatching {
        val data = (payload?.get("data") as? JsonObject)
        (data?.get("code") as? JsonPrimitive)?.contentOrNull
    }.getOrNull()
    if (raw.isNullOrBlank()) return TrpcErrorInfo(message = null, code = code, isPlanLimit = false)
    val message = when {
        raw.startsWith(PLAN_LIMIT_MESSAGE_PREFIX) ->
            if (raw.contains("storage")) STORAGE_FULL_MESSAGE else LIMIT_NEUTRAL_MESSAGE
        else -> raw
    }
    return TrpcErrorInfo(
        message = message,
        code = code,
        isPlanLimit = code == "PRECONDITION_FAILED" && raw.startsWith(PLAN_LIMIT_MESSAGE_PREFIX),
    )
}

/**
 * Whether [error] is a server cap. Classified at the throw site off the raw
 * body (see [trpcErrorInfoFromBody]), never by sniffing the rendered message.
 */
fun isPlanLimitError(error: Throwable?): Boolean = (error as? TrpcException)?.isPlanLimit == true

@Singleton
class TrpcClient @Inject constructor(
    private val client: HttpClient,
    private val auth: AuthRepository,
    private val json: Json,
    private val sessionInvalidator: SessionInvalidator,
) {
    private fun accountUrl(accountId: String): String =
        auth.accounts.value.firstOrNull { it.id == accountId }?.instanceUrl
            ?: throw TrpcException("No instance URL for account $accountId")

    private fun accountToken(accountId: String): String? =
        auth.accounts.value.firstOrNull { it.id == accountId }?.token

    suspend fun <I, O> mutation(
        accountId: String,
        path: String,
        input: I,
        inputSerializer: KSerializer<I>,
        outputSerializer: KSerializer<O>,
    ): O {
        val baseUrl = accountUrl(accountId)
        val token = accountToken(accountId)
        // The server runs tRPC with NO transformer, so the body is the raw
        // input JSON — never the superjson `{"json": ...}` envelope (the
        // server would see it as the literal input and fail Zod validation).
        val inputJson = json.encodeToJsonElement(inputSerializer, input)
        val response = client.post("$baseUrl/api/trpc/$path") {
            contentType(ContentType.Application.Json)
            setBody(json.encodeToString(JsonElement.serializer(), inputJson))
            if (token != null) header("Authorization", "Bearer $token")
        }
        val text = response.bodyAsText()
        if (!response.status.isSuccess()) {
            // Keep the raw body diagnosable in logcat; the thrown message is
            // user-presentable (EXP-219).
            Log.w("TrpcClient", "tRPC $path HTTP ${response.status.value}: $text")
            // Classified on the STATUS, never the message text: a 401 answering
            // a bearer we hold means that session is gone, so the account is
            // signed out locally and the app routes to login instead of every
            // screen 401ing forever.
            sessionInvalidator.reportStatus(
                accountId = accountId,
                statusCode = response.status.value,
                presentedToken = token,
            )
            val info = trpcErrorInfoFromBody(text)
            throw TrpcException(
                info.message ?: "Request failed (HTTP ${response.status.value})",
                response.status,
                code = info.code,
                isPlanLimit = info.isPlanLimit,
            )
        }
        return decodePayload(path, text, outputSerializer)
    }

    /** A mutation whose response payload is ignored (no output type needed). */
    suspend fun <I> mutationUnit(
        accountId: String,
        path: String,
        input: I,
        inputSerializer: KSerializer<I>,
    ) {
        mutation(accountId, path, input, inputSerializer, JsonElement.serializer())
    }

    suspend fun <I, O> query(
        accountId: String,
        path: String,
        input: I,
        inputSerializer: KSerializer<I>,
        outputSerializer: KSerializer<O>,
        omitInputIfEmpty: Boolean = true,
    ): O {
        val baseUrl = accountUrl(accountId)
        val token = accountToken(accountId)
        val inputJson = json.encodeToJsonElement(inputSerializer, input)
        val isEmpty = inputJson is JsonObject && inputJson.isEmpty()
        val url = if (omitInputIfEmpty && isEmpty) {
            "$baseUrl/api/trpc/$path"
        } else {
            // No transformer on the server: `?input=` carries the raw input
            // JSON, not the superjson `{"json": ...}` wrapper.
            val encoded = URLEncoder.encode(json.encodeToString(JsonElement.serializer(), inputJson), "UTF-8")
            "$baseUrl/api/trpc/$path?input=$encoded"
        }
        val response = client.get(url) {
            if (token != null) header("Authorization", "Bearer $token")
        }
        val text = response.bodyAsText()
        if (!response.status.isSuccess()) {
            // Keep the raw body diagnosable in logcat; the thrown message is
            // user-presentable (EXP-219).
            Log.w("TrpcClient", "tRPC $path HTTP ${response.status.value}: $text")
            // Classified on the STATUS, never the message text: a 401 answering
            // a bearer we hold means that session is gone, so the account is
            // signed out locally and the app routes to login instead of every
            // screen 401ing forever.
            sessionInvalidator.reportStatus(
                accountId = accountId,
                statusCode = response.status.value,
                presentedToken = token,
            )
            val info = trpcErrorInfoFromBody(text)
            throw TrpcException(
                info.message ?: "Request failed (HTTP ${response.status.value})",
                response.status,
                code = info.code,
                isPlanLimit = info.isPlanLimit,
            )
        }
        return decodePayload(path, text, outputSerializer)
    }

    private fun <O> decodePayload(
        path: String,
        text: String,
        outputSerializer: KSerializer<O>,
    ): O {
        val envelope = json.parseToJsonElement(text) as? JsonObject
            ?: throw TrpcException("tRPC $path returned non-object")
        val data = (envelope["result"] as? JsonObject)?.get("data")
            ?: throw TrpcException("tRPC $path missing result.data")
        // result.data is the raw output value (no transformer); it may be an
        // object, array, or scalar.
        return json.decodeFromJsonElement(outputSerializer, data)
    }
}
