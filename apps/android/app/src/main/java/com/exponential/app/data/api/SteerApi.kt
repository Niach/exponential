package com.exponential.app.data.api

import com.exponential.app.domain.DeviceDoctor
import com.exponential.app.domain.DomainContract
import javax.inject.Inject
import javax.inject.Singleton
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject

// Mirrors apps/web/src/lib/trpc/steer.ts (the ticket-minting router) + the
// relay wire contract in apps/steer-relay/src/protocol.ts. Android remote-starts
// a coding session on one of the user's own online machines — or, since
// EXP-432, on a teammate's machine shared with the team, where the session is
// still attributed to the requester. The relay carries presence and control
// only; the session content reaches this client from the device over eNet
// (VAPP-43). No local terminal, no CLI, no agent runtime.

/** Whether remote start + live steering is available on this instance. The
 *  server still sends `relayUrl`; nothing reads it and the injected Json is
 *  `ignoreUnknownKeys`. */
@Serializable
data class SteerConfigResult(
    val enabled: Boolean = false,
)

/**
 * The owner of a machine someone ELSE shares with the team (EXP-432) — set
 * only on the rows `devices.list({teamId})` appends after the caller's own,
 * so its absence IS "this one is mine" (see [SteerDevice.isMine]).
 */
@Serializable
data class DeviceOwner(
    @SerialName("id") val id: String,
    @SerialName("name") val name: String,
)

/**
 * One agent's launch defaults as a machine has them configured (EXP-437).
 * [model]/[effort] are contract values where an EMPTY string is the explicit
 * "CLI default" (omit the flag) — the same convention the start options use.
 * S-3: no plan mode (a legacy stored `planMode` key is ignored on decode
 * and never sent back); a legacy `ultracode` key is ignored the same way.
 */
@Serializable
data class AgentLaunchDefaults(
    @SerialName("model") val model: String? = null,
    @SerialName("effort") val effort: String? = null,
    /**
     * EXP-1005: the desktop's auto-rotate-accounts toggle (claude only). This
     * client owns no UI for it and never invents a value: the synced one is
     * ECHOED unchanged on every whole-object save, and null stays ABSENT on
     * the wire (`explicitNulls = false`) because the server keeps the stored
     * value only for a missing key and drops it for an explicit null.
     */
    @SerialName("autoRotateAccounts") val autoRotateAccounts: Boolean? = null,
)

/**
 * A machine's per-agent coding defaults, advertised on the presence row so a
 * remote Start-coding sheet opens on the SAME settings the machine itself
 * would use (EXP-437). [agents] is keyed by contract `codingAgent` id and
 * covers only the RUNNABLE agents; [defaultAgent] is the machine's last used
 * agent and must be clamped to what it can actually run. The whole field is
 * absent on an older desktop — readers fall back to the static contract
 * defaults.
 *
 * EXP-773 dropped `startInTerminal` with the PTY coding path. A stored row may
 * still carry that key; both decoders here are `ignoreUnknownKeys`, so it is
 * simply skipped instead of failing the whole object.
 */
@Serializable
data class DeviceLaunchDefaults(
    /**
     * EXP-1158: the machine's LAST USED agent. Only the DEVICE writes it;
     * clients read it and never send it (the server carries the stored value
     * forward when a save omits it). The account key a pre-EXP-1158 row may
     * still store is an unknown key every decoder here skips.
     */
    @SerialName("defaultAgent") val defaultAgent: String? = null,
    @SerialName("agents") val agents: Map<String, AgentLaunchDefaults> = emptyMap(),
    /**
     * EXP-1196: the DEVICE-level "Computer use" switch (agents may see the
     * screen, click and type), off by default. Null = never set, which reads
     * as OFF and stays ABSENT on the wire (`explicitNulls = false`), which
     * the server stores as off too; an explicit true/false wins.
     */
    @SerialName("computerUse") val computerUse: Boolean? = null,
    /**
     * EXP-1236: the model alias the run's screen-driving subagents run on
     * (contract `computerUseModel`), a top-level key beside the switch. Null
     * = never set: readers seed `DomainContract.deviceComputerUseDefaultsModel`
     * and the key stays ABSENT on the wire, which clears the server's copy.
     */
    @SerialName("computerUseModel") val computerUseModel: String? = null,
    /**
     * NEW-59/#FEED-161: the Work screen, the stable `id` of the display agents
     * drive (`work-screen.json`); null = Auto. Same carry-forward: null stays ABSENT
     * on the wire so the server keeps what is stored, unless
     * [clearComputerUseDisplayId] asks for the explicit null that clears it.
     */
    @SerialName("computerUseDisplayId") val computerUseDisplayId: String? = null,
    /** NEW-59: the person picked Auto: send `computerUseDisplayId: null`. Never decoded. */
    @kotlinx.serialization.Transient val clearComputerUseDisplayId: Boolean = false,
    /**
     * #EXP-2524 (genui-model.json): the device's genUI model, a hosted alias
     * or `local:<id>`; null = Off (Off is never stored) and stays ABSENT on
     * the wire, which the server stores as Off. Readers clamp it
     * (`GenuiModel.clamp`, applied in `parseLaunchDefaults`).
     */
    @SerialName("genuiModel") val genuiModel: String? = null,
    /**
     * #EXP-2524: the fallback (`off` or a hosted alias); null = the contract
     * default. The sheet sends it on every save, even while the model is Off.
     */
    @SerialName("genuiFallback") val genuiFallback: String? = null,
)

/**
 * EXP-484: what a machine knows about ONE agent CLI's local sign-in. Read-only
 * status — no credential is ever carried, copied or refreshed. [plan] is the
 * subscription tier for claude/codex (`api key` for a codex API-key account);
 * an account with no email at all reports `"<provider> (oauth|api key)"`.
 * [checkedAt] is when the machine last probed.
 */
@Serializable
data class AgentAccount(
    @SerialName("signedIn") val signedIn: Boolean = false,
    @SerialName("email") val email: String? = null,
    @SerialName("plan") val plan: String? = null,
    @SerialName("checkedAt") val checkedAt: String? = null,
    /**
     * EXP-849: how USABLE the login is, as the machine's USAGE PROBE saw it
     * (`auth status` is identity only, never health) — one of
     * [AgentHealth]'s wire tokens. Absent on a pre-EXP-849 device: derive it
     * from [signedIn] (`AgentHealthRules.of`). A value this build has no name
     * for reads as `unknown`, never blanks the row.
     */
    @SerialName("health") val health: String? = null,
    /**
     * EXP-825: the agent's login PROFILES on the machine (web
     * `agentAccounts[agent].profiles`) — the composer's Account picker offers
     * them when there are two or more. Absent = the device reported none.
     */
    @SerialName("profiles") val profiles: List<AgentAccountProfile>? = null,
)

/**
 * EXP-825: one login profile of an agent on a machine — [id] is what a start
 * sends as `account`, [active] marks the machine's current login, [email]
 * names it (a login has no other name). Everything but the id is optional
 * (the sender's vintage varies), and the shared decoder ignores unknown keys,
 * so an older device's `label` is simply dropped.
 *
 * EXP-829: the Devices page reads the rest of the entry too (web
 * `DeviceAgentProfileEntry`): [signedIn] / [plan] / [checkedAt] for the
 * identity line, and the profile's OWN [usage] — the active profile's numbers
 * also ride the pre-profile `agentUsage` slot, which is the fallback for a
 * device that only populated that one. [lastLoginAt] is stamped by the device
 * when a sign-in COMMITS into this profile: what an open sign-in
 * sheet watches to see its login land.
 */
@Serializable
data class AgentAccountProfile(
    @SerialName("id") val id: String,
    @SerialName("active") val active: Boolean = false,
    @SerialName("email") val email: String? = null,
    @SerialName("signedIn") val signedIn: Boolean = false,
    @SerialName("plan") val plan: String? = null,
    @SerialName("checkedAt") val checkedAt: String? = null,
    /** EXP-849: this profile's own health — see [AgentAccount.health]. */
    @SerialName("health") val health: String? = null,
    @SerialName("usage") val usage: AgentUsage? = null,
    @SerialName("lastLoginAt") val lastLoginAt: String? = null,
    /**
     * EXP-1533: set (ISO) while the profile holds a persisted claude login
     * (`claude setup-token`, one year): the menu offers "Renew persisted
     * login" instead of "Persist login" (EXP-1626).
     */
    @SerialName("tokenExpiresAt") val tokenExpiresAt: String? = null,
    /**
     * EXP-1626: `token` = this persisted login's usage comes from its
     * long-lived token (its browser login's refresh grant died); null = the
     * browser login feeds it. The preview says which one is active.
     */
    @SerialName("usageSource") val usageSource: String? = null,
)

/**
 * One rate-limit window of an agent's usage (EXP-484). [key] is stable
 * (`session`, `weekly`, `model:<name>`, `credits`, `<durationMins>`) and is
 * what a per-agent window preference stores; [label] is the display string
 * (`5h`, `Week`, `Fable`, `Credits`, `Month`). [percent] is 0-100 as reported.
 */
@Serializable
data class AgentUsageWindow(
    @SerialName("key") val key: String,
    @SerialName("label") val label: String = "",
    @SerialName("percent") val percent: Double = 0.0,
    @SerialName("resetsAt") val resetsAt: String? = null,
)

/**
 * One agent's usage snapshot (EXP-484). [fetchedAt] gates rendering (older
 * than 15 minutes = not shown, fail closed) and [stale] means the numbers are
 * the last good ones after a failed refresh — rendered dimmed with an
 * "as of ..." caption rather than dropped.
 */
@Serializable
data class AgentUsage(
    @SerialName("fetchedAt") val fetchedAt: String? = null,
    @SerialName("stale") val stale: Boolean = false,
    @SerialName("windows") val windows: List<AgentUsageWindow> = emptyList(),
)

/**
 * One machine the caller can start on (mirrors web's `lib/steer-devices.ts`).
 * Every surface reads these from `devices.list` (EXP-403 — the durable
 * registry merged with live relay presence, plus the team's shared servers
 * since EXP-432), but the shape is the RELAY's too: the registry fields are
 * all defaulted, so a relay-only row decodes unchanged and reads as an online
 * desktop.
 *
 * [agents] lists the coding agents the machine can RUN (EXP-201; since
 * EXP-409 that means installed AND signed in) — an ABSENT list is an older
 * sender that only runs claude, but an explicitly EMPTY one means the machine
 * can run nothing right now, so the fallback must never fire on it (see
 * [runnableAgents]). [unauthedAgents] carries the agents installed but SIGNED
 * OUT — never startable, only shown as the reason. [caps] lists feature
 * capabilities (EXP-253: `actions`; EXP-257: `action-inputs`) — absent (old
 * desktop/relay) means none: action starts are strictly gated on it, unlike
 * the lenient agents fallback.
 */
@Serializable
data class SteerDevice(
    @SerialName("deviceId") val deviceId: String,
    @SerialName("deviceLabel") val deviceLabel: String = "",
    @SerialName("connectedAt") val connectedAt: Long = 0,
    @SerialName("agents") val agents: List<String>? = null,
    @SerialName("unauthedAgents") val unauthedAgents: List<String> = emptyList(),
    @SerialName("caps") val caps: List<String>? = null,
    /**
     * EXP-749: the agents this machine runs through the in-process ACP engine
     * (the session screen). Every build above the version floor reports it, so
     * an EMPTY list is the real answer — that machine can start nothing right
     * now. Decoding stays tolerant of a missing key: `devices.acp_agents` is a
     * nullable column and a registry row for a machine that never reported
     * still syncs as NULL (DeviceRows maps that to empty).
     */
    @SerialName("acpAgents") val acpAgents: List<String> = emptyList(),
    /**
     * EXP-437: the machine's per-agent coding defaults, so a remote start
     * pre-fills what that machine would use locally. Absent on older desktops
     * (and on a machine with nothing runnable) — the sheet then falls back to
     * the static contract defaults.
     */
    @SerialName("launchDefaults") val launchDefaults: DeviceLaunchDefaults? = null,
    // ── devices.list registry fields (EXP-403) ───────────────────────────────
    /** `desktop` (the IDE) or `server` (a headless `exponential` daemon). */
    @SerialName("kind") val kind: String = KIND_DESKTOP,
    /**
     * EXP-924: the owner-picked display icon (contract `deviceIcon`). Null —
     * the state every freshly registered machine is in — means the KIND
     * default; resolve it through `deviceIconName`/`deviceIcon`, never here.
     */
    @SerialName("icon") val icon: String? = null,
    @SerialName("platform") val platform: String? = null,
    /** Connected to the relay right now. Relay-only rows omit it and ARE online. */
    @SerialName("online") val online: Boolean = true,
    /** #EXP-2873 (devices-list.json `signedOut`): signed out, so never
     *  [online]. Only the DeviceEntity → SteerDevice mapping stamps it. */
    @kotlinx.serialization.Transient val signedOut: Boolean = false,
    /** ISO timestamp of the last register/heartbeat; null on a relay-only row. */
    @SerialName("lastSeenAt") val lastSeenAt: String? = null,
    /** Backed by a registry row — rename/remove only exist for those. */
    @SerialName("registered") val registered: Boolean = false,
    /** Marketing version as of the last register; null for old builds. */
    @SerialName("version") val version: String? = null,
    /** An Update request is pending on the daemon (cleared when it re-registers). */
    @SerialName("updateRequested") val updateRequested: Boolean = false,
    /**
     * EXP-411: the pending update is parked behind live coding sessions —
     * the daemon applies it once they close ("Update queued", no spinner).
     */
    @SerialName("updateBlocked") val updateBlocked: Boolean = false,
    // ── Team sharing (EXP-432, FEED-33) ──────────────────────────────────────
    /**
     * The teams this machine is shared with, empty when private. Carried on
     * the caller's OWN rows too. Since EXP-481 the per-team share toggles
     * live in the device-settings sheet here as well as on the web.
     */
    @SerialName("sharedTeamIds") val sharedTeamIds: List<String> = emptyList(),
    /** #EXP-2161 (member-space.json): the teams whose members may run their
     *  Assistant here. Only the DeviceEntity → SteerDevice mapping stamps it. */
    @kotlinx.serialization.Transient val assistantTeamIds: List<String> = emptyList(),
    /** #EXP-2305 (device-sharing.json): the CI set, the teams whose CI and
     *  hosted-repository jobs run here. Only the DeviceEntity → SteerDevice
     *  mapping stamps it. */
    @kotlinx.serialization.Transient val runnerTeamIds: List<String> = emptyList(),
    /** #EXP-2231 (device-sandbox.json): teammates' trees run in this
     *  machine's sandbox, and the owner's allowed `host:port` entries. Only
     *  the DeviceEntity → SteerDevice mapping stamps them. */
    @kotlinx.serialization.Transient val sandbox: Boolean = false,
    @kotlinx.serialization.Transient val sandboxHosts: List<String> = emptyList(),
    /** #EXP-2473 (cloud-device.json `devicePresence`): its cloud_devices row's
     *  state, null = not a cloud device (or its row not synced). Only the
     *  DeviceEntity → SteerDevice composition ([composeDeviceList]) stamps it. */
    @kotlinx.serialization.Transient val cloud: com.exponential.app.domain.CloudDevice.CloudPresenceInput? = null,
    /** Set only on a TEAMMATE's shared machine — never on the caller's own. */
    @SerialName("owner") val owner: DeviceOwner? = null,
    /**
     * EXP-622: the caller's DEFAULT machine — pickers prefill it over their
     * first candidate. Set only on the caller's own rows: the flag lives on
     * the device row and belongs to its owner, so a teammate's shared server
     * never prefills off it.
     */
    @SerialName("isDefault") val isDefault: Boolean = false,
    // ── Agent auth + usage status (EXP-484) ──────────────────────────────────
    /**
     * Per-agent sign-in status keyed by contract `codingAgent` id, as the
     * machine last probed it. Absent on relay-only rows and on machines older
     * than EXP-484 — the Agents section then simply doesn't render.
     */
    @SerialName("agentAccounts") val agentAccounts: Map<String, AgentAccount>? = null,
    /** Per-agent usage windows keyed the same way; absent = nothing to show. */
    @SerialName("agentUsage") val agentUsage: Map<String, AgentUsage>? = null,
    /** Server stamp of the last usage write — the offline "as of ..." fallback. */
    @SerialName("agentUsageAt") val agentUsageAt: String? = null,
    /**
     * EXP-481: the synced `devices` ROW id — joins `device_worktrees` rows.
     * Null on rows decoded from `devices.list` / relay payloads (which never
     * carry it); only the DeviceEntity → SteerDevice mapping stamps it.
     */
    @SerialName("rowId") val rowId: String? = null,
    /**
     * EXP-1196/1218/1219: the synced readiness report (`devices.doctor`).
     * Only the DeviceEntity → SteerDevice mapping stamps it — never decoded
     * off a relay / tRPC payload. Null = no report: no readiness block.
     */
    @kotlinx.serialization.Transient val doctor: DeviceDoctor? = null,
    /**
     * #EXP-1617 / #EXP-1804: the synced CI runner settings (`devices.runner`).
     * Only the DeviceEntity → SteerDevice mapping stamps it. Null = never set
     * up (the section shows `RunnerSettings.DEFAULTS`).
     */
    @kotlinx.serialization.Transient val runner: com.exponential.app.domain.RunnerSettings.Settings? = null,
    /**
     * #EXP-2248: the synced local models report (`devices.models`). Only the
     * DeviceEntity → SteerDevice mapping stamps it. Null = never reported
     * (no Models section).
     */
    @kotlinx.serialization.Transient val models: com.exponential.app.domain.DeviceModels.Report? = null,
) {
    /** A headless `exponential` daemon rather than the desktop IDE. */
    val isServer: Boolean get() = kind == KIND_SERVER

    /**
     * EXP-432: one of the caller's own machines. Teammates' shared rows carry
     * an [owner]; own rows never do — the same test web's `deviceIsMine` makes.
     */
    val isMine: Boolean get() = owner == null

    /** EXP-411: the pending update waits for live sessions to close. */
    val updateQueued: Boolean get() = updateRequested && updateBlocked

    /**
     * The agents this machine can launch right now, in contract order. An
     * ABSENT advertisement is a pre-EXP-201 sender that runs exactly claude;
     * an explicitly EMPTY one is a machine with nothing runnable (EXP-409 —
     * every installed agent is signed out), and stays empty. Mirrors web's
     * `deviceAgentIds`. #EXP-2746 (phone-runner.json): a phone runs only the
     * contract `localAgent` (never a coding agent, never the claude
     * fallback); a desktop or server never runs it.
     */
    val runnableAgents: List<String>
        get() = if (isPhone) {
            agents.orEmpty().let { advertised -> DomainContract.localAgentValues.filter { it in advertised } }
        } else {
            agents?.let { advertised ->
                DomainContract.codingAgentValues.filter { it in advertised }
            } ?: listOf(FALLBACK_AGENT)
        }

    /** #EXP-2746: a phone (devices.kind `phone`) that runs sessions on its
     *  on-device model; only the launch composer offers it. */
    val isPhone: Boolean get() = kind == KIND_PHONE

    /**
     * The agents this machine runs through the ACP engine, in contract order
     * (EXP-749) — see [acpAgents]. Empty = nothing can start there.
     */
    val acpAgentIds: List<String>
        get() = DomainContract.codingAgentValues.filter { it in acpAgents }

    /**
     * EXP-773: whether [agent] CANNOT start here — it is outside the machine's
     * ACP set, and there is no PTY path left. Nothing is FILTERED on it: the
     * agent stays pickable, the caption says why the start is blocked.
     */
    fun agentNotReady(agent: String): Boolean = when {
        // #EXP-2746: the local agent is ready once the phone advertises it
        // (it holds a model); its doctor item only says the status.
        com.exponential.app.domain.LocalLaunch.isLocalAgent(agent) -> agent !in runnableAgents
        // EXP-1196: a device that reports its readiness is judged by it (Git
        // ok and the agent's own row ok), like the web composer; an older
        // build keeps the ACP rule.
        else -> doctor?.let { agent !in com.exponential.app.domain.DeviceReadiness.runnableAgents(it) }
            ?: (agent !in acpAgentIds)
    }

    /** EXP-409: agents installed but signed out — displayed, never offered. */
    val unauthedAgentIds: List<String>
        get() = DomainContract.codingAgentValues.filter { it in unauthedAgents }

    /** #EXP-2473: how a list draws it (`devicePresence`): the heartbeat, or a cloud device's state. */
    val presence: com.exponential.app.domain.CloudDevice.Presence
        get() = com.exponential.app.domain.CloudDevice.devicePresence(online, cloud.takeUnless { signedOut })

    /** #EXP-2473: a picker offers it: online, or a cloud device a send wakes
     *  (creating, suspended, resetting); a failed cloud device never. */
    val pickable: Boolean get() = presence.pickable

    /**
     * Whether the machine can take a start at all (EXP-409) — an online
     * desktop whose every installed agent is signed out is as unstartable as
     * an offline one, so pickers drop it and the machines list explains why.
     */
    val hasRunnableAgent: Boolean get() = runnableAgents.isNotEmpty()

    // EXP-672: the `actions` / `action-inputs` / `fix-conflicts` / `chat` /
    // `resume` mirrors are GONE. Every desktop and CLI above the version floor
    // advertises all five whenever it advertises a runnable agent, and the
    // server stopped refusing on them (EXP-624/EXP-639) — the mirrors gated on
    // nothing and only made the pickers lie ("update the desktop app") when the
    // real reason was that no machine was online. What remains here mirrors a
    // gate the server still applies.

    /**
     * EXP-1249/#EXP-1899: the composer offers the per-run Computer use toggle
     * for this machine: it reads the flag (contract
     * `codingSessionComputerUseCap`), its switch is on and it can drive
     * (`ComposerMenu.computerUseOffered`); otherwise the key never rides out.
     */
    val canToggleComputerUse: Boolean
        get() = com.exponential.app.domain.ComposerMenu.computerUseOffered(
            caps = caps,
            doctor = doctor,
            switchOn = launchDefaults?.computerUse == true,
        )

    companion object {
        const val KIND_DESKTOP = "desktop"
        const val KIND_SERVER = "server"
        /** #EXP-2746: contract `deviceKind` `phone`. */
        const val KIND_PHONE = "phone"

        /** What a sender that advertises no agents at all can run. */
        private const val FALLBACK_AGENT = "claude"
    }
}

/** EXP-1529: `steer.tunnelTicket`'s input. */
@Serializable
private data class TunnelTicketInput(val sessionId: String)

/**
 * EXP-1529: `steer.tunnelTicket` = `{disabled: true}` | `{unavailable: true}`
 * | `{ticket, url}` (url = the full ws(s) dial URL, dialled as-is). Every
 * field optional: an older or newer server shape never fails the decode.
 */
@Serializable
data class TunnelTicketResult(
    val disabled: Boolean = false,
    val unavailable: Boolean = false,
    val ticket: String? = null,
    val url: String? = null,
)

/** EXP-1529: `connStats.record`'s input (<= 50 privacy-safe eCore envelopes). */
@Serializable
private data class ConnStatsInput(val events: List<JsonObject>)

@Serializable
data class ConnStatsResult(val accepted: Int = 0)

@Singleton
class SteerApi @Inject constructor(private val trpc: TrpcClient) {

    /** EXP-1529: a viewer ticket for the sealed relay tunnel to [sessionId]'s host device. */
    suspend fun tunnelTicket(accountId: String, sessionId: String): TunnelTicketResult =
        trpc.mutation(
            accountId,
            path = "steer.tunnelTicket",
            input = TunnelTicketInput(sessionId),
            inputSerializer = TunnelTicketInput.serializer(),
            outputSerializer = TunnelTicketResult.serializer(),
        )

    /** EXP-1529: post one batch of connection analytics. */
    suspend fun recordConnStats(accountId: String, events: List<JsonObject>): ConnStatsResult =
        trpc.mutation(
            accountId,
            path = "connStats.record",
            input = ConnStatsInput(events),
            inputSerializer = ConnStatsInput.serializer(),
            outputSerializer = ConnStatsResult.serializer(),
        )

    // EXP-1634: the resolved `steer.config` per account (env-derived, static
    // per instance), so every screen after the first answer reads it at once.
    private val enabledByAccount = ConcurrentHashMap<String, Boolean>()

    /**
     * Steer availability for [accountId]. A failed fetch reads as "off" (web
     * parity) but is never final (EXP-1634: a cold start before the network
     * is up used to hide the Agent composer until the app restarted): it
     * retries with backoff until the server answers, then emits that answer
     * and completes. Collect under `collectLatest` so an account switch
     * cancels it.
     */
    fun enabled(accountId: String): Flow<Boolean> = flow {
        enabledByAccount[accountId]?.let { emit(it); return@flow }
        var backoffMs = 1_000L
        var emittedOff = false
        while (true) {
            val result = runCatching { config(accountId).enabled }
            result.onSuccess {
                enabledByAccount[accountId] = it
                emit(it)
                return@flow
            }
            if (!emittedOff) {
                emittedOff = true
                emit(false)
            }
            delay(backoffMs)
            backoffMs = (backoffMs * 2).coerceAtMost(30_000L)
        }
    }

    /** `steer.config` — enabled iff the server has a relay configured. */
    suspend fun config(accountId: String): SteerConfigResult =
        trpc.query(
            accountId,
            path = "steer.config",
            input = buildJsonObject { },
            inputSerializer = JsonObject.serializer(),
            outputSerializer = SteerConfigResult.serializer(),
        )
}
