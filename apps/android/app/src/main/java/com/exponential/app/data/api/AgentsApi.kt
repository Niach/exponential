package com.exponential.app.data.api

import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

// NEW-2: team AGENTS = definition rows (apps/web/src/lib/trpc/agents.ts).
// Owner writes, members read the synced `agents` shape; the server-only
// `instructions` come through `agents.get`. An agent runs as conversation
// sessions (one per member): message one with `sessions.send({agentId})`.
// `triggers` = `agentTriggerWireJson` elements (`{id?, enabled, kind:
// schedule, cron, tz?}` | `{id?, enabled, kind: event, name}`); an element
// without `id` is new (the server mints it), the WHOLE array is replaced.

/** `agents.create`'s input (`agentFacetsSchema.extend({teamId})`). */
@Serializable
data class AgentCreateInput(
    val teamId: String,
    val name: String,
    val icon: String? = null,
    val color: String? = null,
    val instructions: String = "",
    val triggers: JsonArray = JsonArray(emptyList()),
    val deviceId: String,
    val cli: String? = null,
    val account: String? = null,
    val model: String? = null,
    /** #FEED-365 (agent-settings.json `repository`): the team repository
     *  its conversations start in; null = a scratch dir (dropped off the wire). */
    val repositoryId: String? = null,
)

/** One agent row as `agents.get` / the write echoes answer it. */
@Serializable
data class AgentDto(
    val id: String,
    val teamId: String = "",
    val name: String = "",
    val icon: String? = null,
    val color: String? = null,
    /** Server-only (`agents.get`). */
    val instructions: String = "",
    val triggers: JsonArray = JsonArray(emptyList()),
    val deviceId: String = "",
    val cli: String? = null,
    val account: String? = null,
    val model: String? = null,
    val ownerId: String = "",
    val sortOrder: Double = 0.0,
    /** #FEED-365: server-only (`agents.get`), never on the agents shape. */
    val repositoryId: String? = null,
)

@Serializable
data class AgentResult(val agent: AgentDto, val txid: Long? = null)

/** #EXP-1735: `agents.lead`'s lead (the Assistant and its member). */
@Serializable
data class TeamLeadDto(val agentId: String, val userId: String)

@Serializable
data class TeamLeadResult(val lead: TeamLeadDto? = null)

@Serializable
private data class AgentIdInput(val id: String)

/**
 * `agents.update` patch. An absent field keeps its value; [account] and
 * [model] are NULLABLE server-side: [clearAccount] / [clearModel] send an
 * explicit JSON null (the shared Json would otherwise drop it).
 */
data class UpdateAgentPatch(
    val name: String? = null,
    val icon: String? = null,
    val color: String? = null,
    val instructions: String? = null,
    /** `agentTriggerWireJson` elements; the WHOLE array is replaced. */
    val triggers: List<JsonObject>? = null,
    /** #EXP-1850: the trigger kinds this write names (`agents.update`
     *  replaces only those); sent with every [triggers] write. */
    val triggerKinds: List<String>? = null,
    val deviceId: String? = null,
    val cli: String? = null,
    val account: String? = null,
    val clearAccount: Boolean = false,
    val model: String? = null,
    val clearModel: Boolean = false,
    val sortOrder: Double? = null,
    /** #EXP-1661: the agent's default skills; the WHOLE list is replaced. */
    val skillIds: List<String>? = null,
    /** #EXP-1793: the agent's MCP servers; the WHOLE list is replaced. */
    val mcpServerIds: List<String>? = null,
    /** #EXP-1988 (`assistant.teamPicks`): a team section's write: [skillIds]
     *  / [mcpServerIds] are that team's rows and replace ONLY its picks. */
    val pickTeamId: String? = null,
    /** #EXP-1847: the agent's own voice, a partial write ([AgentVoicePatch]). */
    val voice: AgentVoicePatch? = null,
    /** #FEED-365 (agent-settings.json `repository`): the team repository the
     *  agent's conversations start in; [clearRepository] sends an explicit
     *  null (back to a scratch dir). */
    val repositoryId: String? = null,
    val clearRepository: Boolean = false,
)

/**
 * #EXP-1847 (agent-settings.json `voice`): `agents.update {voice}`'s keys. A
 * null field = the key is absent (kept); an EMPTY string = the key cleared
 * (sent as JSON null). The clip is written only through the clip route.
 */
data class AgentVoicePatch(
    val language: String? = null,
    val transcript: String? = null,
    val wakePhrase: String? = null,
) {
    fun toJson(): JsonObject = buildJsonObject {
        fun field(key: String, value: String?) {
            if (value != null) put(key, if (value.isEmpty()) JsonNull else JsonPrimitive(value))
        }
        field("language", language)
        field("transcript", transcript)
        field("wakePhrase", wakePhrase)
    }
}

internal fun updateAgentInput(agentId: String, patch: UpdateAgentPatch): JsonObject =
    buildJsonObject {
        put("id", agentId)
        patch.name?.let { put("name", it) }
        patch.icon?.let { put("icon", it) }
        patch.color?.let { put("color", it) }
        patch.instructions?.let { put("instructions", it) }
        patch.triggers?.let { put("triggers", JsonArray(it)) }
        patch.triggerKinds?.let { kinds -> put("triggerKinds", JsonArray(kinds.map(::JsonPrimitive))) }
        patch.deviceId?.let { put("deviceId", it) }
        patch.cli?.let { put("cli", it) }
        when {
            patch.account != null -> put("account", patch.account)
            patch.clearAccount -> put("account", JsonNull)
        }
        when {
            patch.model != null -> put("model", patch.model)
            patch.clearModel -> put("model", JsonNull)
        }
        patch.sortOrder?.let { put("sortOrder", it) }
        patch.skillIds?.let { ids -> put("skillIds", JsonArray(ids.map(::JsonPrimitive))) }
        patch.mcpServerIds?.let { ids -> put("mcpServerIds", JsonArray(ids.map(::JsonPrimitive))) }
        patch.pickTeamId?.let { put("pickTeamId", it) }
        patch.voice?.let { put("voice", it.toJson()) }
        when {
            patch.repositoryId != null -> put("repositoryId", patch.repositoryId)
            patch.clearRepository -> put("repositoryId", JsonNull)
        }
    }

@Singleton
class AgentsApi @Inject constructor(private val trpc: TrpcClient) {

    /** Member read: the row with its server-only instructions. */
    suspend fun get(accountId: String, agentId: String): AgentDto =
        trpc.query(
            accountId,
            path = "agents.get",
            input = AgentIdInput(agentId),
            inputSerializer = AgentIdInput.serializer(),
            outputSerializer = AgentResult.serializer(),
        ).agent

    /** Owner-only: a new agent definition (Settings → Agents → New agent). */
    suspend fun create(accountId: String, input: AgentCreateInput): AgentDto =
        trpc.mutation(
            accountId,
            path = "agents.create",
            input = input,
            inputSerializer = AgentCreateInput.serializer(),
            outputSerializer = AgentResult.serializer(),
        ).agent

    /** Owner-only: patch an agent's facets / runner / triggers. */
    suspend fun update(accountId: String, agentId: String, patch: UpdateAgentPatch) {
        trpc.mutationUnit(
            accountId,
            path = "agents.update",
            input = updateAgentInput(agentId, patch),
            inputSerializer = JsonObject.serializer(),
        )
    }

    /** Owner-only: delete an agent (its conversations go with it). */
    suspend fun delete(accountId: String, agentId: String) {
        trpc.mutationUnit(
            accountId,
            path = "agents.delete",
            input = AgentIdInput(agentId),
            inputSerializer = AgentIdInput.serializer(),
        )
    }

    /**
     * #EXP-1717 (agent-settings.json `coordinator`): owner-only, the team's
     * Coordinator = [agentId] (a team agent of [teamId]); null = none. The
     * previous coordinator goes back to `agent` in the same write.
     */
    suspend fun setCoordinator(accountId: String, teamId: String, agentId: String?) {
        trpc.mutationUnit(
            accountId,
            path = "agents.setCoordinator",
            input = kotlinx.serialization.json.buildJsonObject {
                put("teamId", kotlinx.serialization.json.JsonPrimitive(teamId))
                put("agentId", agentId?.let { kotlinx.serialization.json.JsonPrimitive(it) } ?: JsonNull)
            },
            inputSerializer = JsonObject.serializer(),
        )
    }

    /**
     * #EXP-1735 (agent-settings.json `lead`): the team's lead Assistant (its
     * agent and member), null = none. Another member's Assistant is never in
     * the viewer's synced agents, so the row reads it from the server.
     */
    suspend fun lead(accountId: String, teamId: String): TeamLeadDto? =
        trpc.query(
            accountId,
            path = "agents.lead",
            input = buildJsonObject { put("teamId", teamId) },
            inputSerializer = JsonObject.serializer(),
            outputSerializer = TeamLeadResult.serializer(),
        ).lead

    /**
     * #EXP-1735: owner-only, the team's lead = [userId]'s Assistant (created
     * on first use; null = none). A lead pick demotes the team's coordinator
     * in the same write.
     */
    suspend fun setLeadAssistant(accountId: String, teamId: String, userId: String?) {
        trpc.mutationUnit(
            accountId,
            path = "agents.setLeadAssistant",
            input = buildJsonObject {
                put("teamId", teamId)
                put("userId", userId?.let { JsonPrimitive(it) } ?: JsonNull)
            },
            inputSerializer = JsonObject.serializer(),
        )
    }

    /**
     * S-3: the caller's Assistant, created on first use on their newest own
     * desktop (null = no device yet); the row arrives through the agents
     * shape. #EXP-1987: [teamId] = the current team where the caller has one
     * (switch off: that team's Assistant; switch on: a membership check only);
     * null = sent WITHOUT a team (the account's Settings › Assistant, account
     * deep links): the member's ONE Assistant whatever team it sits in.
     */
    suspend fun ensureAssistant(accountId: String, teamId: String?) {
        trpc.mutationUnit(
            accountId,
            path = "agents.ensureAssistant",
            input = kotlinx.serialization.json.buildJsonObject {
                if (teamId != null) put("teamId", kotlinx.serialization.json.JsonPrimitive(teamId))
            },
            inputSerializer = JsonObject.serializer(),
        )
    }
}

/**
 * S-3: `agents.ensureAssistant` once per (account, team) per app run where a
 * team is sent (the composer home, the chats list, the team settings), once
 * per ACCOUNT where none is (#EXP-1987: Settings › Assistant); a failure (no
 * device yet, offline) is retried on the next mount.
 */
object AssistantEnsurer {
    private val done: MutableSet<String> = java.util.concurrent.ConcurrentHashMap.newKeySet()

    /** A team-scoped caller: [teamId] null = nothing to ensure yet. */
    suspend fun ensure(api: AgentsApi, accountId: String?, teamId: String?) {
        if (teamId.isNullOrEmpty()) return
        call(api, accountId, teamId)
    }

    /** #EXP-1987: no team at all (the account's Assistant page). */
    suspend fun ensureForAccount(api: AgentsApi, accountId: String?) = call(api, accountId, null)

    private suspend fun call(api: AgentsApi, accountId: String?, teamId: String?) {
        if (accountId.isNullOrEmpty()) return
        val key = if (teamId == null) accountId else "$accountId:$teamId"
        if (!done.add(key)) return
        try {
            api.ensureAssistant(accountId, teamId)
        } catch (t: Throwable) {
            done.remove(key)
            if (t is kotlinx.coroutines.CancellationException) throw t
        }
    }
}
