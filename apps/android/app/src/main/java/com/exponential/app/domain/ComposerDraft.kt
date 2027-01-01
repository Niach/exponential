package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.put

/**
 * #FEED-219: every composer's synced DRAFT. Pure and locked by
 * `fixtures/composer-draft.json` (`keys`, `unparsable`, `writes`, `fields`,
 * `debounceMs`; the `$comment` holds the rules); mirrors the TS reference
 * `src/composer-draft.ts`.
 */
object ComposerDraft {

    /** The kinds a key may name, the fixture's `<kind>` half. */
    enum class Kind(val wire: String) {
        Comment("comment"),
        Reply("reply"),
        Session("session"),
        Agent("agent"),
        App("app"),
        NewChat("newChat"),
        /** #EXP-2696: THE New composer, one row per person (`new:<userId>`). */
        New("new"),
        ;

        companion object {
            fun fromWire(wire: String): Kind? = entries.firstOrNull { it.wire == wire }
        }
    }

    /** The target a composer writes to. */
    data class Target(val kind: Kind, val id: String) {
        val key: String get() = "${kind.wire}:$id"
    }

    /** The fixture's debounce after the last keystroke. */
    const val DEBOUNCE_MS = 800L

    fun key(target: Target): String = target.key

    /** An unknown kind or a missing id parses to null (the row is ignored). */
    fun parseKey(key: String): Target? {
        val at = key.indexOf(':')
        if (at <= 0) return null
        val id = key.substring(at + 1)
        if (id.isEmpty()) return null
        val kind = Kind.fromWire(key.substring(0, at)) ?: return null
        return Target(kind, id)
    }

    sealed interface Write {
        data class Upsert(val text: String) : Write
        data object Delete : Write
    }

    /** What writing the field's text does to the row: blank deletes. */
    fun write(text: String): Write = if (text.isBlank()) Write.Delete else Write.Upsert(text)

    /**
     * What the field shows: [field] once [edited], else this client's own
     * unechoed write ([local]), else the synced row ([synced]), else empty.
     */
    fun field(field: String, edited: Boolean, local: String?, synced: String?): String =
        if (edited) field else local ?: synced ?: ""

    // ── #EXP-2696: what a `new` row restores besides its text ───────────────

    data class IssueState(
        val title: String = "",
        val teamId: String? = null,
        val boardId: String? = null,
        val status: String? = null,
        val priority: Int? = null,
        val assigneeId: String? = null,
        val labelIds: List<String> = emptyList(),
    )

    data class Picks(
        val deviceId: String? = null,
        val account: String? = null,
        val model: String? = null,
        val effort: String? = null,
        val repositoryId: String? = null,
    )

    /** The `state` jsonb of a `new` row; [teams] null = every team (`all`). */
    data class State(
        val tab: String? = null,
        /** #EXP-2974: the target's last known name (for when it is gone). */
        val tabName: String? = null,
        val teams: List<String>? = null,
        val issue: IssueState? = null,
        val picks: Picks = Picks(),
        val attachmentIds: List<String> = emptyList(),
        val expanded: Boolean = false,
    ) {
        fun toJson(): JsonObject = buildJsonObject {
            put("tab", tab?.let(::JsonPrimitive) ?: JsonNull)
            put("tabName", tabName?.let(::JsonPrimitive) ?: JsonNull)
            put("teams", teams?.let { ids -> JsonArray(ids.map(::JsonPrimitive)) } ?: JsonPrimitive("all"))
            put(
                "issue",
                issue?.let { i ->
                    buildJsonObject {
                        put("title", i.title)
                        put("teamId", i.teamId?.let(::JsonPrimitive) ?: JsonNull)
                        put("boardId", i.boardId?.let(::JsonPrimitive) ?: JsonNull)
                        put("status", i.status?.let(::JsonPrimitive) ?: JsonNull)
                        put("priority", i.priority?.let(::JsonPrimitive) ?: JsonNull)
                        put("assigneeId", i.assigneeId?.let(::JsonPrimitive) ?: JsonNull)
                        put("labelIds", JsonArray(i.labelIds.map(::JsonPrimitive)))
                    }
                } ?: JsonNull,
            )
            put(
                "picks",
                buildJsonObject {
                    picks.deviceId?.let { put("deviceId", it) }
                    picks.account?.let { put("account", it) }
                    picks.model?.let { put("model", it) }
                    picks.effort?.let { put("effort", it) }
                    picks.repositoryId?.let { put("repositoryId", it) }
                },
            )
            put("attachmentIds", JsonArray(attachmentIds.map(::JsonPrimitive)))
            put("expanded", expanded)
        }
    }

    /** What the viewer has now, the clamp [restore] applies. */
    data class Available(
        val teamIds: List<String>,
        val deviceIds: List<String>,
        val repositoryIds: List<String>,
    )

    fun emptyState(): State = State()

    private fun JsonElement?.str(): String? = (this as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() }
    private fun JsonElement?.strings(): List<String> =
        (this as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content }.orEmpty()

    /** A synced state clamped to what the viewer has now (`restoreCases`);
     *  anything malformed = [emptyState]. */
    fun restore(raw: JsonElement?, available: Available): State {
        val obj = raw as? JsonObject ?: return emptyState()
        // #EXP-2974: never clamped: a tab whose target is gone stays the pick.
        val tab = obj["tab"].str()?.takeIf { NewComposer.target(it) != null }
        val teams = obj["teams"].strings().filter { it in available.teamIds }
        val p = obj["picks"] as? JsonObject ?: JsonObject(emptyMap())
        val picks = Picks(
            deviceId = p["deviceId"].str()?.takeIf { it in available.deviceIds },
            account = p["account"].str(),
            model = p["model"].str(),
            effort = p["effort"].str(),
            repositoryId = p["repositoryId"].str()?.takeIf { it in available.repositoryIds },
        )
        val issue = (obj["issue"] as? JsonObject)?.let { i ->
            IssueState(
                title = (i["title"] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty(),
                teamId = i["teamId"].str(),
                boardId = i["boardId"].str(),
                status = i["status"].str(),
                priority = (i["priority"] as? JsonPrimitive)?.takeIf { !it.isString }?.intOrNull,
                assigneeId = i["assigneeId"].str(),
                labelIds = i["labelIds"].strings(),
            )
        }
        return State(
            tab = tab,
            tabName = if (tab == null) null else obj["tabName"].str(),
            teams = teams.ifEmpty { null },
            issue = issue,
            picks = picks,
            attachmentIds = obj["attachmentIds"].strings(),
            expanded = (obj["expanded"] as? JsonPrimitive)?.booleanOrNull == true,
        )
    }

    /** A raw `state` column (jsonb as text) parsed; unparsable = null. */
    fun parseState(raw: String?): JsonElement? =
        raw?.let { runCatching { Json.parseToJsonElement(it) }.getOrNull() }
}
