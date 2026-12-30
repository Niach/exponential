package com.exponential.app.domain

import at.exponential.domain.ffi.DcAgentTrigger
import at.exponential.domain.ffi.DcAgentVoice
import at.exponential.domain.ffi.DcMemberVoice
import at.exponential.domain.ffi.DcTriggerKind
import at.exponential.domain.ffi.DcTriggerRun
import at.exponential.domain.ffi.DcTriggerText
import at.exponential.domain.ffi.DcWakeAgent
import at.exponential.domain.ffi.DcWakeInput
import at.exponential.domain.ffi.DcFast.agentTriggerTexts
import at.exponential.domain.ffi.DcFast.agentWakeListeners
import at.exponential.domain.ffi.DcFast.agentWakeRow
import at.exponential.domain.ffi.DcFast.agentWakeToggle
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * #EXP-2493/#EXP-2500 (P5a of #EXP-2408): the rules here that cost more in
 * Kotlin than a crossing ([AgentSettings.triggerSummary] /
 * [AgentSettings.triggerDetail], [AgentWake]) run in the Rust domain core
 * (`domain-ffi`'s `agent_*`) through the fast transport (`DcFast`); the
 * rest stay Kotlin ports (a sort of a dozen rows or a one-line rule costs
 * less than any crossing: the measurements are in #4078). The last answers
 * per export are kept: a recomposition over equal rows does not cross.
 */
private object Memo {
    val triggerText = DomainMemo<AgentTrigger, DcTriggerText>()
    val listeners = DomainMemo<DcWakeInput, List<AgentWake.Listener>>()
    val wakeRow = DomainMemo<Pair<DcWakeInput, String>, AgentWake.Row>()
}

/**
 * EXP-1291: Team settings → Agents — the Android mirror of
 * `packages/domain-contract/src/agent-settings.ts` (desktop
 * `domain::agent_settings`, iOS `AgentSettings.swift`). Pure and byte-locked
 * by `fixtures/agent-settings.json` (`summaryCases`, `validationCases`),
 * which `AgentSettingsTest` replays; the copy below is the fixture's.
 *
 * The list = Settings rows (icon + color + name like a board row, then
 * `New agent`); an agent page = the board page layout, [FIELDS] top to
 * bottom. Save = `agents.create` for a new agent, `agents.update` after
 * (NEW-2: an agent is a definition row). Owner-only controls hide from
 * members.
 */
object AgentSettings {

    /** NEW-2: the Events band under the agents list (web `AgentEventsBand`):
     *  the team's events newest first, at most this many. */
    const val EVENTS_CAP = 50
    const val EVENTS_TITLE = "Events"
    const val NO_EVENTS = "No events yet"

    /**
     * Who emitted an event, as its row's caption (web `eventEmitterLabel`):
     * the emitting session's title, the person's name, or the server.
     */
    fun eventEmitterLabel(
        emittedBy: String,
        sessionId: String?,
        userId: String?,
        sessionTitle: (String) -> String?,
        userName: (String) -> String,
    ): String = when (emittedBy) {
        "session" -> sessionId?.let(sessionTitle)?.takeIf { it.isNotEmpty() } ?: "Session"
        "user" -> userId?.let(userName) ?: "Someone"
        else -> "Exponential"
    }

    /** One page field: [key] identity | device | account | triggers |
     *  instructions | delete; [control] names the widget. */
    data class Field(
        val key: String,
        val label: String,
        val control: String,
        val required: Boolean,
        val ownerOnly: Boolean = false,
    )

    const val FIELD_IDENTITY = "identity"
    const val FIELD_DEVICE = "device"
    const val FIELD_ACCOUNT = "account"
    const val FIELD_TRIGGERS = "triggers"
    const val FIELD_INSTRUCTIONS = "instructions"
    const val FIELD_DELETE = "delete"

    val FIELDS: List<Field> = listOf(
        Field(FIELD_IDENTITY, "Name", "icon-color-name", required = true),
        Field(FIELD_DEVICE, "Device", "device-picker", required = true),
        Field(FIELD_ACCOUNT, "Account", "account-picker", required = false),
        Field(FIELD_TRIGGERS, "Triggers", "trigger-list", required = false),
        Field(FIELD_INSTRUCTIONS, "Instructions", "markdown", required = false),
        Field(FIELD_DELETE, "Delete agent", "danger", required = false, ownerOnly = true),
    )

    object Copy {
        const val TITLE = "Agents"
        const val NEW_AGENT = "New agent"
        /** NEW-40: the list's empty state (web `AgentsListBand`, no fixture key). */
        const val NO_AGENTS = "No agents yet"
        const val NAME_PLACEHOLDER = "Agent name"
        const val INSTRUCTIONS_PLACEHOLDER = "What this agent takes care of…"
        const val ADD_TRIGGER = "Add"
        const val NO_SCHEDULE = "Waits for messages"
        const val PAUSED = "Paused"
        const val DELETE_CONFIRM = "Delete this agent? Its conversation is deleted with it."
        /** Event summaries by contract `eventBuiltinNames`. */
        val EVENTS: Map<String, String> = mapOf(
            "issue.created" to "When an issue is created",
            "issue.updated" to "When an issue changes",
            "issue.status_changed" to "When an issue's status changes",
            "issue.assigned" to "When an issue is assigned",
            "issue.deleted" to "When an issue is deleted",
            "issue.restored" to "When an issue is restored",
            "issue.purged" to "When a deleted issue is purged",
            "comment.created" to "When a comment is posted",
            "comment.updated" to "When a comment is edited",
            "comment.deleted" to "When a comment is deleted",
            "label.added" to "When a label is added to an issue",
            "label.removed" to "When a label is removed from an issue",
            "pr.opened" to "When a pull request opens",
            "pr.merged" to "When a pull request merges",
            "session.ended" to "When a session ends",
        )
        /** Any other (custom) event name. */
        const val EVENT = "On {name}"
        const val ERROR_NAME_REQUIRED = "Name the agent"
        const val ERROR_NAME_TOO_LONG = "Use at most 64 characters"
        const val ERROR_DEVICE_REQUIRED = "Pick a device"
        const val ERROR_INSTRUCTIONS_TOO_LONG = "Instructions are too long"
        /** EXP-1306: the Account row with no login reported (muted). */
        const val ACCOUNT_LAST_USED = "Last used"
        /** #EXP-1846 (`page`): the agent page's section headers. */
        const val TRIGGERS = "Triggers"
        const val RUNS_ON = "Runs on"
        const val CHECK_IN = "Check in"
        /** #EXP-1850: an app agent's record / webhook trigger, a `run`
         *  trigger's second line. */
        const val RECORD = "When a {record} is {op}"
        val RECORD_OPS: Map<String, String> = linkedMapOf(
            "create" to "created",
            "update" to "updated",
            "delete" to "deleted",
        )
        const val WEBHOOK = "When webhook {name} is called"
        const val RUNS = "Runs {tool}"
        const val HANDS_OFF = "Hands off to {agent}"
    }

    /** #EXP-1846 (agent-settings.json `page.sections`): ONE agent page ×4
     *  for the Assistant and every team agent, top to bottom. */
    const val SECTION_IDENTITY = "identity"
    const val SECTION_RUNS_ON = "runs-on"
    /** #EXP-1988 (`assistant.teamPicks`): the Assistant's page only, ONE
     *  per synced team of its member, right after Runs on. */
    const val SECTION_TEAM_PICKS = "team-picks"
    const val SECTION_TRIGGERS = "triggers"
    const val SECTION_VOICE = "voice"
    const val SECTION_INSTRUCTIONS = "instructions"
    const val SECTION_DELETE = "delete"
    val PAGE_SECTIONS = listOf(
        SECTION_IDENTITY, SECTION_RUNS_ON, SECTION_TEAM_PICKS, SECTION_TRIGGERS, SECTION_VOICE, SECTION_INSTRUCTIONS, SECTION_DELETE,
    )
    /** The Runs on rows, in order. */
    val RUNS_ON_ROWS = listOf("device", "account", "model", "repository", "skills", McpRow.ID)
    /** #EXP-1988: a team section's rows (the Assistant's Runs on drops them). */
    val TEAM_PICKS_ROWS = listOf("skills", McpRow.ID)

    // #EXP-1846 (agent-settings.json `checkIn`): THE Check in = the ONE
    // schedule trigger carrying `preset`, any agent's; the mirror of TS
    // `checkInOf`, `withCheckIn`, `listedTriggers` (replayed by
    // `AgentSettingsTest`).

    private fun presetCron(id: String?): String? = Assistant.SCHEDULES.firstOrNull { it.id == id }?.cron

    private fun isCheckIn(trigger: AgentTrigger): Boolean =
        trigger.whenPart is TriggerWhen.Schedule && !trigger.preset.isNullOrEmpty()

    /** The Check in row's value (`checkInCases`): the preset trigger's id,
     *  `off` when there is none or it is paused. */
    fun checkInOf(triggers: List<AgentTrigger>): String {
        val trigger = triggers.firstOrNull(::isCheckIn) ?: return "off"
        if (!trigger.enabled || presetCron(trigger.preset) == null) return "off"
        return trigger.preset!!
    }

    /** The triggers after a Check in pick (`withCheckInCases`): the preset
     *  trigger replaced IN FRONT (keeping its id and stored zone; a new one
     *  takes [tz]) or removed for `off`; the others unchanged, in order. */
    fun withCheckIn(triggers: List<AgentTrigger>, id: String, tz: String?): List<AgentTrigger> {
        val current = triggers.firstOrNull(::isCheckIn)
        val rest = if (current == null) triggers else triggers.filter { it !== current }
        val cron = presetCron(id) ?: return rest
        val zone = if (current != null) (current.whenPart as TriggerWhen.Schedule).tz else tz
        val next = AgentTrigger(
            id = current?.id,
            enabled = true,
            whenPart = TriggerWhen.Schedule(cron, zone?.takeIf { it.isNotEmpty() }),
            preset = id,
        )
        return listOf(next) + rest
    }

    /** The rows under Check in (`listedCases`): every trigger without `preset`. */
    fun listedTriggers(triggers: List<AgentTrigger>): List<AgentTrigger> =
        triggers.filter { it.preset.isNullOrEmpty() }

    /** #EXP-2997 (`listRow`): what starts an agent, on its row in the list. */
    object ListRow {
        const val NONE = "No triggers"
        const val PAUSED = "Triggers paused"
        const val MORE = "+{count}"
        const val TEST_ID_TRIGGER = "agent-row-trigger"
        const val TEST_ID_MORE = "agent-row-more"
        const val TEST_ID_DEVICE = "agent-row-device"

        fun more(count: Int): String = MORE.replace("{count}", count.toString())
    }

    data class ListedTriggers(val text: String, val more: Int)

    /** `listRow.cases`: the first enabled trigger's summary and how many more
     *  are enabled (web `listTriggers`). */
    fun listTriggers(triggers: List<AgentTrigger>): ListedTriggers {
        val enabled = triggers.filter { it.enabled }
        val first = enabled.firstOrNull()
            ?: return ListedTriggers(if (triggers.isEmpty()) ListRow.NONE else ListRow.PAUSED, 0)
        return ListedTriggers(triggerSummary(first), enabled.size - 1)
    }

    const val TEST_ID_LIST = "agents-settings-list"
    const val TEST_ID_PAGE = "agent-settings-page"

    /** The trigger fields [triggerSummary] reads (a stored agent trigger or
     *  the fixture's case). */
    data class TriggerLike(
        val kind: String,
        val enabled: Boolean? = null,
        /** schedule: the 5-field cron and its IANA zone. */
        val cron: String? = null,
        val tz: String? = null,
        /** event: the events row name it listens on; webhook: the hook. */
        val name: String? = null,
        /** #EXP-1850 record: the record kind and the op it listens on. */
        val record: String? = null,
        val op: String? = null,
        /** #EXP-1850: an app binding the trigger runs instead of a wake. */
        val run: JsonObject? = null,
    )

    /** A stored agent trigger as the schedule rules read it. */
    fun triggerLike(trigger: AgentTrigger): TriggerLike = when (val part = trigger.whenPart) {
        is TriggerWhen.Schedule -> TriggerLike(
            kind = "schedule",
            enabled = trigger.enabled,
            cron = part.cron,
            tz = part.tz,
            run = trigger.run,
        )
        is TriggerWhen.Event -> TriggerLike(kind = "event", enabled = trigger.enabled, name = part.name, run = trigger.run)
        is TriggerWhen.Record -> TriggerLike(
            kind = "record",
            enabled = trigger.enabled,
            record = part.record,
            op = part.op,
            run = trigger.run,
        )
        is TriggerWhen.Webhook -> TriggerLike(kind = "webhook", enabled = trigger.enabled, name = part.name, run = trigger.run)
    }

    private fun run(run: JsonObject?): DcTriggerRun? {
        run ?: return null
        fun JsonObject.text(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
        val records = run["records"] as? JsonObject
        return DcTriggerRun(
            agent = run.text("agent"),
            records = records != null,
            recordsOp = records?.text("op"),
            recordsKind = records?.text("kind"),
            action = run.text("action"),
            upstream = run.text("upstream"),
            tool = run.text("tool"),
        )
    }

    private fun dc(trigger: AgentTrigger): DcAgentTrigger = when (val part = trigger.whenPart) {
        is TriggerWhen.Schedule -> DcAgentTrigger(trigger.id, trigger.enabled, DcTriggerKind.SCHEDULE, part.cron, part.tz, null, null, null, trigger.preset, run(trigger.run))
        is TriggerWhen.Event -> DcAgentTrigger(trigger.id, trigger.enabled, DcTriggerKind.EVENT, null, null, part.name, null, null, trigger.preset, run(trigger.run))
        is TriggerWhen.Record -> DcAgentTrigger(trigger.id, trigger.enabled, DcTriggerKind.RECORD, null, null, null, part.record, part.op, trigger.preset, run(trigger.run))
        is TriggerWhen.Webhook -> DcAgentTrigger(trigger.id, trigger.enabled, DcTriggerKind.WEBHOOK, null, null, part.name, null, null, trigger.preset, run(trigger.run))
    }

    /** One Triggers row's sentence and second line in one crossing (the
     *  Rust core: `summaryCases`, `detailCases`). */
    fun triggerText(trigger: AgentTrigger): DcTriggerText = Memo.triggerText.get(trigger) { agentTriggerTexts(listOf(dc(it))).single() }

    /** One Triggers row's text (`summaryCases`). */
    fun triggerSummary(trigger: AgentTrigger): String = triggerText(trigger).summary

    /** #EXP-1850 (`detailCases`): what a `run` trigger runs; null for a wake. */
    fun triggerDetail(trigger: AgentTrigger): String? = triggerText(trigger).detail

    data class Form(val name: String, val deviceId: String?, val instructions: String)

    data class FormError(val field: String, val message: String)

    /** Field errors in field order; empty = valid. */
    fun validateAgentForm(form: Form): List<FormError> {
        val errors = mutableListOf<FormError>()
        val name = form.name.trim()
        if (name.isEmpty()) {
            errors.add(FormError(FIELD_IDENTITY, Copy.ERROR_NAME_REQUIRED))
        } else if (name.codePointCount(0, name.length) > DomainContract.sessionsSendAgentNameMax) {
            errors.add(FormError(FIELD_IDENTITY, Copy.ERROR_NAME_TOO_LONG))
        }
        if (form.deviceId.isNullOrEmpty()) errors.add(FormError(FIELD_DEVICE, Copy.ERROR_DEVICE_REQUIRED))
        if (form.instructions.toByteArray(Charsets.UTF_8).size > DomainContract.sessionsSendAgentInstructionsMaxBytes) {
            errors.add(FormError(FIELD_INSTRUCTIONS, Copy.ERROR_INSTRUCTIONS_TOO_LONG))
        }
        return errors
    }

    /** One login the Account row may read ([agentAccountValue]'s input). */
    data class AccountValueOption(val id: String, val agent: String, val email: String, val isLastUsed: Boolean)

    /**
     * EXP-1306: what the Account row reads — the picked login's agent mark +
     * its email, the composer chip's value: the option whose id == the pinned
     * [account] (and whose agent == [cli] when set), else [cli]'s first, else
     * the last used one, else the first; null = no login reported (the row
     * reads [Copy.ACCOUNT_LAST_USED]). Replays `accountValueCases`.
     */
    fun agentAccountValue(options: List<AccountValueOption>, account: String?, cli: String?): AccountValueOption? {
        val pin = account?.takeIf { it.isNotEmpty() }
        val agent = cli?.takeIf { it.isNotEmpty() }
        return pin?.let { pinned -> options.firstOrNull { it.id == pinned && (agent == null || it.agent == agent) } }
            ?: agent?.let { picked -> options.firstOrNull { it.agent == picked } }
            ?: options.firstOrNull { it.isLastUsed }
            ?: options.firstOrNull()
    }

    /** #EXP-1383: a synced agent row as [issueActor] / [assigneeOptions] read it. */
    data class AgentRowLike(
        val id: String,
        val name: String,
        val icon: String?,
        val color: String?,
        val sortOrder: Double = 0.0,
    )

    /** #EXP-1383: who an issue event / comment / issue creation reads as. */
    sealed interface IssueActor {
        data class Agent(val id: String, val name: String, val icon: String?, val color: String?) : IssueActor
        data class User(val id: String) : IssueActor
    }

    /**
     * #EXP-1383 (`actor.actorCases`): a synced agent first, else the member,
     * else null (the server / a widget reporter). An unsynced agent falls back
     * to the member.
     */
    fun issueActor(actorAgentId: String?, actorUserId: String?, agents: List<AgentRowLike>): IssueActor? {
        val agent = actorAgentId?.takeIf { it.isNotEmpty() }?.let { id -> agents.firstOrNull { it.id == id } }
        if (agent != null) return IssueActor.Agent(agent.id, agent.name, agent.icon, agent.color)
        if (!actorUserId.isNullOrEmpty()) return IssueActor.User(actorUserId)
        return null
    }

    /** #EXP-1383: the assignee option id prefixes (`assignee.optionCases`). */
    const val ASSIGNEE_UNASSIGNED = "unassigned"
    const val ASSIGNEE_USER_PREFIX = "user:"
    const val ASSIGNEE_AGENT_PREFIX = "agent:"

    /** #EXP-1383: `assignee.copy.unassigned`. */
    const val ASSIGNEE_UNASSIGNED_LABEL = "Unassigned"

    /** The team's agents in assignee-picker order: sortOrder, then name, then id. */
    fun <T> sortedAssigneeAgents(agents: List<T>, row: (T) -> AgentRowLike): List<T> =
        agents.sortedWith(
            compareBy<T> { row(it).sortOrder }
                .thenComparator { a, b -> compareNames(row(a).name, row(b).name) }
                .thenBy { row(it).id },
        )

    /** `localeCompare`-like: case-insensitive first, then exact. */
    private fun compareNames(a: String, b: String): Int {
        val folded = a.compareTo(b, ignoreCase = true)
        return if (folded != 0) folded else a.compareTo(b)
    }

    /**
     * #EXP-1383: the assignee picker's option ids ×4: unassigned, the members
     * in the given order, then the team's agents by sortOrder then name.
     */
    fun assigneeOptions(memberIds: List<String>, agents: List<AgentRowLike>): List<String> =
        listOf(ASSIGNEE_UNASSIGNED) +
            memberIds.map { "$ASSIGNEE_USER_PREFIX$it" } +
            sortedAssigneeAgents(agents) { it }.map { "$ASSIGNEE_AGENT_PREFIX${it.id}" }

    /**
     * #EXP-1383: an issue's assignee = ONE of two exclusive columns. Every
     * write sends BOTH, the cleared one as an explicit null: an agent wins and
     * clears the person.
     */
    data class Assignee(val userId: String?, val agentId: String?) {
        val isEmpty: Boolean get() = userId.isNullOrEmpty() && agentId.isNullOrEmpty()

        /** The two-column write. */
        fun write(): Assignee = if (!agentId.isNullOrEmpty()) Assignee(null, agentId) else Assignee(userId?.takeIf { it.isNotEmpty() }, null)

        companion object {
            val NONE = Assignee(null, null)
        }
    }

    /**
     * #EXP-1383: a solo team hides its assignee control only while it has no
     * agents (an agent is someone to assign to); a set agent assignee keeps it.
     */
    fun hidesAssigneeControl(memberCount: Int, agentCount: Int, assigneeAgentId: String? = null): Boolean =
        memberCount == 1 && agentCount == 0 && assigneeAgentId.isNullOrEmpty()

    // S-3 (owner 2026-10-28): THE ASSISTANT (`assistant` in the fixture;
    // contract `agentRole`), the mirror of TS `ASSISTANT*`,
    // `assistantScheduleOf`, `visibleAgent`, `orderedAgents`; replayed by
    // `AgentSettingsTest` (`scheduleCases`, `visibleCases`, `orderCases`).
    /** A Runs on candidate as [runsOnDeviceIds] reads it. */
    data class RunsOnDevice(val deviceId: String, val kind: String?)

    /**
     * NEW-99 (`assistant.runsOnCases`, TS `runsOnDeviceIds`): the Runs on
     * device picker's devices, in the given order. An Assistant's device is
     * the member's voice device, so it lists desktops only (a bound
     * non-desktop stays, naming itself); a team agent keeps every device.
     */
    fun runsOnDeviceIds(devices: List<RunsOnDevice>, boundId: String?, assistant: Boolean): List<String> =
        devices.filter { !assistant || it.kind == "desktop" || it.deviceId == boundId }.map { it.deviceId }

    /** A Runs on picker row (`runsOnRowCases`): [description] = the secondary
     *  line (devices-list `copy.offline` while offline), [disabled] its state. */
    data class RunsOnRow(val id: String, val description: String?, val disabled: Boolean)

    /**
     * THE Runs on rows ×4 (`runsOnRowCases`, TS `runsOnRows`, web
     * `deviceRows`): the devices of [runsOnDeviceIds], online ones pickable,
     * an offline one listed with `Offline` and disabled unless bound; a bound
     * id no device matches leads by its raw id. [online] is per device id.
     */
    fun runsOnRows(devices: List<RunsOnDevice>, online: (String) -> Boolean, boundId: String?, assistant: Boolean): List<RunsOnRow> {
        val kept = runsOnDeviceIds(devices, boundId, assistant).toSet()
        val rows = devices.filter { it.deviceId in kept }.map {
            val up = online(it.deviceId)
            RunsOnRow(it.deviceId, if (up) null else DevicesList.Copy.OFFLINE, !up && it.deviceId != boundId)
        }
        val unmatched = boundId?.takeIf { id -> id.isNotEmpty() && devices.none { it.deviceId == id } }
        return if (unmatched != null) listOf(RunsOnRow(unmatched, null, false)) + rows else rows
    }

    /**
     * #EXP-1793 (agent-settings.json `mcpRow`): the agent page's MCP servers
     * row, right under Skills (the Assistant: after Skills, the last row of
     * Runs on); THE composer's MCP servers multi picker; owners edit
     * (`agents.update {mcpServerIds}`), members read. Shown while the team
     * has a server or the agent already names one.
     */
    object McpRow {
        const val ID = "mcp-servers"
        const val LABEL = "MCP servers"
        const val AFTER = "skills"
        const val NONE = "None"
        const val MAX = 20
        const val TEST_ID = "agent-settings-mcp-servers"

        fun visible(teamServerCount: Int, agentServerCount: Int): Boolean = teamServerCount > 0 || agentServerCount > 0
    }

    /**
     * #EXP-1717 (agent-settings.json `coordinator`): THE team Coordinator, a
     * ROLE on one team agent (`agents.role = coordinator`, at most one per
     * team). Owners pick it in Team settings › Agents (ONE settings Picker
     * row above the agents list; members read it); `agents.setCoordinator`.
     */
    object Coordinator {
        const val ROLE: String = DomainContract.agentRoleCoordinator
        /** The option id of "no coordinator". */
        const val NONE = "none"
        const val LABEL = "Coordinator"
        const val NONE_LABEL = "None"
        const val REFUSED_OWNER = "Only the team's owners set its coordinator"
        const val REFUSED_AGENT = "Only a team agent of this team can be its coordinator"
        const val TEST_ID_ROW = "settings-agents-coordinator"

        data class OptionLike(val id: String, val name: String, val role: String?, val sortOrder: Double)

        fun isCoordinator(role: String?): Boolean = role == ROLE

        /** `optionCases`: null (= [NONE]) first, then the team agents (never
         *  an Assistant) by sortOrder, then name. */
        fun <T> coordinatorOptions(agents: List<T>, row: (T) -> OptionLike): List<T?> =
            listOf<T?>(null) + agents
                .filter { !Assistant.isAssistant(row(it).role) }
                .sortedWith(
                    compareBy<T> { row(it).sortOrder }
                        .thenComparator { a, b -> compareNames(row(a).name, row(b).name) },
                )

        /** `valueCases`: the team's coordinator id, or null. */
        fun <T> coordinatorOf(agents: List<T>, teamId: String, id: (T) -> String, team: (T) -> String, role: (T) -> String?): String? =
            agents.firstOrNull { team(it) == teamId && isCoordinator(role(it)) }?.let(id)
    }

    /**
     * #EXP-1735 (agent-settings.json `lead`): THE team's lead Assistant, one
     * member's Assistant every member's Assistant reports to. Owners pick it
     * in Team settings › Agents (ONE settings Picker row where the
     * Coordinator row was; members read it); `agents.setLeadAssistant`.
     */
    object Lead {
        /** The option id of "no lead Assistant". */
        const val NONE = "none"
        const val LABEL = "Lead Assistant"
        const val NONE_LABEL = "None"
        const val REFUSED_OWNER = "Only the team's owners set its lead Assistant"
        const val REFUSED_MEMBER = "Only a member of this team can lead it"
        const val NO_ASSISTANT = "That member has no device to run an Assistant on yet"
        const val TEST_ID_ROW = "settings-agents-lead"

        data class MemberLike(val userId: String, val name: String)

        /** `optionCases`: null (= [NONE]) first, then the team's members by
         *  display name, then id. */
        fun <T> leadOptions(members: List<T>, member: (T) -> MemberLike): List<T?> =
            listOf<T?>(null) + members.sortedWith(
                Comparator<T> { a, b -> compareNames(member(a).name, member(b).name) }
                    .thenBy { member(it).userId },
            )
    }

    /**
     * #EXP-2593 (`rotationAccounts`): the team's rotation accounts row, the
     * logins its runs may be moved onto by the device's account rotation
     * (empty = any login).
     */
    object RotationAccounts {
        const val LABEL = "Rotation accounts"
        const val ANY = "Any login"
        const val REFUSED_OWNER = "Only the team's owners set its rotation accounts"
        const val TEST_ID_ROW = "settings-agents-rotation-accounts"
        const val MAX = 20

        /** `valueCases`: [ANY] when empty, else the picker summary. */
        fun value(names: List<String>): String = when (names.size) {
            0 -> ANY
            1, 2 -> names.joinToString(", ")
            else -> "${names[0]}, ${names[1]} +${names.size - 2}"
        }

        /** `optionCases`: the reported names deduped case-insensitively
         *  (first spelling wins) and sorted, then every picked name no
         *  device reports any more. */
        fun options(reported: List<String>, picked: List<String>): List<String> {
            val seen = HashSet<String>()
            fun take(names: List<String>) = names.map { it.trim() }.filter { it.isNotEmpty() && seen.add(it.lowercase()) }
            val own = take(reported).sortedWith(Comparator { a, b ->
                val folded = a.lowercase().compareTo(b.lowercase())
                if (folded != 0) folded else a.compareTo(b)
            })
            return own + take(picked)
        }
    }

    object Assistant {
        const val ROLE = "assistant"
        const val TITLE = "Assistant"
        const val NAME = "Assistant"
        const val RUNS_ON = "Runs on"
        const val CHECK_IN = "Check in"
        const val VOICE = "Voice"
        const val NO_DEVICE = "Connect a desktop to set up your Assistant"
        const val DELETE_REFUSED = "The Assistant can't be deleted"
        const val SCHEDULE_REFUSED = "The Assistant checks in on a schedule only"
        /** #EXP-1439: `agents.update` refuses an Assistant's instructions. */
        const val PROMPT_FIXED = "The Assistant's prompt is built in"
        const val DEFAULT_SCHEDULE = "1h"
        /** No Instructions (#EXP-1439: the prompt is built in), no Delete. */
        val SECTIONS = listOf("identity", "runs-on", "check-in", "voice")

        data class Schedule(val id: String, val label: String, val cron: String?)

        val SCHEDULES = listOf(
            Schedule("off", "Off", null),
            Schedule("15m", "Every 15 minutes", "*/15 * * * *"),
            Schedule("30m", "Every 30 minutes", "*/30 * * * *"),
            Schedule("1h", "Every hour", "0 * * * *"),
            Schedule("daily", "Every day", "0 9 * * *"),
        )

        /** The Model row's value (`modelValueCases`): the pinned model, else
         *  the contract default for the login's CLI (never `Last used`). */
        fun modelValue(model: String?, cli: String?): String = when {
            !model.isNullOrBlank() -> model
            cli == "codex" -> DomainContract.deviceAgentDefaultsCodexModel
            else -> DomainContract.deviceAgentDefaultsModel
        }

        /** The preset stored triggers stand for; null = not an Assistant's
         *  (an event, a custom cron, more than one). */
        fun scheduleOf(triggers: List<TriggerLike>): String? {
            if (triggers.isEmpty()) return "off"
            if (triggers.size > 1) return null
            val trigger = triggers.single()
            if (trigger.kind != "schedule") return null
            val preset = SCHEDULES.firstOrNull { it.cron != null && it.cron == trigger.cron } ?: return null
            return if (trigger.enabled == false) "off" else preset.id
        }

        /** [scheduleOf] over the parsed stored triggers. */
        fun scheduleOfStored(triggers: List<AgentTrigger>): String? = scheduleOf(
            triggers.map { trigger ->
                when (val part = trigger.whenPart) {
                    is TriggerWhen.Schedule -> TriggerLike("schedule", trigger.enabled, part.cron, part.tz)
                    is TriggerWhen.Event -> TriggerLike("event", trigger.enabled, name = part.name)
                    is TriggerWhen.Record -> TriggerLike("record", trigger.enabled, record = part.record, op = part.op)
                    is TriggerWhen.Webhook -> TriggerLike("webhook", trigger.enabled, name = part.name)
                }
            },
        )

        /** The triggers a preset saves as (`off` = none), tagged as the
         *  Check in (#EXP-1846). */
        fun scheduleTriggers(id: String, tz: String? = null): List<AgentTrigger> {
            val cron = SCHEDULES.firstOrNull { it.id == id }?.cron ?: return emptyList()
            return listOf(
                AgentTrigger(id = null, enabled = true, whenPart = TriggerWhen.Schedule(cron, tz?.takeIf { it.isNotEmpty() }), preset = id),
            )
        }

        fun isAssistant(role: String?): Boolean = role == ROLE

        /** Another member's Assistant is never listed (settings, composer, chats). */
        fun visibleAgent(role: String?, ownerId: String?, me: String?): Boolean =
            role != ROLE || ownerId == me

        data class OrderLike(val role: String?, val ownerId: String?, val name: String, val sortOrder: Int)

        /** The agents a member sees, in order: their Assistant first, then the
         *  team agents by sortOrder, then name. */
        fun <T> orderedAgents(agents: List<T>, me: String?, row: (T) -> OrderLike): List<T> =
            agents.filter { row(it).let { r -> visibleAgent(r.role, r.ownerId, me) } }
                .sortedWith(
                    compareBy<T> { if (isAssistant(row(it).role)) 0 else 1 }
                        .thenBy { row(it).sortOrder }
                        .thenComparator { a, b -> compareNames(row(a).name, row(b).name) },
                )

        data class TeamAgentLike(val teamId: String, val role: String?, val ownerId: String?)

        /** #EXP-1714 (`teamAgentsCases`): the agents a team lists = its own rows
         *  (input order) + the viewer's global Assistant (its team is none of the
         *  synced `teamIds`, i.e. their personal team) while the team holds no
         *  Assistant row of theirs. */
        fun <T> agentsInTeam(agents: List<T>, teamId: String, teamIds: Collection<String>, me: String?, row: (T) -> TeamAgentLike): List<T> {
            val own = agents.filter { row(it).teamId == teamId }
            if (own.any { row(it).let { r -> isAssistant(r.role) && r.ownerId == me } }) return own
            val global = agents.firstOrNull { row(it).let { r -> isAssistant(r.role) && r.ownerId == me && r.teamId !in teamIds } }
            return if (global != null) listOf(global) + own else own
        }

        /** #EXP-1988 (`teamPicks.pickAgentCases`, TS `assistantPickAgent`):
         *  the agent a team section of the Assistant's page edits = the
         *  viewer's Assistant [agentsInTeam] lists in [teamId] (switch off:
         *  that team's own; on: the global one), else the page's. */
        fun <T> pickAgent(
            agents: List<T>,
            teamId: String,
            teamIds: Collection<String>,
            me: String?,
            pageAgentId: String?,
            id: (T) -> String,
            row: (T) -> TeamAgentLike,
        ): String? = agentsInTeam(agents, teamId, teamIds, me, row)
            .firstOrNull { row(it).let { r -> isAssistant(r.role) && r.ownerId == me } }
            ?.let(id) ?: pageAgentId

        /** #EXP-1988 (`teamPickCases`, TS `teamPick`): the picks for [teamId]
         *  in a flat list = the listed ids whose row is that team's, pick order. */
        fun teamPick(ids: List<String>, rowTeams: Map<String, String>, teamId: String): List<String> =
            ids.distinct().filter { rowTeams[it] == teamId }

        /** #EXP-2079 (`chatTeams.cases`, TS `assistantChatTeams`): the teams
         *  the lists of a chat read (`#` refs, `@` members, the MCP pick,
         *  prompts, Link / New issue): the own team while it is synced, else
         *  the turn's teams (the Teams pick ∩ the synced teams, else all of
         *  them), in the synced order ([syncedTeamIds] is given in the
         *  cross-team order). Uploads and sends keep the own team. */
        fun chatTeams(ownTeamId: String?, syncedTeamIds: List<String>, pickedTeamIds: Collection<String>?): List<String> {
            if (!ownTeamId.isNullOrEmpty() && ownTeamId in syncedTeamIds) return listOf(ownTeamId)
            if (syncedTeamIds.isEmpty()) return listOfNotNull(ownTeamId?.takeIf { it.isNotEmpty() })
            val picked = pickedTeamIds.orEmpty().toSet()
            val turn = syncedTeamIds.filter { it in picked }
            return turn.ifEmpty { syncedTeamIds }
        }

        /** #EXP-2095 (`chatTeams.memberCases`, TS `assistantChatMembers`): the
         *  `@` list's ONE order ×4: by the shown name (the name, else the
         *  email) lowercased, then the email lowercased, then the id. */
        fun <T> chatMembers(members: List<T>, id: (T) -> String, name: (T) -> String?, email: (T) -> String?): List<T> =
            members.sortedWith(
                compareBy<T>(
                    { (name(it)?.takeIf { shown -> shown.isNotEmpty() } ?: email(it).orEmpty()).lowercase() },
                    { email(it).orEmpty().lowercase() },
                    { id(it) },
                ),
            )

        /** #EXP-2079 (`chatTeams.deviceCases`, TS `assistantOwnDevices`): the
         *  device list of a session in a team the viewer does not sync, that
         *  they started (the Assistant's conversation) = their own machines,
         *  no team rule. */
        fun ownDevices(sessionTeamSynced: Boolean, starterIsViewer: Boolean): Boolean =
            !sessionTeamSynced && starterIsViewer

        /** #EXP-1714: a team-scoped session list also keeps the viewer's own
         *  sessions that sit in no synced team (their personal team). */
        fun inTeamOrPersonal(sessionTeamId: String, userId: String?, teamId: String, teamIds: Collection<String>, me: String?): Boolean =
            sessionTeamId == teamId || (me != null && userId == me && teamIds.isNotEmpty() && sessionTeamId !in teamIds)

        /** #EXP-1987: THE ASSISTANT'S CHAT IS THE MEMBER'S OWN: a chat whose
         *  team is none of the synced teams (their personal team after the
         *  move) and whose starter is the viewer gives the viewer a member's
         *  rights in it. No synced teams yet = not decided (false). */
        fun ownChat(chatTeamId: String?, starterId: String?, teamIds: Collection<String>, me: String?): Boolean =
            !me.isNullOrEmpty() && starterId == me && !chatTeamId.isNullOrEmpty() &&
                teamIds.isNotEmpty() && chatTeamId !in teamIds
    }

    /** #EXP-1990 (agent-settings.json `groupChat`): a session as
     *  [agentChatOf] reads it. */
    data class ChatSessionLike(val id: String, val parentId: String?, val agentId: String?, val userId: String?)

    /** #EXP-1990 (`groupChat.chatCases`, TS `agentChatOf`): THE chat of an
     *  agent for the viewer: its group chat ([groupChatId]) when that root is
     *  synced, none when it names a root the viewer does not sync; with no
     *  group chat the root with its [agentId] the viewer started (the
     *  Assistant; a team agent before the switch). */
    fun <T> agentChatOf(agentId: String, groupChatId: String?, sessions: List<T>, me: String?, row: (T) -> ChatSessionLike): T? {
        if (!groupChatId.isNullOrEmpty()) {
            return sessions.firstOrNull { row(it).let { s -> s.id == groupChatId && s.parentId == null } }
        }
        if (me.isNullOrEmpty()) return null
        return sessions.firstOrNull { row(it).let { s -> s.parentId == null && s.agentId == agentId && s.userId == me } }
    }
}

/** #EXP-1793 (`mcpValueCases`, TS `agentMcpServersValue`): the MCP servers
 *  row's value, the picked names (team list order) as the one picker summary
 *  (`None` / `a` / `a, b` / `a, b +N`). */
fun agentMcpServersValue(names: List<String>): String = when {
    names.isEmpty() -> AgentSettings.McpRow.NONE
    names.size <= 2 -> names.joinToString(", ")
    else -> "${names.take(2).joinToString(", ")} +${names.size - 2}"
}

/** #FEED-365 (agent-settings.json `repository`): a team agent's Repository
 *  row (runs-on, right after Model; the board form's BoardRepoField). */
object AgentRepository {
    const val LABEL = "Repository"
    const val NONE = "None"
    const val TEST_ID = "agent-repository"
}

/** #FEED-365 (`repository.valueCases`, TS `agentRepositoryValue`): the
 *  picked repository's `owner/name`, else `None` muted (unset or no longer
 *  the team's). */
data class AgentRepositoryValue(val label: String, val muted: Boolean)

fun agentRepositoryValue(repositoryId: String?, repositories: List<Pair<String, String>>): AgentRepositoryValue {
    val picked = if (repositoryId.isNullOrEmpty()) null else repositories.firstOrNull { it.first == repositoryId }
    return picked?.let { AgentRepositoryValue(it.second, false) } ?: AgentRepositoryValue(AgentRepository.NONE, true)
}

/**
 * #EXP-1847 (agent-settings.json `voice`, TS `AGENT_VOICE`): every agent's
 * own Voice section (Language, Voice, Transcript, Wake phrase), its copy, the
 * clip upload route and the limits; [agentVoiceOf] resolves the voice against
 * the member's voice settings.
 */
object AgentVoiceSection {
    const val ROW_LANGUAGE = "language"
    const val ROW_CLIP = "clip"
    const val ROW_TRANSCRIPT = "transcript"
    const val ROW_WAKE_PHRASE = "wake-phrase"
    /** #EXP-1859: a TEAM agent's page only (the Assistant's keeps the member Wake word row). */
    const val ROW_WAKE_WORD = "wake-word"
    val ROWS = listOf(ROW_LANGUAGE, ROW_CLIP, ROW_TRANSCRIPT, ROW_WAKE_PHRASE, ROW_WAKE_WORD)

    object Copy {
        const val LABEL = "Voice"
        const val LANGUAGE = "Language"
        const val CLIP = "Voice"
        const val CLIP_BUILT_IN = "Built-in"
        const val CLIP_UPLOAD = "Upload a voice clip"
        const val CLIP_REMOVE = "Remove clip"
        const val TRANSCRIPT = "Transcript"
        const val TRANSCRIPT_PLACEHOLDER = "What the clip says"
        const val WAKE_PHRASE = "Wake phrase"
        const val WAKE_PHRASE_PLACEHOLDER = "Hey {agent}"
        const val ERROR_CLIP_TYPE = "Voice clips must be WAV files"
        const val ERROR_CLIP_SIZE = "Voice clips must be 5 MB or smaller"
    }

    /** `clipUpload`: one multipart part `file`; DELETE clears the clip. */
    object ClipUpload {
        const val ROUTE = "/api/agents/{agentId}/voice-clip"
        val ACCEPT = listOf("audio/wav", "audio/x-wav", "audio/wave")
        const val MAX_BYTES = 5_242_880L
    }

    object Limits {
        const val TRANSCRIPT = 500
        const val WAKE_PHRASE = 64
        const val WAKE_PHRASE_MIN_LETTERS = 6
    }

    object TestIds {
        const val SECTION = "agent-voice"
        const val LANGUAGE = "agent-voice-language"
        const val CLIP = "agent-voice-clip"
        const val CLIP_REMOVE = "agent-voice-clip-remove"
        const val TRANSCRIPT = "agent-voice-transcript"
        const val WAKE_PHRASE = "agent-voice-wake-phrase"
        const val WAKE_WORD = "agent-voice-wake-word"
    }

    fun clipUploadPath(agentId: String): String = ClipUpload.ROUTE.replace("{agentId}", agentId)

    fun wakePhrasePlaceholder(agentName: String): String = Copy.WAKE_PHRASE_PLACEHOLDER.replace("{agent}", agentName)

    /**
     * The picked file's refusal before any upload (null = send it): larger
     * than `clipUpload.maxBytes`, or a declared type that is neither one of
     * `clipUpload.accept` nor generic while the name is no `.wav` (the
     * server sniffs the bytes: pickers often send no or a generic type).
     */
    fun clipRefusal(contentType: String?, filename: String?, sizeBytes: Long?): String? {
        if (sizeBytes != null && sizeBytes > ClipUpload.MAX_BYTES) return Copy.ERROR_CLIP_SIZE
        val type = contentType?.substringBefore(';')?.trim()?.lowercase().orEmpty()
        val generic = type.isEmpty() || type == "application/octet-stream"
        val wavName = filename?.lowercase()?.endsWith(".wav") == true
        if (!generic && type !in ClipUpload.ACCEPT && !wavName) return Copy.ERROR_CLIP_TYPE
        return null
    }

    /** The content type the upload declares: an accepted one as is, else `audio/wav`. */
    fun clipContentType(contentType: String?): String {
        val type = contentType?.substringBefore(';')?.trim()?.lowercase().orEmpty()
        return if (type in ClipUpload.ACCEPT) type else ClipUpload.ACCEPT.first()
    }
}

/** #EXP-1847: an agent's own voice (`agents.voice` jsonb; `{}` = the member's). */
data class AgentVoiceLike(
    val language: String? = null,
    val clipId: String? = null,
    val clipName: String? = null,
    val transcript: String? = null,
    val wakePhrase: String? = null,
) {
    companion object {
        val NONE = AgentVoiceLike()

        /** The synced jsonb TEXT (or an object); null / malformed = none. */
        fun parse(raw: String?): AgentVoiceLike {
            if (raw.isNullOrBlank()) return NONE
            val element = runCatching { kotlinx.serialization.json.Json.parseToJsonElement(raw) }.getOrNull()
            return of(element as? kotlinx.serialization.json.JsonObject ?: return NONE)
        }

        fun of(obj: kotlinx.serialization.json.JsonObject): AgentVoiceLike {
            fun text(key: String): String? =
                (obj[key] as? kotlinx.serialization.json.JsonPrimitive)?.takeIf { it.isString }?.content
            return AgentVoiceLike(
                language = text("language"),
                clipId = text("clipId"),
                clipName = text("clipName"),
                transcript = text("transcript"),
                wakePhrase = text("wakePhrase"),
            )
        }
    }
}

/** #EXP-1847: the member's voice settings the resolution falls back to (`voice.get`). */
data class MemberVoiceLike(
    val language: String,
    val voiceFile: String,
    val voiceTranscript: String,
    val wakePhrase: String,
)

/** The clip an agent speaks with: its uploaded attachment or the member's file path. */
sealed interface AgentVoiceClip {
    data class Attachment(val attachmentId: String) : AgentVoiceClip
    data class Path(val path: String) : AgentVoiceClip
}

data class ResolvedAgentVoice(
    val language: String,
    /** null = the built-in voice. */
    val clip: AgentVoiceClip?,
    val clipLabel: String,
    val transcript: String,
    val wakePhrase: String,
)

/** #EXP-1847 (`voiceOfCases`, TS `agentVoiceOf`): the voice an agent speaks
 *  with ([name] = the TS signature's; the placeholder reads it, not this). */
@Suppress("UNUSED_PARAMETER")
fun agentVoiceOf(role: String?, name: String, voice: AgentVoiceLike?, member: MemberVoiceLike): ResolvedAgentVoice {
    val own = voice ?: AgentVoiceLike.NONE
    val assistant = role == DomainContract.agentRoleAssistant
    val language = own.language?.takeIf { it.isNotEmpty() } ?: member.language
    val ownPhrase = own.wakePhrase?.takeIf { it.isNotBlank() }
    val wakePhrase = ownPhrase ?: if (assistant) member.wakePhrase else ""
    if (!own.clipId.isNullOrEmpty()) {
        return ResolvedAgentVoice(
            language = language,
            clip = AgentVoiceClip.Attachment(own.clipId),
            clipLabel = own.clipName?.takeIf { it.isNotEmpty() } ?: AgentVoiceSection.Copy.CLIP_BUILT_IN,
            transcript = own.transcript ?: "",
            wakePhrase = wakePhrase,
        )
    }
    if (assistant && member.voiceFile.isNotEmpty()) {
        val last = member.voiceFile.split('/', '\\').last()
        return ResolvedAgentVoice(
            language = language,
            clip = AgentVoiceClip.Path(member.voiceFile),
            clipLabel = last.ifEmpty { member.voiceFile },
            transcript = own.transcript ?: member.voiceTranscript,
            wakePhrase = wakePhrase,
        )
    }
    return ResolvedAgentVoice(language, null, AgentVoiceSection.Copy.CLIP_BUILT_IN, own.transcript ?: "", wakePhrase)
}

/**
 * #EXP-1859 (agent-settings.json `voice.wake`): wake phrases per agent. The
 * member's voice device listens for the voice agent, then the team agents of
 * `wakeAgentIds` that fit; a team agent's `wake-word` row reads [row] and
 * flips through [toggle]. #EXP-2493: the rule (phrase folding, clashes, the
 * cap) runs in the Rust core.
 */
object AgentWake {
    object Copy {
        const val WAKE_WORD = "Wake word"
    }

    data class AgentLike(val id: String, val role: String?, val name: String, val voice: AgentVoiceLike?)

    data class SettingsLike(
        val voiceDeviceId: String?,
        /** The voice agent (the member's Assistant). */
        val agentId: String?,
        val wakeWord: Boolean,
        val wakeAgentIds: List<String>,
        val member: MemberVoiceLike,
    )

    data class Input(val settings: SettingsLike, val agents: List<AgentLike>)

    data class Listener(val agentId: String, val phrase: String, val language: String)

    /** [listening] = the agent's phrase is one the device listens for now. */
    data class Row(val on: Boolean, val error: String?, val listening: Boolean = false)

    data class Toggle(val wakeWord: Boolean, val wakeAgentIds: List<String>, val error: String?)

    private fun AgentVoiceLike?.dc(): DcAgentVoice =
        this?.let { DcAgentVoice(it.language, it.clipId, it.clipName, it.transcript, it.wakePhrase) } ?: DcAgentVoice(null, null, null, null, null)

    private fun MemberVoiceLike.dc(): DcMemberVoice = DcMemberVoice(language, voiceFile, voiceTranscript, wakePhrase)

    private fun Input.dc(): DcWakeInput = DcWakeInput(
        settings.voiceDeviceId,
        settings.agentId,
        settings.wakeWord,
        settings.wakeAgentIds,
        settings.member.dc(),
        agents.map { DcWakeAgent(it.id, it.role, it.name, it.voice.dc()) },
    )

    /** `listenersCases`: who the voice device listens for, in order. */
    fun listeners(input: Input): List<Listener> =
        Memo.listeners.get(input.dc()) { dc -> agentWakeListeners(dc).map { Listener(it.agentId, it.phrase, it.language) } }

    /** `rowCases`: a team agent's Wake word row (on, why it does not listen)
     *  and whether it listens, in one crossing. */
    fun row(input: Input, agentId: String): Row =
        Memo.wakeRow.get(input.dc() to agentId) { (dc, id) -> agentWakeRow(dc, id).let { Row(it.on, it.error, it.listening) } }

    /** `toggleCases`: a flip; refused = unchanged with the copy, not a team
     *  agent = unchanged with no copy (the server's NOT_FOUND). */
    fun toggle(input: Input, agentId: String, on: Boolean): Toggle =
        agentWakeToggle(input.dc(), agentId, on).let { Toggle(it.wakeWord, it.wakeAgentIds, it.error) }

}
