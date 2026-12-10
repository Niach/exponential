package com.exponential.app.ui.session

import com.exponential.app.domain.CloudDevice
import com.exponential.app.ui.theme.ExpMono
import com.exponential.app.ui.components.ComposerDraftSync
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import com.exponential.app.ui.components.GlassAlert
import com.exponential.app.ui.components.GlassAlertAction
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.STEER_COMPOSER_PLACEHOLDER
import com.exponential.app.domain.composerModel
import com.exponential.app.ui.components.FloatingBottomBar
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.domain.AgentHealthRules
import com.exponential.app.domain.AgentPhase
import com.exponential.app.domain.AgentUsagePresentation
import com.exponential.app.domain.caption
import com.exponential.app.ui.agent.ComposerPick
import com.exponential.app.ui.agent.issueOption
import com.exponential.app.domain.SessionDeviceMove
import com.exponential.app.domain.SessionAccountSwitch
import com.exponential.app.domain.SlashCommand
import com.exponential.app.domain.SlashCommands
import com.exponential.app.domain.agentWorking
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.GlassMenuSurface
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.domain.Dock
import com.exponential.app.ui.emoji.rememberEmojiData
import com.exponential.app.ui.emoji.rememberEmojiPrefs
import com.exponential.app.ui.markdown.AutocompleteRows
import com.exponential.app.ui.markdown.EMOJI_TYPEAHEAD_LIMIT
import com.exponential.app.ui.markdown.IssueRefHandler
import com.exponential.app.ui.markdown.autocompleteCandidateCount
import com.exponential.app.ui.markdown.autocompleteTriggersAt
import com.exponential.app.ui.markdown.mentionCandidatesFor
import com.exponential.app.ui.markdown.pickAutocompleteAt
import com.exponential.app.ui.markdown.IssueTypeaheadSheetHost
import com.exponential.app.ui.markdown.IssueRefTarget
import com.exponential.app.ui.markdown.withEmoji
import com.exponential.app.ui.markdown.withIssueRef
import com.exponential.app.ui.markdown.withMention
import com.exponential.app.ui.theme.TextEmphasis

// ── Steering input ───────────────────────────────────────────────────────────

/**
 * THE session composer ×4 (dispatcher roots, session 2eb4b1a1): one box for the
 * session view, the CHAT (fed by its ROOT session's view model, so the
 * message rides `sessions.send({sessionId: root})`) and the agent channel —
 * the queue strip, the `/` menu (steerCommands ∪ agent commands) and the
 * `@`/`#`/`:` autocomplete above the card, and the card's footer: `+`, the
 * ONE `/model` picker, the context ring and Send ⇄ Stop while busy.
 *
 * The host's own blocks slot in around the menus: [banners] (status /
 * rate-limit lines), [beforeMenus] (the background-work strip) and
 * [beforeComposer] (the task list). [onOpenUsage] opens [SessionUsageSheet];
 * null = the ring is a gauge only.
 */
@Composable
internal fun SessionComposer(
    viewModel: AgentSessionViewModel,
    expanded: Boolean,
    onExpandedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String = STEER_COMPOSER_PLACEHOLDER,
    capsuleTestTag: String = "steer-composer-capsule",
    onOpenUsage: (() -> Unit)? = null,
    /** The queue strip above the card. The chat + agent channel pass false:
     *  their Conversation already renders queued rows with the Remove X
     *  (EXP-1317). */
    showQueue: Boolean = true,
    trailing: (@Composable () -> Unit)? = null,
    merge: (@Composable () -> Unit)? = null,
    banners: @Composable ColumnScope.() -> Unit = {},
    beforeMenus: @Composable ColumnScope.() -> Unit = {},
    beforeComposer: @Composable ColumnScope.() -> Unit = {},
    /** N-12: THE Dock's cards above the composer, handed this session's own
     *  sources ([SessionDock]); null = those alone ([SessionDockCards]). */
    dock: (@Composable (SessionDock) -> Unit)? = null,
    /** S-3: the composer's surface (an agent chat = `agent`). */
    surface: com.exponential.app.domain.ComposerMenuSurface = com.exponential.app.domain.ComposerMenuSurface.Session,
    /** #FEED-204: an app editor's Device › row; null = every other composer. */
    deviceMenu: SessionComposerDevice? = null,
    /** #EXP-1729: an app editor's ENDED root: Account › / Model › = the
     *  picks its next send carries (they replace the session's own rows);
     *  null = the session's own (a live root: its account / model switch). */
    accountMenu: SessionComposerAccount? = null,
    modelMenu: SessionComposerModel? = null,
) {
    val session by viewModel.session.collectAsStateWithLifecycle()
    val phase by viewModel.phase.collectAsStateWithLifecycle()
    // EXP-1521: only the composer's slice of the live state, so the agent's
    // periodic `turn` frames never recompose the field.
    val composerActivity by viewModel.composerActivity.collectAsStateWithLifecycle()
    val pendingImages by viewModel.pendingImages.collectAsStateWithLifecycle()
    val steerSending by viewModel.steerSending.collectAsStateWithLifecycle()
    val steerImageError by viewModel.steerImageError.collectAsStateWithLifecycle()
    val draft by viewModel.draft.collectAsStateWithLifecycle()
    val sessionConfig by viewModel.sessionConfig.collectAsStateWithLifecycle()
    val sessionUsage by viewModel.sessionUsage.collectAsStateWithLifecycle()
    val issueRefCandidates by viewModel.issueRefCandidates.collectAsStateWithLifecycle()
    // EXP-1211: the session's quick replies; a refused tap = `Couldn't send the reply`.
    val composerReplies by viewModel.composerReplies.collectAsStateWithLifecycle()
    val replyPending by viewModel.replyPending.collectAsStateWithLifecycle()
    val replyError by viewModel.replyError.collectAsStateWithLifecycle()
    com.exponential.app.ui.components.FailedActionToast(replyError, onShown = viewModel::clearReplyError)
    // #NEW-49: a refused Stop waiting (the Dock's watches sheet).
    val watchError by viewModel.watchError.collectAsStateWithLifecycle()
    com.exponential.app.ui.components.FailedActionToast(watchError, onShown = viewModel::clearWatchError)
    // FEED-79: a refused send / unqueue = `Couldn't send the message`.
    val sendError by viewModel.sendError.collectAsStateWithLifecycle()
    com.exponential.app.ui.components.FailedActionToast(
        sendError?.let { com.exponential.app.ui.components.FailedAction("send", "the message", it.ifBlank { null }) },
        onShown = viewModel::clearSendError,
    )
    // A send the composer refused outright (a slash command with attachments)
    // is its own plain toast, the web composer's copy.
    val sendRefusal by viewModel.sendRefusal.collectAsStateWithLifecycle()
    val refusalToaster = LocalToaster.current
    LaunchedEffect(sendRefusal) {
        val refusal = sendRefusal ?: return@LaunchedEffect
        refusalToaster.error(refusal)
        viewModel.clearSendRefusal()
    }
    // The `#` typeahead's handler (the composer sits OUTSIDE the feed's
    // provider: what the user types stays the stored `#IDENTIFIER`).
    val composerIssueRefMenu by viewModel.issueRefMenu.collectAsStateWithLifecycle()
    val composerRefHandler = remember(issueRefCandidates, composerIssueRefMenu) {
        // #EXP-2278: the `#` sheet lists every member team's issues.
        IssueRefHandler(
            issueRefCandidates,
            searchServer = viewModel::searchIssueRefs,
            menu = composerIssueRefMenu,
            searchMenuServer = viewModel::searchIssueRefMenu,
        ) { }
    }
    val catalogAgent = SlashCommands.runAgent(session?.cli)
    val sessionEnded = session?.isEnded == true
    val awaitingInput = phase == AgentPhase.Live && composerActivity.asking
    // N-12: the composer never yields its slot; THE Dock sits above it.
    val composerHidden = false
    val sessionDock = rememberSessionDock(viewModel, onOpenUsage).let { sd ->
        if (showQueue) sd else SessionDock(sd.sources.filter { it !is Dock.Source.Queued }, sd.sheet, sd.action, sd.asks, sd.decide)
    }
    // EXP-790: mid-turn, the empty field's send glyph is a Stop.
    val agentWorking = agentWorking(
        live = phase == AgentPhase.Live,
        sessionEnded = sessionEnded,
        turnState = composerActivity.turnState,
        awaitingInput = awaitingInput,
        needsInput = session?.needsInput == true,
        blocked = AgentUsagePresentation.parseBlocked(session?.blocked) != null,
        compacting = composerActivity.compacting,
    )
    // The context ring ×4 (web `percent !== null`): only once the run has
    // reported its context numbers — never an empty circle.
    // #EXP-2370 (weekly-usage.json): the Exponential AI account's week — THE
    // poller for this session (once a minute while on screen). The ring also
    // opens the sheet when only the week has something to say (web
    // `percent ?? weekly.percent`).
    val weekly = rememberWeeklyUsage(viewModel, poll = true)
    // #EXP-2369 (cloud-device.json AT A SESSION): a session on a cloud device
    // with the period's hours used up draws the cloud Alert in the weekly
    // Alert's slot; ONE Alert (the cloud one wins), Send off while one shows.
    val hostRowId by viewModel.hostDeviceRowId.collectAsStateWithLifecycle()
    val cloudSource = com.exponential.app.ui.components.LocalCloudDeviceSource.current
    val cloudView = hostRowId?.let { cloudSource.view(it) }
    val sessionAlert = CloudDevice.sessionAlert(
        cloudView?.let { CloudDevice.CloudLimitInput(it.tier, it.activeSeconds, it.periodEnd) },
        weekly?.alert != null,
    )
    val contextPercent = AgentUsagePresentation.contextPercent(sessionUsage) ?: weekly?.percent
    val hasUsage = contextPercent != null
    val hostLaunchDefaults by viewModel.hostLaunchDefaults.collectAsStateWithLifecycle()

    // EXP-1334: THE session composer's "+" = composer-menu.json's rows; in a
    // running session Plan / Effort / Computer use / MCP servers
    // change live (`sessions.configure`).
    val picks by viewModel.configurePicks.collectAsStateWithLifecycle()
    val mcpServers by viewModel.mcpServers.collectAsStateWithLifecycle()
    val canComputerUse by viewModel.hostCanToggleComputerUse.collectAsStateWithLifecycle()
    val configureError by viewModel.configureError.collectAsStateWithLifecycle()
    com.exponential.app.ui.components.FailedActionToast(
        configureError?.let { com.exponential.app.ui.components.FailedAction("change", "the session options", it.ifBlank { null }) },
        onShown = viewModel::clearConfigureError,
    )
    // EXP-1252: the options line's Device pin; a refused move =
    // `Couldn't move the session`.
    val moveError by viewModel.moveError.collectAsStateWithLifecycle()
    com.exponential.app.ui.components.FailedActionToast(
        moveError?.let { com.exponential.app.ui.components.FailedAction("move", "the session", it.ifBlank { null }) },
        onShown = viewModel::clearMoveError,
    )
    // #EXP-2079: the chat teams' servers (the Assistant's chat: the turn's teams).
    val mcpTeamIds by viewModel.chatTeamIds.collectAsStateWithLifecycle()
    LaunchedEffect(session?.teamId, mcpTeamIds) { viewModel.loadMcpServers() }
    val composerAgent = session?.cli?.takeIf { it.isNotBlank() } ?: DEFAULT_AGENT
    val promptRows by viewModel.promptRows.collectAsStateWithLifecycle()
    // #EXP-1434: the + menu's prompt lands at the composer's caret (its
    // selection, kept current below where the field value lives).
    val promptCaret = remember { intArrayOf(-1, -1) }
    // #EXP-1535: Account › = THE session account switch (the usage wall's),
    // while the session's device is online and the viewer steers it. A
    // run-level refusal (not claude, offline, busy) or a login's own disables
    // the row; the submenu stays.
    val accountSwitch by viewModel.accountSwitch.collectAsStateWithLifecycle()
    val viewerId by viewModel.currentUserId.collectAsStateWithLifecycle()
    val switchError by viewModel.switchError.collectAsStateWithLifecycle()
    com.exponential.app.ui.components.FailedActionToast(
        switchError?.let { com.exponential.app.ui.components.FailedAction("switch", "the account", it.ifBlank { null }) },
        onShown = viewModel::clearSwitchError,
    )
    val composerAccount = accountMenu ?: session?.let { row ->
        val canSteer = SessionDeviceMove.canSteer(row.shared, row.userId, viewerId)
        // #EXP-1729 (composer-menu.json `account`): an app editor's composer
        // ALWAYS carries the row on a live root: offline, not steerable or no
        // login reported = the row drawn disabled with the switch's refusal.
        val editor = deviceMenu != null
        if (row.isEnded) return@let null
        val runRefusal = when {
            accountSwitch.agent != null && accountSwitch.agent != com.exponential.app.domain.SessionAccountSwitch.SWITCHABLE_AGENT ->
                com.exponential.app.domain.SessionAccountSwitch.REASON_AGENT
            !canSteer -> com.exponential.app.domain.SessionAccountSwitch.REASON_NOT_MINE
            !accountSwitch.deviceOnline -> com.exponential.app.domain.SessionAccountSwitch.REASON_OFFLINE
            accountSwitch.options.isEmpty() -> com.exponential.app.domain.SessionAccountSwitch.REASON_SIGNED_OUT
            else -> null
        }
        // No login reported for the session's agent = no row (web, desktop).
        if (!editor && (!accountSwitch.deviceOnline || !canSteer || accountSwitch.options.isEmpty())) return@let null
        // The row only shows to a viewer who steers the session: the
        // starter-only refusal reads `canSteerSession` here (web parity).
        val gate = accountSwitch.copy(mine = true)
        val options = accountSwitch.options
        SessionComposerAccount(
            refusal = if (editor) runRefusal else null,
            options = options.map { option ->
                com.exponential.app.ui.components.picker.AccountPickerOption(
                    key = option.profileId,
                    agent = accountSwitch.agent?.takeIf { it.isNotBlank() } ?: composerAgent,
                    email = option.caption,
                    healthNote = AgentHealthRules.badgeLabel(option.health),
                    limits = com.exponential.app.domain.AccountOptions.limitsOf(option.usage),
                    disabled = gate.refusal(option, composerActivity.turnState) != null,
                )
            },
            value = options.firstOrNull { it.current }?.profileId,
            onPick = { key ->
                options.firstOrNull { it.profileId == key }
                    ?.takeIf { gate.refusal(it, composerActivity.turnState) == null }
                    ?.let(viewModel::switchAccount)
            },
        )
    }
    // #EXP-1715: the viewer's Assistant's Teams pick (its row + chips).
    val teamsPickState by viewModel.teamsPick.collectAsStateWithLifecycle()
    // #EXP-1793 (composer-menu.json `mcpPick`): an agent chat's "+" is the
    // `agent` surface, its MCP servers › = the conversation's pick.
    val agentChat by viewModel.agentChat.collectAsStateWithLifecycle()
    val agentMcpServerIds by viewModel.agentMcpServerIds.collectAsStateWithLifecycle()
    // #FEED-316: an agent chat's Computer use = the next send's pick.
    val agentComputerUse by viewModel.agentComputerUse.collectAsStateWithLifecycle()
    val menuSurface = if (agentChat) com.exponential.app.domain.ComposerMenuSurface.Agent else surface
    // #ERR-45: one option per issue of the chat teams, built once per synced
    // read, never per recomposition (every keystroke recomposes the composer).
    val issueOptions = remember(issueRefCandidates) { issueRefCandidates.map(::issueOption) }
    // #EXP-2668 (composer-context-row.json): the context row under the card.
    val deviceMove by viewModel.deviceMove.collectAsStateWithLifecycle()
    val contextRule = com.exponential.app.domain.ComposerContextRow.contextRow(
        com.exponential.app.domain.ComposerContextRow.Input(
            surface = if (agentChat) com.exponential.app.domain.ComposerContextRow.Surface.Agent else com.exponential.app.domain.ComposerContextRow.Surface.Session,
            multiTeam = (teamsPickState?.teams?.size ?: 0) > 1,
            teamsPick = teamsPickState != null,
            editor = deviceMenu != null,
            live = session?.isEnded == false,
            canSteer = session?.let { SessionDeviceMove.canSteer(it.shared, it.userId, viewerId) } == true,
            deviceOnline = accountSwitch.deviceOnline,
        ),
    )
    val deviceLabel = deviceMove.label.ifEmpty { accountSwitch.deviceLabel }.ifEmpty { deviceMenu?.label.orEmpty() }
    val deviceIconRow = deviceMove.rows.firstOrNull { it.current }
    val contextDevice = when (contextRule.device) {
        com.exponential.app.domain.ComposerContextRow.Device.Move -> com.exponential.app.ui.agent.ContextSelect(
            options = deviceMove.rows.map { move ->
                com.exponential.app.ui.agent.ContextOption(
                    value = move.id,
                    label = move.name,
                    icon = com.exponential.app.ui.components.deviceIconName(move.icon, move.isServer),
                    // #EXP-2473: a refusal, else a cloud device's state badge label.
                    description = move.reason ?: move.badge,
                    disabled = move.reason != null,
                )
            },
            value = deviceMove.deviceId,
            placeholder = com.exponential.app.domain.ComposerContextRow.COPY_NO_DEVICE,
            readOnly = !deviceMove.visible || deviceMove.blockedReason != null,
            onPick = viewModel::moveToDevice,
        ).takeIf { deviceMove.visible } ?: com.exponential.app.ui.agent.readOnlyContext(deviceLabel, com.exponential.app.domain.ComposerContextRow.COPY_NO_DEVICE)
        com.exponential.app.domain.ComposerContextRow.Device.Pick -> deviceMenu?.let { menu ->
            com.exponential.app.ui.agent.ContextSelect(
                options = com.exponential.app.ui.agent.devicePickerOptions(menu.devices),
                value = menu.value,
                placeholder = com.exponential.app.domain.ComposerContextRow.COPY_CHOOSE_DEVICE,
                readOnly = false,
                onPick = menu.onPick,
            )
        } ?: com.exponential.app.ui.agent.readOnlyContext(deviceLabel, com.exponential.app.domain.ComposerContextRow.COPY_NO_DEVICE)
        com.exponential.app.domain.ComposerContextRow.Device.Read -> com.exponential.app.ui.agent.readOnlyContext(
            deviceLabel,
            com.exponential.app.domain.ComposerContextRow.COPY_NO_DEVICE,
            deviceIconRow?.let { com.exponential.app.ui.components.deviceIconName(it.icon, it.isServer) },
        )
    }
    val currentLogin = accountSwitch.options.firstOrNull { it.current }?.caption
    val loginPlaceholder = com.exponential.app.ui.components.agentLabel(accountSwitch.agent?.takeIf { it.isNotBlank() } ?: composerAgent)
    val contextAccount = when (contextRule.account) {
        com.exponential.app.domain.ComposerContextRow.Account.Read -> null
        else -> composerAccount?.let { account ->
            com.exponential.app.ui.agent.ContextSelect(
                options = com.exponential.app.ui.agent.accountContextOptions(account.options),
                value = account.value,
                placeholder = if (account.options.isEmpty()) loginPlaceholder else com.exponential.app.domain.ComposerContextRow.COPY_CHOOSE_ACCOUNT,
                // #EXP-1729: a refused switch (an editor's live root) reads, never opens.
                readOnly = account.refusal != null || account.options.isEmpty(),
                onPick = account.onPick,
            )
        }
    } ?: com.exponential.app.ui.agent.readOnlyContext(currentLogin, loginPlaceholder)
    val plusMenu = SessionComposerMenu(
        agent = composerAgent,
        effort = picks.effort ?: session?.effort.orEmpty(),
        computerUse = if (agentChat) agentComputerUse else picks.computerUse ?: (session?.computerUse == true),
        canComputerUse = canComputerUse,
        mcpServers = mcpServers,
        // Until `sessions.mcpPicks` lands the row reads empty (web parity),
        // never the team defaults. #EXP-1793: an agent chat's = its pick.
        mcpServerIds = if (agentChat) agentMcpServerIds else picks.mcpServerIds ?: emptyList(),
        issues = issueOptions,
        // An ENDED session takes no configure: the rows read-only (the server
        // refuses `This session has ended`). S-3: no Plan switch.
        readOnly = sessionEnded,
        device = deviceMenu,
        onConfigure = viewModel::configure,
        surface = menuSurface,
        onToggleMcp = if (agentChat) viewModel::toggleAgentMcpServer else null,
        onComputerUse = if (agentChat) viewModel::setAgentComputerUse else null,
        prompts = promptRows,
        onPickPrompt = { prompt -> viewModel.insertPrompt(prompt.id, at = promptCaret[0] to promptCaret[1]) },
        account = composerAccount,
        teams = teamsPickState?.let { state ->
            com.exponential.app.ui.agent.TeamsPickBinding(
                state.teams,
                state.picked,
                viewModel::setTeamsPick,
                state.own?.let { com.exponential.app.domain.TeamsPick.Owner.Root(it) } ?: com.exponential.app.domain.TeamsPick.Owner.Assistant,
                current = state.current,
            )
        },
        context = SessionComposerContext(
            start = contextRule.start != null,
            device = contextDevice,
            account = contextAccount,
        ),
    )

    // Steer attach (EXP-511, wave D: ANY file, images included) — the system
    // document picker feeds the VM's pending list; the upload rides the
    // SESSION route (EXP-698), so every kind of run accepts one.
    // EXP-1635: Camera | Photos | File, all through the same pending list.
    val context = LocalContext.current
    val addPick: (ComposerPick) -> Unit = { picked ->
        when (picked) {
            is ComposerPick.Read ->
                viewModel.addPendingImage(picked.uri, picked.bytes, picked.filename, picked.mime)
            is ComposerPick.Refused -> viewModel.refusePendingAttachment(picked.message)
        }
    }
    val attach = com.exponential.app.ui.agent.rememberComposerAttachPicker(addPick)

    // EXP-724: the `/` command menu. `slashSelected` is the highlighted row
    // (↑/↓ wrap); `slashDismissedFor` is the draft Escape/Back was pressed on
    // — the menu stays shut until the text changes, so dismissing is not
    // undone by the next recomposition. `slashConfirm` holds the command
    // awaiting its "context is discarded" confirmation.
    var slashSelected by remember { mutableIntStateOf(0) }
    var slashDismissedFor by remember { mutableStateOf<String?>(null) }
    var slashConfirm by remember { mutableStateOf<SlashCommand?>(null) }
    // NEW-2: the builtins, then the team's prompts (a prompt's pick puts its
    // body in the draft).
    val slashMatches by viewModel.slashCandidates.collectAsStateWithLifecycle()
    val promptFailure by viewModel.promptFailure.collectAsStateWithLifecycle()
    com.exponential.app.ui.components.FailedActionToast(promptFailure, onShown = viewModel::clearPromptFailure)
    val sendFailure by viewModel.sendFailure.collectAsStateWithLifecycle()
    com.exponential.app.ui.components.FailedActionToast(sendFailure, onShown = viewModel::clearSendFailure)
    val acceptSlash: (com.exponential.app.domain.SlashCandidate) -> Unit = { candidate ->
        when (candidate) {
            is com.exponential.app.domain.SlashCandidate.Command -> {
                viewModel.setDraft(candidate.command.insertion)
                // Accepting closes the menu; it reopens as soon as the
                // draft changes again (never auto-sends).
                slashDismissedFor = candidate.command.insertion
            }
            is com.exponential.app.domain.SlashCandidate.Prompt -> {
                slashDismissedFor = draft
                viewModel.insertPrompt(candidate.prompt.id)
            }
        }
    }
    val slashMenuOpen = slashMatches.isNotEmpty() && slashDismissedFor != draft
    // A changed candidate list can never leave the highlight past its end.
    LaunchedEffect(slashMatches) { slashSelected = 0 }

    // ── EXP-802/EXP-805: the composer's `@` / `#` / `:` autocomplete ─────────
    // The steer composer speaks the same three triggers as the issue comment
    // composer, so the field's TextFieldValue is hoisted HERE: the menu mounts
    // as a plain sibling above the composer (exactly like the `/` menu), and a
    // picked row splices against this very value. The draft string still lives
    // in the connection — it has to survive a reconnect — so this is the
    // caret's home, not the text's.
    // EXP-1520: the field is local while typing; the draft is adopted only
    // on an outside rewrite (ComposerDraftSync).
    val draftSync = remember(viewModel) { ComposerDraftSync(viewModel.draft) }
    var composerField by draftSync
    // EXP-1635 (share-targets.json): a share into THIS chat: its composer
    // opens prefilled, nothing sent until Send.
    val shareSelection = remember(context) { com.exponential.app.ui.share.shareSelection(context) }
    val chatShare by shareSelection.pendingChatShare.collectAsStateWithLifecycle()
    val shareSessionId = session?.id
    val shareScope = rememberCoroutineScope()
    LaunchedEffect(chatShare, shareSessionId) {
        val waiting = chatShare?.takeIf { it.sessionId != null && it.sessionId == shareSessionId } ?: return@LaunchedEffect
        // The delivery outlives this effect (taking the share restarts it).
        com.exponential.app.ui.share.takeChatShare(shareScope, { shareSelection.takePendingChatShare(waiting) }) {
            onExpandedChange(true)
            com.exponential.app.ui.share.deliverChatShare(
                context = context,
                share = waiting.share,
                currentDraft = composerField.text,
                onText = { text ->
                    composerField = TextFieldValue(text, TextRange(text.length))
                    viewModel.setDraft(text)
                },
                onPick = addPick,
            )
        }
    }
    promptCaret[0] = composerField.selection.min
    promptCaret[1] = composerField.selection.max
    // The ARMED latch (BlockTextField parity, EXP-322): only a TEXT change may
    // OPEN the menu. Moving the caret back into an existing `#EXP-238` or
    // `@ann@example.com` must not pop it — on a phone the caret moves on every
    // tap, and a menu that reopens on a tap is a menu nothing can dismiss.
    var composerArmed by remember { mutableStateOf(false) }
    // The draft stays the store (EXP-621), but the field only takes it on an
    // OUTSIDE rewrite (a send clearing the draft, a `/` pick, a restored
    // draft), never the echo of its own typing (EXP-1520). An outside rewrite
    // is not typing, so it also DISARMS.
    LaunchedEffect(draftSync) { draftSync.follow { composerArmed = false } }
    val mentionMembers by viewModel.mentionMembers.collectAsStateWithLifecycle()
    // `#` needs no plumbing beyond the handler the feed already builds — the
    // composer sits OUTSIDE that provider (what the user types must stay the
    // stored `#IDENTIFIER` contract, never a bare identifier), so it reads the
    // same object directly.
    val composerTriggers = autocompleteTriggersAt(
        beforeCaret = composerField.text.take(composerField.selection.start),
        mentionsEnabled = mentionMembers.isNotEmpty(),
        refsEnabled = issueRefCandidates.isNotEmpty() || composerIssueRefMenu.targets.isNotEmpty(),
    )
    val composerMentions = mentionCandidatesFor(mentionMembers, composerTriggers.mentionQuery)
    // EXP-892: ranked by the shared engine, with the server's full-text hits
    // (comment bodies included) spliced in behind them once typing settles.
    // SLOP-28 (EXP-1259 D4): `#` opens THE search list in a bottom sheet
    // (the IssueTypeaheadSheetHost below), never issue rows in this menu.
    val composerRefs = emptyList<IssueRefTarget>()
    val composerEmojiMatch = composerTriggers.emoji
    val composerEmojiData = rememberEmojiData(enabled = composerEmojiMatch != null)
    val composerEmojiPrefs = rememberEmojiPrefs()
    val composerEmoji = if (composerEmojiMatch != null && composerEmojiData != null) {
        composerEmojiData.search(composerEmojiMatch.query, limit = EMOJI_TYPEAHEAD_LIMIT)
    } else {
        emptyList()
    }
    // The trigger stopped matching (the caret left the token, whitespace was
    // typed, the trigger was deleted): a fresh text change has to re-arm.
    LaunchedEffect(composerTriggers.none) {
        if (composerTriggers.none) composerArmed = false
    }
    // EXP-892: the highlighted autocomplete row — the TOP one while typing,
    // moved by a hardware ↑/↓ and picked by Enter/Tab, like the `/` menu.
    val composerCandidateCount =
        autocompleteCandidateCount(composerMentions, composerRefs, composerEmoji)
    var autocompleteSelected by remember { mutableIntStateOf(0) }
    LaunchedEffect(composerMentions, composerRefs, composerEmoji) { autocompleteSelected = 0 }
    // Every pick splices against the LIVE value (EXP-655) and clears the latch.
    fun commitComposerToken(spliced: TextFieldValue?) {
        val next = spliced ?: return
        composerField = next
        viewModel.setDraft(next.text)
        composerArmed = false
    }
    IssueTypeaheadSheetHost(
        handler = composerRefHandler.takeIf { issueRefCandidates.isNotEmpty() || composerIssueRefMenu.targets.isNotEmpty() },
        field = composerField,
        armed = composerArmed && composerTriggers.issueRef != null,
        onDisarm = { composerArmed = false },
        onCommit = { next -> commitComposerToken(next) },
    )
    // `:tada:` — the closing colon plus an EXACT shortcode commits immediately
    // (no trailing space), so a user who habitually types the closed form never
    // leaves literal shortcode text in a steered message. Web/iOS/desktop
    // parity, and armed-gated like the menu: re-reading an old `:tada:` with
    // the caret must not rewrite it.
    val composerClosedShortcode = composerEmojiMatch?.takeIf { it.closed }?.query
    LaunchedEffect(composerClosedShortcode, composerEmojiData, composerArmed) {
        val code = composerClosedShortcode ?: return@LaunchedEffect
        if (!composerArmed) return@LaunchedEffect
        val record = composerEmojiData?.findShortcode(code) ?: return@LaunchedEffect
        commitComposerToken(composerField.withEmoji(record, trailingSpace = false))
        composerEmojiPrefs.pushRecent(record.unicode)
    }

    // The ONE menu above the composer. `/` commands and the three
    // composer triggers are already mutually exclusive on CONTENT (a
    // slash command matches only a draft that opens with `/`, the
    // others only a token at the caret), so resolving them into one
    // value is DEFENCE, not arbitration: it makes it impossible for
    // two menus to stack, or for the key guards below to drive a menu
    // that is not on screen.
    val composerMenu = when {
        // EXP-1291: an ended session's composer still sends (the server
        // continues it), so only a card waiting on the viewer retires it.
        composerHidden -> ComposerMenu.None
        slashMenuOpen -> ComposerMenu.Slash
        composerArmed &&
            (composerMentions.isNotEmpty() || composerRefs.isNotEmpty() ||
                composerEmoji.isNotEmpty()) -> ComposerMenu.Autocomplete
        else -> ComposerMenu.None
    }

    Column(modifier = modifier.fillMaxWidth()) {
        // #EXP-2376: the composer is measured first; the cards above take
        // what is left (a tall decision card's body scrolls inside it).
        Column(
            modifier = Modifier
                .weight(1f, fill = false)
                .fillMaxWidth()
                .padding(horizontal = 12.dp),
        ) {
            banners()
            // A rejected pick or a failed image upload (EXP-511) — the text and
            // the thumbnails survive, so the send is retryable.
            val imageFailure = steerImageError
            if (imageFailure != null) {
                BannerRow {
                    Text(
                        imageFailure,
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }

            beforeMenus()

            // EXP-724/EXP-802: both menus are a normal child above the
            // composer, not a Popup — the composer is already pinned to the
            // bottom above the IME, so a menu simply grows upward from it, and
            // a sibling cannot steal the field's focus by construction.
            when (composerMenu) {
                ComposerMenu.Slash -> {
                    SlashCommandMenu(
                        candidates = slashMatches,
                        selected = slashSelected,
                        onPick = acceptSlash,
                    )
                    Spacer(Modifier.height(8.dp))
                }
                ComposerMenu.Autocomplete -> {
                    AutocompleteRows(
                        mentionCandidates = composerMentions,
                        refCandidates = composerRefs,
                        emojiCandidates = composerEmoji,
                        selectedIndex = autocompleteSelected,
                        onPickMention = { commitComposerToken(composerField.withMention(it)) },
                        onPickIssueRef = { commitComposerToken(composerField.withIssueRef(it)) },
                        onPickEmoji = { record ->
                            commitComposerToken(
                                composerField.withEmoji(record, trailingSpace = true),
                            )
                            composerEmojiPrefs.pushRecent(record.unicode)
                        },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Spacer(Modifier.height(8.dp))
                }
                ComposerMenu.None -> Unit
            }
            beforeComposer()
            // N-12: THE Dock's cards, 6dp over the composer.
            Box(Modifier.weight(1f, fill = false).fillMaxWidth().padding(bottom = 6.dp).testTag(Dock.TestIds.DOCK)) {
                if (dock != null) dock(sessionDock) else SessionDockCards(sessionDock)
            }
            // #EXP-2370: the week used up on the Exponential AI account = THE
            // inline Alert at the composer's top edge (never in the
            // transcript); `ownAccount` = the Usage sheet's account switch.
            // #EXP-2369: or the cloud device's hours-used-up Alert, same look,
            // same slot, same account switch (`sessionAlert` picks ONE).
            when (sessionAlert.alert) {
                "cloud" -> cloudView?.let {
                    CloudSessionLimitAlert(it, onOwnAccount = onOpenUsage, modifier = Modifier.padding(bottom = 6.dp))
                }
                "weekly" -> weekly?.alert?.let { alert ->
                    WeeklyLimitAlert(
                        alert = alert,
                        onOwnAccount = onOpenUsage,
                        modifier = Modifier.padding(bottom = 6.dp),
                    )
                }
            }
            // EXP-1211: the quick replies sit directly above the card, and
            // hide whenever the composer does (the ask dock). Web's `/` menu
            // floats over them: here they yield while it is up.
            val replies = composerReplies
            if (!composerHidden && replies != null && composerMenu != ComposerMenu.Slash) {
                ComposerRepliesRow(
                    replies = replies,
                    pending = replyPending,
                    onSend = { itemId -> viewModel.sendReply(replies.messageId, itemId) },
                    onDismiss = { viewModel.dismissReplies(replies.messageId) },
                )
                Spacer(Modifier.height(8.dp))
            }
            // Escape has no hardware key on most phones — Back dismisses
            // the menu, and only the menu (EXP-724). One handler per menu,
            // and [composerMenu] guarantees at most one is ever enabled.
            BackHandler(enabled = composerMenu == ComposerMenu.Slash) {
                slashDismissedFor = draft
            }
            BackHandler(enabled = composerMenu == ComposerMenu.Autocomplete) {
                composerArmed = false
            }
        }
        // ── The floating bottom bar / steering input ─────────────────────────
        // Fully seamless (EXP-312): no captions, no operator state; live
        // implies ownership, input just sends. EXP-621: the composer is
        // present for the WHOLE life of the session, not only while the
        // socket happens to be up — a mid-reconnect blip used to yank the
        // keyboard and the typed text away. Only a finished session retires
        // it; until the stream is live, sending is disabled rather than
        // hidden. EXP-820: a card waiting on this viewer takes its place (see
        // [composerHidden]). EXP-893: retired or displaced, the BAR stays —
        // with only the host's trailing circle — and goes without one.
        if (!composerHidden) {
            // EXP-1521: the field's key handler, read through a stable modifier so a
            // recomposition of this composer never re-runs the field itself.
            val onFieldKey: (androidx.compose.ui.input.key.KeyEvent) -> Boolean = onFieldKey@{ event ->
                if (event.type != KeyEventType.KeyDown) return@onFieldKey false
                // EXP-892: the autocomplete owns the same four keys while
                // IT is the menu that is up.
                if (composerMenu == ComposerMenu.Autocomplete && composerCandidateCount > 0) {
                    return@onFieldKey when (event.key) {
                        Key.DirectionUp -> {
                            autocompleteSelected =
                                (autocompleteSelected - 1 + composerCandidateCount) %
                                    composerCandidateCount
                            true
                        }
                        Key.DirectionDown -> {
                            autocompleteSelected =
                                (autocompleteSelected + 1) % composerCandidateCount
                            true
                        }
                        Key.Enter, Key.NumPadEnter, Key.Tab -> {
                            pickAutocompleteAt(
                                index = autocompleteSelected
                                    .coerceIn(0, composerCandidateCount - 1),
                                mentionCandidates = composerMentions,
                                refCandidates = composerRefs,
                                emojiCandidates = composerEmoji,
                                onPickMention = {
                                    commitComposerToken(composerField.withMention(it))
                                },
                                onPickIssueRef = {
                                    commitComposerToken(composerField.withIssueRef(it))
                                },
                                onPickEmoji = { record ->
                                    commitComposerToken(
                                        composerField.withEmoji(record, trailingSpace = true),
                                    )
                                    composerEmojiPrefs.pushRecent(record.unicode)
                                },
                            )
                            true
                        }
                        Key.Escape -> {
                            composerArmed = false
                            true
                        }
                        else -> false
                    }
                }
                // Keyed on the RESOLVED menu, not on `slashMenuOpen`:
                // ↑/↓/Enter must only ever drive the menu that is up.
                if (composerMenu != ComposerMenu.Slash) return@onFieldKey false
                when (event.key) {
                    // ↑/↓ wrap around the candidate list.
                    Key.DirectionUp -> {
                        slashSelected =
                            (slashSelected - 1 + slashMatches.size) % slashMatches.size
                        true
                    }
                    Key.DirectionDown -> {
                        slashSelected = (slashSelected + 1) % slashMatches.size
                        true
                    }
                    // Enter ACCEPTS while the menu is open; it never
                    // sends the half-typed command underneath it.
                    Key.Enter, Key.NumPadEnter -> {
                        slashMatches.getOrNull(slashSelected)?.let(acceptSlash)
                        true
                    }
                    Key.Escape -> {
                        slashDismissedFor = draft
                        true
                    }
                    else -> false
                }
            }
            val currentOnFieldKey by rememberUpdatedState(onFieldKey)
            val fieldKeyModifier = remember { Modifier.onPreviewKeyEvent { currentOnFieldKey(it) } }
            SteerComposer(
                value = composerField,
                // A user edit is the ONLY write that may arm the `@`/`#`/`:`
                // menu (web parity: the autocomplete opens on a document
                // change, never on a caret move).
                onValueChange = { next ->
                    if (next.text != composerField.text) composerArmed = true
                    composerField = next
                    viewModel.setDraft(next.text)
                },
                // The composer's own rewrites — the `[Image #k]` markers and
                // their renumbering — write the same state and never arm.
                onValueRewrite = { next ->
                    composerField = next
                    viewModel.setDraft(next.text)
                },
                fieldModifier = fieldKeyModifier,
                pendingImages = pendingImages,
                sending = steerSending,
                // EXP-1291: a message is `sessions.send({sessionId})` — the
                // server holds it until the device takes it (an idle session
                // resumes, an ended one continues), so the relay socket no
                // longer gates sending.
                live = true,
                // EXP-790: mid-turn, the empty field's send glyph is a
                // Stop that interrupts the agent.
                working = agentWorking,
                onInterrupt = viewModel::interrupt,
                // #EXP-2370: walled on the Exponential AI account = no Send
                // (Stop still stops a running turn).
                // #EXP-2369: or the cloud device's hours used up (`sessionAlert`).
                sendDisabled = weekly?.sendDisabled == true || sessionAlert.sendDisabled,
                expanded = expanded,
                onExpandedChange = onExpandedChange,
                attach = attach,
                menu = plusMenu,
                onRemoveImage = viewModel::removePendingImage,
                // EXP-724: a command that discards the conversation is
                // confirmed first; everything else sends straight out. A
                // command with attachments never reaches the confirm: the
                // send refuses it (`Remove the attachments to send a command`).
                onSend = {
                    val command = viewModel.pendingSlashCommand()
                    if (command?.confirm == true && pendingImages.isEmpty()) slashConfirm = command else viewModel.sendDraft()
                },
                model = modelMenu?.value ?: composerModel(
                    config = sessionConfig,
                    rowModel = session?.model,
                    cli = session?.cli,
                    launchDefaults = hostLaunchDefaults,
                ),
                modelPickable = modelMenu != null || catalogAgent == DEFAULT_AGENT,
                onPickModel = modelMenu?.onPick ?: { alias -> viewModel.sendCommand("/model $alias"); Unit },
                contextPercent = contextPercent,
                hasUsage = hasUsage,
                onOpenUsage = { onOpenUsage?.invoke() },
                placeholder = placeholder,
                capsuleTestTag = capsuleTestTag,
                trailing = trailing,
                merge = merge,
            )
        } else {
            if (trailing != null || merge != null) {
                FloatingBottomBar(right = trailing, afterCentre = merge) {
                    Spacer(Modifier.weight(1f))
                }
            }
        }
    }

    // EXP-724: `/clear` throws the conversation away — the same
    // confirm shape as the kill dialog, with the copy pinned ×4.
    val confirmCommand = slashConfirm
    if (confirmCommand != null) {
        GlassAlert(
            title = SlashCommands.confirmTitle(confirmCommand.name),
            body = SlashCommands.CONFIRM_BODY,
            onDismiss = { slashConfirm = null },
            trailing = listOf(
                GlassAlertAction("Cancel", onClick = { slashConfirm = null }),
                GlassAlertAction(
                    SlashCommands.confirmButton(confirmCommand.name),
                    destructive = true,
                    onClick = {
                        slashConfirm = null
                        viewModel.sendDraft()
                    },
                ),
            ),
            defaultAction = 0,
        )
    }
}

/**
 * Which menu is up over the steer composer (EXP-802/EXP-805). The `/` commands
 * and the `@`/`#`/`:` autocomplete cannot both match the same draft, so this is
 * DEFENCE rather than arbitration: one value means two menus can never stack,
 * and the composer's key guards can only ever drive the one on screen.
 */
private enum class ComposerMenu { None, Slash, Autocomplete }

/**
 * EXP-772: the run's MODE above the composer, and nothing else. Model and
 * effort pickers are gone from a live session — they are launch decisions, and
 * a mid-run swap only ever muddied the transcript.
 *
 * Fire-and-forget: the tap sends one `set_mode` frame and nothing here goes
 * into a pending state, because the publisher's re-emitted `config_state` IS
 * the confirmation. An agent that refuses re-emits the old mode and the chip
 * snaps back.
 *
 * `plan` plus exactly one other mode draws as a compact Plan SWITCH: a
 * two-entry dropdown for "Plan or Build" is a menu that can only ever say the
 * thing the pill already shows.
 */
/**
 * EXP-724: the curated slash-command menu above the composer — the same rows
 * the desktop can execute, filtered by this run's agent. It sits in the layout
 * (no Popup): the composer is already pinned above the IME, so the menu grows
 * upward from it and the keyboard never has to move.
 */
@Composable
private fun SlashCommandMenu(
    candidates: List<com.exponential.app.domain.SlashCandidate>,
    selected: Int,
    onPick: (com.exponential.app.domain.SlashCandidate) -> Unit,
) {
    GlassMenuSurface(modifier = Modifier.fillMaxWidth()) {
        // Web's `TypeaheadMenu` above the composer has no height cap: every
        // builtin and every team prompt shows; it scrolls only when the
        // layout runs out of room.
        Column(
            modifier = Modifier
                .verticalScroll(rememberScrollState())
                // Scrolls with the content, matching M3's menu padding.
                .padding(vertical = 4.dp),
        ) {
            candidates.forEachIndexed { index, candidate ->
                val highlighted = index == selected
                if (candidate is com.exponential.app.domain.SlashCandidate.Prompt) {
                    // NEW-2: a team prompt — its icon and name (web
                    // `PromptCandidateRow`).
                    SlashPromptRow(
                        prompt = candidate.prompt,
                        highlighted = highlighted,
                        onClick = { onPick(candidate) },
                    )
                    return@forEachIndexed
                }
                val command = (candidate as com.exponential.app.domain.SlashCandidate.Command).command
                // A command that discards the conversation reads as
                // destructive here, exactly as its confirm dialog does.
                val nameColor = if (command.confirm) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.onSurface
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 44.dp)
                        .background(
                            if (highlighted) {
                                Color.White.copy(alpha = 0.06f)
                            } else {
                                Color.Transparent
                            },
                        )
                        .clickable { onPick(candidate) }
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "/${command.name}",
                        style = MaterialTheme.typography.labelMedium,
                        fontFamily = ExpMono,
                        color = nameColor,
                        maxLines = 1,
                    )
                    // Web `CommandCandidateRow`: the name, the description
                    // left-aligned after it, the `<argHint>` trailing.
                    Spacer(Modifier.width(8.dp))
                    Text(
                        command.description,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurface.copy(
                            alpha = TextEmphasis.Secondary,
                        ),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    if (command.argHint.isNotEmpty()) {
                        Spacer(Modifier.width(8.dp))
                        Text(
                            "<${command.argHint}>",
                            style = MaterialTheme.typography.labelMedium,
                            fontFamily = ExpMono,
                            color = MaterialTheme.colorScheme.onSurface.copy(
                                alpha = TextEmphasis.Tertiary,
                            ),
                            maxLines = 1,
                        )
                    }
                }
            }
        }
    }
}

/** NEW-2: one team prompt in a `/` menu: its curated glyph and its name. */
@Composable
internal fun SlashPromptRow(
    prompt: com.exponential.app.domain.SlashPrompt,
    highlighted: Boolean,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .background(if (highlighted) Color.White.copy(alpha = 0.06f) else Color.Transparent)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 8.dp)
            .testTag("slash-prompt-${prompt.id}"),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            prompt.icon?.let { ExpIcons.byName(it) } ?: ExpIcons.actionDefault,
            contentDescription = null,
            modifier = Modifier.size(16.dp),
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        )
        Spacer(Modifier.width(10.dp))
        Text(
            prompt.name,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
