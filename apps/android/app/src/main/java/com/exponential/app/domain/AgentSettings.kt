package com.exponential.app.domain

import at.exponential.domain.ffi.DcAccountOption
import at.exponential.domain.ffi.DcAgentRef
import at.exponential.domain.ffi.DcAgentTrigger
import at.exponential.domain.ffi.DcAgentVoice
import at.exponential.domain.ffi.DcMemberRef
import at.exponential.domain.ffi.DcMemberVoice
import at.exponential.domain.ffi.DcRunsOnDevice
import at.exponential.domain.ffi.DcTriggerKind
import at.exponential.domain.ffi.DcTriggerRun
import at.exponential.domain.ffi.DcTriggerText
import at.exponential.domain.ffi.DcVoiceClip
import at.exponential.domain.ffi.DcWakeAgent
import at.exponential.domain.ffi.DcWakeInput
import at.exponential.domain.ffi.agentAccountValue as dcAgentAccountValue
import at.exponential.domain.ffi.agentAssigneeOrder
import at.exponential.domain.ffi.agentChatMemberOrder
import at.exponential.domain.ffi.agentChatTeams
import at.exponential.domain.ffi.agentCheckIn
import at.exponential.domain.ffi.agentInTeam
import at.exponential.domain.ffi.agentLeadOrder
import at.exponential.domain.ffi.agentMcpServersValue as dcAgentMcpServersValue
import at.exponential.domain.ffi.agentModelValue
import at.exponential.domain.ffi.agentOrdered
import at.exponential.domain.ffi.agentPick
import at.exponential.domain.ffi.agentRunsOnRows
import at.exponential.domain.ffi.agentSettingsSpec
import at.exponential.domain.ffi.agentTriggerTexts
import at.exponential.domain.ffi.agentValidateForm
import at.exponential.domain.ffi.agentVoiceOf as dcAgentVoiceOf
import at.exponential.domain.ffi.agentWakeListeners
import at.exponential.domain.ffi.agentWakeRow
import at.exponential.domain.ffi.agentWakeToggle
import at.exponential.domain.ffi.agentWithCheckIn
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** agent-settings.json minus its cases, read once (#EXP-2493). */
private val spec by lazy { agentSettingsSpec() }

/** The last answers per export (#EXP-2493): a recomposition over equal rows
 *  does not cross JNA again. */
private object Memo {
    val triggerText = DomainMemo<AgentTrigger, DcTriggerText>()
    val checkIn = DomainMemo<List<AgentTrigger>, at.exponential.domain.ffi.DcCheckIn>()
    val form = DomainMemo<AgentSettings.Form, List<AgentSettings.FormError>>()
    val account = DomainMemo<Triple<List<DcAccountOption>, String?, String?>, UInt?>()
    val runsOn = DomainMemo<Triple<List<DcRunsOnDevice>, String?, Boolean>, List<AgentSettings.RunsOnRow>>()
    val model = DomainMemo<Pair<String?, String?>, String>()
    val mcp = DomainMemo<List<String>, String>()
    val ordered = DomainMemo<Pair<List<DcAgentRef>, String?>, List<UInt>>()
    val inTeam = DomainMemo<List<Any?>, List<UInt>>()
    val pick = DomainMemo<List<Any?>, String?>()
    val assignee = DomainMemo<List<DcAgentRef>, List<UInt>>()
    val lead = DomainMemo<List<DcMemberRef>, List<UInt>>()
    val members = DomainMemo<List<DcMemberRef>, List<UInt>>()
    val chatTeams = DomainMemo<Triple<String?, List<String>, List<String>?>, List<String>>()
    val voice = DomainMemo<List<Any?>, ResolvedAgentVoice>()
    val listeners = DomainMemo<DcWakeInput, List<AgentWake.Listener>>()
    val wakeRow = DomainMemo<Pair<DcWakeInput, String>, AgentWake.Row>()
}

/**
 * EXP-1291: Team settings → Agents and the Assistant (fixtures/agent-settings.json).
 * #EXP-2493 (P5a of #EXP-2408): a thin wrapper over the Rust domain core
 * (`domain-ffi`'s `agent_*`, which replay the fixture); this file maps the
 * app's types to the binding's `Dc…` records and back. Lists of rows cross
 * as small records and orders come back as indices into the caller's list.
 * What stays here: one-line predicates a row filter calls per row
 * ([Assistant.visibleAgent], [issueActor], [McpRow.visible]: a crossing
 * would cost more than the rule), copy no fixture holds, and [agentChatOf]
 * (a scan over every synced session: the session tree moves in P6).
 */
object AgentSettings {

    /** NEW-2: the Events band under the agents list (web `AgentEventsBand`). */
    const val EVENTS_CAP = 50
    const val EVENTS_TITLE = "Events"
    const val NO_EVENTS = "No events yet"

    /** Who emitted an event, as its row's caption (web `eventEmitterLabel`). */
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
    const val FIELD_INSTRUCTIONS = "instructions"
    const val FIELD_DELETE = "delete"

    val FIELDS: List<Field> by lazy { spec.fields.map { Field(it.key, it.label, it.control, it.required, it.ownerOnly) } }

    object Copy {
        val TITLE: String get() = spec.copy.title
        val NEW_AGENT: String get() = spec.copy.newAgent
        /** NEW-40: the list's empty state (web `AgentsListBand`, no fixture key). */
        const val NO_AGENTS = "No agents yet"
        val NAME_PLACEHOLDER: String get() = spec.copy.namePlaceholder
        val INSTRUCTIONS_PLACEHOLDER: String get() = spec.copy.instructionsPlaceholder
        val ADD_TRIGGER: String get() = spec.copy.addTrigger
        val DELETE_CONFIRM: String get() = spec.copy.deleteConfirm
        /** Event summaries by contract `eventBuiltinNames`, fixture order. */
        val EVENTS: Map<String, String> by lazy { spec.copy.eventNames.zip(spec.copy.eventTexts).toMap() }
        val ACCOUNT_LAST_USED: String get() = spec.copy.accountLastUsed
        val TRIGGERS: String get() = spec.copy.triggers
        val RUNS_ON: String get() = spec.copy.runsOn
        val CHECK_IN: String get() = spec.copy.checkIn
    }

    const val TEST_ID_LIST = "agents-settings-list"
    const val TEST_ID_PAGE = "agent-settings-page"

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

    /** One Triggers row's sentence and second line in one crossing. */
    fun triggerText(trigger: AgentTrigger): DcTriggerText = Memo.triggerText.get(trigger) { agentTriggerTexts(listOf(dc(it))).single() }

    /** One Triggers row's text (`summaryCases`). */
    fun triggerSummary(trigger: AgentTrigger): String = triggerText(trigger).summary

    /** #EXP-1850 (`detailCases`): what a `run` trigger runs; null for a wake. */
    fun triggerDetail(trigger: AgentTrigger): String? = triggerText(trigger).detail

    /** The Check in row's value (`checkInCases`): the preset trigger's id, `off`. */
    fun checkInOf(triggers: List<AgentTrigger>): String = checkIn(triggers).first

    /** The Check in row's value and the rows under it, in one crossing. */
    fun checkIn(triggers: List<AgentTrigger>): Pair<String, List<AgentTrigger>> {
        val checkIn = Memo.checkIn.get(triggers) { agentCheckIn(it.map(::dc)) }
        return checkIn.value to checkIn.listed.map { triggers[it.toInt()] }
    }

    /** The triggers after a Check in pick (`withCheckInCases`): the preset
     *  trigger IN FRONT (keeping its id and stored zone) or none for `off`;
     *  every other trigger kept as stored, in order. */
    fun withCheckIn(triggers: List<AgentTrigger>, id: String, tz: String?): List<AgentTrigger> {
        val edit = agentWithCheckIn(triggers.map(::dc), id, tz)
        val front = edit.front?.let { AgentTrigger(it.id, it.enabled, TriggerWhen.Schedule(it.cron.orEmpty(), it.tz), it.preset) }
        return listOfNotNull(front) + edit.kept.map { triggers[it.toInt()] }
    }

    /** The rows under Check in (`listedCases`): every trigger without `preset`. */
    fun listedTriggers(triggers: List<AgentTrigger>): List<AgentTrigger> = checkIn(triggers).second

    data class Form(val name: String, val deviceId: String?, val instructions: String)

    data class FormError(val field: String, val message: String)

    /** Field errors in field order; empty = valid (`validationCases`). */
    fun validateAgentForm(form: Form): List<FormError> = Memo.form.get(form) { f ->
        agentValidateForm(f.name, f.deviceId, f.instructions).map { FormError(it.field, it.message) }
    }

    /** One login the Account row may read ([agentAccountValue]'s input). */
    data class AccountValueOption(val id: String, val agent: String, val email: String, val isLastUsed: Boolean)

    /** EXP-1306 (`accountValueCases`): the login the Account row reads; null =
     *  no login reported (the row reads [Copy.ACCOUNT_LAST_USED]). */
    fun agentAccountValue(options: List<AccountValueOption>, account: String?, cli: String?): AccountValueOption? =
        Memo.account.get(Triple(options.map { DcAccountOption(it.id, it.agent, it.email, it.isLastUsed) }, account, cli)) { (o, a, c) ->
            dcAgentAccountValue(o, a, c)
        }?.let { options[it.toInt()] }

    /** #EXP-1383: a synced agent row as [issueActor] / the assignee picker read it. */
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

    /** #EXP-1383 (`actor.actorCases`): a synced agent first, else the member,
     *  else null. A lookup each issue row makes: it stays here. */
    fun issueActor(actorAgentId: String?, actorUserId: String?, agents: List<AgentRowLike>): IssueActor? {
        val agent = actorAgentId?.takeIf { it.isNotEmpty() }?.let { id -> agents.firstOrNull { it.id == id } }
        if (agent != null) return IssueActor.Agent(agent.id, agent.name, agent.icon, agent.color)
        if (!actorUserId.isNullOrEmpty()) return IssueActor.User(actorUserId)
        return null
    }

    /** #EXP-1383: the assignee option id prefix (`assignee.optionCases`). */
    const val ASSIGNEE_AGENT_PREFIX = "agent:"

    /** #EXP-1383: `assignee.copy.unassigned`. */
    const val ASSIGNEE_UNASSIGNED_LABEL = "Unassigned"

    /** The team's agents in assignee-picker order: sortOrder, then name, then id. */
    fun <T> sortedAssigneeAgents(agents: List<T>, row: (T) -> AgentRowLike): List<T> =
        Memo.assignee.get(agents.map { row(it).let { r -> DcAgentRef(r.id, null, r.name, null, null, r.sortOrder) } }) { agentAssigneeOrder(it) }
            .map { agents[it.toInt()] }

    /** #EXP-1383: an issue's assignee = ONE of two exclusive columns; every
     *  write sends BOTH, the cleared one as an explicit null. */
    data class Assignee(val userId: String?, val agentId: String?) {
        val isEmpty: Boolean get() = userId.isNullOrEmpty() && agentId.isNullOrEmpty()

        /** The two-column write: an agent wins and clears the person. */
        fun write(): Assignee = if (!agentId.isNullOrEmpty()) Assignee(null, agentId) else Assignee(userId?.takeIf { it.isNotEmpty() }, null)

        companion object {
            val NONE = Assignee(null, null)
        }
    }

    /** A Runs on candidate as [runsOnRows] reads it. */
    data class RunsOnDevice(val deviceId: String, val kind: String?)

    /** A Runs on picker row: [description] = the secondary line, [disabled] its state. */
    data class RunsOnRow(val id: String, val description: String?, val disabled: Boolean)

    /** THE Runs on rows ×4 (`runsOnRowCases`); [online] is per device id. */
    fun runsOnRows(devices: List<RunsOnDevice>, online: (String) -> Boolean, boundId: String?, assistant: Boolean): List<RunsOnRow> =
        Memo.runsOn.get(Triple(devices.map { DcRunsOnDevice(it.deviceId, it.kind, online(it.deviceId)) }, boundId, assistant)) { (d, b, a) ->
            agentRunsOnRows(d, b, a).map { RunsOnRow(it.id, it.description, it.disabled) }
        }

    /** #EXP-1793 (agent-settings.json `mcpRow`): the agent page's MCP servers row. */
    object McpRow {
        val LABEL: String get() = spec.picks.mcpLabel
        val NONE: String get() = spec.picks.mcpNone
        const val TEST_ID = "agent-settings-mcp-servers"

        /** Shown while the team has a server or the agent already names one. */
        fun visible(teamServerCount: Int, agentServerCount: Int): Boolean = teamServerCount > 0 || agentServerCount > 0
    }

    /** #EXP-1735 (agent-settings.json `lead`): THE team's lead Assistant. */
    object Lead {
        /** The option id of "no lead Assistant". */
        const val NONE = "none"
        val LABEL: String get() = spec.picks.leadLabel
        val NONE_LABEL: String get() = spec.picks.leadNone
        val TEST_ID_ROW: String get() = spec.picks.leadTestId

        data class MemberLike(val userId: String, val name: String)

        /** `optionCases`: null (= [NONE]) first, then the members by display name, then id. */
        fun <T> leadOptions(members: List<T>, member: (T) -> MemberLike): List<T?> =
            listOf<T?>(null) + Memo.lead.get(members.map { member(it).let { m -> DcMemberRef(m.userId, m.name, null) } }) { agentLeadOrder(it) }
                .map { members[it.toInt()] }
    }

    object Assistant {
        const val ROLE = "assistant"
        val TITLE: String get() = spec.assistant.title
        val NAME: String get() = spec.assistant.name
        val NO_DEVICE: String get() = spec.assistant.noDevice

        data class Schedule(val id: String, val label: String, val cron: String?)

        val SCHEDULES: List<Schedule> by lazy { spec.assistant.schedules.map { Schedule(it.id, it.label, it.cron) } }

        /** The Model row's value (`modelValueCases`). */
        fun modelValue(model: String?, cli: String?): String = Memo.model.get(model to cli) { (m, c) -> agentModelValue(m, c) }

        fun isAssistant(role: String?): Boolean = role == ROLE

        /** Another member's Assistant is never listed (`visibleCases`); a
         *  filter every agent row passes through, so it stays here. */
        fun visibleAgent(role: String?, ownerId: String?, me: String?): Boolean =
            role != ROLE || (ownerId != null && ownerId == me)

        data class OrderLike(val role: String?, val ownerId: String?, val name: String, val sortOrder: Int)

        /** The agents a member sees, in order (`orderCases`). */
        fun <T> orderedAgents(agents: List<T>, me: String?, row: (T) -> OrderLike): List<T> =
            Memo.ordered.get(agents.map { row(it).let { r -> DcAgentRef("", null, r.name, r.role, r.ownerId, r.sortOrder.toDouble()) } } to me) { (a, m) ->
                agentOrdered(a, m)
            }.map { agents[it.toInt()] }

        data class TeamAgentLike(val teamId: String, val role: String?, val ownerId: String?)

        private fun refs(agents: List<TeamAgentLike>, ids: List<String>? = null): List<DcAgentRef> =
            agents.mapIndexed { index, r -> DcAgentRef(ids?.get(index) ?: index.toString(), r.teamId, "", r.role, r.ownerId, 0.0) }

        /** #EXP-1714 (`teamAgentsCases`): the agents a team lists. */
        fun <T> agentsInTeam(agents: List<T>, teamId: String, teamIds: Collection<String>, me: String?, row: (T) -> TeamAgentLike): List<T> =
            Memo.inTeam.get(listOf(refs(agents.map(row)), teamId, teamIds.toList(), me)) {
                agentInTeam(refs(agents.map(row)), teamId, teamIds.toList(), me)
            }.map { agents[it.toInt()] }

        /** #EXP-1988 (`teamPicks.pickAgentCases`): the agent a team section of
         *  the Assistant's page edits, else the page's. */
        fun <T> pickAgent(
            agents: List<T>,
            teamId: String,
            teamIds: Collection<String>,
            me: String?,
            pageAgentId: String?,
            id: (T) -> String,
            row: (T) -> TeamAgentLike,
        ): String? = refs(agents.map(row), agents.map(id)).let { refs ->
            Memo.pick.get(listOf(refs, teamId, teamIds.toList(), me, pageAgentId)) { agentPick(refs, teamId, teamIds.toList(), me, pageAgentId) }
        }

        /** #EXP-2079 (`chatTeams.cases`): the teams the lists of a chat read. */
        fun chatTeams(ownTeamId: String?, syncedTeamIds: List<String>, pickedTeamIds: Collection<String>?): List<String> =
            Memo.chatTeams.get(Triple(ownTeamId, syncedTeamIds, pickedTeamIds?.toList())) { (o, s, p) -> agentChatTeams(o, s, p) }

        /** #EXP-2095 (`chatTeams.memberCases`): the `@` list's ONE order ×4. */
        fun <T> chatMembers(members: List<T>, id: (T) -> String, name: (T) -> String?, email: (T) -> String?): List<T> =
            Memo.members.get(members.map { DcMemberRef(id(it), name(it), email(it)) }) { agentChatMemberOrder(it) }.map { members[it.toInt()] }

        /** #EXP-2079 (`chatTeams.deviceCases`): a session in a team the viewer
         *  does not sync, that they started, lists their own machines. */
        fun ownDevices(sessionTeamSynced: Boolean, starterIsViewer: Boolean): Boolean =
            !sessionTeamSynced && starterIsViewer

        /** #EXP-1987: a chat in the viewer's personal team that they started
         *  is their own (no synced teams yet = not decided). */
        fun ownChat(chatTeamId: String?, starterId: String?, teamIds: Collection<String>, me: String?): Boolean =
            !me.isNullOrEmpty() && starterId == me && !chatTeamId.isNullOrEmpty() &&
                teamIds.isNotEmpty() && chatTeamId !in teamIds
    }

    /** #EXP-1990 (agent-settings.json `groupChat`): a session as [agentChatOf] reads it. */
    data class ChatSessionLike(val id: String, val parentId: String?, val agentId: String?, val userId: String?)

    /** #EXP-1990 (`groupChat.chatCases`): THE chat of an agent for the viewer:
     *  its group chat when that root is synced; with none, the root with its
     *  [agentId] the viewer started. A scan over the synced sessions: stays
     *  here until the session tree moves (P6). */
    fun <T> agentChatOf(agentId: String, groupChatId: String?, sessions: List<T>, me: String?, row: (T) -> ChatSessionLike): T? {
        if (!groupChatId.isNullOrEmpty()) {
            return sessions.firstOrNull { row(it).let { s -> s.id == groupChatId && s.parentId == null } }
        }
        if (me.isNullOrEmpty()) return null
        return sessions.firstOrNull { row(it).let { s -> s.parentId == null && s.agentId == agentId && s.userId == me } }
    }
}

/** #EXP-1793 (`mcpValueCases`): the MCP servers row's value. */
fun agentMcpServersValue(names: List<String>): String = Memo.mcp.get(names) { dcAgentMcpServersValue(it) }

/**
 * #EXP-1847 (agent-settings.json `voice`): every agent's own Voice section,
 * its copy, the clip upload route and the limits.
 */
object AgentVoiceSection {
    object Copy {
        val LABEL: String get() = spec.voice.label
        val LANGUAGE: String get() = spec.voice.language
        val CLIP: String get() = spec.voice.clip
        val CLIP_BUILT_IN: String get() = spec.voice.clipBuiltIn
        val CLIP_REMOVE: String get() = spec.voice.clipRemove
        val TRANSCRIPT: String get() = spec.voice.transcript
        val TRANSCRIPT_PLACEHOLDER: String get() = spec.voice.transcriptPlaceholder
        val WAKE_PHRASE: String get() = spec.voice.wakePhrase
        val ERROR_CLIP_TYPE: String get() = spec.voice.errorClipType
        val ERROR_CLIP_SIZE: String get() = spec.voice.errorClipSize
    }

    object ClipUpload {
        val ACCEPT: List<String> get() = spec.voice.clipAccept
        val MAX_BYTES: Long get() = spec.voice.clipMaxBytes
    }

    object Limits {
        val TRANSCRIPT: Int get() = spec.voice.limitTranscript.toInt()
        val WAKE_PHRASE: Int get() = spec.voice.limitWakePhrase.toInt()
        val WAKE_PHRASE_MIN_LETTERS: Int get() = spec.voice.limitWakePhraseMinLetters.toInt()
    }

    /** Test ids (no fixture key). */
    object TestIds {
        const val SECTION = "agent-voice"
        const val LANGUAGE = "agent-voice-language"
        const val CLIP = "agent-voice-clip"
        const val CLIP_REMOVE = "agent-voice-clip-remove"
        const val TRANSCRIPT = "agent-voice-transcript"
        const val WAKE_PHRASE = "agent-voice-wake-phrase"
        const val WAKE_WORD = "agent-voice-wake-word"
    }

    fun clipUploadPath(agentId: String): String = spec.voice.clipRoute.replace("{agentId}", agentId)

    fun wakePhrasePlaceholder(agentName: String): String = spec.voice.wakePhrasePlaceholder.replace("{agent}", agentName)

    /**
     * The picked file's refusal before any upload (null = send it): larger
     * than `clipUpload.maxBytes`, or a declared type that is neither accepted
     * nor generic while the name is no `.wav`. Android's pickers often send no
     * or a generic type (the server sniffs the bytes), so this picker rule
     * stays the platform's.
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

        /** The synced jsonb TEXT (the Room column's decoding); null / malformed = none. */
        fun parse(raw: String?): AgentVoiceLike {
            if (raw.isNullOrBlank()) return NONE
            val element = runCatching { kotlinx.serialization.json.Json.parseToJsonElement(raw) }.getOrNull()
            val obj = element as? JsonObject ?: return NONE
            fun text(key: String): String? = (obj[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
            return AgentVoiceLike(text("language"), text("clipId"), text("clipName"), text("transcript"), text("wakePhrase"))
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

private fun AgentVoiceLike?.dc(): DcAgentVoice =
    this?.let { DcAgentVoice(it.language, it.clipId, it.clipName, it.transcript, it.wakePhrase) } ?: DcAgentVoice(null, null, null, null, null)

private fun MemberVoiceLike.dc(): DcMemberVoice = DcMemberVoice(language, voiceFile, voiceTranscript, wakePhrase)

/** #EXP-1847 (`voiceOfCases`): the voice an agent speaks with. */
fun agentVoiceOf(role: String?, name: String, voice: AgentVoiceLike?, member: MemberVoiceLike): ResolvedAgentVoice =
    Memo.voice.get(listOf(role, name, voice, member)) { resolveVoice(role, name, voice, member) }

private fun resolveVoice(role: String?, name: String, voice: AgentVoiceLike?, member: MemberVoiceLike): ResolvedAgentVoice {
    val resolved = dcAgentVoiceOf(role, name, voice.dc(), member.dc())
    val clip = when (val clip = resolved.clip) {
        is DcVoiceClip.Attachment -> AgentVoiceClip.Attachment(clip.attachmentId)
        is DcVoiceClip.Path -> AgentVoiceClip.Path(clip.path)
        null -> null
    }
    return ResolvedAgentVoice(resolved.language, clip, resolved.clipLabel, resolved.transcript, resolved.wakePhrase)
}

/**
 * #EXP-1859 (agent-settings.json `voice.wake`): wake phrases per agent. The
 * member's voice device listens for the voice agent, then the team agents of
 * `wakeAgentIds` that fit; a team agent's `wake-word` row reads [row] and
 * flips through [toggle].
 */
object AgentWake {
    object Copy {
        val WAKE_WORD: String get() = spec.voice.wakeWord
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
