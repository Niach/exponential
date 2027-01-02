package com.exponential.app.ui.apps

import at.exponential.engine.ffi.ExpressPorts
import at.exponential.engine.ffi.PortAnswer
import at.exponential.engine.ffi.expressHostArgs
import at.exponential.engine.ffi.expressHostChanges
import at.exponential.engine.ffi.expressHostFunctions
import at.exponential.engine.ffi.expressHostOutbox
import at.exponential.engine.ffi.expressHostPortCall
import at.exponential.engine.ffi.expressHostPortKinds
import at.exponential.engine.ffi.expressHostState
import at.exponential.engine.ffi.expressHostView
import at.exponential.engine.ffi.expressRun
import at.exponential.ui.json.JsonValue
import com.exponential.app.domain.AppActions
import java.time.Instant
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/**
 * #VAPP-324 (format 7 flag day): a SYNCED app read as format 7, the twin of
 * the desktop's `app_express.rs`. The run view reads ONLY `apps.express`, the
 * editor's head preview `express_draft ?: express`; there is no format 6
 * fallback (a refused envelope = `copy.needsUpdate`).
 *
 * - [project]: the envelope → the screens' package (`expressHostView`: the
 *   format 6 shape the Compose host paints, MARKED with `express: {actions}`)
 *   + the body the engine runs (`engineBody`).
 * - [plan]: a press of one of the view's engine actions (`actions_<name>` or
 *   `Event(name)`, routed by the SDK's `HostOptions.expressAction`) runs the
 *   action through the engine (`expressRun`) over the app's synced records
 *   (`expressHostState`); a commit becomes the `apps.records.batch` writes
 *   (`expressHostChanges`, PascalCase kinds), then the `ui` effects
 *   (`setSurface` → the surface data, `toast`, `navigate`). A refusal or a
 *   rollback lands nothing: the failed-action toast with its message. [run]
 *   = [step] + the `exponential` port's I/O (#VAPP-340).
 *
 * #VAPP-340 (express-host.json `portCallCases`/`outboxCases`, the web's
 * `runExpressAction` twin): the host serves the `ui` kind and the
 * `exponential` kind (`expressHostPortKinds`, the run's `portKinds`). Each
 * `exponential` call is an `exponential_<noun>_<op>` function, gated as
 * format 6 gated it (the app's grants, else the consent card) and run as the
 * viewer: a `read` op during the run ([step] replays with the answers it has;
 * [run] gates and runs the pending one, then runs again), an effect gated
 * BEFORE the commit and run after it, before the `ui` effects ([run]).
 */
object AppExpress {
    private val json = Json { ignoreUnknownKeys = true }

    /** A format 7 envelope projected for this host. */
    data class Projected(
        /** The envelope as synced. */
        val envelope: JsonObject,
        /** The screens' package (format 6 shape, marked) as JSON text. */
        val viewJson: String,
        /** The body the engine runs (the keys engine 1 parses). */
        val engineBody: JsonElement,
        /** The view's engine actions (`express.actions`). */
        val actions: List<String>,
    )

    /** The envelope's projection; a failure's message = why it was refused
     *  (`format`, `version`, `kind`, `body`, or unreadable JSON). */
    fun project(envelopeJson: String): Result<Projected> = runCatching {
        val envelope = json.parseToJsonElement(envelopeJson) as? JsonObject ?: error("format")
        val v = json.parseToJsonElement(expressHostView(envelopeJson)).jsonObject
        (v["refused"] as? JsonPrimitive)?.contentOrNull?.let { error(it) }
        val view = v["view"] as? JsonObject ?: error("view")
        val actions = (v["actions"] as? JsonArray ?: view["express"]?.jsonObject?.get("actions") as? JsonArray)
            ?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }.orEmpty()
        // #VAPP-340: the screens' direct `exponential_*` calls the body
        // declares run as format 6 ran them (express-host.json `functionCases`).
        val functions = json.parseToJsonElement(expressHostFunctions((envelope["body"] ?: JsonObject(emptyMap())).toString()))
        Projected(envelope, JsonObject(view + ("functions" to functions)).toString(), v["engineBody"] ?: JsonNull, actions)
    }

    /** #FEED-433: the screens' package of an envelope; null = none or refused. */
    fun view(envelopeJson: String?): JsonValue? =
        envelopeJson?.let { project(it).getOrNull() }?.let { runCatching { JsonValue.parse(it.viewJson) }.getOrNull() }

    /** The typed actions a [view] lets its screens and ports call (the settings tab's Tools). */
    fun declaredActions(view: JsonValue?): List<String> =
        AppActions.declaredActions(view?.get("functions")?.array?.mapNotNull { it.string }.orEmpty())

    /** A stored kind under its format 7 name (`time_entry` → `TimeEntry`),
     *  express-host.json `kindName7` (the eengine-express `kind_name7` twin). */
    fun kindName7(kind: String): String =
        kind.split('_').filter { it.isNotEmpty() }.joinToString("") { p -> p.replaceFirstChar { it.uppercaseChar() } }

    /** What a committed run lands. */
    data class Planned(
        /** `apps.records.batch` writes. */
        val writes: List<JsonObject> = emptyList(),
        /** `ui.setSurface` writes, in step order. */
        val sets: List<Pair<String, JsonElement>> = emptyList(),
        /** `ui.toast`: (message, tone). */
        val toasts: List<Pair<String, String>> = emptyList(),
        /** `ui.navigate`: the last one (screen, params). */
        val navigate: Pair<String, JsonObject>? = null,
        /** #VAPP-340: the `exponential` port's effects (`hostOutbox` calls), in step order. */
        val calls: List<HostCall> = emptyList(),
    )

    /** #VAPP-340: one `exponential` port call as the function the host runs
     *  (`exponential_sessions_send`) and its args in stored form. */
    data class HostCall(val function: String, val args: JsonObject)

    /** One engine run: committed, or a `read` the host has no answer for yet. */
    sealed interface Step {
        data class Committed(val planned: Planned) : Step
        /** Gate and run [call], then run again with its answer appended. */
        data class Pending(val call: HostCall) : Step
    }

    /** The Engine's host functions this host runs (the ffi; a fake in tests). */
    interface Engine {
        fun portKinds(): String
        fun state(requestJson: String): String
        fun args(requestJson: String): String
        fun run(requestJson: String, ports: ExpressPorts): String
        fun changes(requestJson: String): String
        fun portCall(requestJson: String): String
        fun outbox(requestJson: String): String
    }

    /** The Engine's ffi (`at.exponential.engine.ffi`). */
    object FfiEngine : Engine {
        private val kinds by lazy { expressHostPortKinds() }
        override fun portKinds(): String = kinds
        override fun state(requestJson: String): String = expressHostState(requestJson)
        override fun args(requestJson: String): String = expressHostArgs(requestJson)
        override fun run(requestJson: String, ports: ExpressPorts): String = expressRun(requestJson, ports)
        override fun changes(requestJson: String): String = expressHostChanges(requestJson)
        override fun portCall(requestJson: String): String = expressHostPortCall(requestJson)
        override fun outbox(requestJson: String): String = expressHostOutbox(requestJson)
    }

    /** #VAPP-340: past this many `read` answers a run stops (a loop that never settles). */
    const val MAX_PORT_READS = 32

    /** One run's inputs that are not the app's. */
    data class RunInputs(val nowMs: Long, val randHex: String, val device: String)

    /**
     * #VAPP-340 (`replayPorts`): the i-th call answers the i-th of [answers];
     * the first one past them maps through `hostPortCall` (an `{error}` = that
     * error) and is [pending]: it answers an error, so the run rolls back.
     */
    private class ReplayPorts(private val engine: Engine, private val body: JsonElement, private val answers: List<PortAnswer>) : ExpressPorts {
        private var next = 0
        var pending: HostCall? = null
            private set

        override fun `call`(`package`: String, `port`: String, `op`: String, `argsJson`: String): PortAnswer {
            val i = next++
            if (i < answers.size) return answers[i]
            return try {
                val args = runCatching { json.parseToJsonElement(argsJson) }.getOrElse { JsonNull }
                val mapped = json.parseToJsonElement(
                    engine.portCall(buildJsonObject { put("body", body); put("port", port); put("op", op); put("args", args) }.toString()),
                ).jsonObject
                (mapped["error"] as? JsonPrimitive)?.contentOrNull?.let { return PortAnswer.Error(it) }
                val function = (mapped["function"] as? JsonPrimitive)?.contentOrNull ?: return PortAnswer.Error("portUnavailable")
                if (pending == null) pending = HostCall(function, mapped["args"] as? JsonObject ?: JsonObject(emptyMap()))
                PortAnswer.Error("pending")
            } catch (e: Exception) {
                PortAnswer.Error(e.message ?: "portUnavailable")
            }
        }
    }

    private val ISO_MS: DateTimeFormatter = DateTimeFormatter.ofPattern("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'").withZone(ZoneOffset.UTC)

    /** The engine's `now`: ISO 8601 UTC with milliseconds. */
    fun isoMs(nowMs: Long): String = ISO_MS.format(Instant.ofEpochMilli(nowMs))

    /** `{op: insert|update|delete, kind, id, data?}` (`expressHostChanges`) →
     *  the `apps.records.batch` write; null = an op the batch has not. */
    fun batchWrite(change: JsonObject): JsonObject? {
        fun text(key: String) = (change[key] as? JsonPrimitive)?.contentOrNull
        val kind = text("kind") ?: return null
        val id = text("id") ?: return null
        val data = change["data"] as? JsonObject ?: JsonObject(emptyMap())
        return when (text("op")) {
            "insert" -> buildJsonObject { put("op", "upsert"); put("kind", kind); put("data", data); put("newId", id) }
            "update" -> buildJsonObject { put("op", "upsert"); put("kind", kind); put("id", id); put("data", data) }
            "delete" -> buildJsonObject { put("op", "delete"); put("id", id) }
            else -> null
        }
    }

    /** A stored row as the boundary reads it (`{id, kind, data}`). */
    fun row(id: String, kind: String, dataJson: String?): JsonObject = buildJsonObject {
        put("id", id)
        put("kind", kind)
        put("data", dataJson?.let { runCatching { json.parseToJsonElement(it) as? JsonObject }.getOrNull() } ?: JsonObject(emptyMap()))
    }

    /** The words of an action that draws a `seq` number (express-host.json `seqRefused`). */
    const val SEQ_REFUSED = "This app can't give out numbers yet."

    /** The failure of a run: refused or rolled back (the package's message, else the code). */
    class Failed(message: String) : Exception(message)

    /**
     * Run [action] of the app ([appId] = the apps row) over its stored
     * [rows] (`{id, kind, data}`) with the press's [args], serving no
     * `exponential` read: success = committed (what to land), failure =
     * refused or rolled back.
     */
    fun plan(appId: String, projected: Projected, rows: List<JsonObject>, action: String, args: JsonObject, inputs: RunInputs, engine: Engine = FfiEngine): Result<Planned> =
        step(appId, projected, rows, action, args, inputs, emptyList(), engine).mapCatching { s ->
            when (s) {
                is Step.Committed -> s.planned
                is Step.Pending -> throw Failed("portUnavailable")
            }
        }

    /**
     * ONE engine run of [action] with the `read` [answers] the host has
     * (pure apart from [engine]): committed = what to land (the writes, the
     * `ui` effects, the `exponential` calls), [Step.Pending] = the first read
     * past [answers]; failure = refused or rolled back.
     */
    fun step(appId: String, projected: Projected, rows: List<JsonObject>, action: String, args: JsonObject, inputs: RunInputs, answers: List<PortAnswer>, engine: Engine = FfiEngine): Result<Step> = runCatching {
        val body = projected.envelope["body"] ?: JsonNull
        val pkg = (projected.envelope["id"] as? JsonPrimitive)?.contentOrNull.orEmpty()
        val stored = JsonArray(rows)
        val state = json.parseToJsonElement(engine.state(buildJsonObject { put("body", body); put("rows", stored) }.toString()))
        val engineArgs = json.parseToJsonElement(engine.args(buildJsonObject { put("body", body); put("action", action); put("args", args); put("rows", stored) }.toString()))
        val request = buildJsonObject {
            put("package", pkg)
            put("body", projected.engineBody)
            put("portKinds", json.parseToJsonElement(engine.portKinds()))
            put("state", state)
            put(
                "invocation",
                buildJsonObject {
                    put("action", action)
                    put("args", engineArgs)
                    put("origin", "gesture")
                    put("now", isoMs(inputs.nowMs))
                    put("rand", inputs.randHex)
                    put("device", inputs.device)
                },
            )
            // #VAPP-337: the ui effects in the screens' forms (`screenArgs`).
            put("screenForms", true)
        }
        val ports = ReplayPorts(engine, body, answers)
        val answer = json.parseToJsonElement(engine.run(request.toString(), ports)).jsonObject
        ports.pending?.let { return@runCatching Step.Pending(it) }
        fun text(o: JsonObject?, key: String) = (o?.get(key) as? JsonPrimitive)?.contentOrNull
        if (text(answer, "outcome") != "committed") {
            throw Failed(text(answer, "message") ?: text(answer, "code") ?: "rolledBack")
        }
        // `seq` lives in the engine state (`$seq`), which no host stores yet:
        // a number drawn here would be drawn again next time.
        val drawn = (answer["state"] as? JsonObject)?.get("\$seq") as? JsonArray
        if (!drawn.isNullOrEmpty()) throw Failed(SEQ_REFUSED)
        val released = json.parseToJsonElement(
            engine.outbox(buildJsonObject { put("body", body); put("outbox", answer["outbox"] ?: JsonArray(emptyList())) }.toString()),
        ).jsonObject
        text(released, "error")?.let { throw Failed(it) }
        val changes = json.parseToJsonElement(
            engine.changes(buildJsonObject { put("app", appId); put("body", body); put("rows", stored); put("post", answer["state"] ?: JsonNull) }.toString()),
        ).jsonObject
        val writes = (changes["changes"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.let(::batchWrite) }
        val sets = mutableListOf<Pair<String, JsonElement>>()
        val toasts = mutableListOf<Pair<String, String>>()
        var navigate: Pair<String, JsonObject>? = null
        for (e in (released["ui"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }) {
            val a = e["args"] as? JsonObject
            when (text(e, "op")) {
                "setSurface" -> sets += text(a, "path").orEmpty() to (a?.get("value") ?: JsonNull)
                "toast" -> toasts += text(a, "message").orEmpty() to (text(a, "tone") ?: "info")
                "navigate" -> navigate = text(a, "screen").orEmpty() to (a?.get("params") as? JsonObject ?: JsonObject(emptyMap()))
            }
        }
        val calls = (released["calls"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }.mapNotNull { c ->
            text(c, "function")?.let { HostCall(it, c["args"] as? JsonObject ?: JsonObject(emptyMap())) }
        }
        Step.Committed(Planned(writes, sets, toasts, navigate, calls))
    }

    /** What [run] does outside the engine (the host's; fakes in tests). */
    class RunDeps(
        /** An `exponential` call's gate (the app's grants, else the consent card): null = allowed, else why not. */
        val gate: suspend (HostCall) -> String?,
        /** Run an allowed call as the viewer (a tools/call): its answer, or a throw (the failed-action toast is the caller's). */
        val call: suspend (HostCall) -> JsonElement?,
        /** `apps.records.batch` with the writes, in ONE call; a throw = the action fails. */
        val commit: suspend (List<JsonObject>) -> Unit,
    )

    /**
     * #VAPP-340: one press to the end, the web's `runExpressAction`: the
     * engine (a `read` gated, run, then the run again with the same inputs
     * and its answer), every call gated BEFORE anything lands, then the
     * writes committed ([RunDeps.commit]), then the calls in order. Success =
     * the [Planned] whose writes HAVE landed (the host applies only its `ui`
     * effects); failure = nothing more lands, the `ui` effects never run.
     * [engineContext] = where the engine runs (off the main thread).
     */
    suspend fun run(
        appId: String,
        projected: Projected,
        rows: List<JsonObject>,
        action: String,
        args: JsonObject,
        inputs: RunInputs,
        deps: RunDeps,
        engine: Engine = FfiEngine,
        engineContext: CoroutineContext = EmptyCoroutineContext,
    ): Result<Planned> {
        fun fail(message: String?): Result<Planned> = Result.failure(Failed(message ?: "portFailed"))
        suspend fun <T> attempt(block: suspend () -> T): Result<T> = try {
            Result.success(block())
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Result.failure(e)
        }
        val answers = mutableListOf<PortAnswer>()
        val planned: Planned
        while (true) {
            val s = withContext(engineContext) { step(appId, projected, rows, action, args, inputs, answers.toList(), engine) }
                .getOrElse { return Result.failure(it) }
            if (s is Step.Committed) {
                planned = s.planned
                break
            }
            val pending = (s as Step.Pending).call
            if (answers.size >= MAX_PORT_READS) return fail("portFailed")
            deps.gate(pending)?.let { return fail(it) }
            val result = attempt { deps.call(pending) }.getOrElse { return fail(it.message) }
            answers += PortAnswer.Result((result ?: JsonNull).toString())
        }
        // Every call is allowed BEFORE anything lands, as format 6 gated its calls.
        for (c in planned.calls) deps.gate(c)?.let { return fail(it) }
        if (planned.writes.isNotEmpty()) attempt { deps.commit(planned.writes) }.onFailure { return fail(it.message) }
        for (c in planned.calls) attempt { deps.call(c) }.onFailure { return fail(it.message) }
        return Result.success(planned)
    }

    /** A fresh `rand`: 64 hex digits. */
    fun randHex(): String = java.util.UUID.randomUUID().toString().replace("-", "") + java.util.UUID.randomUUID().toString().replace("-", "")
}
