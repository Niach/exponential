package com.exponential.app.ui.apps

import at.exponential.engine.ffi.ExpressPorts
import at.exponential.engine.ffi.PortAnswer
import at.exponential.engine.ffi.expressHostArgs
import at.exponential.engine.ffi.expressHostChanges
import at.exponential.engine.ffi.expressHostState
import at.exponential.engine.ffi.expressHostView
import at.exponential.engine.ffi.expressRun
import java.time.Instant
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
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
 *   rollback lands nothing: the failed-action toast with its message.
 *
 * The engine's ports: only the built-in `ui` kind runs here; any `read` or
 * `reserve` op answers `unavailable` (the action rolls back).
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
        Projected(envelope, view.toString(), v["engineBody"] ?: JsonNull, actions)
    }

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
    )

    /** One run's inputs that are not the app's. */
    data class RunInputs(val nowMs: Long, val randHex: String, val device: String)

    /** The engine's ports on this host: nothing but the built-in `ui` kind. */
    private object NoPorts : ExpressPorts {
        override fun `call`(`package`: String, `port`: String, `op`: String, `argsJson`: String): PortAnswer = PortAnswer.Error("unavailable")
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

    /** The failure of a run: refused or rolled back (the package's message, else the code). */
    class Failed(message: String) : Exception(message)

    /**
     * Run [action] of the app ([appId] = the apps row) over its stored
     * [rows] (`{id, kind, data}`) with the press's [args]: success =
     * committed (what to land), failure = refused or rolled back.
     */
    fun plan(appId: String, projected: Projected, rows: List<JsonObject>, action: String, args: JsonObject, inputs: RunInputs): Result<Planned> = runCatching {
        val body = projected.envelope["body"] ?: JsonNull
        val pkg = (projected.envelope["id"] as? JsonPrimitive)?.contentOrNull.orEmpty()
        val stored = JsonArray(rows)
        val state = json.parseToJsonElement(expressHostState(buildJsonObject { put("body", body); put("rows", stored) }.toString()))
        val engineArgs = json.parseToJsonElement(expressHostArgs(buildJsonObject { put("body", body); put("action", action); put("args", args); put("rows", stored) }.toString()))
        val request = buildJsonObject {
            put("package", pkg)
            put("body", projected.engineBody)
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
        val answer = json.parseToJsonElement(expressRun(request.toString(), NoPorts)).jsonObject
        fun text(o: JsonObject?, key: String) = (o?.get(key) as? JsonPrimitive)?.contentOrNull
        if (text(answer, "outcome") != "committed") {
            throw Failed(text(answer, "message") ?: text(answer, "code") ?: "rolledBack")
        }
        val changes = json.parseToJsonElement(
            expressHostChanges(buildJsonObject { put("app", appId); put("body", body); put("rows", stored); put("post", answer["state"] ?: JsonNull) }.toString()),
        ).jsonObject
        val writes = (changes["changes"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.let(::batchWrite) }
        val ports = (body as? JsonObject)?.get("ports") as? JsonObject
        fun isUi(port: String?) = port != null && text(ports?.get(port) as? JsonObject, "kind") == "ui"
        val sets = mutableListOf<Pair<String, JsonElement>>()
        val toasts = mutableListOf<Pair<String, String>>()
        var navigate: Pair<String, JsonObject>? = null
        for (e in (answer["outbox"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }) {
            if (!isUi(text(e, "port"))) continue
            val a = (e["screenArgs"] ?: e["args"]) as? JsonObject
            when (text(e, "op")) {
                "setSurface" -> sets += text(a, "path").orEmpty() to (a?.get("value") ?: JsonNull)
                "toast" -> toasts += text(a, "message").orEmpty() to (text(a, "tone") ?: "info")
                "navigate" -> navigate = text(a, "screen").orEmpty() to (a?.get("params") as? JsonObject ?: JsonObject(emptyMap()))
            }
        }
        Planned(writes, sets, toasts, navigate)
    }

    /** A fresh `rand`: 64 hex digits. */
    fun randHex(): String = java.util.UUID.randomUUID().toString().replace("-", "") + java.util.UUID.randomUUID().toString().replace("-", "")
}
