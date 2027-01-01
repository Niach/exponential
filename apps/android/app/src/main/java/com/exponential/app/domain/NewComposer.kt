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
        const val AGENT_PLACE = "new-composer-agents"
        const val DEVICE_PLACE = "new-composer-devices"
        const val MORE = "new-composer-more"
        const val TEAM_FILTER = "new-composer-teams"
        const val EXPAND = "new-composer-expand"
        const val CLOSE = "new-composer-close"
        const val TITLE = "new-composer-title"
        const val FIELD = "new-composer-field"
        const val BOTTOM_ROW = "new-composer-row"
        const val PLUS = "new-composer-plus"
        const val ACTION = "new-composer-action"
    }

    object Copy {
        const val ISSUE = "Issue"
        const val AGENT = "Agent"
        const val DEVICE = "Device"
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
        const val UNAVAILABLE = "{name} is not available."
        const val AGENT_UNAVAILABLE = "This agent is not available."
        const val DEVICE_UNAVAILABLE = "This device is not available."
        const val DEVICE_OFFLINE = "{name} is offline."
        const val DEVICE_NO_AGENT = "No agent is signed in on {name}."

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

    /** Whether the selected target can take the message now. */
    enum class TargetState(val wire: String) {
        Ready("ready"),
        /** Its list is not in yet: Send held, no notice. */
        Loading("loading"),
        /** Gone, or listed but not startable: Send held, the notice says why. */
        Missing("missing"),
        ;

        companion object {
            fun fromWire(wire: String): TargetState? = entries.firstOrNull { it.wire == wire }
        }
    }

    /** #EXP-2974: every target in order, the selected one and its state. */
    data class Tabs(val tabs: List<Tab>, val selected: String, val state: TargetState, val notice: String?) {
        /** The selected tab (always listed). */
        val selectedTab: Tab get() = tabs.first { it.value == selected }
    }

    const val ISSUE_TAB = "issue"
    fun agentTab(id: String) = "agent:$id"
    fun deviceTab(id: String) = "device:$id"

    /** What a tab value names; [id] null = Issue. */
    data class Target(val kind: TabKind, val id: String?)

    private val TARGET = Regex("^(agent|device):(.+)$")

    /** `composerTarget`: null = malformed (nothing picked). */
    fun target(value: String?): Target? {
        if (value == ISSUE_TAB) return Target(TabKind.Issue, null)
        val match = value?.let(TARGET::find) ?: return null
        return Target(TabKind.fromWire(match.groupValues[1])!!, match.groupValues[2])
    }

    /**
     * `composerTabs` (#EXP-2974): A PICK STAYS. The default (the Assistant,
     * else the first agent, else Issue) applies only while nothing is
     * [picked]; a picked target that is gone keeps its tab under its listed
     * name, else [pickedName], and holds Send. [devices] = every listed one.
     */
    fun tabs(
        agents: List<TabsAgent>,
        me: String?,
        devices: List<TabsDevice>,
        picked: String?,
        pickedName: String? = null,
        agentsLoaded: Boolean = true,
        devicesLoaded: Boolean = true,
    ): Tabs {
        val agentTabs = AgentSettings.Assistant.orderedAgents(agents, me) {
            AgentSettings.Assistant.OrderLike(it.role, it.ownerId, it.name, it.sortOrder)
        }.map { Tab(agentTab(it.id), TabKind.Agent, it.name, false) }.toMutableList()
        val deviceTabs = devices.filter { it.online && it.coding }
            .map { Tab(deviceTab(it.id), TabKind.Device, it.name, false) }.toMutableList()
        val target = target(picked)
        val fallback = agentTabs.firstOrNull()?.value ?: ISSUE_TAB
        var state = TargetState.Ready
        var notice: String? = null
        if (target != null && target.kind != TabKind.Issue) {
            val agent = target.kind == TabKind.Agent
            val own = if (agent) agentTabs else deviceTabs
            if (own.none { it.value == picked }) {
                val listed = if (agent) null else devices.firstOrNull { it.id == target.id }
                val name = listed?.name?.ifEmpty { null } ?: pickedName?.ifEmpty { null }
                own += Tab(picked!!, target.kind, name ?: if (agent) Copy.AGENT else Copy.DEVICE, false)
                if (if (agent) agentsLoaded else devicesLoaded) {
                    state = TargetState.Missing
                    notice = when {
                        name == null -> if (agent) Copy.AGENT_UNAVAILABLE else Copy.DEVICE_UNAVAILABLE
                        listed == null -> Copy.UNAVAILABLE
                        listed.online -> Copy.DEVICE_NO_AGENT
                        else -> Copy.DEVICE_OFFLINE
                    }.replace("{name}", name.orEmpty())
                } else {
                    state = TargetState.Loading
                }
            }
        }
        return Tabs(
            tabs = listOf(Tab(ISSUE_TAB, TabKind.Issue, Copy.ISSUE, false)) + agentTabs +
                deviceTabs.mapIndexed { index, tab -> tab.copy(separatorBefore = index == 0) },
            selected = if (target != null) picked!! else fallback,
            state = state,
            notice = notice,
        )
    }

    /** One place of the top row. [value] null = the unpicked device picker;
     *  [menu] null = a tab (a press selects it), else a picker's rows. */
    data class Place(
        val value: String?,
        val kind: TabKind,
        val label: String,
        val separatorBefore: Boolean,
        val selected: Boolean,
        val menu: List<String>?,
    )

    data class Row(val grouped: Boolean, val places: List<Place>)

    /** `composerRow` (#EXP-2974): one tab per target while they are few and
     *  all fit ([fits], measured), else Issue · agent picker · device picker. */
    fun row(
        tabs: List<Tab>,
        selected: String,
        state: TargetState = TargetState.Ready,
        formFactor: FormFactor,
        fits: Boolean,
    ): Row {
        if (tabs.size <= 1 || (fits && tabs.size <= formFactor.maxVisible)) {
            return Row(false, tabs.map { Place(it.value, it.kind, it.label, it.separatorBefore, it.value == selected, null) })
        }
        val places = TabKind.entries.mapNotNull { kind ->
            val own = tabs.filter { it.kind == kind }
            if (own.isEmpty()) return@mapNotNull null
            val current = own.firstOrNull { it.value == selected }
            val shown = current ?: if (kind == TabKind.Device) null else own.first()
            Place(
                value = shown?.value,
                kind = kind,
                label = shown?.label ?: Copy.DEVICE,
                separatorBefore = false,
                selected = current != null,
                // A target that cannot be picked now is no row of its menu.
                menu = if (kind == TabKind.Issue) null else own.filter { it !== current || state == TargetState.Ready }.map { it.value },
            )
        }
        return Row(true, places)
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
