package com.exponential.app.ui.agent

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.domain.AgentComposerPrompt
import com.exponential.app.domain.ComposerDraft
import com.exponential.app.domain.ComposerMenu
import com.exponential.app.domain.ComposerMenuConditions
import com.exponential.app.domain.ComposerContextRow
import com.exponential.app.domain.LocalLaunch
import com.exponential.app.domain.ComposerMenuRowId
import com.exponential.app.domain.ComposerMenuSurface
import com.exponential.app.domain.FeedbackStates
import com.exponential.app.domain.IssueDraftPage
import com.exponential.app.domain.IssuePriority
import com.exponential.app.domain.IssuePropertySelect
import com.exponential.app.domain.IssueStatusCategory
import com.exponential.app.domain.MAX_STEER_FILES
import com.exponential.app.domain.MAX_STEER_IMAGES
import com.exponential.app.domain.NewComposer
import com.exponential.app.domain.ScopePicker
import com.exponential.app.domain.SlashCommands
import com.exponential.app.domain.SlashPrompt
import com.exponential.app.domain.ToastAction
import com.exponential.app.domain.mcpPickValue
import com.exponential.app.domain.skillsMenuValue
import com.exponential.app.ui.components.CLI_DEFAULT_EFFORT
import com.exponential.app.ui.components.ComposerDraftSync
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.FieldError
import com.exponential.app.ui.components.GenUiSelect
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.PendingAttachmentStrip
import com.exponential.app.ui.components.accountOptionsFor
import com.exponential.app.ui.components.toPickerAccount
import com.exponential.app.ui.components.agentLabel
import com.exponential.app.ui.components.availableAgentsFor
import com.exponential.app.ui.components.deviceOptionLabel
import com.exponential.app.ui.components.effortLabel
import com.exponential.app.ui.components.effortValuesFor
import com.exponential.app.ui.components.modelLabel
import com.exponential.app.ui.components.modelOptionsFor
import com.exponential.app.ui.components.picker.McpServerPicker
import com.exponential.app.ui.components.picker.SkillPicker
import com.exponential.app.ui.components.rememberDelayedFlag
import com.exponential.app.ui.emoji.rememberEmojiData
import com.exponential.app.ui.emoji.rememberEmojiPrefs
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.issue.HeldFile
import com.exponential.app.ui.issue.IssueDraftViewModel
import com.exponential.app.ui.issue.toSelectStatus
import com.exponential.app.ui.markdown.AutocompleteRows
import com.exponential.app.ui.markdown.EMOJI_TYPEAHEAD_LIMIT
import com.exponential.app.ui.markdown.IssueRefHandler
import com.exponential.app.ui.markdown.IssueRefTarget
import com.exponential.app.ui.markdown.IssueTypeaheadSheetHost
import com.exponential.app.ui.markdown.autocompleteCandidateCount
import com.exponential.app.ui.markdown.autocompleteTriggersAt
import com.exponential.app.ui.markdown.mentionCandidatesFor
import com.exponential.app.ui.markdown.pickAutocompleteAt
import com.exponential.app.ui.markdown.withEmoji
import com.exponential.app.ui.markdown.withIssueRef
import com.exponential.app.ui.markdown.withMention
import com.exponential.app.ui.steer.ActionRunState
import com.exponential.app.ui.theme.TextEmphasis
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/**
 * #EXP-2696: THE New composer on a phone (new-composer.json, plan v4): ONE
 * composer for issues and chats behind the one New button, a docked sheet
 * over the page it was opened on for a chat tab, full screen for the Issue
 * tab ([NewComposerPage], `composerPresentation`). The tabs pick
 * what the text becomes: Issue (the title over the same text, the property
 * Selects, Create through the issue create path, [IssueDraftViewModel] in
 * its composer mode), an agent (a message into the viewer's conversation
 * with it, its device and account read-only) or an online coding device (a
 * Temporary session there, repository/model/account picks), both through
 * [AgentComposerViewModel]'s one `sessions.send`. The text, the title, the
 * picks and the tab autosave into the person's `new:<userId>` composer
 * draft; Back never discards (a draft with content toasts Draft saved ·
 * Reopen), `···` › Discard draft does, a send or Create deletes it.
 */
@Composable
fun NewComposerScreen(
    onBack: () -> Unit,
    /** Reopen after the Draft saved toast (the composer again, no seed). */
    onReopen: () -> Unit,
    onOpenIssue: (issueId: String) -> Unit,
    /** An accepted send lands on its chat. */
    onLandInChat: (chatId: String) -> Unit,
    /** A created issue lands on it. */
    onCreatedIssue: (issueId: String) -> Unit,
    pendingComposerFocus: Boolean = false,
    onComposerFocused: () -> Unit = {},
    viewModel: AgentComposerViewModel = hiltViewModel(),
    dataViewModel: AgentLaunchDataViewModel = hiltViewModel(),
    issueViewModel: IssueDraftViewModel = hiltViewModel(),
    /** #EXP-2782: the other signed-in servers' agents, devices and teams
     *  (ComposerAccounts); a pick of one moves the composer there ([onMove]). */
    elsewhere: ComposerAccounts.Elsewhere = ComposerAccounts.Elsewhere.NONE,
    onMove: (ComposerCarry) -> Unit = {},
    /** #EXP-2782: what a move from another server's composer carried here. */
    carried: ComposerCarry? = null,
    onCarried: () -> Unit = {},
) {
    // ── The chat half ────────────────────────────────────────────────────────
    val teamId by viewModel.teamId.collectAsStateWithLifecycle()
    LaunchedEffect(teamId) { dataViewModel.setTeam(teamId) }
    LaunchedEffect(Unit) { viewModel.ensureAssistant() }
    val me by viewModel.me.collectAsStateWithLifecycle()
    val agents by dataViewModel.agents.collectAsStateWithLifecycle()
    val agentDefinitions by viewModel.agentDefinitions.collectAsStateWithLifecycle()
    val memberTeams by viewModel.memberTeams.collectAsStateWithLifecycle()
    val candidateDevices by viewModel.candidateDevices.collectAsStateWithLifecycle()
    val deviceRows by dataViewModel.deviceRows.collectAsStateWithLifecycle()
    val device by viewModel.device.collectAsStateWithLifecycle()
    val launch by viewModel.launch.collectAsStateWithLifecycle()
    val draft by viewModel.draft.collectAsStateWithLifecycle()
    val images by viewModel.images.collectAsStateWithLifecycle()
    val imageError by viewModel.imageError.collectAsStateWithLifecycle()
    val sending by viewModel.sending.collectAsStateWithLifecycle()
    val starting by viewModel.starting.collectAsStateWithLifecycle()
    val runState by viewModel.runState.collectAsStateWithLifecycle()
    val steerEnabled by viewModel.steerEnabled.collectAsStateWithLifecycle()
    val pickedTab by viewModel.tab.collectAsStateWithLifecycle()
    val teamFilter by viewModel.teamFilter.collectAsStateWithLifecycle()
    val agentModel by viewModel.agentModel.collectAsStateWithLifecycle()
    val agentEffort by viewModel.agentEffort.collectAsStateWithLifecycle()
    val chatRepoId by viewModel.chatRepoId.collectAsStateWithLifecycle()
    val teamRepos by dataViewModel.repos.collectAsStateWithLifecycle()
    val actionsState by dataViewModel.actionsState.collectAsStateWithLifecycle()
    val chatTeamPrompts by viewModel.chatTeamPrompts.collectAsStateWithLifecycle()
    val mcpServers by viewModel.mcpServers.collectAsStateWithLifecycle()
    val mcpServerIds by viewModel.mcpServerIds.collectAsStateWithLifecycle()
    val skills by viewModel.skills.collectAsStateWithLifecycle()
    val skillIds by viewModel.skillIds.collectAsStateWithLifecycle()
    val designPick by viewModel.designPick.collectAsStateWithLifecycle()
    val computerUse by viewModel.computerUse.collectAsStateWithLifecycle()
    val agentComputerUse by viewModel.agentComputerUse.collectAsStateWithLifecycle()
    val agentComputerUseOffered by viewModel.agentComputerUseOffered.collectAsStateWithLifecycle()
    val issueRefCandidates by viewModel.issueRefCandidates.collectAsStateWithLifecycle()
    val issueRefMenu by viewModel.issueRefMenu.collectAsStateWithLifecycle()
    val mentionMembers by viewModel.mentionMembers.collectAsStateWithLifecycle()
    val restoredRaw by viewModel.restored.collectAsStateWithLifecycle()

    // ── The issue half (the existing create path) ───────────────────────────
    val issue by issueViewModel.state.collectAsStateWithLifecycle()
    val statuses by issueViewModel.statuses.collectAsStateWithLifecycle()
    val labels by issueViewModel.labels.collectAsStateWithLifecycle()
    val teamUsers by issueViewModel.teamUsers.collectAsStateWithLifecycle()
    val assignableAgents by issueViewModel.assignableAgents.collectAsStateWithLifecycle()
    val teamAgents by issueViewModel.teamAgents.collectAsStateWithLifecycle()
    val soloMemberId by issueViewModel.soloMemberId.collectAsStateWithLifecycle()
    val board by issueViewModel.board.collectAsStateWithLifecycle()
    val scopeSource by issueViewModel.scopeSource.collectAsStateWithLifecycle()
    val uploadsInFlight by issueViewModel.uploadsInFlight.collectAsStateWithLifecycle()
    val issueMessage by issueViewModel.message.collectAsStateWithLifecycle()
    FailedActionToast(issueMessage, onShown = issueViewModel::consumeMessage)

    // ── The tabs ────────────────────────────────────────────────────────────
    // Reads the live states (a restore computes them again after its wait).
    // #EXP-2782: this server's agents and devices, then the other servers'
    // (never their Assistant, ComposerAccounts); the default pick is always
    // this server's, so only a person's pick moves the composer.
    fun currentTabs(picked: String?): NewComposer.Tabs {
        val localAgents = agents.mapIndexed { index, a ->
            NewComposer.TabsAgent(
                id = a.agentId,
                name = a.name,
                role = if (a.assistant) com.exponential.app.domain.DomainContract.agentRoleAssistant else null,
                ownerId = if (a.assistant) me else null,
                sortOrder = index,
            )
        }
        val localDevices = candidateDevices.orEmpty().map { NewComposer.TabsDevice(it.deviceId, deviceOptionLabel(it), online = true, coding = true) }
        val localIds = localDevices.map { it.id }.toSet()
        val otherAgents = elsewhere.agents.mapIndexed { index, a ->
            NewComposer.TabsAgent(id = a.agentId, name = a.name, role = null, ownerId = null, sortOrder = agents.size + index)
        }
        // One daemon on two other servers is ONE tab (the first server's).
        val otherDevices = elsewhere.devices.filter { it.deviceId !in localIds }.distinctBy { it.deviceId }
            .map { NewComposer.TabsDevice(it.deviceId, deviceOptionLabel(it), online = true, coding = true) }
        val localDefault = NewComposer.tabs(localAgents, me, localDevices, null, NewComposer.FormFactor.Phone).selected
        fun all(pick: String) = NewComposer.tabs(
            agents = localAgents + otherAgents,
            me = me,
            devices = localDevices + otherDevices,
            picked = pick,
            formFactor = NewComposer.FormFactor.Phone,
        )
        // A pick not listed (yet) falls back to THIS server's default, never
        // to another server's first agent.
        val base = all(localDefault)
        return if (picked != null && (base.visible + base.overflow).any { it.value == picked }) all(picked) else base
    }
    val tabs = remember(agents, me, candidateDevices, pickedTab, elsewhere) { currentTabs(pickedTab) }
    // #EXP-2782: the tabs that are this server's (the rest move the composer).
    val localTabValues = remember(agents, candidateDevices) {
        setOf(NewComposer.ISSUE_TAB) + agents.map { NewComposer.agentTab(it.agentId) } +
            candidateDevices.orEmpty().map { NewComposer.deviceTab(it.deviceId) }
    }
    val tabAgents = agents + elsewhere.agents
    val tabDevices = candidateDevices.orEmpty() + elsewhere.devices
    var pendingMove by remember { mutableStateOf<ComposerMove?>(null) }
    // #EXP-2782: a share still being delivered holds a move back (the files
    // read into THIS composer first, then go with it).
    var deliveringShare by remember { mutableStateOf(false) }
    val allTabs = tabs.visible + tabs.overflow
    val selected = allTabs.firstOrNull { it.value == tabs.selected } ?: allTabs.first()
    val selectedAgent = selected.id?.takeIf { selected.kind == NewComposer.TabKind.Agent }?.let { id -> agents.firstOrNull { it.agentId == id } }
    val tabIcons = remember(allTabs, tabAgents, tabDevices) {
        allTabs.associate { tab ->
            tab.value to when (tab.kind) {
                NewComposer.TabKind.Issue -> NewComposerGlyphs.ISSUE
                // #EXP-2746: a phone's tab wears `smartphone`.
                NewComposer.TabKind.Device -> if (tabDevices.any { it.deviceId == tab.id && it.isPhone }) NewComposerGlyphs.PHONE else NewComposerGlyphs.DEVICE
                NewComposer.TabKind.Agent -> tabAgents.firstOrNull { it.agentId == tab.id }
                    ?.let { if (it.assistant) NewComposerGlyphs.ASSISTANT else it.icon.ifEmpty { NewComposerGlyphs.AGENT } }
                    ?: NewComposerGlyphs.AGENT
            }
        }
    }
    // #EXP-2696: an agent's colour on its tab glyph (the Assistant keeps its mark's ink).
    val tabIconColors = remember(allTabs, tabAgents) {
        allTabs.mapNotNull { tab ->
            if (tab.kind != NewComposer.TabKind.Agent) return@mapNotNull null
            tabAgents.firstOrNull { it.agentId == tab.id }?.takeIf { !it.assistant && it.color.isNotEmpty() }?.let { tab.value to it.color }
        }.toMap()
    }
    // The selected tab names the recipient / the machine (never a draft write).
    LaunchedEffect(selected.value, candidateDevices == null) {
        // #EXP-2782: another server's tab moves the composer there (looked
        // at again once this server's devices land: a device tab picked before
        // then may turn out to be another server's).
        // A device can sit on two servers under one id: only once this
        // server's devices are known does a device tab count as elsewhere.
        val known = selected.kind != NewComposer.TabKind.Device || candidateDevices != null
        if (known) elsewhere.accountOfTab(selected.value, localTabValues)?.let { account ->
            pendingMove = ComposerMove(account, tab = selected.value)
            return@LaunchedEffect
        }
        viewModel.showTab(selected.value)
        when (selected.kind) {
            NewComposer.TabKind.Agent -> viewModel.setRecipient(selected.id)
            NewComposer.TabKind.Device -> {
                viewModel.setRecipient(null)
                selected.id?.let(viewModel::followDeviceTab)
            }
            NewComposer.TabKind.Issue -> viewModel.setRecipient(null)
        }
    }

    // ── Restore (composer-draft.json `restoreCases`) ────────────────────────
    LaunchedEffect(restoredRaw) {
        val raw = restoredRaw ?: return@LaunchedEffect
        withTimeoutOrNull(RESTORE_WAIT_MS) {
            snapshotFlow { agents.isNotEmpty() && memberTeams.isNotEmpty() }.first { it }
        }
        // #EXP-2782: moved here from another server: its text wins.
        if (viewModel.carriedIn) {
            viewModel.consumeRestored()
            return@LaunchedEffect
        }
        val state = ComposerDraft.restore(
            raw,
            ComposerDraft.Available(
                tabs = currentTabs(null).let { it.visible + it.overflow }.map { it.value } +
                    // A device still resolving keeps its tab (its pick drops below if it never shows).
                    listOfNotNull((raw as? kotlinx.serialization.json.JsonObject)?.get("tab")?.let { (it as? kotlinx.serialization.json.JsonPrimitive)?.content }?.takeIf { it.startsWith("device:") && candidateDevices == null }),
                teamIds = memberTeams.map { it.id },
                deviceIds = candidateDevices.orEmpty().map { it.deviceId },
                repositoryIds = teamRepos.map { it.id },
            ),
        )
        viewModel.consumeRestored()
        viewModel.applyRestored(state)
        state.issue?.let(issueViewModel::restoreComposer)
    }

    // ── The field (the steer composer's hoisted-value pattern) ──────────────
    val draftSync = remember(viewModel) { ComposerDraftSync(viewModel.draft) }
    var composerField by draftSync
    var composerArmed by remember { mutableStateOf(false) }
    LaunchedEffect(draftSync) { draftSync.follow { composerArmed = false } }
    fun setField(next: TextFieldValue) {
        composerField = next
        viewModel.setDraft(next.text)
    }

    // A play button's issues (or prompt) start a Temporary session: its
    // device's tab, and the issues stand in the text as chips (once).
    val subject by viewModel.subject.collectAsStateWithLifecycle()
    val pool by viewModel.startCandidates.collectAsStateWithLifecycle()
    LaunchedEffect(device?.deviceId) {
        val settled = device ?: return@LaunchedEffect
        if (viewModel.seed.hasSubject && viewModel.seed.tab == null) viewModel.seedTab(NewComposer.deviceTab(settled.deviceId))
    }
    var refsPlaced by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(subject, pool, issueRefCandidates) {
        if (refsPlaced) return@LaunchedEffect
        val ids = (subject as? ComposerSubject.Issues)?.ids ?: return@LaunchedEffect
        val idents = ids.mapNotNull { id ->
            pool.firstOrNull { it.id == id }?.identifier ?: issueRefCandidates.firstOrNull { it.issueId == id }?.identifier
        }
        if (idents.size < ids.size) return@LaunchedEffect
        refsPlaced = true
        val missing = idents.filter { "#$it" !in composerField.text }
        if (missing.isEmpty()) return@LaunchedEffect
        val lead = missing.joinToString(" ") { "#$it" } + " "
        val text = lead + composerField.text
        setField(TextFieldValue(text, TextRange(text.length)))
    }

    // The Issue tab's fields mirror into the draft's state (a write only
    // once the person touched them; a restore or a default never writes).
    var issueTouched by remember { mutableStateOf(false) }

    // #EXP-2782: a move from another server's composer lands here: its tab,
    // teams, text, title and files (the files upload to THIS server).
    LaunchedEffect(carried) {
        val carry = carried ?: return@LaunchedEffect
        viewModel.adoptCarried(carry.tab, carry.teams)
        setField(TextFieldValue(carry.text, TextRange(carry.text.length)))
        carry.title?.let { title ->
            issueTouched = true
            issueViewModel.onTitleChange(title)
        }
        carry.files.forEach { viewModel.addImage(it.uri, it.bytes, it.filename, it.contentType) }
        onCarried()
    }
    // #EXP-2782: a pick of another server's tab or team: the text, title and
    // files go with the composer, and this server's draft of them goes.
    LaunchedEffect(pendingMove, deliveringShare) {
        val move = pendingMove ?: return@LaunchedEffect
        if (deliveringShare) return@LaunchedEffect
        pendingMove = null
        val carry = ComposerCarry(
            account = move.account,
            tab = move.tab,
            teams = move.teams,
            text = composerField.text,
            title = issue.title.takeIf { it.isNotEmpty() },
            files = images.map { ComposerCarry.CarriedFile(it.uri, it.bytes, it.filename, it.contentType) },
        )
        viewModel.discardNew()
        issueViewModel.clearComposer()
        onMove(carry)
    }
    LaunchedEffect(issue.title, issue.boardId, issue.status, issue.priority, issue.assigneeId, issue.labelIds, board?.teamId) {
        val empty = issue.title.isEmpty() && !issueTouched
        viewModel.setIssueDraft(
            if (empty) {
                null
            } else {
                ComposerDraft.IssueState(
                    title = issue.title,
                    teamId = board?.teamId,
                    boardId = issue.boardId,
                    status = issue.status.rowId ?: issue.status.id,
                    priority = issue.priority.ordinal,
                    assigneeId = issue.assigneeId,
                    labelIds = issue.labelIds.toList(),
                )
            },
            touch = issueTouched,
        )
    }

    // ── `@` / `#` / `:` / `/` (the Agent page's autocomplete) ───────────────
    val currentOnOpenIssue by rememberUpdatedState(onOpenIssue)
    val issueRefHandler = remember(issueRefCandidates, issueRefMenu) {
        IssueRefHandler(
            issueRefCandidates,
            searchServer = viewModel::searchIssueRefs,
            menu = issueRefMenu,
            searchMenuServer = viewModel::searchIssueRefMenu,
        ) { target -> currentOnOpenIssue(target.issueId) }
    }
    val chatTab = selected.kind != NewComposer.TabKind.Issue
    val toMyAssistant = selectedAgent?.assistant == true
    val teamPrompts = if (toMyAssistant) chatTeamPrompts else actionsState.actions.orEmpty().map { SlashPrompt(it.id, it.name, it.icon) }
    val slashPrompts = remember(draft, teamPrompts, chatTab) {
        if (chatTab) SlashCommands.promptMatches(draft, teamPrompts) else emptyList()
    }
    val triggers = autocompleteTriggersAt(
        beforeCaret = composerField.text.take(composerField.selection.start),
        mentionsEnabled = mentionMembers.isNotEmpty(),
        refsEnabled = issueRefCandidates.isNotEmpty() || issueRefMenu.targets.isNotEmpty(),
    )
    val mentionCandidates = mentionCandidatesFor(mentionMembers, triggers.mentionQuery)
    val refCandidates = emptyList<IssueRefTarget>()
    val emojiMatch = triggers.emoji
    val emojiData = rememberEmojiData(enabled = emojiMatch != null)
    val emojiPrefs = rememberEmojiPrefs()
    val emojiCandidates = if (emojiMatch != null && emojiData != null) emojiData.search(emojiMatch.query, limit = EMOJI_TYPEAHEAD_LIMIT) else emptyList()
    LaunchedEffect(triggers.none) { if (triggers.none) composerArmed = false }
    fun commitToken(spliced: TextFieldValue?) {
        val next = spliced ?: return
        setField(next)
        composerArmed = false
    }
    val closedShortcode = emojiMatch?.takeIf { it.closed }?.query
    LaunchedEffect(closedShortcode, emojiData, composerArmed) {
        val code = closedShortcode ?: return@LaunchedEffect
        if (!composerArmed) return@LaunchedEffect
        val record = emojiData?.findShortcode(code) ?: return@LaunchedEffect
        commitToken(composerField.withEmoji(record, trailingSpace = false))
        emojiPrefs.pushRecent(record.unicode)
    }
    val menuOpen = composerArmed && (mentionCandidates.isNotEmpty() || emojiCandidates.isNotEmpty())
    val candidateCount = autocompleteCandidateCount(mentionCandidates, refCandidates, emojiCandidates)
    var menuSelected by remember { mutableIntStateOf(0) }
    LaunchedEffect(mentionCandidates, emojiCandidates) { menuSelected = 0 }
    fun pickSelectedToken() {
        pickAutocompleteAt(
            index = menuSelected.coerceIn(0, (candidateCount - 1).coerceAtLeast(0)),
            mentionCandidates = mentionCandidates,
            refCandidates = refCandidates,
            emojiCandidates = emojiCandidates,
            onPickMention = { commitToken(composerField.withMention(it)) },
            onPickIssueRef = { commitToken(composerField.withIssueRef(it)) },
            onPickEmoji = { record ->
                commitToken(composerField.withEmoji(record, trailingSpace = true))
                emojiPrefs.pushRecent(record.unicode)
            },
        )
    }
    val composerFocus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    IssueTypeaheadSheetHost(
        handler = issueRefHandler.takeIf { issueRefCandidates.isNotEmpty() || issueRefMenu.targets.isNotEmpty() },
        field = composerField,
        armed = composerArmed && triggers.issueRef != null,
        onDisarm = { composerArmed = false },
        onCommit = { next -> commitToken(next) },
        onRefocus = {
            runCatching { composerFocus.requestFocus() }
            keyboard?.show()
        },
    )
    // The New chat shortcut: the field focused once attached.
    LaunchedEffect(pendingComposerFocus) {
        if (!pendingComposerFocus) return@LaunchedEffect
        repeat(FOCUS_TRIES) {
            if (runCatching { composerFocus.requestFocus() }.isSuccess) {
                keyboard?.show()
                onComposerFocused()
                return@LaunchedEffect
            }
            kotlinx.coroutines.delay(FOCUS_STEP_MS)
        }
        onComposerFocused()
    }

    // ── Landing ─────────────────────────────────────────────────────────────
    val startedSessionId by viewModel.startedSessionId.collectAsStateWithLifecycle()
    LaunchedEffect(startedSessionId) {
        val id = startedSessionId ?: return@LaunchedEffect
        viewModel.consumeStartedSession()
        onLandInChat(id)
    }
    val createdIssueId by issueViewModel.createdIssueId.collectAsStateWithLifecycle()
    LaunchedEffect(createdIssueId) {
        val id = createdIssueId ?: return@LaunchedEffect
        issueViewModel.consumeCreated()
        // A Create deletes the draft (new-composer.json `composerDismiss` sent).
        viewModel.discardNew()
        onCreatedIssue(id)
    }

    // ── Gate + action ───────────────────────────────────────────────────────
    val busy = sending || starting != null || runState is ActionRunState.Sending
    val agentNotReady = device?.agentNotReady(launch.agent) == true
    val hasMessage = draft.isNotBlank() || images.isNotEmpty()
    val withinLimit = AgentComposerPrompt.withinLimit(draft, images.count { it.isImage }, images.filter { !it.isImage }.map { it.filename })
    val row = NewComposer.bottomRow(
        selected.kind,
        assistant = toMyAssistant,
        pinsModel = selectedAgent?.let { a -> !a.assistant && agentDefinitions.firstOrNull { it.id == a.agentId }?.let { d -> (d.runnerDefaults.model ?: d.model) != null } == true } == true,
    )
    val canSend = when (selected.kind) {
        NewComposer.TabKind.Issue -> IssueDraftPage.createEnabled(issue.title, issue.boardId != null, issue.creating, uploadsInFlight)
        NewComposer.TabKind.Agent -> selectedAgent != null && hasMessage && withinLimit && !busy && teamId != null
        NewComposer.TabKind.Device -> device != null && !agentNotReady && hasMessage && withinLimit && !busy && teamId != null && steerEnabled == true
    }
    fun act() {
        if (!canSend) return
        when (selected.kind) {
            NewComposer.TabKind.Issue -> {
                issueViewModel.prepareComposerCreate(
                    description = composerField.text.replace(IMAGE_MARKER, "").trim(),
                    files = images.map { HeldFile(it.key, it.uri, it.filename, it.contentType) },
                )
                issueViewModel.create()
            }
            else -> viewModel.submit()
        }
    }
    val actionLabel = when (row.action) {
        NewComposer.Action.Create -> NewComposer.Copy.CREATE
        NewComposer.Action.Send -> if (selected.kind == NewComposer.TabKind.Agent) {
            AgentComposerPrompt.submitTitle(AgentComposerPrompt.Subject.Agent)
        } else {
            AgentComposerPrompt.submitTitle(AgentComposerPrompt.Subject.None)
        }
    }

    // ── Feedback ────────────────────────────────────────────────────────────
    val toaster = LocalToaster.current
    val retry by rememberUpdatedState { act() }
    LaunchedEffect(runState) {
        val failed = runState as? ActionRunState.Failed ?: return@LaunchedEffect
        val toastId = toaster.error(
            if (selected.kind == NewComposer.TabKind.Agent) FeedbackStates.errorTitle("send", "the message") else FeedbackStates.errorTitle("start", "the session"),
            failed.message,
            ToastAction(FeedbackStates.RETRY) { retry() },
        )
        viewModel.clearRunFailure(toastId)
    }
    val startTimedOut by viewModel.startTimedOut.collectAsStateWithLifecycle()
    LaunchedEffect(startTimedOut) {
        val label = startTimedOut ?: return@LaunchedEffect
        val toastId = toaster.error(
            FeedbackStates.STARTING_TIMEOUT_TITLE,
            FeedbackStates.startingTimeoutDescription(label),
            ToastAction(FeedbackStates.RETRY) { retry() },
        )
        viewModel.consumeStartTimedOut(toastId)
    }
    val dismissToast by viewModel.dismissToast.collectAsStateWithLifecycle()
    LaunchedEffect(dismissToast) {
        val id = dismissToast ?: return@LaunchedEffect
        toaster.dismiss(id)
        viewModel.consumeDismissToast()
    }
    val uploadFailure by viewModel.uploadFailure.collectAsStateWithLifecycle()
    FailedActionToast(uploadFailure, "upload", "the attachment", onShown = viewModel::clearUploadFailure, retry = { retry() })

    // ── Closing: Back never discards ────────────────────────────────────────
    val reopen by rememberUpdatedState(onReopen)
    fun leave() {
        if (viewModel.leaveNew()) {
            toaster.info(NewComposer.Copy.DRAFT_SAVED, action = ToastAction(NewComposer.Copy.REOPEN) { reopen() })
        }
        onBack()
    }
    // Back with no menu open = the page's own (it slides away, then [leave]).
    BackHandler(enabled = menuOpen) { composerArmed = false }

    // ── Attachments ─────────────────────────────────────────────────────────
    val addPick: (ComposerPick) -> Unit = { picked ->
        when (picked) {
            is ComposerPick.Read -> viewModel.addImage(picked.uri, picked.bytes, picked.filename, picked.mime)
            is ComposerPick.Refused -> viewModel.refuseAttachment(picked.message)
        }
    }
    val attach = rememberComposerAttachPicker(addPick)

    // EXP-1635 (share-targets.json STEP 2): a share picked for a new chat or an
    // agent lands HERE: its tab picked, the text and files in, nothing sent
    // until Send. The pick is an agent id or `temporary` (a device tab).
    run {
        val context = androidx.compose.ui.platform.LocalContext.current
        val selection = remember(context) { com.exponential.app.ui.share.shareSelection(context) }
        val chatShare by selection.pendingChatShare.collectAsStateWithLifecycle()
        val shareScope = androidx.compose.runtime.rememberCoroutineScope()
        LaunchedEffect(chatShare) {
            val waiting = chatShare?.takeIf { it.sessionId == null } ?: return@LaunchedEffect
            com.exponential.app.ui.share.takeChatShare(shareScope, { selection.takePendingChatShare(waiting) }) {
                deliveringShare = true
                try {
                when (val pick = waiting.pick) {
                    null -> Unit
                    com.exponential.app.domain.ComposerAgentRow.TEMPORARY_PICK ->
                        device?.let { viewModel.pickTab(NewComposer.deviceTab(it.deviceId)) }
                    else -> viewModel.pickTab(NewComposer.agentTab(pick))
                }
                waiting.teamId?.let { viewModel.setTeamFilter(listOf(it)) }
                    ?: viewModel.resolveScopeFrom(listOfNotNull(waiting.share.subject, waiting.share.text).joinToString(" "))
                com.exponential.app.ui.share.deliverChatShare(
                    context = context,
                    share = waiting.share,
                    currentDraft = composerField.text,
                    onText = { text -> setField(TextFieldValue(text, TextRange(text.length))) },
                    onPick = addPick,
                )
                } finally {
                    deliveringShare = false
                }
            }
        }
    }
    ComposerImageMarkers(images, composerField) { setField(it) }

    // ── Sheets ──────────────────────────────────────────────────────────────
    var moreOpen by remember { mutableStateOf(false) }
    var teamsOpen by remember { mutableStateOf(false) }
    // #EXP-2772: + › Design closes the + and opens THE Select's sheet.
    var designOpen by remember { mutableStateOf(false) }
    var plusMenuOpen by remember { mutableStateOf(false) }
    var mcpPickerOpen by remember { mutableStateOf(false) }
    var skillPickerOpen by remember { mutableStateOf(false) }

    val namedTeams = memberTeams.map { NewComposer.NamedTeam(it.id, it.name) }
    val teamIds = namedTeams.map { it.id }

    val placeholder = when (selected.kind) {
        NewComposer.TabKind.Issue -> NewComposer.Copy.DESCRIPTION_PLACEHOLDER
        NewComposer.TabKind.Agent -> NewComposer.Copy.agentPlaceholder(selected.label)
        NewComposer.TabKind.Device -> NewComposer.Copy.devicePlaceholder(selected.label)
    }

    NewComposerPage(
        tabs = tabs,
        tabIcons = tabIcons,
        tabIconColors = tabIconColors,
        onPickTab = viewModel::pickTab,
        onBack = ::leave,
        backEnabled = !menuOpen,
        moreOpen = moreOpen,
        onMoreOpenChange = { moreOpen = it },
        more = { close ->
            tabs.overflow.forEach { tab ->
                NewComposerMoreRow(
                    label = tab.label,
                    icon = newComposerTabGlyph(tab, agents.firstOrNull { it.agentId == tab.id }?.assistant == true),
                    onClick = {
                        close()
                        viewModel.pickTab(tab.value)
                    },
                    modifier = Modifier.testTag("${NewComposer.TestIds.MORE}-${tab.value}"),
                )
            }
            NewComposerMoreRow(
                label = NewComposer.Copy.DISCARD,
                icon = ExpIcons.uiClose,
                destructive = true,
                onClick = {
                    close()
                    viewModel.discardNew()
                    issueViewModel.clearComposer()
                    issueTouched = false
                    composerField = TextFieldValue("")
                },
                modifier = Modifier.testTag("${NewComposer.TestIds.MORE}-discard"),
            )
        },
        title = if (selected.kind == NewComposer.TabKind.Issue) issue.title else null,
        onTitleChange = { title ->
            issueTouched = true
            issueViewModel.onTitleChange(title)
        },
        field = composerField,
        onFieldChange = { next ->
            if (next.text != composerField.text) composerArmed = true
            setField(next)
        },
        fieldModifier = Modifier.focusRequester(composerFocus).onPreviewKeyEvent { event ->
            if (event.type != KeyEventType.KeyDown || !menuOpen || candidateCount == 0) return@onPreviewKeyEvent false
            when (event.key) {
                Key.DirectionUp -> { menuSelected = (menuSelected - 1 + candidateCount) % candidateCount; true }
                Key.DirectionDown -> { menuSelected = (menuSelected + 1) % candidateCount; true }
                Key.Enter, Key.NumPadEnter, Key.Tab -> { pickSelectedToken(); true }
                Key.Escape -> { composerArmed = false; true }
                else -> false
            }
        },
        placeholder = placeholder,
        action = row.action,
        actionLabel = actionLabel,
        actionEnabled = canSend,
        sending = if (selected.kind == NewComposer.TabKind.Issue) issue.creating else sending || starting != null,
        onAction = ::act,
        onPlus = { plusMenuOpen = true },
        chipRefs = issueRefHandler,
        plusAnchor = { ComposerAttachMenu(attach) },
        strip = {
            val startingShown = rememberDelayedFlag(starting != null)
            starting?.takeIf { startingShown }?.let { StartingRow(it) }
            PendingAttachmentStrip(
                items = images,
                enabled = !sending,
                onRemove = { index -> removeComposerAttachment(images, index, composerField, { setField(it) }, viewModel::removeImage) },
            )
            FieldError(imageError, modifier = Modifier.padding(bottom = 4.dp))
        },
        above = {
            Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
                if (slashPrompts.isNotEmpty()) {
                    NewComposerSlashRows(slashPrompts) { prompt ->
                        viewModel.pickPrompt(prompt.id)
                        setField(TextFieldValue(""))
                    }
                }
                if (menuOpen) {
                    AutocompleteRows(
                        mentionCandidates = mentionCandidates,
                        refCandidates = refCandidates,
                        emojiCandidates = emojiCandidates,
                        selectedIndex = menuSelected,
                        onPickMention = { commitToken(composerField.withMention(it)) },
                        onPickIssueRef = { commitToken(composerField.withIssueRef(it)) },
                        onPickEmoji = { record ->
                            commitToken(composerField.withEmoji(record, trailingSpace = true))
                            emojiPrefs.pushRecent(record.unicode)
                        },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                // Why a device tab cannot start (the one caption the row keeps).
                val blocker = when {
                    selected.kind != NewComposer.TabKind.Device -> null
                    steerEnabled == false -> "Remote start isn't available on this server."
                    agentNotReady -> "Not ready on ${device?.deviceLabel?.ifBlank { device?.deviceId }}. Run the doctor there."
                    else -> null
                }
                blocker?.let {
                    Text(
                        it,
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        modifier = Modifier.padding(horizontal = 8.dp).testTag("launch-not-ready-note"),
                    )
                }
            }
        },
    ) {
        when (selected.kind) {
            NewComposer.TabKind.Issue -> {
                val world = remember(scopeSource, teamFilter) {
                    val filter = teamFilter
                    if (filter == null) {
                        scopeSource.world
                    } else {
                        scopeSource.world.copy(
                            teams = scopeSource.world.teams.filter { it.id in filter },
                            boards = scopeSource.world.boards.filter { it.teamId in filter },
                        )
                    }
                }
                val scopeValue = ScopePicker.Value(teamId = board?.teamId, boardId = board?.id)
                NewComposerField(
                    id = "teamBoard",
                    props = remember(world, scopeValue) { ScopePicker.selectProps(world, ScopePicker.Mode.TEAM_BOARD, scopeValue, title = ScopePicker.SELECT_COPY_CREATE_TITLE).asField() },
                    onChange = { raw ->
                        ScopePicker.selectChange(world, ScopePicker.Mode.TEAM_BOARD, raw).boardId?.let {
                            issueTouched = true
                            issueViewModel.pickBoard(it)
                        }
                    },
                )
                val creatable = statuses.filter { it.category != IssueStatusCategory.Duplicate }
                NewComposerField(
                    id = "status",
                    props = remember(creatable, issue.status) { IssuePropertySelect.statusProps(creatable.map { it.toSelectStatus() }, issue.status.id).asField() },
                    onChange = { raw ->
                        creatable.firstOrNull { it.id == raw }?.let {
                            issueTouched = true
                            issueViewModel.setStatus(it)
                        }
                    },
                )
                NewComposerField(
                    id = "priority",
                    props = remember(issue.priority) { IssuePropertySelect.priorityProps(issue.priority.wire).asField() },
                    onChange = { raw ->
                        if (raw.isNotEmpty()) {
                            issueTouched = true
                            issueViewModel.onChipChange { it.copy(priority = IssuePriority.fromWire(raw)) }
                        }
                    },
                )
                val hideAssignee = soloMemberId != null && teamAgents.isEmpty() && issue.assigneeAgentId == null
                if (!hideAssignee) {
                    NewComposerField(
                        id = "assignee",
                        props = remember(teamUsers, assignableAgents, issue.assigneeId, issue.assigneeAgentId) {
                            assigneeFieldProps(
                                members = teamUsers.map { FieldOption(it.name?.ifBlank { null } ?: it.email, it.id, image = it.image ?: "") },
                                agents = assignableAgents.map { FieldOption(it.name, "agent:${it.id}", icon = it.icon?.ifEmpty { null } ?: NewComposerGlyphs.AGENT, iconColor = it.color) },
                                value = issue.assigneeAgentId?.let { "agent:$it" } ?: issue.assigneeId,
                            )
                        },
                        onChange = { raw ->
                            issueTouched = true
                            issueViewModel.onChipChange {
                                when {
                                    raw.startsWith("agent:") -> it.copy(assigneeId = null, assigneeAgentId = raw.removePrefix("agent:"))
                                    raw.isEmpty() || raw == NO_ASSIGNEE -> it.copy(assigneeId = null, assigneeAgentId = null)
                                    else -> it.copy(assigneeId = raw, assigneeAgentId = null)
                                }
                            }
                        },
                    )
                }
                NewComposerField(
                    id = "labels",
                    props = remember(labels, issue.labelIds) {
                        fieldSelectProps(
                            name = "labels",
                            label = LABELS,
                            value = labels.filter { it.id in issue.labelIds }.joinToString(",") { it.id },
                            options = labels.map { FieldOption(it.name, it.id, icon = "circle", iconColor = it.color) },
                            multiple = true,
                            countLabel = LABELS_COUNT,
                        )
                    },
                    onChange = { raw ->
                        issueTouched = true
                        val ids = raw.split(',').filter { it.isNotEmpty() }.toSet()
                        issueViewModel.onChipChange { it.copy(labelIds = ids) }
                    },
                )
            }
            NewComposer.TabKind.Agent -> {
                val def = agentDefinitions.firstOrNull { it.id == selectedAgent?.agentId }
                val defaults = def?.runnerDefaults
                val agentDeviceId = defaults?.deviceId ?: def?.deviceId?.ifEmpty { null }
                // An agent naming no device runs on the viewer's default one (the Assistant's usual case).
                val agentDevice = candidateDevices.orEmpty().firstOrNull { it.deviceId == agentDeviceId }
                    ?: device.takeIf { agentDeviceId == null }
                val deviceName = agentDevice?.let(::deviceOptionLabel)
                    ?: deviceRows.firstOrNull { it.deviceId == agentDeviceId }?.label?.ifBlank { null }
                val cli = defaults?.cli ?: def?.cli ?: DEFAULT_AGENT
                val accountText = agentDevice?.let { d ->
                    val options = accountOptionsFor(d, availableAgentsFor(d)).filter { it.agent == cli }
                    val named = defaults?.account ?: def?.account
                    (if (named != null) options.firstOrNull { it.id == named } else com.exponential.app.domain.AccountOptions.lastUsed(options) ?: options.firstOrNull())?.email
                } ?: agentLabel(cli)
                val pinned = defaults?.model ?: def?.model
                row.fields.forEach { field ->
                    when (field.id) {
                        "device" -> NewComposerField("device", readOnlyField("device", DEVICE_LABEL, deviceName, NewComposerGlyphs.DEVICE), description = "$DEVICE_LABEL: ${deviceName ?: "—"} (the agent's own)")
                        "account" -> NewComposerField("account", readOnlyField("account", ACCOUNT_LABEL, accountText), description = "$ACCOUNT_LABEL: $accountText (the agent's own)")
                        "model" -> if (field.mode == NewComposer.FieldMode.Read) {
                            NewComposerField("model", readOnlyField("model", MODEL_LABEL, pinned?.let(::modelLabel), NewComposerGlyphs.MODEL), description = "$MODEL_LABEL: ${pinned?.let(::modelLabel)} (the agent pins it)")
                        } else {
                            val options = modelOptionsFor(cli)
                            val value = agentModel ?: pinned ?: options.firstOrNull().orEmpty()
                            NewComposerField(
                                id = "model",
                                props = remember(options, value, agentEffort, cli) { modelEffortProps(cli, options, value, agentEffort.orEmpty()) },
                                onChange = { raw ->
                                    val (model, effort) = modelEffortChange(raw)
                                    if (model.isNotEmpty()) {
                                        viewModel.setAgentModel(model)
                                        viewModel.setAgentEffort(effort.ifEmpty { null })
                                    }
                                },
                            )
                        }
                    }
                }
            }
            NewComposer.TabKind.Device -> {
                val accountOptions = accountOptionsFor(device, availableAgentsFor(device))
                // #EXP-2746 (phone-runner.json): a phone's local agent runs
                // on its model alone: no repository, no account value.
                deviceTabFields(row.fields, launch.agent).forEach { field ->
                    when (field.id) {
                        "repository" -> NewComposerField(
                            id = "repository",
                            props = remember(teamRepos, chatRepoId) {
                                fieldSelectProps("repository", REPOSITORY_LABEL, chatRepoId, teamRepos.map { FieldOption(it.fullName, it.id, icon = NewComposerGlyphs.REPOSITORY) })
                            },
                            onChange = { raw -> if (raw.isNotEmpty()) viewModel.setChatRepo(raw) },
                        )
                        "model" -> {
                            // #EXP-2746: a phone's local models, each disabled
                            // until the phone holds it.
                            val choices = if (LocalLaunch.isLocalAgent(launch.agent)) LocalLaunch.modelChoices(device?.models) else null
                            val options = choices?.map { it.value } ?: modelOptionsFor(launch.agent)
                            val disabled = choices.orEmpty().filter { it.disabled }.map { it.value }.toSet()
                            NewComposerField(
                                id = "model",
                                props = remember(options, disabled, launch.model, launch.effort, launch.agent) { modelEffortProps(launch.agent, options, launch.model, launch.effort, disabled) },
                                onChange = { raw ->
                                    val (model, effort) = modelEffortChange(raw)
                                    if (model.isNotEmpty()) {
                                        viewModel.setModel(model)
                                        viewModel.setEffort(effort)
                                    }
                                },
                            )
                        }
                        // #EXP-2782: THE AccountPicker, each login with its usage.
                        "account" -> ComposerAccountPicker(
                            options = remember(accountOptions) { accountOptions.map { it.toPickerAccount() } },
                            value = (accountOptions.firstOrNull { it.key == launch.accountKey } ?: accountOptions.firstOrNull())?.key,
                            onChange = { key -> accountOptions.firstOrNull { it.key == key }?.let(viewModel::selectAccount) },
                            testTag = "${NewComposer.TestIds.BOTTOM_ROW}-account",
                        )
                    }
                }
            }
        }
    }

    // ── The team filter (#EXP-2763: + › Team): THE genUI Select, multiple ───
    if (teamsOpen) {
        GenUiSelect(
            surfaceId = "new-composer-teams",
            // #EXP-2782: every signed-in server's teams; another server's
            // moves the composer there with just it checked.
            props = teamFilterProps(
                namedTeams + elsewhere.teams.map { NewComposer.NamedTeam(it.id, it.name) },
                teamFilter,
                (memberTeams + elsewhere.teams).associate { it.id to it.iconUrl },
            ),
            onChange = { raw ->
                when (val press = ComposerAccounts.teamPress(teamFilter, raw, teamIds, elsewhere)) {
                    is ComposerAccounts.TeamPress.Local -> viewModel.setTeamFilter(press.filter)
                    is ComposerAccounts.TeamPress.Move -> {
                        teamsOpen = false
                        pendingMove = ComposerMove(
                            press.account,
                            tab = selected.value.takeIf { selected.kind == NewComposer.TabKind.Issue },
                            teams = listOf(press.teamId),
                        )
                    }
                }
            },
            open = true,
            hidden = true,
            onOpenChange = { if (!it) teamsOpen = false },
            node = "teams",
        )
    }

    // ── The Design pick (#EXP-2772: + › Design): THE genUI Select ──────────
    if (designOpen) {
        GenUiSelect(
            surfaceId = "composer-design-system",
            props = designPickProps(designPick),
            onChange = { raw -> if (raw.isNotEmpty()) viewModel.setDesignPick(raw) },
            open = true,
            hidden = true,
            onOpenChange = { if (!it) designOpen = false },
            node = "design",
        )
    }

    // ── The ONE + menu (composer-menu.json) ─────────────────────────────────
    if (plusMenuOpen) {
        val temporary = selected.kind == NewComposer.TabKind.Device
        val agentTab = selected.kind == NewComposer.TabKind.Agent
        NewComposerPlusMenu(
            surface = if (temporary) ComposerMenuSurface.Launch else ComposerMenuSurface.Agent,
            // #EXP-2746: a phone's local agent has no MCP servers, skills,
            // computer use or repository (its Effort is gone already).
            conditions = LocalLaunch.conditions(ComposerMenuConditions(
                temporary = temporary,
                mcp = chatTab && mcpServers.isNotEmpty(),
                mcpPick = chatTab,
                skills = temporary && skills.isNotEmpty(),
                computerUse = when {
                    temporary -> device?.canToggleComputerUse == true
                    agentTab -> agentComputerUseOffered
                    else -> false
                },
                computerUsePick = chatTab,
                prompts = chatTab && teamPrompts.isNotEmpty(),
                designSystems = temporary && designPick.visible,
            ), if (temporary) launch.agent else ""),
            codex = launch.agent == "codex",
            effortValue = effortLabel(launch.effort),
            mcpValue = mcpPickValue(mcpServerIds.size),
            computerUse = if (temporary) computerUse else agentComputerUse,
            canAttach = images.count { it.isImage } < MAX_STEER_IMAGES || images.count { !it.isImage } < MAX_STEER_FILES,
            onRow = { id ->
                plusMenuOpen = false
                when (id) {
                    ComposerMenuRowId.AddFile -> attach.open = true
                    ComposerMenuRowId.McpServers -> mcpPickerOpen = true
                    ComposerMenuRowId.Skills -> skillPickerOpen = true
                    ComposerMenuRowId.DesignSystem -> designOpen = true
                    else -> Unit
                }
            },
            onComputerUseChange = { on -> if (temporary) viewModel.setComputerUse(on) else viewModel.setAgentComputerUse(on) },
            onDismiss = { plusMenuOpen = false },
            issues = remember(issueRefCandidates) { issueRefCandidates.map(::issueOption) },
            text = composerField.text,
            onToggleIssue = { option, add ->
                setField(if (add) insertIssueRef(composerField, option.identifier) else removeIssueRef(composerField, option.identifier))
            },
            prompts = teamPrompts,
            onPickPrompt = viewModel::pickPrompt,
            values = mapOf(
                ComposerMenuRowId.Skills to skillsMenuValue(skillIds.size),
                ComposerMenuRowId.DesignSystem to designPick.label,
            ),
            // #EXP-2782 (`teamFilterShown`): never on an agent tab.
            teamRow = if (NewComposer.teamFilterShown(selected.kind, namedTeams.size + elsewhere.teams.size)) {
                NewComposer.teamFilterLabel(teamFilter, namedTeams) to {
                    plusMenuOpen = false
                    teamsOpen = true
                }
            } else {
                null
            },
        )
    }
    if (mcpPickerOpen) {
        McpServerPicker(
            servers = mcpServers,
            value = mcpServerIds,
            onToggle = viewModel::toggleMcpServer,
            open = true,
            onOpenChange = { open -> if (!open) mcpPickerOpen = false },
        )
    }
    if (skillPickerOpen) {
        SkillPicker(
            skills = skills,
            value = skillIds,
            onToggle = viewModel::toggleSkill,
            open = true,
            onOpenChange = { open -> if (!open) skillPickerOpen = false },
        )
    }
}

/**
 * The New composer's `+` sheet (THE composer menu, composer-menu.json):
 * Issue › is the Context multi-pick ([NewComposerContextPage]), Prompts ›
 * the team's prompts; the rest as the launch composer's.
 */
@Composable
internal fun NewComposerPlusMenu(
    surface: ComposerMenuSurface,
    conditions: ComposerMenuConditions,
    codex: Boolean,
    effortValue: String?,
    mcpValue: String?,
    computerUse: Boolean,
    canAttach: Boolean,
    onRow: (ComposerMenuRowId) -> Unit,
    onComputerUseChange: (Boolean) -> Unit,
    onDismiss: () -> Unit,
    issues: List<IssueOption>,
    text: String,
    onToggleIssue: (IssueOption, Boolean) -> Unit,
    prompts: List<SlashPrompt>,
    onPickPrompt: (String) -> Unit,
    values: Map<ComposerMenuRowId, String?> = emptyMap(),
    /** The styleguide opens a submenu at once. */
    initialPage: ComposerMenuRowId? = null,
    /** #EXP-2763: the team filter's + row (label, press). */
    teamRow: Pair<String, () -> Unit>? = null,
) {
    ComposerPlusMenuSheet(
        // Effort stands beside the model in the bottom row, never twice.
        layout = ComposerMenu.composerMenuLayout(surface, conditions)
            .filterNot { it is com.exponential.app.domain.ComposerMenuEntry.Row && it.id == ComposerMenuRowId.Effort }
            .let(::tidySeparators),
        codex = codex,
        effortValue = effortValue,
        mcpValue = mcpValue,
        computerUse = computerUse,
        canAttach = canAttach,
        onRow = onRow,
        onComputerUseChange = onComputerUseChange,
        onDismiss = onDismiss,
        issuePage = { _ -> NewComposerContextPage(issues = issues, text = text, onToggle = onToggleIssue) },
        pages = mapOf(
            ComposerMenuRowId.Prompts to { close ->
                ComposerPromptsPage(
                    prompts = prompts,
                    onPick = { prompt ->
                        onPickPrompt(prompt.id)
                        close()
                    },
                )
            },
        ),
        values = values,
        initialPage = initialPage,
        teamRow = teamRow,
    )
}

/** The `/` rows over the bottom row: the team's prompts. */
@Composable
private fun NewComposerSlashRows(prompts: List<SlashPrompt>, onPick: (SlashPrompt) -> Unit) {
    com.exponential.app.ui.components.GlassMenuSurface(modifier = Modifier.fillMaxWidth().testTag("agent-composer-slash-menu")) {
        Column(modifier = Modifier.padding(vertical = 4.dp)) {
            prompts.forEachIndexed { index, prompt ->
                com.exponential.app.ui.session.SlashPromptRow(prompt = prompt, highlighted = index == 0, onClick = { onPick(prompt) })
            }
        }
    }
}

/** Separators never lead, trail or double (composer-menu.json). */
private fun tidySeparators(rows: List<com.exponential.app.domain.ComposerMenuEntry>): List<com.exponential.app.domain.ComposerMenuEntry> {
    val out = mutableListOf<com.exponential.app.domain.ComposerMenuEntry>()
    for (row in rows) {
        val sep = row == com.exponential.app.domain.ComposerMenuEntry.Separator
        if (sep && (out.isEmpty() || out.last() == com.exponential.app.domain.ComposerMenuEntry.Separator)) continue
        out += row
    }
    while (out.lastOrNull() == com.exponential.app.domain.ComposerMenuEntry.Separator) out.removeAt(out.lastIndex)
    return out
}

/**
 * new-composer.json "model + effort": ONE Select over both, a section per
 * model, a row per effort (the CLI default first); the trigger reads
 * `Opus · High`. Value = `model|effort`; an agent with no efforts = models only.
 */
internal fun modelEffortProps(cli: String, models: List<String>, model: String, effort: String, disabled: Set<String> = emptySet()) =
    effortValuesFor(cli).let { efforts ->
        if (efforts.isEmpty()) {
            fieldSelectProps("model", MODEL_LABEL, model, models.map { FieldOption(modelLabel(it), it, disabled = it in disabled) })
        } else {
            fieldSelectProps(
                name = "model",
                label = MODEL_LABEL,
                // No model named yet: the placeholder, never an empty pair.
                value = if (model.isEmpty()) "" else "$model|$effort",
                options = models.flatMap { m ->
                    (listOf(CLI_DEFAULT_EFFORT) + efforts).map { e ->
                        FieldOption(
                            label = effortLabel(e),
                            value = "$m|$e",
                            section = modelLabel(m),
                            selectedLabel = if (e.isEmpty()) modelLabel(m) else "${modelLabel(m)} · ${effortLabel(e)}",
                            disabled = m in disabled,
                        )
                    }
                },
            )
        }
    }

/**
 * #EXP-2746 (phone-runner.json): a device tab's bottom-row fields for
 * [agent]. A phone's local agent runs on no repository (composer-menu.json
 * `repositories`) and has no login (composer-context-row.json `local`: no
 * account value): its row is the model alone (web `deviceTabFields`).
 */
internal fun deviceTabFields(fields: List<NewComposer.Field>, agent: String): List<NewComposer.Field> {
    if (!LocalLaunch.isLocalAgent(agent)) return fields
    val row = ComposerContextRow.contextRow(
        ComposerContextRow.Input(ComposerContextRow.Surface.Launch, ComposerContextRow.Recipient.Temporary, local = true),
    )
    return fields.filter { it.id != "repository" && !(it.id == "account" && row.account == null) }
}

/** A model + effort Select's change: (model, effort); a bare model = no effort. */
internal fun modelEffortChange(raw: String): Pair<String, String> =
    raw.substringBefore('|') to raw.substringAfter('|', "")

/** The assignee Select: No assignee, the members, the team's agents. */
internal fun assigneeFieldProps(members: List<FieldOption>, agents: List<FieldOption>, value: String?) =
    fieldSelectProps(
        name = "assignee",
        label = ASSIGNEE_LABEL,
        value = value ?: NO_ASSIGNEE,
        options = listOf(FieldOption(NO_ASSIGNEE_LABEL, NO_ASSIGNEE, icon = "circle-user")) +
            members.map { it.copy(section = MEMBERS_SECTION) } +
            agents.map { it.copy(section = AGENTS_SECTION) },
    )

private val IMAGE_MARKER = Regex("\\[Image #\\d+\\]\\s?")
private const val RESTORE_WAIT_MS = 3_000L
private const val FOCUS_TRIES = 40
private const val FOCUS_STEP_MS = 100L
internal const val NO_ASSIGNEE = "none"
internal const val NO_ASSIGNEE_LABEL = "No assignee"
internal const val ASSIGNEE_LABEL = "Assignee"
internal const val MEMBERS_SECTION = "Members"
internal const val AGENTS_SECTION = "Agents"
internal const val LABELS = "Labels"
internal const val LABELS_COUNT = "{count} labels"
internal const val DEVICE_LABEL = "Device"
internal const val ACCOUNT_LABEL = "Account"
internal const val MODEL_LABEL = "Model"
internal const val REPOSITORY_LABEL = "Repository"
