package com.exponential.app.domain

/**
 * #EXP-2696: THE New composer (issues and chats behind the one New button).
 * Pure and locked by `fixtures/new-composer.json` (its `$comment` holds the
 * rules); mirrors the TS reference `src/new-composer.ts`, replayed by
 * `NewComposerTest`.
 */
object NewComposer {

    object TestIds {
        const val ROOT = "new-composer"
        const val TABS = "new-composer-tabs"
        const val MORE = "new-composer-more"
        const val TEAM_FILTER = "new-composer-teams"
        const val EXPAND = "new-composer-expand"
        const val CLOSE = "new-composer-close"
        const val TITLE = "new-composer-title"
        const val FIELD = "new-composer-field"
        const val BOTTOM_ROW = "new-composer-row"
        const val PLUS = "new-composer-plus"
        const val ACTION = "new-composer-action"
        const val DOT = "new-button-draft-dot"
    }

    object Copy {
        const val ISSUE = "Issue"
        const val CREATE_ISSUE = "Create issue"
        const val CREATE = "Create"
        const val ALL_TEAMS = "All teams"
        const val TEAMS = "Teams"
        const val TEAMS_COUNT = "{count} teams"
        const val MORE = "More"
        const val EXPAND = "Expand"
        const val COLLAPSE = "Collapse"
        const val CLOSE = "Close"
        const val DISCARD = "Discard draft"
        const val DRAFT_SAVED = "Draft saved"
        const val REOPEN = "Reopen"
        const val TITLE_PLACEHOLDER = "Issue title"
        const val DESCRIPTION_PLACEHOLDER = "Add description…"
        const val AGENT_PLACEHOLDER = "Message {name}…"
        const val DEVICE_PLACEHOLDER = "What should we build on {device}?"

        fun agentPlaceholder(name: String) = AGENT_PLACEHOLDER.replace("{name}", name)
        fun devicePlaceholder(device: String) = DEVICE_PLACEHOLDER.replace("{device}", device)
    }

    /** `presentation` (dp). */
    const val FLOATING_WIDTH = 880
    const val EXPANDED_WIDTH = 1120
    const val TOP_OFFSET = 120

    /** `motion.switchMs`. */
    const val SWITCH_MS = 180

    /** `motion.presentMs`: a phone's sheet growing into the full-screen
     *  Issue page and back (one spring; animations off = instant). */
    const val PRESENT_MS = 280

    /** `teamFilter.allValue`. */
    const val ALL = "all"

    enum class FormFactor(val wire: String, val maxVisible: Int) {
        Wide("wide", 7),
        Phone("phone", 3),
        ;

        companion object {
            fun fromWire(wire: String): FormFactor? = entries.firstOrNull { it.wire == wire }
        }
    }

    enum class TabKind(val wire: String) {
        Issue("issue"),
        Agent("agent"),
        Device("device"),
        ;

        companion object {
            fun fromWire(wire: String): TabKind? = entries.firstOrNull { it.wire == wire }
        }
    }

    /** One tab: `issue`, `agent:<id>` or `device:<id>`; a divider stands
     *  before [separatorBefore] (the first device). */
    data class Tab(val value: String, val kind: TabKind, val label: String, val separatorBefore: Boolean) {
        /** The agent's or device's id (null for Issue). */
        val id: String? get() = value.substringAfter(':', "").takeIf { kind != TabKind.Issue && it.isNotEmpty() }
    }

    data class TabsAgent(val id: String, val name: String, val role: String?, val ownerId: String?, val sortOrder: Int)

    data class TabsDevice(val id: String, val name: String, val online: Boolean, val coding: Boolean)

    data class Tabs(val visible: List<Tab>, val overflow: List<Tab>, val selected: String)

    const val ISSUE_TAB = "issue"
    fun agentTab(id: String) = "agent:$id"
    fun deviceTab(id: String) = "device:$id"

    /** The top row for a viewer. [picked] = the last pick or the opener's
     *  seed (null/unknown = the default: the Assistant, else the first
     *  agent, else Issue). */
    fun tabs(
        agents: List<TabsAgent>,
        me: String?,
        devices: List<TabsDevice>,
        picked: String?,
        formFactor: FormFactor,
    ): Tabs {
        val issue = Tab(ISSUE_TAB, TabKind.Issue, Copy.ISSUE, false)
        val agentTabs = AgentSettings.Assistant.orderedAgents(agents, me) {
            AgentSettings.Assistant.OrderLike(it.role, it.ownerId, it.name, it.sortOrder)
        }.map { Tab(agentTab(it.id), TabKind.Agent, it.name, false) }
        val deviceTabs = devices.filter { it.online && it.coding }
            .mapIndexed { index, device -> Tab(deviceTab(device.id), TabKind.Device, device.name, index == 0) }
        val all = listOf(issue) + agentTabs + deviceTabs
        val selected = picked?.takeIf { p -> all.any { it.value == p } }
            ?: all.firstOrNull { it.kind == TabKind.Agent }?.value
            ?: ISSUE_TAB
        val limit = formFactor.maxVisible
        if (all.size <= limit) return Tabs(all, emptyList(), selected)
        val visible = all.take(limit).toMutableList()
        // The selected tab is never hidden: it takes the last visible place.
        if (visible.none { it.value == selected }) visible[limit - 1] = all.first { it.value == selected }
        val shown = visible.map { it.value }.toSet()
        var seenDevice = false
        val fixed = visible.map { tab ->
            val first = tab.kind == TabKind.Device && !seenDevice
            if (tab.kind == TabKind.Device) seenDevice = true
            tab.copy(separatorBefore = first)
        }
        val overflow = all.filter { it.value !in shown }.map { it.copy(separatorBefore = false) }
        return Tabs(fixed, overflow, selected)
    }

    enum class FieldMode(val wire: String) { Pick("pick"), Read("read") }

    data class Field(val id: String, val mode: FieldMode)

    enum class Action(val wire: String) { Create("create"), Send("send") }

    data class BottomRow(val fields: List<Field>, val action: Action)

    /** `bottomRow`. */
    val ISSUE_FIELDS = listOf("teamBoard", "status", "priority", "assignee", "labels")
    val AGENT_FIELDS = listOf("device", "account", "model")
    val DEVICE_FIELDS = listOf("repository", "model", "account")

    /** The bottom row under the text for the selected tab ([pinsModel]: an
     *  agent whose definition pins a model). */
    @Suppress("UNUSED_PARAMETER")
    fun bottomRow(kind: TabKind, assistant: Boolean = false, pinsModel: Boolean = false): BottomRow = when (kind) {
        TabKind.Issue -> BottomRow(ISSUE_FIELDS.map { Field(it, FieldMode.Pick) }, Action.Create)
        TabKind.Device -> BottomRow(DEVICE_FIELDS.map { Field(it, FieldMode.Pick) }, Action.Send)
        TabKind.Agent -> BottomRow(
            AGENT_FIELDS.map { Field(it, if (it == "model" && !pinsModel) FieldMode.Pick else FieldMode.Read) },
            Action.Send,
        )
    }

    /** The team filter: every team (null) or the picked ids. */
    fun teamFilterPick(current: List<String>?, pick: String, teamIds: List<String>): List<String>? {
        if (pick == ALL) return null
        if (pick !in teamIds) return current
        if (current == null) return listOf(pick)
        val next = if (pick in current) current - pick else current + pick
        val ordered = teamIds.filter { it in next }
        return if (ordered.isEmpty() || ordered.size == teamIds.size) null else ordered
    }

    /** #EXP-2782 (`teamFilterShown`): the filter shows only where it changes
     *  something: the issue tab and a device tab (a plain chat), with more
     *  than one team. An agent tab (the Assistant, a team agent) has none. */
    fun teamFilterShown(kind: TabKind, teamCount: Int): Boolean = kind != TabKind.Agent && teamCount > 1

    data class NamedTeam(val id: String, val name: String)

    /** The filter's trigger label. */
    fun teamFilterLabel(current: List<String>?, teams: List<NamedTeam>): String {
        if (current == null) return Copy.ALL_TEAMS
        val names = teams.filter { it.id in current }.map { it.name }
        if (names.size == 1) return names[0]
        return Copy.TEAMS_COUNT.replace("{count}", names.size.toString())
    }

    enum class Dismiss(val wire: String) {
        Escape("escape"), Close("close"), Outside("outside"), Discard("discard"), Sent("sent");

        companion object {
            fun fromWire(wire: String): Dismiss? = entries.firstOrNull { it.wire == wire }
        }
    }

    data class DismissResult(val keep: Boolean, val toast: Boolean)

    /** What closing the composer does to its draft (Back = [Dismiss.Close]). */
    fun dismiss(how: Dismiss, hasContent: Boolean): DismissResult =
        if (how == Dismiss.Discard || how == Dismiss.Sent) DismissResult(false, false) else DismissResult(hasContent, hasContent)

    /** Text, a title or a file is content; picks alone never are. */
    fun hasContent(text: String, title: String? = null, attachmentIds: List<String>? = null): Boolean =
        text.isNotBlank() || !title.isNullOrBlank() || !attachmentIds.isNullOrEmpty()

    enum class Presentation(val wire: String) {
        Fullscreen("fullscreen"), Sheet("sheet"), Floating("floating"), Expanded("expanded"), Inline("inline"),
    }

    /** How the composer stands (plan v4): a phone docks it as a sheet, the
     *  Issue tab alone full screen; md+ the home hosts it inline, every
     *  other opener floats it. */
    fun presentation(formFactor: FormFactor, expanded: Boolean, home: Boolean = false, kind: TabKind): Presentation = when {
        formFactor == FormFactor.Phone -> if (kind == TabKind.Issue) Presentation.Fullscreen else Presentation.Sheet
        expanded -> Presentation.Expanded
        home -> Presentation.Inline
        else -> Presentation.Floating
    }
}
