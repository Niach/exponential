package com.exponential.app.ui.session

import androidx.compose.foundation.layout.fillMaxSize

import androidx.compose.foundation.layout.statusBarsPadding

import androidx.compose.material3.Icon
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.shape.RoundedCornerShape
import com.exponential.app.domain.CloudDevice
import com.exponential.app.ui.theme.GlassTokens
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.data.api.AgentLaunchDefaults
import com.exponential.app.data.api.DeviceLaunchDefaults
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.api.deviceUpdateAvailable
import com.exponential.app.domain.DeviceReadiness
import com.exponential.app.domain.DeviceSandbox
import com.exponential.app.domain.DevicesList
import com.exponential.app.domain.GenuiModel
import com.exponential.app.domain.MemberSpace
import com.exponential.app.domain.DomainContract
import com.exponential.app.ui.components.ClaimedFailedActionToast
import com.exponential.app.ui.components.CloudDeviceSections
import com.exponential.app.ui.components.LocalCloudDeviceSource
import com.exponential.app.ui.components.CLI_DEFAULT_EFFORT
import com.exponential.app.ui.components.COMPUTER_USE_MODEL_LABEL
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.ui.components.DangerZoneSection
import com.exponential.app.ui.components.DeviceReadinessBlock
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GlassSheet
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.IconPicker
import com.exponential.app.ui.components.InlineSpinner
import com.exponential.app.ui.components.LaunchOptionsSection
import com.exponential.app.ui.components.LaunchOptionsVariant
import com.exponential.app.ui.components.OptionGroup
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SheetHeight
import com.exponential.app.ui.components.SwitchRow
import com.exponential.app.ui.components.defaultModelFor
import com.exponential.app.ui.components.ModelPickerRow
import com.exponential.app.ui.components.WorkScreenPickerRow
import com.exponential.app.ui.components.seedModel
import com.exponential.app.ui.components.deviceIconName
import com.exponential.app.ui.components.effortValuesFor
import com.exponential.app.ui.components.seedComputerUseModel
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.issue.NeedsInputAmber
import com.exponential.app.ui.theme.glassGroup
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.components.PromptAlert
import com.exponential.app.domain.Prompts
import com.exponential.app.domain.WorkScreen

// The device-settings sheet (EXP-481) — the mobile twin of the web dialog,
// styled like the Start-coding sheet (EXP-208/EXP-211 chrome: full height,
// status-bar inset, no drag handle). Replaces the Rename menu entry: name,
// the EXP-622 default-machine toggle (which machine every device picker
// prefills), team sharing (server machines only — the toggle was web-only
// before) and the machine's per-agent launch defaults (SERVER-authoritative:
// editable while the machine is OFFLINE, it converges on return). The
// EXP-909 follow-up added its last two sections: Update (server daemons
// only) and Remove, which used to hang off the device row's ⋯ menu — the row
// keeps ONE control now, the gear that opens this sheet.
//
// EXP-1043 (EXP-1020's Android half): ONE layout on the four clients. No
// worktrees — a machine's worktrees are a LOCAL surface, the IDE's own, and
// the remote command queue that drove them from here went with them.
// #EXP-2519: "Remove device" is the sheet's Danger zone (devices-list.json
// `dangerZone`), the same band + row as team General's Delete team.
//
// EXP-490: settings sheet, not a form — there is no Cancel and no Save. Edits
// AUTO-SAVE (debounced in the ViewModel, flushed on blur and on dismiss), and
// the fields track the LIVE synced row: every delta reseeds them, EXCEPT while
// an edit of that section is pending (a save in flight, or the name field
// focused), which would stomp what the user is doing.

/** `devices.rename` caps the label at 255 chars server-side. */
private const val MAX_DEVICE_LABEL = 255

@Composable
fun DeviceSettingsSheet(
    device: SteerDevice,
    onDismiss: () -> Unit,
    /**
     * The registry mutations Update and Remove ride (they were the row's, and
     * moved in here with the rest of curating a machine). On the Devices tab
     * this resolves to the SAME instance the list holds, so a request in
     * flight disables both surfaces at once.
     */
    agentsViewModel: AgentsViewModel = hiltViewModel(),
    /** #EXP-2549: the device's settings as a PAGE of the settings list (the
     *  device's name in the top bar, its description first, [onDismiss] =
     *  back) instead of the sheet. */
    asPage: Boolean = false,
) {
    // #EXP-2782 (no active account): the Devices list holds every signed-in
    // server's devices, so the sheet reads and writes the DEVICE's server:
    // its view models (and every one inside) live in that account's scope.
    val account = agentsViewModel.accountOf(device.deviceId)
    if (account == null) {
        DeviceSettingsSheetBody(device, onDismiss, hiltViewModel(), agentsViewModel, hiltViewModel(), asPage)
    } else {
        com.exponential.app.navigation.AccountScope(account) {
            DeviceSettingsSheetBody(
                device = device,
                onDismiss = onDismiss,
                viewModel = hiltViewModel(key = "device-settings:$account"),
                agentsViewModel = agentsViewModel,
                modelsViewModel = hiltViewModel(key = "device-models:$account"),
                asPage = asPage,
            )
        }
    }
}

@Composable
private fun DeviceSettingsSheetBody(
    device: SteerDevice,
    onDismiss: () -> Unit,
    viewModel: DeviceSettingsViewModel,
    agentsViewModel: AgentsViewModel,
    /** #EXP-2302: the viewer's own devices + their private `ui` models. */
    modelsViewModel: DeviceModelsViewModel,
    asPage: Boolean,
) {

    LaunchedEffect(device.rowId) { viewModel.bind(device.rowId) }
    // #EXP-2302 (device-models.json STORAGE + PEERS): only an OWN device
    // reads the private `ui` models (owner-only `devices.privateModels`).
    DisposableEffect(device.isMine) {
        if (device.isMine) modelsViewModel.follow()
        onDispose { modelsViewModel.unfollow() }
    }
    val ownDevices by modelsViewModel.ownDevices.collectAsStateWithLifecycle()
    val privateModels by modelsViewModel.privateModels.collectAsStateWithLifecycle()
    val owned = remember(device, ownDevices, privateModels) { ownerModels(device, ownDevices, privateModels) }

    val teams by viewModel.teams.collectAsStateWithLifecycle()
    val nameBusy by viewModel.nameBusy.collectAsStateWithLifecycle()
    val shareBusy by viewModel.shareBusy.collectAsStateWithLifecycle()
    val defaultBusy by viewModel.defaultBusy.collectAsStateWithLifecycle()
    val latestVersions by agentsViewModel.latestVersions.collectAsStateWithLifecycle()
    val deviceBusy by agentsViewModel.deviceBusy.collectAsStateWithLifecycle()
    // FEED-79: every failed write or command here is ONE error toast.
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    ClaimedFailedActionToast(failure, viewModel::claimFailure)
    val deviceFailure by agentsViewModel.failure.collectAsStateWithLifecycle()
    ClaimedFailedActionToast(deviceFailure, agentsViewModel::claimFailure)
    val commandStates by viewModel.commandStates.collectAsStateWithLifecycle()
    // #EXP-2161: members' Assistants (the opt-in rows, `copy.members`).
    val assistantsBusy by viewModel.assistantsBusy.collectAsStateWithLifecycle()
    val spaceMembers by viewModel.members.collectAsStateWithLifecycle()
    val removingSpace by viewModel.removingSpace.collectAsStateWithLifecycle()
    var optInTeam by remember { mutableStateOf<String?>(null) }
    // #EXP-2231 (device-sandbox.json): the off confirm and the first-share
    // confirm (the team waiting on it).
    val sandboxBusy by viewModel.sandboxBusy.collectAsStateWithLifecycle()
    var confirmSandboxOff by remember { mutableStateOf(false) }
    var shareConfirm by remember { mutableStateOf<String?>(null) }
    DisposableEffect(device.rowId, device.isServer) {
        viewModel.followMembers(device.rowId.takeIf { device.isServer })
        onDispose { viewModel.followMembers(null) }
    }
    optInTeam?.let { teamId ->
        PromptAlert(
            prompt = MemberSpace.optInPrompt(),
            onDismiss = { optInTeam = null },
            handlers = mapOf(
                MemberSpace.ACTION_ALLOW to {
                    viewModel.setAssistantTeam(device.deviceId, teamId, true) { optInTeam = null }
                },
            ),
            loading = MemberSpace.ACTION_ALLOW.takeIf { assistantsBusy },
            testTags = mapOf(MemberSpace.ACTION_ALLOW to "member-space-allow"),
        )
    }

    if (confirmSandboxOff) {
        PromptAlert(
            prompt = DeviceSandbox.offPrompt(),
            onDismiss = { confirmSandboxOff = false },
            handlers = mapOf(
                DeviceSandbox.ACTION_OFF to {
                    viewModel.setSandbox(device.deviceId, false) { confirmSandboxOff = false }
                },
            ),
            loading = DeviceSandbox.ACTION_OFF.takeIf { sandboxBusy },
            testTags = mapOf(DeviceSandbox.ACTION_OFF to "device-sandbox-off-confirm"),
        )
    }
    shareConfirm?.let { teamId ->
        PromptAlert(
            prompt = DeviceSandbox.sharePrompt(teams.firstOrNull { it.id == teamId }?.name.orEmpty()),
            onDismiss = { shareConfirm = null },
            handlers = mapOf(
                DeviceSandbox.ACTION_SHARE to {
                    viewModel.setShared(device.deviceId, teamId, true)
                    shareConfirm = null
                },
            ),
            testTags = mapOf(DeviceSandbox.ACTION_SHARE to "device-sandbox-share-confirm"),
        )
    }

    // A rename/remove/update on THIS machine is in flight: its controls stay
    // put but disable until the change lands.
    val deviceMutating = device.deviceId in deviceBusy
    // A server runs the CLI, a desktop the IDE — each compares against its own
    // channel's advertised latest.
    val latestVersion = if (device.isServer) latestVersions.cli else latestVersions.desktop
    val outdated = deviceUpdateAvailable(device.version, latestVersion)

    var label by remember { mutableStateOf(device.deviceLabel.ifBlank { device.deviceId }) }
    var nameFocused by remember { mutableStateOf(false) }
    // EXP-924: the optimistic icon pick, drawn over the synced row until the
    // write's own delta arrives (which clears it) — or until it fails, when the
    // picker hands the previous value back.
    var iconPick by remember(device.rowId) { mutableStateOf<String?>(null) }
    var editableAgents by remember { mutableStateOf(editableAgents(device)) }
    // EXP-1158: the machine's LAST USED agent — read-only here, only the
    // device writes it. It opens the agent tab.
    var lastUsedAgent by remember { mutableStateOf(seededDefaultAgent(device, editableAgents)) }
    var agentTab by remember { mutableStateOf(lastUsedAgent) }
    var drafts by remember {
        mutableStateOf(editableAgents.associateWith { agentDraft(device, it) })
    }
    // EXP-1196: the device-level Computer use switch. Null = never set (OFF),
    // echoed as absent, which the server stores as off too.
    var computerUse by remember { mutableStateOf(device.launchDefaults?.computerUse) }
    // EXP-1236: the alias the run's screen-driving subagents run on — the
    // picker row under the switch (only while it is on), saved beside it.
    // Always a contract value here (the seed clamps to the default).
    var computerUseModel by remember {
        mutableStateOf(seedComputerUseModel(device.launchDefaults?.computerUseModel))
    }
    // NEW-59: the Work screen (a display id, #FEED-161; null = Auto), the row
    // under the model row. Picking Auto sends the explicit null that clears
    // the stored one; otherwise null stays absent (carried forward).
    var computerUseDisplayId by remember { mutableStateOf(device.launchDefaults?.computerUseDisplayId) }
    var clearComputerUseDisplayId by remember { mutableStateOf(false) }
    // #EXP-2524 (genui-model.json): the genUI model (null = Off) and its
    // fallback (always a value: the stored one, else the contract default),
    // both clamped; every save sends both, the fallback even while Off.
    var genuiModel by remember { mutableStateOf(seedGenuiSettings(device).genuiModel) }
    var genuiFallback by remember { mutableStateOf(GenuiModel.fallbackValue(seedGenuiSettings(device))) }
    // "Remove device" waiting on its confirm. The sheet needs no dismiss of
    // its own afterwards: the caller re-resolves the live row, which is gone.
    var confirmRemove by remember { mutableStateOf(false) }
    // The readiness block's `sign_in`: the ONE remote sign-in sheet.
    var loginTarget by remember { mutableStateOf<AgentLoginTarget?>(null) }
    // #EXP-2369: the cloud limit Alert's `Use own account` — the Devices
    // card's Add account (agent pick), then the same sign-in sheet.
    var addAccountOpen by remember { mutableStateOf(false) }
    // A cloud_devices row names this devices row = a cloud device (#EXP-2369).
    val cloudView = device.rowId?.let { LocalCloudDeviceSource.current.view(it) }

    // Live reseeds. The name only re-seeds while the field is idle, the
    // defaults only while nothing of theirs is queued or in flight — otherwise
    // the echo of the user's own save would land back on top of a newer edit.
    LaunchedEffect(device.deviceLabel) {
        if (!nameFocused && !viewModel.hasPendingRename()) {
            label = device.deviceLabel.ifBlank { device.deviceId }
        }
    }
    // The synced icon moved (our own write landing, or another client's) — the
    // row is the truth again, so the optimistic pick steps aside.
    LaunchedEffect(device.icon) { iconPick = null }
    LaunchedEffect(device.launchDefaults, device.agents, device.unauthedAgents) {
        if (!viewModel.hasPendingDefaults()) {
            editableAgents = editableAgents(device)
            lastUsedAgent = seededDefaultAgent(device, editableAgents)
            drafts = editableAgents.associateWith { agentDraft(device, it) }
            computerUse = device.launchDefaults?.computerUse
            computerUseModel = seedComputerUseModel(device.launchDefaults?.computerUseModel)
            computerUseDisplayId = device.launchDefaults?.computerUseDisplayId
            clearComputerUseDisplayId = false
            genuiModel = seedGenuiSettings(device).genuiModel
            genuiFallback = GenuiModel.fallbackValue(seedGenuiSettings(device))
            if (agentTab !in editableAgents) agentTab = editableAgents.first()
        }
    }

    // Last chance for a debounce that hasn't elapsed (the ViewModel flushes on
    // a scope that survives this composable).
    DisposableEffect(Unit) {
        onDispose { viewModel.flushPending() }
    }

    /** Queue the WHOLE edited struct — `setLaunchDefaults` replaces the stored object. */
    fun queueDefaults(
        next: Map<String, AgentDraft> = drafts,
        nextComputerUse: Boolean? = computerUse,
        nextComputerUseModel: String = computerUseModel,
        nextComputerUseDisplayId: String? = computerUseDisplayId,
        nextClearComputerUseDisplayId: Boolean = clearComputerUseDisplayId,
        nextGenuiModel: String? = genuiModel,
        nextGenuiFallback: String = genuiFallback,
    ) {
        viewModel.queueDefaults(
            device.deviceId,
            buildDefaults(
                editableAgents,
                next,
                computerUse = nextComputerUse,
                computerUseModel = nextComputerUseModel,
                computerUseDisplayId = nextComputerUseDisplayId,
                clearComputerUseDisplayId = nextClearComputerUseDisplayId,
                genuiModel = nextGenuiModel,
                genuiFallback = nextGenuiFallback,
            ),
        )
    }

    fun pickComputerUseDisplayId(next: String?) {
        computerUseDisplayId = next
        clearComputerUseDisplayId = next == null
        queueDefaults(nextComputerUseDisplayId = next, nextClearComputerUseDisplayId = next == null)
    }

    fun editDraft(agent: String, edit: (AgentDraft) -> AgentDraft) {
        val next = drafts + (agent to edit(drafts[agent] ?: agentDraft(device, agent)))
        drafts = next
        queueDefaults(next = next)
    }

    // EXP-686: the static sheet title — the machine's own name is the editable
    // field right below it. EXP-694: no bottom button at all — edits save
    // themselves, so a "Done" that only dismissed duplicated the drag handle.
    DeviceSettingsChrome(asPage = asPage, name = device.deviceLabel.ifBlank { device.deviceId }, onDismiss = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .verticalScroll(rememberScrollState()),
        ) {
            Column(modifier = Modifier.fillMaxWidth()) {
                // ── Name ─────────────────────────────────────────────────
                // EXP-924: ONE identity row — the icon picker then the name, the
                // board form's layout (a machine IS its glyph and its name). A
                // pick writes straight through and is drawn optimistically until
                // the devices shape echoes it back; a failure reverts and is an
                // error toast, like a failed rename (FEED-79).
                // P27: no "Name" header — the identity row needs none (web).
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                ) {
                    // #EXP-2369 (cloud-device.json `kindIcons`): a cloud device
                    // wears the `cloud` glyph, which is NEVER pickable — drawn
                    // plain in the picker's place, nothing to open.
                    if (cloudView != null) {
                        val shape = RoundedCornerShape(GlassTokens.RowRadius)
                        Box(
                            modifier = Modifier
                                .size(36.dp)
                                .border(1.dp, MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Quaternary), shape)
                                .testTag("device-settings-cloud-icon"),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                ExpIcons.byName(CloudDevice.kindIcon("cloud")) ?: ExpIcons.uiCloud,
                                contentDescription = CloudDevice.Copy.TITLE,
                                tint = MaterialTheme.colorScheme.primary,
                                modifier = Modifier.size(20.dp),
                            )
                        }
                    } else {
                        IconPicker(
                            // The RESOLVED name, so a machine that never picked one
                            // shows its kind default selected rather than nothing.
                            selected = deviceIconName(iconPick ?: device.icon, device.isServer),
                            onSelect = { picked ->
                                val previous = iconPick
                                iconPick = picked
                                agentsViewModel.setDeviceIcon(device.deviceId, picked) {
                                    iconPick = previous
                                }
                            },
                            pickable = ExpIcons.devicePickable,
                        )
                    }
                    Column(modifier = Modifier.weight(1f).glassGroup()) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            GlassTextField(
                                value = label,
                                onValueChange = { next ->
                                    label = next.take(MAX_DEVICE_LABEL)
                                    viewModel.queueRename(
                                        device.deviceId,
                                        label.trim()
                                            .takeIf { it.isNotEmpty() && it != device.deviceLabel },
                                    )
                                },
                                singleLine = true,
                                // Inside the group — the group owns the chrome.
                                bordered = false,
                                modifier = Modifier
                                    .weight(1f)
                                    .onFocusChanged {
                                        nameFocused = it.isFocused
                                        if (!it.isFocused) {
                                            // A rename that arrived while focused
                                            // was deliberately skipped — catch up
                                            // unless an edit is owed.
                                            val hadPending = viewModel.hasPendingRename()
                                            viewModel.flushPending()
                                            if (!hadPending) {
                                                label = device.deviceLabel
                                                    .ifBlank { device.deviceId }
                                            }
                                        }
                                    },
                            )
                            if (nameBusy) {
                                InlineSpinner(
                                    // The 14dp box keeps its 2dp end inset: a 12dp ring at its top start.
                                    modifier = Modifier.size(14.dp).padding(end = 2.dp, bottom = 2.dp),
                                    size = 12.dp,
                                    strokeWidth = 2.dp,
                                    color = MaterialTheme.colorScheme.onSurface,
                                )
                                Spacer(Modifier.width(12.dp))
                            }
                        }
                    }
                }
                Spacer(Modifier.height(8.dp))

                // ── Cloud device (#EXP-2369, cloud-device.json) ──────────
                // Badges, the hours Alert and Usage: a device with a
                // cloud_devices row (its devices row id) is a cloud device.
                cloudView?.let { cloud ->
                    // `Use own account` = THIS device's Add account sign-in
                    // (the person's own subscription on the cloud device).
                    CloudDeviceSections(
                        cloud,
                        device.version,
                        Modifier.padding(bottom = 8.dp),
                        onOwnAccount = { addAccountOpen = true },
                    )
                }

                // ── Default machine (EXP-622) ───────────────────────────
                OptionGroup {
                    SwitchRow(
                        title = "Default device",
                        checked = device.isDefault,
                        onCheckedChange = { next ->
                            viewModel.setDefault(device.deviceId, next)
                        },
                        enabled = !defaultBusy,
                    )
                }
                Spacer(Modifier.height(8.dp))

                // ── Sharing (server machines only, EXP-432/EXP-481/FEED-33) ─
                // One switch per team, rendered straight off the live row like
                // the default-device toggle: a machine may be shared with
                // several teams at once.
                if (device.isServer) {
                    SectionHeader("Sharing", modifier = Modifier.padding(horizontal = 16.dp))
                    OptionGroup {
                        // EXP-994: a grouped list of rows carries a hairline
                        // between them — a stack of bare switches read as one
                        // control with several thumbs.
                        teams.forEachIndexed { index, team ->
                            if (index > 0) GroupDivider()
                            SwitchRow(
                                title = team.name,
                                checked = device.sharedTeamIds.contains(team.id),
                                onCheckedChange = { next ->
                                    // #EXP-2231: the first share turns the
                                    // sandbox on, so it asks first.
                                    if (DeviceSandbox.shareNeedsConfirm(device.sharedTeamIds, device.sandbox, next)) {
                                        shareConfirm = team.id
                                    } else {
                                        viewModel.setShared(device.deviceId, team.id, next)
                                    }
                                },
                                enabled = !shareBusy,
                            )
                            // #EXP-2161 (member-space.json): members'
                            // Assistants, under each shared team's switch.
                            if (device.sharedTeamIds.contains(team.id)) {
                                val checked = device.assistantTeamIds.contains(team.id)
                                val optIn = MemberSpace.optInRow(checked, device.kind, device.doctor)
                                GroupDivider()
                                SwitchRow(
                                    title = MemberSpace.Copy.OPT_IN,
                                    description = if (optIn.disabled) optIn.detail else null,
                                    checked = checked,
                                    onCheckedChange = { next ->
                                        if (next) optInTeam = team.id
                                        else viewModel.setAssistantTeam(device.deviceId, team.id, false)
                                    },
                                    enabled = !optIn.disabled && !assistantsBusy,
                                    // Indented under its team (web `pl-8`).
                                    modifier = Modifier.padding(start = 16.dp).testTag("device-settings-assistants-${team.id}"),
                                )
                            }
                        }
                    }
                    Text(
                        "Teammates of a shared team can start sessions on this " +
                            "device. Sessions are attributed to whoever starts them.",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        modifier = Modifier.padding(horizontal = 32.dp, vertical = 2.dp),
                    )
                    Spacer(Modifier.height(8.dp))
                    // #EXP-2231: the Sandbox group, right under Sharing.
                    DeviceSandboxGroup(
                        checked = device.sandbox,
                        owner = device.isMine,
                        badge = DeviceSandbox.badge(device),
                        hosts = device.sandboxHosts,
                        busy = sandboxBusy,
                        onToggle = { next ->
                            if (next) viewModel.setSandbox(device.deviceId, true) else confirmSandboxOff = true
                        },
                        onHosts = { hosts -> viewModel.setSandboxHosts(device.deviceId, hosts) },
                    )
                    Spacer(Modifier.height(8.dp))
                    // #EXP-2161: `copy.members`, who runs their Assistant here.
                    if (spaceMembers.isNotEmpty()) {
                        SectionHeader(MemberSpace.Copy.MEMBERS, modifier = Modifier.padding(horizontal = 16.dp))
                        OptionGroup {
                            spaceMembers.forEachIndexed { index, member ->
                                if (index > 0) GroupDivider()
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(horizontal = 16.dp, vertical = 8.dp)
                                        .testTag("member-space-${member.spaceId}"),
                                ) {
                                    Text(
                                        member.name,
                                        style = MaterialTheme.typography.bodyLarge,
                                        maxLines = 1,
                                        overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                                        modifier = Modifier.weight(1f),
                                    )
                                    GlassPill(
                                        MemberSpace.Copy.REMOVE,
                                        size = PillSize.Sm,
                                        onClick = { viewModel.removeSpace(member.spaceId) },
                                        enabled = removingSpace == null,
                                        loading = removingSpace == member.spaceId,
                                    )
                                }
                            }
                        }
                        Spacer(Modifier.height(8.dp))
                    }
                }

                // ── Readiness (EXP-1196/1218/1219) ──────────────────────
                // THE device readiness block, off the synced doctor — a phone
                // is always ANOTHER device, so only `update` and `sign_in`
                // carry a pill. The Computer use switch is the block's own
                // row and rides the same whole-object defaults save. An older
                // build (doctor = null) renders no block, just the switch.
                val doctor = device.doctor
                if (doctor != null) {
                    val busyKeys = doctor.items.mapNotNull { item ->
                        item.key.takeIf {
                            commandStates[agentUpdateCommandKey(device.deviceId, it)].let { state ->
                                state is DeviceCommandUiState.Sending ||
                                    state is DeviceCommandUiState.Running
                            }
                        }
                    }.toSet()
                    DeviceReadinessBlock(
                        groups = DeviceReadiness.groups(
                            doctor,
                            remote = true,
                            computerUseOn = computerUse,
                        ),
                        onAction = { row ->
                            when (row.action) {
                                DeviceReadiness.ACTION_UPDATE ->
                                    viewModel.agentUpdate(device.deviceId, row.key, device.online)
                                DeviceReadiness.ACTION_SIGN_IN ->
                                    loginTarget = AgentLoginTarget(device = device, agent = row.key)
                            }
                        },
                        onComputerUseChange = { next ->
                            computerUse = next
                            queueDefaults(nextComputerUse = next)
                        },
                        busyKeys = busyKeys,
                        computerUseModel = computerUseModel,
                        onComputerUseModelChange = { next ->
                            computerUseModel = next
                            queueDefaults(nextComputerUseModel = next)
                        },
                        workScreenDisplays = doctor.displays,
                        computerUseDisplayId = computerUseDisplayId,
                        onComputerUseDisplayChange = ::pickComputerUseDisplayId,
                        // #EXP-1514: its `agent_space` row is `ok`.
                        workScreenSpaceOffered = WorkScreen.spaceOffered(doctor),
                    )
                } else {
                    OptionGroup {
                        SwitchRow(
                            title = "Computer use",
                            checked = computerUse == true,
                            onCheckedChange = { next ->
                                computerUse = next
                                queueDefaults(nextComputerUse = next)
                            },
                        )
                        // EXP-1236: the model picker under the bare switch too,
                        // while it is on.
                        if (computerUse == true) {
                            GroupDivider()
                            ModelPickerRow(
                                label = COMPUTER_USE_MODEL_LABEL,
                                agent = DEFAULT_AGENT,
                                value = computerUseModel,
                                onSelect = { next ->
                                    computerUseModel = next
                                    queueDefaults(nextComputerUseModel = next)
                                },
                            )
                            // NEW-59: the Work screen under the model row
                            // (#EXP-1514: no doctor = no space offered).
                            GroupDivider()
                            WorkScreenPickerRow(
                                displays = null,
                                value = computerUseDisplayId,
                                onSelect = ::pickComputerUseDisplayId,
                            )
                        }
                    }
                }
                // ── genUI (#EXP-2524, genui-model.json) ──────────────────
                // Directly after Computer use. A phone is never the device
                // (local = false); offline still edits (it applies later).
                Spacer(Modifier.height(8.dp))
                DeviceGenuiSection(
                    view = GenuiModel.view(
                        GenuiModel.Context(
                            settings = GenuiModel.Settings(genuiModel, genuiFallback),
                            models = owned.models,
                            claudeSignedIn = GenuiModel.claudeSignedIn(device.agentAccounts),
                            local = false,
                            owner = device.isMine,
                            online = device.online,
                            capable = device.caps.orEmpty().contains(GenuiModel.CAP),
                            device = device.deviceLabel.ifBlank { device.deviceId },
                            peers = owned.peers,
                        ),
                    ),
                    onModelChange = { next ->
                        // Off is never stored: it rides as an absent key.
                        val model = next.takeIf { it != GenuiModel.OFF }
                        genuiModel = model
                        queueDefaults(nextGenuiModel = model)
                    },
                    onFallbackChange = { next ->
                        genuiFallback = next
                        queueDefaults(nextGenuiFallback = next)
                    },
                )
                Spacer(Modifier.height(8.dp))
                // ── Lanes (#EXP-2582, devices-list.json `lanes`) ─────────
                // After readiness + the genUI model block: the device's job
                // queue off `doctor.lanes`; none reported = no section.
                device.doctor?.lanes?.let { lanes ->
                    DeviceLanesSection(lanes, Modifier.padding(horizontal = 16.dp))
                    Spacer(Modifier.height(8.dp))
                }

                // ── Agent defaults (server-authoritative, EXP-481) ───────
                if (!device.online) {
                    Text(
                        "Applies when the device comes online.",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        modifier = Modifier.padding(horizontal = 32.dp, vertical = 2.dp),
                    )
                }
                // EXP-694: the SAME agent card every launch surface renders — the
                // embedded agent tabs, model/effort and the toggles, in one
                // inset-grouped card. EXP-862: NO accounts or usage in here — those
                // belong to Devices → Accounts, the one surface that owns them.
                val draft = drafts[agentTab] ?: agentDraft(device, agentTab)
                LaunchOptionsSection(
                    variant = LaunchOptionsVariant.Device,
                    // The sheet already IS the machine — no "Runs on" row.
                    devices = emptyList(),
                    device = null,
                    onDeviceChange = {},
                    agent = agentTab,
                    availableAgents = editableAgents,
                    onAgentChange = { agentTab = it },
                    model = draft.model,
                    onModelChange = { next -> editDraft(agentTab) { it.copy(model = next) } },
                    effort = draft.effort,
                    onEffortChange = { next -> editDraft(agentTab) { it.copy(effort = next) } },
                    // EXP-1005: the device-level rotation switch (claude only;
                    // absent on the row = ON, a flip stores the explicit value).
                    autoRotateAccounts = draft.autoRotateAccounts,
                    onAutoRotateAccountsChange = { next ->
                        editDraft(agentTab) { it.copy(autoRotateAccounts = next) }
                    },
                )
                // ── CI runner (#EXP-1617 / #EXP-1804, runner-settings.json) ─
                Spacer(Modifier.height(16.dp))
                com.exponential.app.ui.ci.RunnerSettingsSection(device = device, modifier = Modifier.padding(horizontal = 16.dp))
                // ── Models (#EXP-2248, device-models.json) ───────────────
                // Nothing while the device never reported its models.
                if (device.models != null) {
                    Spacer(Modifier.height(16.dp))
                    DeviceModelsSection(
                        device = device,
                        owned = owned,
                        modifier = Modifier.padding(horizontal = 16.dp),
                        viewModel = modelsViewModel,
                    )
                }
                // Whatever follows (Update, else Remove) opens with its own
                // 8dp gap — the section needs no second one.

                // ── Update (server daemons only) ─────────────────────────
                // Self-update is a SERVER capability: the desktop app updates
                // itself through its own channel, so it has no control here. The
                // row used to carry this; a device list is for curating machines,
                // and curating one is what this sheet is.
                if (device.isServer) {
                    Spacer(Modifier.height(8.dp))
                    SectionHeader("Update", modifier = Modifier.padding(horizontal = 16.dp))
                    OptionGroup {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 8.dp),
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    device.version?.let { "v$it" } ?: "Version unknown",
                                    style = MaterialTheme.typography.bodyLarge,
                                    color = MaterialTheme.colorScheme.onSurface,
                                )
                                if (outdated) {
                                    Text(
                                        "Update available: v$latestVersion",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = NeedsInputAmber,
                                    )
                                }
                            }
                            // EXP-420 (web `showDeviceUpdateButton`): a control only
                            // where the ask can land — an online, registered server
                            // with a newer version out, or one already updating.
                            // Otherwise the version line alone is the whole answer.
                            if (device.online &&
                                device.registered &&
                                (outdated || device.updateRequested)
                            ) {
                                when {
                                    // EXP-411: parked behind live sessions — say so
                                    // instead of spinning until the last one closes.
                                    device.updateQueued -> GlassPill(
                                        "Queued",
                                        icon = ExpIcons.uiUpdate,
                                        size = PillSize.Sm,
                                        enabled = false,
                                    )
                                    device.updateRequested -> GlassPill(
                                        "Updating…",
                                        size = PillSize.Sm,
                                        enabled = false,
                                        loading = true,
                                    )
                                    else -> GlassPill(
                                        "Update",
                                        icon = ExpIcons.uiUpdate,
                                        size = PillSize.Sm,
                                        tint = NeedsInputAmber,
                                        enabled = !deviceMutating,
                                        onClick = {
                                            agentsViewModel.requestDeviceUpdate(device.deviceId)
                                        },
                                    )
                                }
                            }
                        }
                    }
                    if (device.updateQueued) {
                        // FEED-36, the pinned sentence ×4 (web QUEUED_UPDATE_TOOLTIP).
                        Text(
                            "Live sessions hold this update for at most 10 minutes — the device " +
                                "then restarts itself and every session continues.",
                            style = MaterialTheme.typography.labelSmall,
                            color = NeedsInputAmber,
                            modifier = Modifier.padding(horizontal = 32.dp, vertical = 2.dp),
                        )
                    }
                }

                // ── Danger zone ──────────────────────────────────────────
                // #EXP-2519 (devices-list.json `dangerZone`): the app's ONE
                // Danger zone (team General's Delete team): the danger band
                // over ONE row, the muted sentence + THE small destructive
                // button trailing. Never a full-width red row.
                Spacer(Modifier.height(8.dp))
                DangerZoneSection(
                    description = DevicesList.DangerZone.TEXT,
                    label = DevicesList.DangerZone.BUTTON,
                    onClick = { confirmRemove = true },
                    enabled = !deviceMutating,
                    modifier = Modifier.padding(horizontal = 16.dp),
                    buttonModifier = Modifier.testTag("remove-device-button"),
                )
                Spacer(Modifier.height(24.dp))
            }
        }
    }

    if (addAccountOpen) {
        AddAccountSheet(
            device = device,
            onPick = { agent ->
                addAccountOpen = false
                loginTarget = AgentLoginTarget(device = device, agent = agent)
            },
            onDismiss = { addAccountOpen = false },
        )
    }

    loginTarget?.let { target ->
        AgentLoginSheet(
            target = target,
            onDismiss = { loginTarget = null },
            liveDevice = device,
        )
    }

    // Removing drops the registry row only — say so, or an owner who removes a
    // machine that is still running the daemon reads its return as a bug.
    if (confirmRemove) {
        PromptAlert(
            prompt = Prompts.RemoveDevice.prompt(device.deviceLabel.ifBlank { device.deviceId }),
            onDismiss = { confirmRemove = false },
            handlers = mapOf(
                "remove" to {
                    agentsViewModel.removeDevice(device.deviceId)
                    confirmRemove = false
                },
            ),
        )
    }
}

/**
 * Inline command feedback (EXP-323 idiom — captions the triggering row). A
 * Failed command is the ViewModel's error toast instead (FEED-79).
 */
/** #EXP-2549: the sheet, or the settings list's device PAGE. */
@Composable
private fun DeviceSettingsChrome(
    asPage: Boolean,
    name: String,
    onDismiss: () -> Unit,
    content: @Composable androidx.compose.foundation.layout.ColumnScope.() -> Unit,
) {
    if (!asPage) {
        GlassSheet(
            title = "Device settings",
            onDismiss = onDismiss,
            modifier = Modifier.testTag("device-settings-sheet"),
            height = SheetHeight.Full,
            content = content,
        )
        return
    }
    com.exponential.app.ui.components.PinnedScaffold(
        topBar = {
            com.exponential.app.ui.components.PageHeader(
                title = name,
                onBack = onDismiss,
                modifier = Modifier.statusBarsPadding(),
            )
        },
    ) { padding ->
        Column(
            Modifier
                .padding(padding)
                .fillMaxSize()
                .testTag("device-settings-page"),
        ) {
            com.exponential.app.ui.components.SettingsPageLead(
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                head = com.exponential.app.domain.SettingsDialog.pageHead("device:", deviceName = name),
            )
            content()
        }
    }
}

@Composable
internal fun CommandCaption(state: DeviceCommandUiState?) {
    val text = when (state) {
        is DeviceCommandUiState.Queued -> "Queued — runs when the device comes online."
        is DeviceCommandUiState.Done -> state.message ?: "Done."
        else -> return
    }
    Text(
        text,
        style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        modifier = Modifier.padding(horizontal = 32.dp, vertical = 2.dp),
    )
}

/** One agent's editable defaults draft. */
data class AgentDraft(
    val model: String,
    val effort: String,
    /**
     * EXP-1005: claude's "Auto-rotate accounts" switch. Null = the stored row
     * has no key (the launcher reads that as ON); a flip stores the explicit
     * value, and an untouched draft echoes the synced value unchanged (the
     * mutation replaces the whole object).
     */
    val autoRotateAccounts: Boolean? = null,
)

/**
 * The agents the editor offers tabs for: everything the machine runs, has
 * installed-but-signed-out, or already has defaults stored for — contract
 * order; the full contract set when the row knows nothing (a fresh offline
 * machine stays editable).
 */
internal fun editableAgents(device: SteerDevice): List<String> {
    val known = buildSet {
        addAll(device.agents.orEmpty())
        addAll(device.unauthedAgents)
        addAll(device.launchDefaults?.agents?.keys.orEmpty())
        // EXP-688: an agent the machine only reports an ACCOUNT or USAGE for
        // still needs its tab — that block is where its sign-in and limits
        // live now.
        addAll(device.agentAccounts?.keys.orEmpty())
        addAll(device.agentUsage?.keys.orEmpty())
    }
    val ordered = DomainContract.codingAgentValues.filter { it in known }
    return ordered.ifEmpty { DomainContract.codingAgentValues }
}

/** The device's last used agent (`defaultAgent`), clamped to the editable set. */
internal fun seededDefaultAgent(device: SteerDevice, editable: List<String>): String =
    device.launchDefaults?.defaultAgent?.takeIf { it in editable }
        ?: DEFAULT_AGENT.takeIf { it in editable }
        ?: editable.firstOrNull()
        ?: DEFAULT_AGENT

/**
 * One agent's draft seeded from the stored defaults, vocabulary-validated and
 * capability-clamped the way the start sheet seeds (a stored value from a
 * different app version must not render an un-pickable state).
 */
internal fun agentDraft(device: SteerDevice, agent: String): AgentDraft {
    val defaults = device.launchDefaults?.agents?.get(agent)
        ?: return AgentDraft(
            model = defaultModelFor(agent),
            effort = CLI_DEFAULT_EFFORT,
        )
    return AgentDraft(
        // Every model is explicit: a blank or unknown stored value reads as
        // the contract default.
        model = seedModel(defaults.model, agent, defaultModelFor(agent)),
        effort = defaults.effort
            ?.takeIf { it == CLI_DEFAULT_EFFORT || it in effortValuesFor(agent) }
            ?: CLI_DEFAULT_EFFORT,
        // EXP-1005: echoed as stored, never clamped or defaulted here.
        autoRotateAccounts = defaults.autoRotateAccounts,
    )
}

/** #EXP-2524: the row's genUI keys, clamped (`GenuiModel.clamp`). */
internal fun seedGenuiSettings(device: SteerDevice): GenuiModel.Settings =
    GenuiModel.clamp(GenuiModel.Settings(device.launchDefaults?.genuiModel, device.launchDefaults?.genuiFallback))

/**
 * The whole-object payload `devices.setLaunchDefaults` replaces the row with:
 * every editable agent's draft.
 */
internal fun buildDefaults(
    agents: List<String>,
    drafts: Map<String, AgentDraft>,
    // EXP-1196: the device-level switch; null (never set) stays absent.
    computerUse: Boolean? = null,
    // EXP-1236: the switch's model alias; null stays absent the same way.
    computerUseModel: String? = null,
    // NEW-59: the Work screen; null stays absent unless [clearComputerUseDisplayId]
    // (Auto picked) asks for the explicit null that clears it.
    computerUseDisplayId: String? = null,
    clearComputerUseDisplayId: Boolean = false,
    // #EXP-2524: the genUI model (null = Off, stays absent) and its fallback
    // (the sheet always holds one, so it rides on every save).
    genuiModel: String? = null,
    genuiFallback: String? = null,
): DeviceLaunchDefaults = DeviceLaunchDefaults(
    genuiModel = genuiModel,
    genuiFallback = genuiFallback,
    computerUse = computerUse,
    computerUseModel = computerUseModel,
    computerUseDisplayId = computerUseDisplayId,
    clearComputerUseDisplayId = clearComputerUseDisplayId,
    // EXP-1158: no `defaultAgent` — the last used agent is the device's to
    // write, and the request never carries it (`setLaunchDefaultsInput`).
    agents = agents.associateWith { agent ->
        val draft = drafts[agent]
            ?: AgentDraft(
                model = defaultModelFor(agent),
                effort = CLI_DEFAULT_EFFORT,
            )
        AgentLaunchDefaults(
            model = draft.model,
            effort = draft.effort,
            // EXP-1005: the synced value rides back unchanged; absent stays
            // absent so the server keeps whatever the desktop stored.
            autoRotateAccounts = draft.autoRotateAccounts,
        )
    },
)

/**
 * #EXP-2549 (settings-nav.json `dialog.devices`): one of the viewer's OWN
 * devices' whole settings as a PAGE of the settings list (its row under
 * Devices, `/devices/<id>/settings`). A device that is gone (removed here or
 * elsewhere) leaves the page.
 */
@Composable
fun DeviceSettingsPage(
    deviceId: String,
    onBack: () -> Unit,
    agentsViewModel: AgentsViewModel = hiltViewModel(),
) {
    val devices by agentsViewModel.devices.collectAsStateWithLifecycle()
    val device = devices?.firstOrNull { it.deviceId == deviceId && it.isMine }
    var left by remember { mutableStateOf(false) }
    LaunchedEffect(devices == null, device == null) {
        if (devices != null && device == null && !left) {
            left = true
            onBack()
        }
    }
    if (device != null) {
        DeviceSettingsSheet(device = device, onDismiss = onBack, agentsViewModel = agentsViewModel, asPage = true)
    }
}

/** #EXP-2582 THE Lanes section (devices-list.json `lanes`): one genUI
 *  Section of Rows off `doctor.lanes`, times against this clock. */
@Composable
internal fun DeviceLanesSection(
    lanes: List<com.exponential.app.domain.DeviceLaneEntry>,
    modifier: Modifier = Modifier,
    /** Null = this device's clock, read when [lanes] change (each heartbeat). */
    nowMs: Long? = null,
) {
    val tree = remember(lanes, nowMs) {
        DevicesList.lanesTree(DevicesList.laneRows(lanes, nowMs ?: System.currentTimeMillis()))
    }
    com.exponential.app.ui.ci.CiSurface(
        surfaceId = DevicesList.LANES_SECTION_ID,
        tree = tree,
        modifier = modifier.fillMaxWidth().testTag(DevicesList.LANES_SECTION_ID),
    )
}
