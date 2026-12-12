package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * #EXP-2249 / #EXP-2254: THE ScopePicker's pure model, the Android mirror of
 * `packages/domain-contract/src/scope-picker.ts`, locked by
 * `fixtures/scope-picker.json` (`ScopePickerTest`; its `$comment` is the
 * spec). Team mode picks a team (multi = the Assistant's checkboxes),
 * TEAM_BOARD a team › board; the default is never silently the first team.
 */
object ScopePicker {
    const val COPY_SUGGESTED = "Suggested"
    const val COPY_TEAMS = "Teams"
    const val COPY_ALL = "All teams"
    const val COPY_MORE = "{name} +{n}"
    const val COPY_PAIR = "{team} › {board}"
    const val COPY_CHOOSE_TEAM = "Choose team"
    const val COPY_CHOOSE_BOARD = "Choose board"
    const val RECENT_MAX = 3
    const val STORAGE_KEY = "scope-recent:v1:{account}:{surface}"
    const val LEGACY_KEY = "last_board_id_{account}"

    /** How long the pill flashes when a cue moved it (fixture `flash`). */
    const val FLASH_MS = 2400L

    const val TEST_ID_PILL = "scope-pill"
    /** #EXP-2668: New issue's board chip (scope-picker.json `chip.testId`). */
    const val TEST_ID_CHIP = "issue-draft-board-chip"
    fun optionTestId(id: String): String = "scope-option-$id"
    fun sectionTestId(id: String): String = "scope-section-$id"

    /** Fixture `reasonHints`: the pill's hint per reason (null = none). */
    val REASON_HINTS: Map<String, String?> = mapOf(
        "context" to null,
        "cue:issue" to "Mentioned issue",
        "cue:repo" to "This chat's repo",
        "cue:url" to "Shared link's repo",
        "recent" to "Last used",
        "activity" to "Most active",
        "only" to null,
        "all" to null,
    )

    /** The storage key of a surface's (`chat` | `issue` | `share`) recents for one account. */
    fun recentKey(account: String, surface: String): String =
        STORAGE_KEY.replace("{account}", account).replace("{surface}", surface)

    enum class Mode { TEAM, TEAM_BOARD }

    data class Team(val id: String, val name: String, val lastActivityAt: String? = null)
    data class Board(
        val id: String,
        val teamId: String,
        val name: String,
        val prefix: String,
        val sortOrder: Double,
        val icon: String? = null,
        val repositoryId: String? = null,
        /** #EXP-2628: the board's colour (hex), its glyph's tint in the Select. */
        val color: String? = null,
    )
    data class Repository(val id: String, val teamId: String, val fullName: String)
    data class Issue(val identifier: String, val boardId: String)
    data class Entry(val teamId: String, val boardId: String? = null)

    /** The viewer's world: teams in sidebar order. */
    data class World(
        val teams: List<Team>,
        val boards: List<Board>,
        val repositories: List<Repository> = emptyList(),
        val issues: List<Issue> = emptyList(),
    )

    data class Context(val boardId: String? = null, val teamId: String? = null, val teamIds: List<String>? = null)
    data class Cues(val issueRefs: List<String> = emptyList(), val repositoryId: String? = null, val url: String? = null)

    /** `reason`: context | cue:issue | cue:repo | cue:url | recent | activity | only | all; null = no default. */
    data class Default(
        val teamId: String? = null,
        val boardId: String? = null,
        val teamIds: List<String>? = null,
        val reason: String? = null,
    )

    data class Value(val teamId: String? = null, val boardId: String? = null, val teamIds: List<String>? = null)

    data class Option(
        val id: String,
        val team: String,
        val board: String?,
        val label: String,
        val prefix: String?,
        val icon: String?,
        val hint: String?,
    )

    data class Section(val id: String, val title: String, val options: List<Option>)

    private class Index(world: World) {
        val teams = world.teams
        val teamById = world.teams.associateBy { it.id }
        val boardsByTeam: Map<String, List<Board>> = world.boards
            .filter { it.teamId in teamById }
            .groupBy { it.teamId }
            .mapValues { (_, boards) -> boards.sortedBy { it.sortOrder } }
        val boardById: Map<String, Board> = boardsByTeam.values.flatten().associateBy { it.id }
        fun boardsOf(teamId: String): List<Board> = boardsByTeam[teamId].orEmpty()
        fun orderedBoards(): List<Board> = teams.flatMap { boardsOf(it.id) }
    }

    private fun githubRepo(url: String): String? {
        val rest = url.trim().replace(Regex("^https?://", RegexOption.IGNORE_CASE), "")
        val parts = rest.split('?', '#').first().split('/')
        val host = parts.first().lowercase().removePrefix("www.")
        if (host != "github.com" || parts.size < 3 || parts[1].isEmpty() || parts[2].isEmpty()) return null
        return "${parts[1]}/${parts[2].replace(Regex("\\.git$", RegexOption.IGNORE_CASE), "")}".lowercase()
    }

    fun resolveDefault(
        world: World,
        mode: Mode,
        multi: Boolean = false,
        context: Context = Context(),
        cues: Cues = Cues(),
        recents: List<Entry> = emptyList(),
    ): Default {
        val ix = Index(world)
        if (multi) {
            val stored = context.teamIds.orEmpty().toSet()
            val picked = ix.teams.filter { it.id in stored }.map { it.id }
            if (picked.isEmpty() || picked.size == ix.teams.size) return Default(reason = "all")
            return Default(teamIds = picked, reason = "context")
        }
        val boardMode = mode == Mode.TEAM_BOARD
        fun usable(teamId: String) = teamId in ix.teamById && (!boardMode || ix.boardsOf(teamId).isNotEmpty())
        fun boardIn(teamId: String): String? {
            if (!boardMode) return null
            val recent = recents.firstOrNull { e ->
                e.teamId == teamId && e.boardId != null && ix.boardById[e.boardId]?.teamId == teamId
            }
            return recent?.boardId ?: ix.boardsOf(teamId).firstOrNull()?.id
        }
        fun atBoard(board: Board, reason: String) =
            Default(teamId = board.teamId, boardId = if (boardMode) board.id else null, reason = reason)
        fun atTeam(teamId: String, reason: String) = Default(teamId = teamId, boardId = boardIn(teamId), reason = reason)
        fun viaRepo(repositoryId: String, reason: String): Default? {
            ix.orderedBoards().firstOrNull { it.repositoryId == repositoryId }?.let { return atBoard(it, reason) }
            val repo = world.repositories.firstOrNull { it.id == repositoryId } ?: return null
            return if (usable(repo.teamId)) atTeam(repo.teamId, reason) else null
        }

        // 1 context
        context.boardId?.let { ix.boardById[it] }?.let { return atBoard(it, "context") }
        context.teamId?.takeIf { usable(it) }?.let { return atTeam(it, "context") }

        // 2 cue:issue
        for (reference in cues.issueRefs) {
            val wanted = reference.trim().uppercase()
            val synced = world.issues.firstOrNull { it.identifier.uppercase() == wanted }
            synced?.let { ix.boardById[it.boardId] }?.let { return atBoard(it, "cue:issue") }
            val dash = wanted.lastIndexOf('-')
            if (dash <= 0) continue
            val prefix = wanted.substring(0, dash)
            val matches = ix.orderedBoards().filter { it.prefix.uppercase() == prefix }
            if (matches.size == 1) return atBoard(matches[0], "cue:issue")
        }

        // 3 cue:repo
        cues.repositoryId?.let { viaRepo(it, "cue:repo") }?.let { return it }

        // 4 cue:url
        cues.url?.let(::githubRepo)?.let { linked ->
            world.repositories.firstOrNull { it.fullName.lowercase() == linked }
                ?.let { viaRepo(it.id, "cue:url") }
                ?.let { return it }
        }

        // 5 recent
        for (entry in recents) {
            if (!usable(entry.teamId)) continue
            val board = entry.boardId?.let { ix.boardById[it] }?.takeIf { it.teamId == entry.teamId }
            return if (board != null) atBoard(board, "recent") else atTeam(entry.teamId, "recent")
        }

        // 6 activity
        var active: Team? = null
        for (team in ix.teams) {
            val at = team.lastActivityAt ?: continue
            if (!usable(team.id)) continue
            if (active == null || at > active.lastActivityAt.orEmpty()) active = team
        }
        active?.let { return atTeam(it.id, "activity") }

        // 7 only
        val candidates = ix.teams.filter { usable(it.id) }
        if (candidates.size == 1) return atTeam(candidates[0].id, "only")
        return Default()
    }

    private fun teamOption(team: Team) = Option(team.id, team.id, null, team.name, null, null, null)
    private fun boardOption(board: Board, hint: String?) =
        Option(board.id, board.teamId, board.id, board.name, board.prefix, board.icon, hint)

    fun options(
        world: World,
        mode: Mode,
        multi: Boolean = false,
        recents: List<Entry> = emptyList(),
        resolved: Default? = null,
        query: String = "",
    ): List<Section> {
        val ix = Index(world)
        val boardMode = mode == Mode.TEAM_BOARD
        val q = query.trim().lowercase()
        val sections = mutableListOf<Section>()

        if (q.isEmpty() && !multi) {
            val entries = mutableListOf<Entry>()
            val leadReason = resolved?.reason
            if (resolved?.teamId != null && leadReason != null && (leadReason == "context" || leadReason.startsWith("cue:"))) {
                entries += Entry(resolved.teamId, resolved.boardId)
            }
            entries += recents
            val seen = mutableSetOf<String>()
            val options = mutableListOf<Option>()
            for (entry in entries) {
                if (options.size >= RECENT_MAX) break
                val team = ix.teamById[entry.teamId] ?: continue
                val option = if (boardMode) {
                    val board = entry.boardId?.let { ix.boardById[it] }?.takeIf { it.teamId == team.id } ?: continue
                    boardOption(board, team.name)
                } else {
                    teamOption(team)
                }
                if (seen.add(option.id)) options += option
            }
            if (options.isNotEmpty()) sections += Section("suggested", COPY_SUGGESTED, options)
        }

        fun hit(text: String) = q.isEmpty() || text.lowercase().contains(q)
        if (boardMode) {
            for (team in ix.teams) {
                val teamHit = hit(team.name)
                val options = ix.boardsOf(team.id)
                    .filter { teamHit || hit(it.name) || hit(it.prefix) }
                    .map { boardOption(it, null) }
                if (options.isNotEmpty()) sections += Section(team.id, team.name, options)
            }
        } else {
            val options = ix.teams.filter { hit(it.name) }.map(::teamOption)
            if (options.isNotEmpty()) sections += Section("teams", COPY_TEAMS, options)
        }
        return sections
    }

    fun pillLabel(world: World, mode: Mode, value: Value, multi: Boolean = false): String {
        val ix = Index(world)
        if (multi) {
            val picked = value.teamIds.orEmpty().toSet()
            val teams = ix.teams.filter { it.id in picked }
            return when {
                teams.isEmpty() || teams.size == ix.teams.size -> COPY_ALL
                teams.size == 1 -> teams[0].name
                else -> COPY_MORE.replace("{name}", teams[0].name).replace("{n}", (teams.size - 1).toString())
            }
        }
        if (mode == Mode.TEAM_BOARD) {
            val board = value.boardId?.let { ix.boardById[it] } ?: return COPY_CHOOSE_BOARD
            return COPY_PAIR.replace("{team}", ix.teamById.getValue(board.teamId).name).replace("{board}", board.name)
        }
        return value.teamId?.let { ix.teamById[it] }?.name ?: COPY_CHOOSE_TEAM
    }

    /**
     * #EXP-2668: New issue's board chip (the first property chip): the board under its
     * team, the board alone while exactly one team has visible boards, nothing picked (or
     * a board the viewer no longer sees) = [COPY_CHOOSE_BOARD]. TS `scopeChipLabel`.
     */
    fun chipLabel(world: World, value: Value): String {
        val ix = Index(world)
        val board = value.boardId?.let { ix.boardById[it] } ?: return COPY_CHOOSE_BOARD
        if (ix.boardsByTeam.size <= 1) return board.name
        return COPY_PAIR.replace("{team}", ix.teamById.getValue(board.teamId).name).replace("{board}", board.name)
    }

    // ── Live cues (#EXP-2273 / #EXP-2275) ───────────────────────────────────

    private val ISSUE_REF =
        Regex("(?:(?<![A-Za-z0-9_#])#|/issues/)([A-Za-z][A-Za-z0-9]*-[0-9]+)(?![A-Za-z0-9_-])")
    private val GITHUB_URL =
        Regex("https?://(?:www\\.)?github\\.com/[^\\s<>()\\[\\]\"'`]*", RegexOption.IGNORE_CASE)

    /** What a text says about where it goes: its issue refs and links, its first GitHub link. */
    fun textCues(text: String): Cues = Cues(
        issueRefs = ISSUE_REF.findAll(text).map { it.groupValues[1] }.distinctBy { it.uppercase() }.toList(),
        url = GITHUB_URL.find(text)?.value?.trimEnd('.', ',', ';', ':', '!', '?'),
    )

    /** A new chat's `cues.repositoryId`: the repository [picked] by hand, else
     *  the one every worktree of the device picked by hand belongs to. */
    fun repositoryCue(picked: String?, deviceRepositories: List<String>, repositories: List<Repository>): String? {
        if (!picked.isNullOrEmpty()) return picked
        val name = deviceRepositories.map { it.lowercase() }.distinct().singleOrNull() ?: return null
        return repositories.firstOrNull { it.fullName.lowercase() == name }?.id
    }

    data class Follow(val scope: Default, val flash: Boolean)

    /** What the pill shows after a [fresh] resolve; [picked] = a hand pick, a
     *  picked subject or a send in flight. */
    fun follow(opened: Default, held: Default, fresh: Default, picked: Boolean): Follow = when {
        picked -> Follow(held, false)
        fresh.reason?.startsWith("cue:") == true ->
            Follow(fresh, fresh.teamId != held.teamId || fresh.boardId != held.boardId)
        else -> Follow(if (opened.teamId == null) held else opened, false)
    }

    // ── #EXP-2321 (`multiPick`): the multi arm stays open while rows toggle ──

    const val MULTI_COPY_ALL = "All teams"
    const val MULTI_COPY_ONLY = "Only this team"
    const val MULTI_COPY_DONE = "Done"
    const val TEST_ID_SHORTCUT_ALL = "scope-shortcut-all"
    const val TEST_ID_SHORTCUT_ONLY = "scope-shortcut-only"
    const val TEST_ID_DONE = "scope-done"

    /** The checked teams in sidebar order: null, or none left, = every team. */
    private fun checkedTeams(teams: List<Team>, teamIds: List<String>?): List<Team> {
        val kept = teams.filter { teamIds?.contains(it.id) == true }
        return if (teamIds == null || kept.isEmpty()) teams else kept
    }

    /** A row press: the new checked set (null = every team); the last checked
     *  team and a [locked] one (a plain chat's own) never uncheck. */
    fun multiToggle(teams: List<Team>, teamIds: List<String>?, toggle: String, locked: String? = null): List<String>? {
        val checked = checkedTeams(teams, teamIds).map { it.id }.toMutableSet()
        if (toggle in checked) {
            if (checked.size > 1 && toggle != locked) checked -= toggle
        } else if (teams.any { it.id == toggle }) {
            checked += toggle
        }
        val next = teams.filter { it.id in checked }.map { it.id }
        return if (next.size == teams.size) null else next
    }

    /** A shortcut chip; [teamIds] = what a press sets (null = every team). */
    data class MultiShortcut(val id: String, val label: String, val enabled: Boolean, val active: Boolean, val teamIds: List<String>?)

    /** The two chips over the rows: All teams, Only this team ([current] = the surface's team). */
    fun multiShortcuts(teams: List<Team>, teamIds: List<String>?, current: String?): List<MultiShortcut> {
        val checked = checkedTeams(teams, teamIds)
        val every = checked.size == teams.size
        val team = teams.firstOrNull { it.id == current }
        return listOf(
            MultiShortcut("all", MULTI_COPY_ALL, enabled = true, active = every, teamIds = null),
            MultiShortcut(
                "only",
                MULTI_COPY_ONLY,
                enabled = team != null,
                active = team != null && !every && checked.size == 1 && checked[0].id == team.id,
                teamIds = team?.let { listOf(it.id) },
            ),
        )
    }

    enum class MultiKeyAction { TOGGLE, TOGGLE_CLEAR, CLOSE }

    /** A key in the open multi picker's search field (a hardware keyboard). */
    fun multiKey(key: String, query: String): MultiKeyAction? {
        val typed = query.isNotEmpty()
        return when (key) {
            " " -> if (typed) null else MultiKeyAction.TOGGLE
            "Enter" -> if (typed) MultiKeyAction.TOGGLE_CLEAR else MultiKeyAction.CLOSE
            "Escape" -> MultiKeyAction.CLOSE
            else -> null
        }
    }

    /** The checked teams' names, sidebar order (the pill's accessibility label). */
    fun multiNames(teams: List<Team>, teamIds: List<String>?): List<String> = checkedTeams(teams, teamIds).map { it.name }

    /** A successful create's destination leads the surface's recents. */
    fun recordUse(recents: List<Entry>, entry: Entry): List<Entry> =
        (listOf(entry) + recents.filter { it != entry }).take(RECENT_MAX)

    // ── #EXP-2625 (`select`): the popup IS the genUI Select ×4 ──────────────

    const val SELECT_COPY_ONLY_TEAM = "Only {team}"
    const val SELECT_COPY_ONLY_THIS = "Only this team"
    const val SELECT_COPY_COUNT = "{count} teams"
    const val SELECT_COPY_BOARD = "Board"
    /** #EXP-2628: the phone sheet's title per host purpose (`select.copy`). */
    const val SELECT_COPY_MOVE_TITLE = "Move to board"
    const val SELECT_COPY_CREATE_TITLE = "Create in"

    private fun option(label: String, value: String, section: String, extra: Map<String, String> = emptyMap()) =
        JsonObject(mapOf("label" to JsonPrimitive(label), "value" to JsonPrimitive(value)) + extra.mapValues { JsonPrimitive(it.value) } + ("section" to JsonPrimitive(section)))

    /**
     * The genUI Select node's props every surface mounts for the scope pick
     * (TS `scopeSelectProps`): team = the viewer's teams with their picture
     * ([images], "" = initials); multi adds All / Only <current> and the
     * count; teamBoard = every board under its team's section. The
     * resolved default's [reason] hint ([REASON_HINTS]) is the picked
     * option's muted `description` (single picks only). [title] = the phone
     * sheet's title ([SELECT_COPY_MOVE_TITLE] / [SELECT_COPY_CREATE_TITLE]);
     * null = no `title` key.
     */
    fun selectProps(
        world: World,
        mode: Mode,
        value: Value,
        multi: Boolean = false,
        current: String? = null,
        images: Map<String, String?> = emptyMap(),
        reason: String? = null,
        title: String? = null,
    ): JsonObject {
        val props = selectBody(world, mode, value, multi, current, images, reason)
        return if (title.isNullOrEmpty()) props else JsonObject(props + ("title" to JsonPrimitive(title)))
    }

    private fun selectBody(
        world: World,
        mode: Mode,
        value: Value,
        multi: Boolean = false,
        current: String? = null,
        images: Map<String, String?> = emptyMap(),
        reason: String? = null,
    ): JsonObject {
        val ix = Index(world)
        if (mode == Mode.TEAM_BOARD) {
            val options = ix.teams.flatMap { team ->
                ix.boardsOf(team.id).map { board ->
                    option(board.name, board.id, team.name, listOfNotNull("selectedLabel" to COPY_PAIR.replace("{team}", team.name).replace("{board}", board.name), "icon" to (board.icon?.takeIf { it.isNotEmpty() } ?: if (board.repositoryId != null) "code" else "square-kanban"), board.color?.takeIf { it.isNotEmpty() }?.let { "iconColor" to it }, "hint" to board.prefix).toMap())
                }
            }
            return buildJsonObject {
                put("triggerVariant", "button"); put("name", "scope"); put("label", SELECT_COPY_BOARD)
                put("placeholder", COPY_CHOOSE_BOARD); put("value", value.boardId ?: ""); put("options", JsonArray(described(options, value.boardId, reason)))
            }
        }
        val options = ix.teams.map { option(it.name, it.id, COPY_TEAMS, mapOf("image" to (images[it.id] ?: ""))) }
        return buildJsonObject {
            put("triggerVariant", "button"); put("name", "scope"); put("label", COPY_TEAMS); put("placeholder", COPY_CHOOSE_TEAM)
            if (!multi) {
                put("value", value.teamId ?: "")
            } else {
                put("multiple", true)
                put("value", checkedTeams(ix.teams, value.teamIds).joinToString(",") { it.id })
                val team = ix.teams.firstOrNull { it.id == current }
                val only = if (team != null) {
                    buildJsonObject { put("label", SELECT_COPY_ONLY_TEAM.replace("{team}", team.name)); put("values", JsonArray(listOf(JsonPrimitive(team.id)))) }
                } else {
                    buildJsonObject { put("label", SELECT_COPY_ONLY_THIS); put("values", JsonArray(emptyList())); put("disabled", true) }
                }
                put("presets", JsonArray(listOf(buildJsonObject { put("label", COPY_ALL) }, only)))
                put("countLabel", SELECT_COPY_COUNT)
            }
            put("options", JsonArray(if (multi) options else described(options, value.teamId, reason)))
        }
    }

    /** The picked option carries the default's reason hint as its `description` (TS `described`). */
    private fun described(options: List<JsonObject>, picked: String?, reason: String?): List<JsonObject> {
        val hint = reason?.let { REASON_HINTS[it] }
        if (hint == null || picked.isNullOrEmpty()) return options
        return options.map { if ((it["value"] as? JsonPrimitive)?.content == picked) JsonObject(it + ("description" to JsonPrimitive(hint))) else it }
    }

    /** The Select's `change {value}` as the scope value (TS `scopeSelectChange`);
     *  multi = the comma list, [locked] added back, every team (or none) = null. */
    fun selectChange(world: World, mode: Mode, value: String, multi: Boolean = false, locked: String? = null): Value {
        val ix = Index(world)
        if (mode == Mode.TEAM_BOARD) {
            val board = ix.boardById[value]
            return Value(teamId = board?.teamId, boardId = board?.id)
        }
        if (!multi) return Value(teamId = value.ifEmpty { null })
        val picked = value.split(',').filter { it.isNotEmpty() }.toMutableSet()
        if (!locked.isNullOrEmpty()) picked += locked
        val ids = ix.teams.filter { it.id in picked }.map { it.id }
        return Value(teamIds = if (ids.isEmpty() || ids.size == ix.teams.size) null else ids)
    }
}
