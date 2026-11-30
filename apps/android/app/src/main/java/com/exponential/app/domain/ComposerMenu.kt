package com.exponential.app.domain

// EXP-1249: the composer's ONE "+" menu as a pure layout, the x4 mirror of web
// `components/launch-dialog/composer-menu.ts`, locked against
// `packages/domain-contract/fixtures/composer-menu.json` (`ComposerMenuTest`):
// which rows show for the picked agent / device / subject, in what order,
// with which concept glyph and copy. Phones open it as a bottom sheet of the
// same rows, submenus as pushed pages (`AgentComposer.kt` binds the ids).
// EXP-1259: the suggestion rows are gone (`composer-home.json` owns the page
// around the card). NEW-2: the Run action row is gone (prompts live in the
// `/` menu); the `mcp` condition = the team has a server. S-3: rows carry
// `surfaces` (launch | session | agent) and `when` lists; Device / Account /
// Model / Repository are + rows (no options line); `message-agent` is gone.

enum class ComposerMenuRowId(val wire: String) {
    AddFile("add-file"),
    ImplementIssue("implement-issue"),
    /** #EXP-1434: the team's prompts (the `/` menu's list) as a submenu. */
    Prompts("prompts"),
    /** #EXP-1715: the viewer's Assistant's Teams pick (`teamsPick`), multi. */
    Teams("teams"),
    Device("device"),
    Account("account"),
    Model("model"),
    Repository("repository"),
    Effort("effort"),
    Ultracode("ultracode"),
    McpServers("mcp-servers"),
    /** #EXP-1661: the team's skills (skills.json `menuRow`), multi pick. */
    Skills("skills"),
    ComputerUse("computer-use"),
}

enum class ComposerMenuRowKind { Submenu, Item, Toggle }

/** S-3: which composer the "+" sits on (a row's `surfaces`). */
enum class ComposerMenuSurface(val wire: String) { Launch("launch"), Session("session"), Agent("agent") }

/** When a row shows (fixture `conditions`). */
enum class ComposerMenuCondition(val wire: String) {
    Temporary("temporary"),
    Device("device"),
    Account("account"),
    Model("model"),
    Repositories("repositories"),
    Ultracode("ultracode"),
    Mcp("mcp"),
    /** #EXP-1793: the MCP servers pick can change here (launch while
     *  temporary; an agent chat, always). */
    McpPick("mcpPick"),
    /** #EXP-1661: the team has at least one skill. */
    Skills("skills"),
    ComputerUse("computerUse"),
    /** #FEED-316: the computer use pick can change here (launch while
     *  temporary or with an agent picked; an agent chat, always). */
    ComputerUsePick("computerUsePick"),
    Prompts("prompts"),
    /** #EXP-1715: the message goes to the viewer's Assistant. */
    Assistant("assistant"),
    /** #EXP-1715: the viewer belongs to more than one team. */
    Teams("teams"),
}

data class ComposerMenuConditions(
    /** S-3: launch with the agent row on Temporary session. */
    val temporary: Boolean = false,
    val device: Boolean = false,
    val account: Boolean = false,
    val model: Boolean = false,
    /** The team has more than one repository. */
    val repositories: Boolean = false,
    val ultracode: Boolean = false,
    val mcp: Boolean = false,
    /** #EXP-1793: the MCP servers pick can change here (launch while
     *  temporary; an agent chat, always). */
    val mcpPick: Boolean = false,
    /** #EXP-1661: the team has at least one skill. */
    val skills: Boolean = false,
    val computerUse: Boolean = false,
    /** #FEED-316: the computer use pick can change here (launch while
     *  temporary or with an agent picked; an agent chat, always). */
    val computerUsePick: Boolean = false,
    /** #EXP-1434: the team has at least one prompt. */
    val prompts: Boolean = false,
    /** #EXP-1715: the message goes to the viewer's Assistant. */
    val assistant: Boolean = false,
    /** #EXP-1715: the viewer belongs to more than one team. */
    val teams: Boolean = false,
) {
    fun holds(condition: ComposerMenuCondition): Boolean = when (condition) {
        ComposerMenuCondition.Temporary -> temporary
        ComposerMenuCondition.Device -> device
        ComposerMenuCondition.Account -> account
        ComposerMenuCondition.Model -> model
        ComposerMenuCondition.Repositories -> repositories
        ComposerMenuCondition.Ultracode -> ultracode
        ComposerMenuCondition.Mcp -> mcp
        ComposerMenuCondition.McpPick -> mcpPick
        ComposerMenuCondition.Skills -> skills
        ComposerMenuCondition.ComputerUse -> computerUse
        ComposerMenuCondition.ComputerUsePick -> computerUsePick
        ComposerMenuCondition.Prompts -> prompts
        ComposerMenuCondition.Assistant -> assistant
        ComposerMenuCondition.Teams -> teams
    }
}

/** EXP-1635 (composer-menu.json `addFile.phoneChoices`): add-file on a phone. */
enum class ComposerAddFileChoice(val wire: String, val label: String, val icon: String) {
    Camera("camera", "Camera", "ui-camera"),
    Photos("photos", "Photos", "ui-photos"),
    File("file", "File", "ui-file"),
    ;

    companion object {
        /** The sub-choice's rows; Camera only on a device that has one. */
        fun visible(hasCamera: Boolean): List<ComposerAddFileChoice> =
            entries.filter { it != Camera || hasCamera }
    }
}

sealed interface ComposerMenuEntry {
    data class Row(
        val id: ComposerMenuRowId,
        val kind: ComposerMenuRowKind,
        val label: String,
        /** The codex wording of the row, when it has one (`Reasoning`). */
        val codexLabel: String? = null,
        /** A concept id (`packages/icons/icons.json`). */
        val icon: String,
        /** S-3: the composers the row exists on. */
        val surfaces: Set<ComposerMenuSurface> = ComposerMenuSurface.entries.toSet(),
        /** S-3: every condition must hold (`when`: one or a list). */
        val conditions: List<ComposerMenuCondition> = emptyList(),
    ) : ComposerMenuEntry

    data object Separator : ComposerMenuEntry
}

object ComposerMenu {
    const val PLUS_TEST_ID = "agent-composer-plus-button"
    const val MENU_TEST_ID = "agent-composer-menu"
    const val IMPLEMENT_SUBMIT_TEST_ID = "agent-composer-implement"
    const val SUBMENU_SEARCH_TEST_ID = "agent-composer-submenu-search"
    const val PLUS_LABEL = "Add"

    /**
     * SLOP-28 (EXP-1259 D5): Implement issue is the shared search list
     * (`search-list.json`) — one row height, at most this many
     * rows visible before the list scrolls. Phones push them as pages of
     * 44dp rows ([SearchList.ROW_HEIGHT_PHONE]).
     */
    const val SUBMENU_ROW_HEIGHT = 32
    const val SUBMENU_MAX_ROWS = 8

    /** The per-run payload key and the device cap that reads it. */
    const val COMPUTER_USE_PAYLOAD_KEY = "computerUse"

    /** #EXP-1899: the toggle's shown value: on (the run follows the
     *  device's switch) until the person opts out. */
    fun computerUseShown(pick: Boolean?): Boolean = pick ?: true

    /**
     * #EXP-1899 (`conditions.computerUse`, replayed off `computerUse.offered`):
     * the toggle shows only where the device takes the pick AND computer use
     * runs there: its doctor's computer_use row is `ok`/`action` (switch on,
     * it can drive), else, with no doctor, its `launch_defaults.computerUse`.
     */
    fun computerUseOffered(caps: List<String>?, doctor: DeviceDoctor?, switchOn: Boolean): Boolean {
        if (caps?.contains(COMPUTER_USE_RUN_CAP) != true) return false
        if (doctor == null) return switchOn
        val state = doctor.items.firstOrNull { it.key == DeviceReadiness.KEY_COMPUTER_USE }?.state
        return state == "ok" || state == "action"
    }

    /**
     * #EXP-1899 ×4: only an opt-out rides the start (`false`); untouched or
     * switched back on sends nothing, so the run follows the device's
     * switch. Null too where the toggle is not offered ([offered] false).
     */
    fun computerUseWire(pick: Boolean?, offered: Boolean): Boolean? =
        if (offered && pick == false) false else null

    /** #FEED-316: who a send goes to (`computerUse.sendCases` `target`). */
    enum class ComputerUseSendTarget { Temporary, Agent }

    /**
     * #FEED-316 (`computerUse.sendCases`): the `computerUse` key a send
     * carries. A Temporary session's start only ever opts out (omitted =
     * follows the switch); a message to an agent carries its pick only where
     * it differs from the conversation's [seed] (none = off); no row = no key.
     */
    fun computerUseSendKey(target: ComputerUseSendTarget, offered: Boolean, on: Boolean, seed: Boolean? = null): Boolean? {
        if (!offered) return null
        return when (target) {
            ComputerUseSendTarget.Agent -> if (on == (seed ?: false)) null else on
            ComputerUseSendTarget.Temporary -> if (on) null else false
        }
    }

    val COMPUTER_USE_RUN_CAP: String = DomainContract.codingSessionComputerUseCap

    private val LAUNCH = setOf(ComposerMenuSurface.Launch)
    private val LAUNCH_AND_AGENT = setOf(ComposerMenuSurface.Launch, ComposerMenuSurface.Agent)
    private val ALL = ComposerMenuSurface.entries.toSet()

    /** Every row in fixture order (`rows`). */
    val ROWS: List<ComposerMenuEntry> = listOf(
        ComposerMenuEntry.Row(ComposerMenuRowId.AddFile, ComposerMenuRowKind.Item, "Photo or file", icon = "ui-attach", surfaces = ALL),
        ComposerMenuEntry.Row(ComposerMenuRowId.ImplementIssue, ComposerMenuRowKind.Submenu, "Issue", icon = "editor-issue-ref", surfaces = ALL),
        ComposerMenuEntry.Row(
            ComposerMenuRowId.Prompts, ComposerMenuRowKind.Submenu, "Prompts",
            icon = "coding-command", surfaces = ALL, conditions = listOf(ComposerMenuCondition.Prompts),
        ),
        ComposerMenuEntry.Row(
            ComposerMenuRowId.Teams, ComposerMenuRowKind.Submenu, "Teams",
            icon = "ui-team", surfaces = ALL,
            conditions = listOf(ComposerMenuCondition.Assistant, ComposerMenuCondition.Teams),
        ),
        ComposerMenuEntry.Separator,
        ComposerMenuEntry.Row(
            ComposerMenuRowId.Device, ComposerMenuRowKind.Submenu, "Device",
            icon = "nav-devices", surfaces = ALL, conditions = listOf(ComposerMenuCondition.Device),
        ),
        ComposerMenuEntry.Row(
            ComposerMenuRowId.Account, ComposerMenuRowKind.Submenu, "Account",
            icon = "settings-account", surfaces = ALL, conditions = listOf(ComposerMenuCondition.Account),
        ),
        ComposerMenuEntry.Row(
            ComposerMenuRowId.Model, ComposerMenuRowKind.Submenu, "Model",
            icon = "coding-assistant", surfaces = ALL, conditions = listOf(ComposerMenuCondition.Model),
        ),
        ComposerMenuEntry.Row(
            ComposerMenuRowId.Repository, ComposerMenuRowKind.Submenu, "Repository",
            icon = "settings-repositories", surfaces = LAUNCH,
            conditions = listOf(ComposerMenuCondition.Temporary, ComposerMenuCondition.Repositories),
        ),
        ComposerMenuEntry.Separator,
        ComposerMenuEntry.Row(
            ComposerMenuRowId.Effort, ComposerMenuRowKind.Submenu, "Effort", codexLabel = "Reasoning",
            icon = "ui-estimate", surfaces = LAUNCH, conditions = listOf(ComposerMenuCondition.Temporary),
        ),
        ComposerMenuEntry.Row(
            ComposerMenuRowId.Ultracode, ComposerMenuRowKind.Toggle, "Ultracode",
            icon = "action-default", surfaces = LAUNCH,
            conditions = listOf(ComposerMenuCondition.Temporary, ComposerMenuCondition.Ultracode),
        ),
        ComposerMenuEntry.Separator,
        ComposerMenuEntry.Row(
            ComposerMenuRowId.McpServers, ComposerMenuRowKind.Submenu, "MCP servers",
            icon = "ui-mcp", surfaces = LAUNCH_AND_AGENT,
            conditions = listOf(ComposerMenuCondition.McpPick, ComposerMenuCondition.Mcp),
        ),
        ComposerMenuEntry.Row(
            ComposerMenuRowId.Skills, ComposerMenuRowKind.Submenu, "Skills",
            icon = "ui-docs", surfaces = LAUNCH,
            conditions = listOf(ComposerMenuCondition.Temporary, ComposerMenuCondition.Skills),
        ),
        ComposerMenuEntry.Row(
            ComposerMenuRowId.ComputerUse, ComposerMenuRowKind.Toggle, "Computer use",
            icon = "nav-computer", surfaces = LAUNCH_AND_AGENT,
            conditions = listOf(ComposerMenuCondition.ComputerUsePick, ComposerMenuCondition.ComputerUse),
        ),
    )

    fun rowTestId(id: ComposerMenuRowId): String = "agent-composer-menu-${id.wire}"

    /** The rows the "+" shows on [surface] under [conditions] (a row's
     *  `when` = all must hold), separators tidied (never leading, trailing
     *  or doubled). */
    fun composerMenuLayout(surface: ComposerMenuSurface, conditions: ComposerMenuConditions): List<ComposerMenuEntry> {
        val out = mutableListOf<ComposerMenuEntry>()
        for (entry in ROWS) {
            when (entry) {
                ComposerMenuEntry.Separator -> {
                    val last = out.lastOrNull()
                    if (last != null && last != ComposerMenuEntry.Separator) out += ComposerMenuEntry.Separator
                }
                is ComposerMenuEntry.Row -> {
                    if (surface !in entry.surfaces) continue
                    if (entry.conditions.any { !conditions.holds(it) }) continue
                    out += entry
                }
            }
        }
        while (out.lastOrNull() == ComposerMenuEntry.Separator) out.removeAt(out.lastIndex)
        return out
    }

    /** The Implement submenu's footer button once something is picked. */
    fun implementButtonLabel(count: Int): String =
        if (count == 1) "Implement 1 issue" else "Implement $count issues"
}

/**
 * #EXP-1715 (composer-menu.json `teamsPick`): the viewer's Assistant's (and
 * a plain chat's, [plain]) Teams pick, which teams a turn may touch (`sessions.send` `scopeTeamIds`). null =
 * EVERY team; the last checked team cannot be unchecked; every team checked
 * again = null. Web `composer-menu.ts` `teamsPickValue` + `team-pick.tsx`.
 */
object TeamsPick {
    const val ALL = "All teams"
    const val MANY = "{n} teams"

    data class Team(val id: String, val name: String)

    /** The Teams row's value: every team = [ALL], one = its name, else
     *  "{n} teams"; a picked team the viewer left no longer counts. */
    fun value(picked: List<String>?, teams: List<Team>): String {
        val chosen = if (picked == null) teams else teams.filter { it.id in picked }
        if (chosen.isEmpty() || chosen.size == teams.size) return ALL
        if (chosen.size == 1) return chosen[0].name
        return MANY.replace("{n}", chosen.size.toString())
    }

    /** #EXP-2122 (`plainCases`): a plain root's pick. [shown] = what the picker
     *  and the chips hold; [scope] = the next send's `scopeTeamIds` (null =
     *  its own team only), sent only when [changed]. */
    data class Plain(val shown: List<String>, val changed: Boolean, val scope: List<String>?)

    /** [own] is always in; the others = [picked], null = untouched = [stored]. */
    fun plain(own: String, stored: List<String>?, picked: List<String>?, teamIds: List<String>): Plain {
        fun ordered(ids: List<String>) = teamIds.filter { it != own && it in ids }
        val kept = ordered(stored.orEmpty())
        val others = if (picked == null) kept else ordered(picked)
        return Plain(
            shown = teamIds.filter { it == own || it in others },
            changed = others != kept,
            scope = others.takeIf { it.isNotEmpty() && others != kept },
        )
    }

    /** Whose pick it is (`removableCases`). */
    sealed interface Owner {
        data object Assistant : Owner

        /** A plain root, [own] = its own team. */
        data class Root(val own: String) : Owner

        /** Home's plain chat. */
        data object Home : Owner
    }

    /** The chips with an ×: never one that could only widen a plain chat's pick. */
    fun removable(owner: Owner, chips: List<String>): List<String> = when (owner) {
        Owner.Assistant -> chips
        is Owner.Root -> chips - owner.own
        Owner.Home -> if (chips.size == 1) emptyList() else chips
    }

    /** A tap in a plain root's picker or on a chip: the new set (null = every
     *  team, each id stored) minus its own team. */
    fun plainPicked(own: String, next: List<String>?, teamIds: List<String>): List<String> = (next ?: teamIds) - own

    /** The teams a pick holds (null = every team), in the teams' order. */
    fun pickedIds(picked: List<String>?, teamIds: List<String>): List<String> =
        teamIds.filter { picked == null || it in picked }

    /** A changed set back to the stored pick: every team = null; none = no
     *  change (the caller keeps the last team checked). */
    fun next(next: Collection<String>, teamIds: List<String>): List<String>? {
        val kept = teamIds.filter { it in next }
        if (kept.isEmpty() || kept.size == teamIds.size) return null
        return kept
    }

    /** The chips: the picked teams while the pick is a SUBSET, else none. */
    fun <T> chips(picked: List<String>?, teams: List<T>, id: (T) -> String): List<T> {
        if (picked == null) return emptyList()
        val chosen = teams.filter { id(it) in picked }
        return if (chosen.isEmpty() || chosen.size == teams.size) emptyList() else chosen
    }

    /** A chip's remove: the last one goes = every team again. */
    fun remove(picked: List<String>?, teamIds: List<String>, removed: String): List<String>? {
        val chosen = pickedIds(picked, teamIds)
        if (chosen.size <= 1) return null
        return next(chosen - removed, teamIds)
    }
}
