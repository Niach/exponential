package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

/**
 * #AOS-4 (fixtures/model-jobs.json, its `$comment` is the spec): ONE MODEL
 * PER JOB, the half a phone needs: the picker rows, their genUI document and
 * the logins and local models of the person's computers. A pick stays the JSON
 * object the server clamped (`modelJobs.get`). `ModelJobsTest` replays
 * `viewCases`, `treeCases`, `fleetCases` and `saveCases` and pins the tables below.
 */
object ModelJobs {
    data class Job(
        val job: String,
        val title: String,
        val subtitle: String?,
        val icon: String,
        val off: Boolean,
        val local: Boolean,
        val account: Boolean,
        val whenLocal: Boolean,
        val preset: JsonObject,
    )

    data class Local(val id: String, val name: String)

    data class Model(val agent: String, val model: String, val label: String)

    val OFF: JsonObject = buildJsonObject { put("kind", "off") }

    private fun local(id: String) = buildJsonObject { put("kind", "local"); put("id", id) }

    private fun account(agent: String, email: String?, model: String) = buildJsonObject {
        put("kind", "account")
        put("agent", agent)
        if (email != null) put("email", email)
        put("model", model)
    }

    val JOBS: List<Job> = listOf(
        Job("interface", "Interface", null, "layout-grid", off = true, local = true, account = true, whenLocal = false, preset = OFF),
        Job("computerUse", "Computer use", null, "monitor", off = false, local = false, account = false, whenLocal = false, preset = account("claude", null, "haiku")),
        Job(
            "fallback", "Emergency fallback", "Draws interfaces when the usual model isn't available", "circle-dot",
            off = true, local = true, account = true, whenLocal = true, preset = local("qwen3.5-4b"),
        ),
    )

    val LOCALS: List<Local> = listOf(Local("qwen3.5-4b", "Qwen3.5 4B"), Local("qwen3.5-2b", "Qwen3.5 2B"))

    val MODELS: List<Model> = listOf(
        Model("claude", "fable", "Claude Fable"),
        Model("claude", "opus", "Claude Opus"),
        Model("claude", "haiku", "Claude Haiku"),
    )

    /** model-jobs.json `copy`. */
    object Copy {
        const val TITLE = "Models"
        const val OFF = "Off"
        const val LOCAL_HERE = "On this computer"
        const val LOCAL_ELSEWHERE = "On your computers"
        const val LOCAL_ABSENT = "Not downloaded"
    }

    /** The event a row's Select fires: context `{job}`, payload the option's key. */
    const val PICK = "modelJob"

    data class Login(val agent: String, val email: String?, val signedIn: Boolean)

    /** A model of [LOCALS] whose adapter is on a computer; [installed] = the model is there too. */
    data class LocalModel(val id: String, val installed: Boolean)

    data class Option(val key: String, val label: String, val description: String?, val pick: JsonObject)

    data class Row(val job: String, val title: String, val subtitle: String?, val icon: String, val value: String, val options: List<Option>)

    /** The last saved picks and the sent ones, in the order they were made (`saveCases`). */
    data class Saves(val saved: JsonObject, private val sent: List<Sent> = emptyList(), val last: Int = 0) {
        data class Sent(val n: Int, val job: String, val pick: JsonObject)

        /** A pick made now; its number is the new [last]. */
        fun pick(job: String, pick: JsonObject): Saves = copy(sent = sent + Sent(last + 1, job, pick), last = last + 1)

        /** The answer to pick [n]; one a newer save overtook changes nothing. */
        fun answered(n: Int, ok: Boolean): Saves {
            val done = sent.firstOrNull { it.n == n } ?: return this
            if (!ok) return copy(sent = sent - done)
            return copy(saved = JsonObject(saved + (done.job to done.pick)), sent = sent.filter { it.job != done.job || it.n > n })
        }

        val shown: JsonObject get() = JsonObject(saved + sent.map { it.job to it.pick })
    }

    private fun JsonElement?.text(): String? = (this as? JsonPrimitive)?.takeIf { it !is JsonNull && it.isString }?.contentOrNull

    private fun emailKey(email: String?): String = email.orEmpty().trim().lowercase()

    /** The option key a picker holds for a pick. */
    fun key(pick: JsonObject): String = when (pick["kind"].text()) {
        "off" -> "off"
        "local" -> "local:${pick["id"].text().orEmpty()}"
        else -> "account:${pick["agent"].text().orEmpty()}:${pick["model"].text().orEmpty()}:${emailKey(pick["email"].text())}"
    }

    private fun option(pick: JsonObject, locals: List<LocalModel>, here: Boolean): Option = when (pick["kind"].text()) {
        "off" -> Option(key(pick), Copy.OFF, null, pick)
        "local" -> {
            val id = pick["id"].text().orEmpty()
            val where = when {
                locals.none { it.id == id && it.installed } -> Copy.LOCAL_ABSENT
                here -> Copy.LOCAL_HERE
                else -> Copy.LOCAL_ELSEWHERE
            }
            Option(key(pick), LOCALS.firstOrNull { it.id == id }?.name ?: id, where, pick)
        }
        else -> {
            val model = pick["model"].text().orEmpty()
            val known = MODELS.firstOrNull { it.agent == pick["agent"].text() && it.model == model }
            Option(key(pick), known?.label ?: model, pick["email"].text(), pick)
        }
    }

    /** The rows, in order. [jobs] = the stored setting; a phone is never the computer ([here]). */
    fun view(jobs: JsonObject, accounts: List<Login>, locals: List<LocalModel>, here: Boolean = false): List<Row> =
        JOBS.filter { !it.whenLocal || jobs[it.job] is JsonObject || locals.isNotEmpty() }.map { spec ->
            val picks = buildList {
                if (spec.off) add(OFF)
                if (spec.local) LOCALS.filter { known -> locals.any { it.id == known.id } }.forEach { add(local(it.id)) }
                if (spec.account) {
                    for (login in accounts.filter { it.signedIn }) {
                        val email = login.email?.trim()?.takeIf { it.isNotEmpty() }
                        MODELS.filter { it.agent == login.agent }.forEach { add(account(it.agent, email, it.model)) }
                    }
                } else {
                    MODELS.forEach { add(account(it.agent, null, it.model)) }
                }
            }
            val stored = jobs[spec.job] as? JsonObject ?: spec.preset
            // A pick no list offers now (its login is gone) stays visible.
            val options = (picks + stored).map { option(it, locals, here) }.distinctBy { it.key }
            Row(spec.job, spec.title, spec.subtitle, spec.icon, key(stored), options)
        }

    /** The rows as the ONE genUI document every client and arcOS draw. */
    fun tree(rows: List<Row>): JsonObject = buildJsonObject {
        put("id", "model_jobs")
        put("component", "Section")
        put("children", buildJsonArray { rows.forEach { add(rowNode(it)) } })
    }

    /** The document's data: each Select is bound at `/jobs/<job>`. */
    fun data(rows: List<Row>): JsonObject = buildJsonObject {
        putJsonObject("jobs") { rows.forEach { put(it.job, it.value) } }
    }

    private fun rowNode(row: Row): JsonObject = buildJsonObject {
        val id = "model_job_${row.job}"
        put("id", id)
        put("component", "Stack")
        putJsonObject("props") { put("direction", "horizontal"); put("align", "center"); put("gap", "sm") }
        putJsonObject("style") { put("paddingLeft", "\$spacing.md") }
        putJsonArray("children") {
            add(
                buildJsonObject {
                    put("id", "${id}_icon")
                    put("component", "Icon")
                    putJsonObject("props") { put("name", row.icon); put("size", "sm") }
                },
            )
            add(
                buildJsonObject {
                    put("id", "${id}_row")
                    put("component", "SettingsRow")
                    putJsonObject("props") {
                        put("label", row.title)
                        row.subtitle?.let { put("description", it) }
                    }
                    putJsonObject("style") {
                        put("flexGrow", 1)
                        put("flexShrink", 1)
                        put("minWidth", 0)
                        put("paddingLeft", 0)
                        put("paddingRight", "\$spacing.md")
                        put("paddingTop", "\$spacing.sm")
                        put("paddingBottom", "\$spacing.sm")
                    }
                    putJsonArray("children") { add(select(id, row)) }
                },
            )
        }
    }

    private fun select(id: String, row: Row): JsonObject = buildJsonObject {
        put("id", "${id}_pick")
        put("component", "Select")
        putJsonObject("style") {
            put("width", 280)
            put("maxWidth", "100%")
            putJsonObject("@media (form-factor: phone)") { put("width", "100%") }
            putJsonObject("@media (min-width: 520px)") { put("minWidth", 280); put("maxWidth", 280) }
        }
        putJsonObject("props") {
            put("name", id)
            putJsonObject("value") { put("@path", "/jobs/${row.job}") }
            putJsonArray("options") {
                row.options.forEach { option ->
                    add(
                        buildJsonObject {
                            put("label", option.label)
                            put("value", option.key)
                            option.description?.let {
                                put("description", it)
                                put("selectedLabel", "${option.label} · $it")
                            }
                        },
                    )
                }
            }
        }
        putJsonObject("on") {
            putJsonObject("change") {
                putJsonObject("event") {
                    put("name", PICK)
                    putJsonObject("context") { put("job", row.job) }
                }
            }
        }
    }

    /** One of the person's OWN devices: `agent_accounts` and `models` as reported. */
    data class Device(val agentAccounts: JsonElement?, val models: JsonElement?)

    /** The logins and local models of the person's computers. */
    fun fleet(devices: List<Device>): Pair<List<Login>, List<LocalModel>> {
        fun entries(value: JsonElement?) = (value as? JsonArray).orEmpty().filterIsInstance<JsonObject>()
        val accounts = MODELS.map { it.agent }.distinct().flatMap { agent ->
            devices.mapNotNull { (it.agentAccounts as? JsonObject)?.get(agent) as? JsonObject }
                .flatMap { entry -> entries(entry["profiles"]).ifEmpty { listOf(entry) } }
                .filter { (it["signedIn"] as? JsonPrimitive)?.booleanOrNull == true && it["health"].text() !in SIGNED_OUT }
                .map { emailKey(it["email"].text()) }
                .distinct().sorted()
                .map { Login(agent, it.takeIf(String::isNotEmpty), signedIn = true) }
        }
        val items = devices.flatMap { entries((it.models as? JsonObject)?.get("items")) }.filter { it["kind"].text() == "ui" }
        val locals = LOCALS.mapNotNull { known ->
            items.filter { it["id"].text() == known.id }.takeIf { it.isNotEmpty() }
                ?.let { reports -> LocalModel(known.id, reports.any { it["state"].text() == "installed" }) }
        }
        return accounts to locals
    }

    private val SIGNED_OUT = setOf("signed_out", "needs_relogin")
}
