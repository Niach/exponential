package com.exponential.app.data.api

import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

// Mirrors apps/web/src/lib/trpc/devices.ts. The EXP-403 registry is the
// caller's OWN machines — the desktop IDE and headless `exponential` daemon
// servers. Since EXP-481 the registry is server-authoritative synced state
// (the `devices` + `device_worktrees` shapes — see DeviceEntity); this API
// carries the curation mutations (rename/remove/update/share), the
// server-authoritative launch-defaults edit, and the owner→device command
// queue (durable rows the machine picks up on its heartbeat, online or not).
// The rows themselves come from sync; EXP-485 retired `devices.list` here for
// the informational `latestVersions` query.
//
// EXP-1043: this client no longer EMITS worktree commands — a machine's
// worktrees are a local surface, the IDE's own. EXP-1060 (compat round 26)
// retired the `worktree_remove` / `worktree_prune` kinds server-side.

/**
 * Informational `CLIENT_LATEST_VERSION_*` values (null when unset
 * server-side) — a row whose [SteerDevice.version] compares below hints that
 * an update is available.
 */
@Serializable
data class DeviceLatestVersions(
    @SerialName("desktop") val desktop: String? = null,
    @SerialName("cli") val cli: String? = null,
)

@Serializable
private data class DeviceIdInput(@SerialName("deviceId") val deviceId: String)

@Serializable
private data class RemoveSignsOut(@SerialName("devices") val devices: String? = null)

@Serializable
private data class RenameDeviceInput(
    @SerialName("deviceId") val deviceId: String,
    @SerialName("label") val label: String,
)

/**
 * `devices.setIcon` (EXP-924) — the owner-picked device glyph, or a literal
 * `null` to fall back to the kind default. A [JsonObject] rather than a
 * `@Serializable` class on purpose: the shared Json omits nulls
 * (`explicitNulls = false`), which would turn the reset into a no-op (the
 * `boards.update` branch-clear story).
 */
internal fun setDeviceIconInput(deviceId: String, icon: String?): JsonObject = buildJsonObject {
    put("deviceId", deviceId)
    put("icon", icon?.let(::JsonPrimitive) ?: JsonNull)
}

/** `devices.setDefault` (EXP-622) — flag/unflag the caller's default machine. */
@Serializable
private data class SetDefaultInput(
    @SerialName("deviceId") val deviceId: String,
    @SerialName("isDefault") val isDefault: Boolean,
)

/** `devices.createCommand`'s answer — the queued row's id, for [DevicesApi.getCommand] polling. */
@Serializable
data class CreatedCommand(@SerialName("id") val id: String)

/**
 * One queued owner→device command (EXP-481) — an agent sign-in, sign-out or
 * removal, pending until the machine completes it. [result] carries the
 * device-reported message: the login URL, or the refusal reason on a `failed`
 * row.
 */
@Serializable
data class DeviceCommandDto(
    @SerialName("id") val id: String,
    @SerialName("kind") val kind: String = "",
    @SerialName("status") val status: String = STATUS_PENDING,
    @SerialName("result") val result: String? = null,
) {
    val isTerminal: Boolean get() = status == STATUS_DONE || status == STATUS_FAILED

    companion object {
        const val STATUS_PENDING = "pending"
        const val STATUS_DONE = "done"
        const val STATUS_FAILED = "failed"
    }
}

/**
 * `devices.createInstallToken` (EXP-1111): a one-time `EXP_INSTALL_TOKEN` for
 * the server install command, [expiresAt] = ISO-8601 (15 minutes out).
 */
@Serializable
data class InstallToken(
    @SerialName("token") val token: String,
    @SerialName("expiresAt") val expiresAt: String,
)

@Serializable
private data class CommandIdInput(@SerialName("commandId") val commandId: String)

/** `devices.setShared`'s toggle form (FEED-33): one team in or out. */
@Serializable
internal data class SetSharedInput(
    @SerialName("deviceId") val deviceId: String,
    @SerialName("teamId") val teamId: String,
    @SerialName("shared") val shared: Boolean,
)

/**
 * `devices.dropShare` (FEED-149): [id] = the synced `devices` ROW id (not the
 * machine's device id), [teamId] = the team the share is dropped from.
 */
/** `devices.setAssistantTeam` (#EXP-2161): members' Assistants on a device, per team. */
@Serializable
private data class SetAssistantTeamInput(
    @SerialName("deviceId") val deviceId: String,
    @SerialName("teamId") val teamId: String,
    @SerialName("allowed") val allowed: Boolean,
)

/** `devices.setSandbox` (#EXP-2231): [id] = a team owner's row of the machine. */
@Serializable
private data class SetSandboxInput(
    @SerialName("deviceId") val deviceId: String,
    @SerialName("sandbox") val sandbox: Boolean,
    @SerialName("id") val id: String? = null,
)

/** `devices.modelCommand` (#EXP-2248, device-models.json): one model action. */
@Serializable
private data class ModelCommandInput(
    @SerialName("deviceId") val deviceId: String,
    @SerialName("action") val action: String,
    @SerialName("modelId") val modelId: String,
    /** #EXP-2302: a peer row's Download pulls from this own device (null = omitted). */
    @SerialName("fromDeviceId") val fromDeviceId: String? = null,
)

/** `devices.setSandboxHosts` (#EXP-2231): the owner's allowed `host:port` entries. */
@Serializable
private data class SetSandboxHostsInput(
    @SerialName("deviceId") val deviceId: String,
    @SerialName("hosts") val hosts: List<String>,
)

@Serializable
internal data class DropShareInput(
    @SerialName("id") val id: String,
    @SerialName("teamId") val teamId: String,
)

/** The shared Json's encode half (`HttpClientModule.provideJson`). */
private val launchDefaultsJson = Json {
    explicitNulls = false
    encodeDefaults = true
}

/**
 * `devices.setLaunchDefaults` input. Hand-built so the `defaultAgent` KEY never
 * rides: the last used agent is the DEVICE's to write (EXP-1158), and the
 * server carries the stored value forward when a save omits it. Every other
 * field encodes exactly as [DeviceLaunchDefaults] always did; decoding is
 * untouched, except NEW-59's explicit `computerUseDisplayId: null` (Auto picked).
 */
internal fun setLaunchDefaultsInput(
    deviceId: String,
    defaults: DeviceLaunchDefaults,
): JsonObject {
    val encoded = launchDefaultsJson
        .encodeToJsonElement(DeviceLaunchDefaults.serializer(), defaults)
        .jsonObject
    return buildJsonObject {
        put("deviceId", deviceId)
        val launchDefaults = encoded - "defaultAgent"
        put(
            "launchDefaults",
            JsonObject(
                // NEW-59: Auto picked = the explicit null that clears the stored display.
                if (defaults.clearComputerUseDisplayId && defaults.computerUseDisplayId == null) {
                    launchDefaults + ("computerUseDisplayId" to JsonNull)
                } else {
                    launchDefaults
                },
            ),
        )
    }
}

@Singleton
class DevicesApi @Inject constructor(private val trpc: TrpcClient) {

    /**
     * `devices.latestVersions` (EXP-485) — the instance's informational
     * `CLIENT_LATEST_VERSION_*` values, the only thing the machine list still
     * needs from tRPC. Input-less: an empty object is dropped from the URL
     * entirely (TrpcClient's omitInputIfEmpty).
     */
    suspend fun latestVersions(accountId: String): DeviceLatestVersions =
        trpc.query(
            accountId,
            path = "devices.latestVersions",
            input = buildJsonObject { },
            inputSerializer = JsonObject.serializer(),
            outputSerializer = DeviceLatestVersions.serializer(),
        )

    /**
     * `devices.createInstallToken` (EXP-1111, EXP-1169): input-less, rate
     * limited per user (429 on a burst). The device-setup block swallows every
     * failure and keeps the plain command.
     */
    suspend fun createInstallToken(accountId: String): InstallToken =
        trpc.mutation(
            accountId,
            path = "devices.createInstallToken",
            input = buildJsonObject { },
            inputSerializer = JsonObject.serializer(),
            outputSerializer = InstallToken.serializer(),
        )

    /** `devices.rename` — the registry label wins over what the relay holds. */
    suspend fun rename(accountId: String, deviceId: String, label: String) {
        trpc.mutationUnit(
            accountId,
            path = "devices.rename",
            input = RenameDeviceInput(deviceId = deviceId, label = label),
            inputSerializer = RenameDeviceInput.serializer(),
        )
    }

    /**
     * `devices.setIcon` (EXP-924) — the machine's display glyph, from the
     * device icon set (contract `deviceIcon`). [icon] = null RESETS it to the
     * kind default; the pick lands back through the devices shape.
     */
    suspend fun setIcon(accountId: String, deviceId: String, icon: String?) {
        trpc.mutationUnit(
            accountId,
            path = "devices.setIcon",
            input = setDeviceIconInput(deviceId, icon),
            inputSerializer = JsonObject.serializer(),
        )
    }

    /**
     * `devices.setDefault` (EXP-622) — make this machine the caller's default,
     * the row every device picker prefills. The server clears the flag on the
     * caller's other machines in the same transaction, so the result arrives
     * through the devices shape rather than this response.
     */
    suspend fun setDefault(accountId: String, deviceId: String, isDefault: Boolean) {
        trpc.mutationUnit(
            accountId,
            path = "devices.setDefault",
            input = SetDefaultInput(deviceId = deviceId, isDefault = isDefault),
            inputSerializer = SetDefaultInput.serializer(),
        )
    }

    /** `devices.removeSignsOut`: the other listed devices a Remove signs out,
     *  in words; null = none. */
    suspend fun removeSignsOut(accountId: String, deviceId: String): String? =
        trpc.query(
            accountId,
            path = "devices.removeSignsOut",
            input = DeviceIdInput(deviceId = deviceId),
            inputSerializer = DeviceIdInput.serializer(),
            outputSerializer = RemoveSignsOut.serializer(),
        ).devices

    /**
     * `devices.remove` — drops the registry row only; a machine whose daemon
     * still runs re-registers itself on its next heartbeat.
     */
    suspend fun remove(accountId: String, deviceId: String) {
        trpc.mutationUnit(
            accountId,
            path = "devices.remove",
            input = DeviceIdInput(deviceId = deviceId),
            inputSerializer = DeviceIdInput.serializer(),
        )
    }

    /**
     * `devices.requestUpdate` — flag a server daemon to self-update on its
     * next heartbeat. [SteerDevice.updateRequested] stays true until the
     * daemon re-registers, whether or not a newer build existed.
     */
    suspend fun requestUpdate(accountId: String, deviceId: String) {
        trpc.mutationUnit(
            accountId,
            path = "devices.requestUpdate",
            input = DeviceIdInput(deviceId = deviceId),
            inputSerializer = DeviceIdInput.serializer(),
        )
    }

    /**
     * `devices.setShared` (EXP-481, FEED-33): toggle ONE team in or out of
     * the share set of one of the caller's SERVER machines. The other teams
     * on the row are untouched; the synced `shared_team_ids` re-renders it.
     */
    suspend fun setShared(accountId: String, deviceId: String, teamId: String, shared: Boolean) {
        trpc.mutationUnit(
            accountId,
            path = "devices.setShared",
            input = SetSharedInput(deviceId = deviceId, teamId = teamId, shared = shared),
            inputSerializer = SetSharedInput.serializer(),
        )
    }

    /**
     * #EXP-2161 (member-space.json `optInCases`): the device OWNER lets
     * [teamId]'s members run their Assistant on [deviceId] (or stops it;
     * members running there end). PRECONDITION_FAILED with the doctor's
     * detail when the machine cannot host them.
     */
    suspend fun setAssistantTeam(accountId: String, deviceId: String, teamId: String, allowed: Boolean) {
        trpc.mutationUnit(
            accountId,
            path = "devices.setAssistantTeam",
            input = SetAssistantTeamInput(deviceId, teamId, allowed),
            inputSerializer = SetAssistantTeamInput.serializer(),
        )
    }

    /**
     * #EXP-2231 (device-sandbox.json `toggleCases`): the device's OWNER turns
     * the sandbox on or off; a team OWNER only on, naming their row [rowId]
     * of the machine. The synced `sandbox` re-renders the switch.
     */
    suspend fun setSandbox(accountId: String, deviceId: String, sandbox: Boolean, rowId: String? = null) {
        trpc.mutationUnit(
            accountId,
            path = "devices.setSandbox",
            input = SetSandboxInput(deviceId, sandbox, rowId),
            inputSerializer = SetSandboxInput.serializer(),
        )
    }

    /** #EXP-2231 (`hostCases`): the owner's allowed hosts, each already
     *  through `DeviceSandbox.validHost` (the server checks again). */
    suspend fun setSandboxHosts(accountId: String, deviceId: String, hosts: List<String>) {
        trpc.mutationUnit(
            accountId,
            path = "devices.setSandboxHosts",
            input = SetSandboxHostsInput(deviceId, hosts),
            inputSerializer = SetSandboxHostsInput.serializer(),
        )
    }

    /**
     * #EXP-2248 (device-models.json): the device's OWNER queues a model
     * command ([action] = download | retry | remove | activate) on a capable
     * device; the device runs it and re-reports through the synced row.
     */
    suspend fun modelCommand(
        accountId: String,
        deviceId: String,
        action: String,
        modelId: String,
        fromDeviceId: String? = null,
    ) {
        trpc.mutationUnit(
            accountId,
            path = "devices.modelCommand",
            input = ModelCommandInput(deviceId, action, modelId, fromDeviceId),
            inputSerializer = ModelCommandInput.serializer(),
        )
    }

    /**
     * #EXP-2302 (device-models.json STORAGE): owner-only, input-less: the
     * private `ui` items of the CALLER's devices, which `devices.models` no
     * longer syncs; deviceId → items.
     */
    suspend fun privateModels(accountId: String): Map<String, List<com.exponential.app.domain.DeviceModels.Item>> {
        val answer = trpc.query(
            accountId,
            path = "devices.privateModels",
            input = buildJsonObject { },
            inputSerializer = JsonObject.serializer(),
            outputSerializer = JsonObject.serializer(),
        )
        return com.exponential.app.domain.DeviceModels.privateItems(answer)
    }

    /** #EXP-2161: a team OWNER switches members' Assistants off on a
     *  teammate's device row [rowId] (off only). */
    suspend fun dropAssistantTeam(accountId: String, rowId: String, teamId: String) {
        trpc.mutationUnit(
            accountId,
            path = "devices.dropAssistantTeam",
            input = DropShareInput(id = rowId, teamId = teamId),
            inputSerializer = DropShareInput.serializer(),
        )
    }

    /**
     * `devices.dropShare` (FEED-149): a team OWNER drops a TEAMMATE's machine
     * [rowId] from [teamId]'s share set (FORBIDDEN for anyone else). The
     * synced `shared_team_ids` drops the row from the Team devices list.
     */
    suspend fun dropShare(accountId: String, rowId: String, teamId: String) {
        trpc.mutationUnit(
            accountId,
            path = "devices.dropShare",
            input = DropShareInput(id = rowId, teamId = teamId),
            inputSerializer = DropShareInput.serializer(),
        )
    }

    /**
     * `devices.setLaunchDefaults` (EXP-481) — edit a machine's
     * server-authoritative per-agent coding defaults. Works with the machine
     * OFFLINE: the row is the truth and the machine's settings.json converges
     * on its next heartbeat (a relay nudge makes an online one immediate).
     * UI edits deliberately omit the device-push CAS stamp — unconditional
     * last-write-wins between humans.
     */
    suspend fun setLaunchDefaults(
        accountId: String,
        deviceId: String,
        defaults: DeviceLaunchDefaults,
    ) {
        trpc.mutationUnit(
            accountId,
            path = "devices.setLaunchDefaults",
            input = setLaunchDefaultsInput(deviceId = deviceId, defaults = defaults),
            inputSerializer = JsonObject.serializer(),
        )
    }

    /**
     * `devices.createCommand` (EXP-481) — queue a command for the machine.
     * Durable: an OFFLINE machine runs it when it returns (the sheet says so
     * instead of blocking). Build the payload with [agentLoginCommand],
     * [agentLoginCodeCommand], [agentProfileSignOutCommand], [agentUpdateCommand] or
     * [agentProfileRemoveCommand] — the worktree kinds are no longer emitted
     * from here (see the file header).
     */
    suspend fun createCommand(
        accountId: String,
        command: JsonObject,
    ): CreatedCommand =
        trpc.mutation(
            accountId,
            path = "devices.createCommand",
            input = command,
            inputSerializer = JsonObject.serializer(),
            outputSerializer = CreatedCommand.serializer(),
        )

    /** `devices.getCommand` — the issuing UI's poll target while a command runs. */
    suspend fun getCommand(accountId: String, commandId: String): DeviceCommandDto =
        trpc.query(
            accountId,
            path = "devices.getCommand",
            input = CommandIdInput(commandId = commandId),
            inputSerializer = CommandIdInput.serializer(),
            outputSerializer = DeviceCommandDto.serializer(),
        )
}

/**
 * The `agent_login` input for [DevicesApi.createCommand] (EXP-484) — ask the
 * machine to run [agent]'s OWN sign-in flow and publish the login URL (plus
 * the codex device code) back as the command result. [switchAccount] signs the
 * current account out first.
 *
 * The login lands on the profile whose EMAIL it signs in as (a new email adds
 * one); [profileId] only names the login the sign-in was FOR, so the device can
 * tell a duplicate apart. Absent = "Add account".
 *
 * EXP-1533/EXP-1626: [longLived] (claude) = "Persist login": a one-year
 * `claude setup-token` attached to the EXISTING profile [profileId] through
 * the same link + code flow. Add account and Sign in never send it (the
 * normal browser login).
 */
fun agentLoginCommand(
    deviceId: String,
    agent: String,
    switchAccount: Boolean,
    profileId: String? = null,
    longLived: Boolean = false,
): JsonObject =
    buildJsonObject {
        put("deviceId", deviceId)
        put("kind", "agent_login")
        put("agent", agent)
        put("switch", switchAccount)
        profileId?.trim()?.takeIf { it.isNotEmpty() }?.let { put("profileId", it) }
        if (longLived) put("longLived", true)
    }

/**
 * The `agent_login_cancel` input for [DevicesApi.createCommand] (EXP-1626) —
 * the requester closed its sign-in sheet before the login landed: the machine
 * stops the `agent_login` run [loginCommandId] (its `claude setup-token`
 * child is killed and its staging dropped) unless a code was already handed
 * to it; a row the machine never picked up is failed server-side.
 */
fun agentLoginCancelCommand(deviceId: String, agent: String, loginCommandId: String): JsonObject =
    buildJsonObject {
        put("deviceId", deviceId)
        put("kind", "agent_login_cancel")
        put("agent", agent)
        put("loginCommandId", loginCommandId)
    }

/**
 * The `agent_profile_remove` input for [DevicesApi.createCommand] (EXP-862) —
 * the machine deletes ITS OWN copy of the login [profileId] for [agent]: the
 * agent CLI's config dir for that profile (credentials included) and its index
 * row. The ACCOUNT is untouched — no `codex logout` is ever run, which would
 * revoke it server-wide, and nothing about it leaves the machine.
 */
fun agentProfileRemoveCommand(deviceId: String, agent: String, profileId: String): JsonObject =
    buildJsonObject {
        put("deviceId", deviceId)
        put("kind", "agent_profile_remove")
        put("agent", agent)
        put("profileId", profileId)
    }

/**
 * The `agent_profile_sign_out` input for [DevicesApi.createCommand] (EXP-1137) —
 * the machine signs the login [profileId] for [agent] OUT and keeps its row:
 * claude's own `auth logout` inside that profile's config dir, codex's
 * credential file deleted (never `codex logout`). The ACCOUNT is untouched.
 */
fun agentProfileSignOutCommand(deviceId: String, agent: String, profileId: String): JsonObject =
    buildJsonObject {
        put("deviceId", deviceId)
        put("kind", "agent_profile_sign_out")
        put("agent", agent)
        put("profileId", profileId)
    }

/**
 * The `agent_login_code` input for [DevicesApi.createCommand] (EXP-765) — hand
 * the authorization code the browser showed back to the sign-in still waiting
 * on the machine, which types it into that login's prompt. The server trims
 * [code] and refuses an empty one.
 */
fun agentLoginCodeCommand(deviceId: String, agent: String, code: String): JsonObject =
    buildJsonObject {
        put("deviceId", deviceId)
        put("kind", "agent_login_code")
        put("agent", agent)
        put("code", code)
    }

/**
 * The `agent_usage_refresh` input for [DevicesApi.createCommand] (EXP-747 C4,
 * EXP-829) — ask the machine to re-read [agent]'s usage for [profileId] past
 * the shared TTL (never past its own rate-limit floor; the device answers by
 * re-reporting on its next heartbeat, not through the command result).
 */
fun agentUsageRefreshCommand(deviceId: String, agent: String, profileId: String): JsonObject =
    buildJsonObject {
        put("deviceId", deviceId)
        put("kind", "agent_usage_refresh")
        put("agent", agent)
        put("profileId", profileId)
    }

/**
 * Whether [version] compares below [latest] (both `major.minor.patch`).
 * Missing or unparseable on either side = no hint, never a false alarm.
 * Mirrors `updateAvailable` in apps/web/src/components/my-machines.tsx.
 */
fun deviceUpdateAvailable(version: String?, latest: String?): Boolean {
    val have = parseVersionTuple(version) ?: return false
    val want = parseVersionTuple(latest) ?: return false
    for (i in 0 until 3) {
        if (have[i] != want[i]) return have[i] < want[i]
    }
    return false
}

// `major[.minor[.patch]]` with any `-rc1`/`+build` suffix stripped, missing
// components read as 0 — the web `parseVersionTuple` rules, so both clients
// hint on exactly the same version pairs.
internal fun parseVersionTuple(version: String?): List<Int>? {
    val core = version?.trim()?.takeWhile { it != '-' && it != '+' } ?: return null
    val parts = core.split(".")
    val major = parts.getOrNull(0)?.toIntOrNull() ?: return null
    return listOf(major, parts.getOrNull(1)?.toIntOrNull() ?: 0, parts.getOrNull(2)?.toIntOrNull() ?: 0)
}

/**
 * The `agent_update` input for [DevicesApi.createCommand] (EXP-1196/1218):
 * the machine runs [agent]'s OWN self-updater (`claude update` / `codex
 * update`) and completes the row with the version move. The readiness block's
 * `update` action — the only one besides `sign_in` another device may run.
 */
fun agentUpdateCommand(deviceId: String, agent: String): JsonObject =
    buildJsonObject {
        put("deviceId", deviceId)
        put("kind", "agent_update")
        put("agent", agent)
    }
