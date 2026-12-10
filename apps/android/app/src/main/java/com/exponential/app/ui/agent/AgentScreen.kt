package com.exponential.app.ui.agent

import com.exponential.app.ui.components.ComposerDraftSync
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.zIndex
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.domain.AgentComposerPrompt
import com.exponential.app.domain.SlashCommands
import com.exponential.app.domain.SlashPrompt
import com.exponential.app.domain.AgentComposerSeed
import com.exponential.app.domain.AgentHome
import com.exponential.app.domain.FeedbackStates
import com.exponential.app.domain.ComposerMenu
import com.exponential.app.domain.ComposerMenuConditions
import com.exponential.app.domain.ComposerMenuSurface
import com.exponential.app.domain.ComposerAgentRow
import com.exponential.app.domain.TeamsPick
import com.exponential.app.domain.ComposerContextRow
import com.exponential.app.ui.components.picker.ModelPicker
import com.exponential.app.ui.components.picker.ModelPickerOption
import com.exponential.app.ui.components.toPickerAccount
import com.exponential.app.ui.components.modelLabel
import com.exponential.app.ui.components.modelOptionsFor
import com.exponential.app.domain.ComposerMenuRowId
import androidx.compose.foundation.lazy.LazyListScope
import com.exponential.app.domain.mcpPickValue
import com.exponential.app.domain.skillsMenuValue
import com.exponential.app.ui.components.CLI_DEFAULT_EFFORT
import com.exponential.app.ui.components.effortLabel
import com.exponential.app.ui.components.effortValuesFor
import com.exponential.app.ui.components.picker.McpServerPicker
import com.exponential.app.ui.components.picker.SkillPicker
import com.exponential.app.ui.components.picker.Picker
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.components.picker.PickerMode
import com.exponential.app.domain.LaunchDeviceRules
import com.exponential.app.domain.MAX_STEER_FILES
import com.exponential.app.domain.MAX_STEER_IMAGES
import com.exponential.app.domain.resumeWorktreeFor
import com.exponential.app.domain.DeviceReadiness
import com.exponential.app.ui.components.DeviceNotReadyRow
import com.exponential.app.ui.components.DeviceLowDiskRow
import com.exponential.app.ui.components.accountOptionsFor
import com.exponential.app.ui.components.availableAgentsFor
import com.exponential.app.ui.emoji.rememberEmojiData
import com.exponential.app.ui.emoji.rememberEmojiPrefs
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.issue.NeedsInputAmber
import com.exponential.app.ui.markdown.AutocompleteRows
import com.exponential.app.ui.markdown.EMOJI_TYPEAHEAD_LIMIT
import com.exponential.app.ui.markdown.IssueRefHandler
import com.exponential.app.ui.markdown.autocompleteCandidateCount
import com.exponential.app.ui.markdown.autocompleteTriggersAt
import com.exponential.app.ui.markdown.mentionCandidatesFor
import com.exponential.app.ui.markdown.pickAutocompleteAt
import com.exponential.app.ui.markdown.withEmoji
import com.exponential.app.ui.markdown.withIssueRef
import com.exponential.app.ui.markdown.withMention
import com.exponential.app.ui.steer.ActionRunState
import com.exponential.app.domain.ToastAction
import com.exponential.app.ui.components.ExponentialMark
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.gettingstarted.GettingStartedSection
import com.exponential.app.ui.markdown.IssueRefTarget
import com.exponential.app.ui.markdown.IssueTypeaheadSheetHost
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassRow
import kotlinx.coroutines.launch

/**
 * EXP-825: the AGENT page — the ONE launcher on every client. The
 * composer card ([AgentComposer]: subject chips, the message, images, the
 * labelled submit), the `@`/`#`/`:` candidate menu under it, S-3: the agent
 * row over the card ([ComposerAgentRowView]; no options line, the runner
 * picks are + rows) and the start captions, under the dawn
 * ([AgentPageFrame], FEED-100). The "+" opens THE composer menu
 * ([ComposerPlusMenuSheet], composer-menu.json). EXP-1291: a send is ONE
 * `sessions.send` new root in the current team; the page lands on it.
 *
 * #EXP-2109: a PUSHED page (no tab bar, the back control): New › Chat, the New
 * chat shortcut and a share (empty seed), and every play button with a
 * preselection ([AgentComposerSeed] on the `agent?…` route). A start is
 * only a COMMAND — the shared delegate waits for the desktop's synced row and
 * this page opens the live session once (EXP-536).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AgentScreen(
    onBack: () -> Unit,
    /** A raw session view (`session/{id}`). */
    onOpenSession: (sessionId: String) -> Unit,
    onOpenIssue: (issueId: String) -> Unit,
    /** A chat (`chat/{id}`). */
    onOpenChat: (chatId: String) -> Unit = {},
    /** EXP-1291: an accepted send LANDS on its chat (the new root IS the
     *  chat), replacing this page when it was pushed; default = [onOpenChat]. */
    onLandInChat: (chatId: String) -> Unit = onOpenChat,
    /** The New chat shortcut asked for the composer focused (app-shortcuts.json). */
    pendingComposerFocus: Boolean = false,
    onComposerFocused: () -> Unit = {},
    viewModel: AgentComposerViewModel = hiltViewModel(),
    dataViewModel: AgentLaunchDataViewModel = hiltViewModel(),
) {
    // ── Composer state ──────────────────────────────────────────────────────
    val teamId by viewModel.teamId.collectAsStateWithLifecycle()
    LaunchedEffect(teamId) { dataViewModel.setTeam(teamId) }
    val steerEnabled by viewModel.steerEnabled.collectAsStateWithLifecycle()
    val runState by viewModel.runState.collectAsStateWithLifecycle()
    val candidateDevices by viewModel.candidateDevices.collectAsStateWithLifecycle()
    val onlineDevices by viewModel.onlineDevices.collectAsStateWithLifecycle()
    val device by viewModel.device.collectAsStateWithLifecycle()
    // EXP-836: what a play button's machine request could not be honoured as.
    val deviceRequestNote by viewModel.deviceRequestNote.collectAsStateWithLifecycle()
    val launch by viewModel.launch.collectAsStateWithLifecycle()
    val subject by viewModel.subject.collectAsStateWithLifecycle()
    val draft by viewModel.draft.collectAsStateWithLifecycle()
    val images by viewModel.images.collectAsStateWithLifecycle()
    val imageError by viewModel.imageError.collectAsStateWithLifecycle()
    val resume by viewModel.resume.collectAsStateWithLifecycle()
    val sending by viewModel.sending.collectAsStateWithLifecycle()
    val issueRefCandidates by viewModel.issueRefCandidates.collectAsStateWithLifecycle()
    val mentionMembers by viewModel.mentionMembers.collectAsStateWithLifecycle()
    val pool by viewModel.startCandidates.collectAsStateWithLifecycle()
    // EXP-1291: an action's `issue` inputs pick from the team's issues.
    // EXP-1249: the "+" menu's MCP servers pick and per-run computer use.
    val mcpServers by viewModel.mcpServers.collectAsStateWithLifecycle()
    val mcpServerIds by viewModel.mcpServerIds.collectAsStateWithLifecycle()
    // #EXP-1661: the "+" menu's Skills pick.
    val skills by viewModel.skills.collectAsStateWithLifecycle()
    val skillIds by viewModel.skillIds.collectAsStateWithLifecycle()
    val computerUse by viewModel.computerUse.collectAsStateWithLifecycle()
    // #FEED-316: a message to the picked agent's Computer use (the turn's pick).
    val agentComputerUse by viewModel.agentComputerUse.collectAsStateWithLifecycle()
    val agentComputerUseOffered by viewModel.agentComputerUseOffered.collectAsStateWithLifecycle()
    // #EXP-2668: the picked agent's definition (the context row's read values).
    val recipientDefinition by viewModel.recipientDefinition.collectAsStateWithLifecycle()
    // EXP-1270: whether Getting started still follows the card (no board yet).
    val teamHasBoard by viewModel.teamHasBoard.collectAsStateWithLifecycle()
    // EXP-1271: the start in flight, until its row lands or it times out.
    val starting by viewModel.starting.collectAsStateWithLifecycle()
    val startTimedOut by viewModel.startTimedOut.collectAsStateWithLifecycle()

    // ── Lookup data ─────────────────────────────────────────────────────────
    val actionsState by dataViewModel.actionsState.collectAsStateWithLifecycle()
    val teamRepos by dataViewModel.repos.collectAsStateWithLifecycle()
    val deviceWorktrees by dataViewModel.deviceWorktrees.collectAsStateWithLifecycle()
    val syncedDeviceRows by dataViewModel.deviceRows.collectAsStateWithLifecycle()
    // S-3: the team's agents (the agent row over the card), the viewer's
    // Assistant first.
    val agents by dataViewModel.agents.collectAsStateWithLifecycle()
    val me by viewModel.me.collectAsStateWithLifecycle()
    val memberTeams by viewModel.memberTeams.collectAsStateWithLifecycle()
    val chatRepoId by viewModel.chatRepoId.collectAsStateWithLifecycle()
    // S-3 (composer-home.json `agentRow`): the last tap; a page mount starts
    // on the default (the Assistant, else Temporary session) again — unless
    // the route seeds a launch (the start circle's issue, a prompt, a
    // machine): that mounts on Temporary session so the seeded subject is
    // not replaced by the Assistant (iOS parity).
    var agentPick by remember { mutableStateOf(ComposerAgentRow.seedPick(viewModel.seed)) }
    val agentRow = remember(agents, me, agentPick) { composerAgentRowState(agents, me, agentPick) }
    val pickedAgentId = agentRow.agent?.agentId
    // The model's recipient follows the row. EXP-1450: the recipient is NOT
    // a subject, so the issue chips stay beside a picked agent ...
    LaunchedEffect(pickedAgentId) { viewModel.setRecipient(pickedAgentId) }
    // ... and an issue or prompt subject picked after mount is a launch: the
    // row follows to Temporary session (iOS `onChange(of: subject)`).
    LaunchedEffect(subject) {
        val launch = subject is ComposerSubject.Issues || subject is ComposerSubject.Prompt
        val next = ComposerAgentRow.pickForSubject(launch, agentPick)
        if (next != agentPick && pickedAgentId != null) viewModel.keepTeamForLaunch()
        agentPick = next
    }
    // S-3: the composer home makes sure the viewer has an Assistant.
    LaunchedEffect(Unit) { viewModel.ensureAssistant() }

    // EXP-1291: an accepted send answers with its session — a NEW ROOT, i.e.
    // the chat itself — and the page lands there ONCE.
    val startedSessionId by viewModel.startedSessionId.collectAsStateWithLifecycle()
    LaunchedEffect(startedSessionId) {
        val sessionId = startedSessionId ?: return@LaunchedEffect
        viewModel.consumeStartedSession()
        onLandInChat(sessionId)
    }
    // ── Subject resolution ──────────────────────────────────────────────────
    val actionSubject = subject as? ComposerSubject.Prompt
    val issueSubject = subject as? ComposerSubject.Issues
    // NEW-3: the agent row's pick; the send goes into my DM (EXP-1450: with
    // the issue chips forwarded).
    val recipientId by viewModel.recipient.collectAsStateWithLifecycle()
    val recipientAgent = recipientId?.let { picked -> agents.firstOrNull { it.agentId == picked } }
    // #EXP-1715 (composer-menu.json `teamsPick`): a message to the viewer's
    // Assistant carries the turn's teams (null = every team).
    val pickTeamRows by viewModel.pickTeams.collectAsStateWithLifecycle()
    val teamsPicked by viewModel.teamsPick.collectAsStateWithLifecycle()
    // #EXP-2094: addressed to my Assistant (`listAgents` keeps only the
    // viewer's own), the lists read the chat teams.
    val toMyAssistant = recipientAgent?.assistant == true
    val chatTeamPrompts by viewModel.chatTeamPrompts.collectAsStateWithLifecycle()
    // #EXP-2109: a plain chat carries THE same pick, at least one team.
    val plainTeams by viewModel.plainTeamIds.collectAsStateWithLifecycle()
    val scopeDefault by viewModel.scopeDefault.collectAsStateWithLifecycle()
    val scopeFlash by viewModel.scopeFlash.collectAsStateWithLifecycle()
    val chatRecents by viewModel.chatRecents.collectAsStateWithLifecycle()
    val screenTeam by viewModel.homeTeamId.collectAsStateWithLifecycle()
    val teamsPick = when {
        // #EXP-2321: `Only this team` = the screen's team.
        toMyAssistant -> TeamsPickBinding(pickTeamRows, teamsPicked, viewModel::setTeamsPick, current = screenTeam)
        recipientId == null -> TeamsPickBinding(
            pickTeamRows, plainTeams, viewModel::setPlainTeams, TeamsPick.Owner.Home,
            recents = chatRecents, resolved = scopeDefault, flash = scopeFlash,
        )
        else -> null
    }
    // NEW-2: the picked saved prompt's synced row (its chip).
    val selectedAction = actionSubject?.let { picked ->
        actionsState.actions?.firstOrNull { it.id == picked.id }
    }
    // The checked issues' rows. A seeded id outside the codeable pool (a done
    // issue the detail's play button still offers) falls back to the team's
    // issue index so its chip still renders — the server decides the rest.
    val checkedOptions = remember(issueSubject, pool, issueRefCandidates) {
        val byId = pool.associateBy { it.id }
        issueSubject?.ids.orEmpty().mapNotNull { id ->
            byId[id] ?: issueRefCandidates.firstOrNull { it.issueId == id }?.let(::issueOption)
        }
    }
    val checkedCount = issueSubject?.ids?.size ?: 0

    // #EXP-2171 `chatRepo`: the seed's repository, else the team's only one.
    LaunchedEffect(teamRepos) { viewModel.defaultChatRepo(teamRepos.map { it.id }) }

    // ── Resume (EXP-481) ────────────────────────────────────────────────────
    val deviceRowId = device?.rowId
        ?: syncedDeviceRows.firstOrNull { it.deviceId == device?.deviceId }?.id
    val resumeCandidate = if (checkedCount == 1 && device != null) {
        resumeWorktreeFor(deviceWorktrees, deviceRowId, checkedOptions.firstOrNull()?.identifier, launch.agent)
    } else {
        null
    }

    // ── Gate ────────────────────────────────────────────────────────────────
    val repoIds = checkedOptions.mapNotNull { it.repositoryId }.toSet()
    val multiRepo = repoIds.size > 1
    val overCap = checkedCount > MAX_BATCH_ISSUES
    val agentNotReady = device?.agentNotReady(launch.agent) == true
    val hasText = draft.isNotBlank()
    val subjectOk = when (subject) {
        // A chat needs SOMETHING to say — text or an image (EXP-739: the
        // repo is optional).
        null -> hasText || images.isNotEmpty()
        // #EXP-2171: issues defaulting to different repositories ASK for
        // one (the + menu's Repository ›), never block.
        is ComposerSubject.Issues -> checkedCount in 1..MAX_BATCH_ISSUES && (!multiRepo || chatRepoId.isNotEmpty())
        is ComposerSubject.Prompt -> selectedAction != null
    }
    val busy = sending || starting != null || runState is ActionRunState.Sending
    val canSubmit = (recipientAgent != null || (device != null && !agentNotReady)) && !busy && subjectOk &&
        AgentComposerPrompt.withinLimit(
            draft,
            images.count { it.isImage },
            images.filter { !it.isImage }.map { it.filename },
        )
    // The ONE pure place the subject turns into copy: the submit's contract
    // label and (EXP-1038) the headline verb above the field. EXP-1450: a
    // picked agent changes only the submit ("Send"); the issue headline and
    // chips stay up beside it.
    val promptSubject = when {
        actionSubject != null -> AgentComposerPrompt.Subject.Action
        checkedCount > 0 -> AgentComposerPrompt.Subject.Issues(checkedCount)
        else -> AgentComposerPrompt.Subject.None
    }
    val submitLabel = AgentComposerPrompt.submitTitle(
        if (recipientAgent != null) AgentComposerPrompt.Subject.Agent else promptSubject,
    )
    val headline = AgentComposerPrompt.headline(promptSubject)
    // The reason the composer cannot start right now (iOS `blocker` parity);
    // null when it can, or when the only thing missing is the message itself.
    val blocker: String? = when {
        teamId == null -> "Pick a team first."
        // NEW-3: a DM needs no device of mine (the agent's runs it).
        recipientAgent != null -> null
        // The pool is still resolving (steer config / the devices shape's
        // first snapshot): no verdict yet, so no "no desktop" note either.
        device == null && candidateDevices == null -> null
        device == null -> LaunchDeviceRules.noDeviceNote(launch.agent, onlineDevices.orEmpty())
        agentNotReady -> "Not ready on ${device?.deviceLabel?.ifBlank { device?.deviceId }}. Run the doctor there."
        multiRepo && chatRepoId.isEmpty() -> MULTI_REPO_NOTE
        overCap -> "At most $MAX_BATCH_ISSUES issues per session. Split the batch."
        !AgentComposerPrompt.withinLimit(
            draft,
            images.count { it.isImage },
            images.filter { !it.isImage }.map { it.filename },
        ) ->
            "The message is too long (${AgentComposerPrompt.MAX_LENGTH} characters at most)."
        else -> null
    }

    // ── The field + its `@` / `#` / `:` autocomplete (EXP-802/EXP-805) ──────
    // The same hoisted-value pattern the steer composer uses: the draft
    // string lives in the ViewModel (it has to survive the page), the caret
    // here, and the candidate rows mount as a sibling UNDER the card so a pick
    // splices against this very value.
    // EXP-1520: local while typing, the draft adopted only on an outside
    // rewrite (ComposerDraftSync), never the echo of its own keystrokes.
    val draftSync = remember(viewModel) { ComposerDraftSync(viewModel.draft) }
    var composerField by draftSync
    var composerArmed by remember { mutableStateOf(false) }
    LaunchedEffect(draftSync) { draftSync.follow { composerArmed = false } }
    // NEW-2: the `/` menu of the launch composer = the team's prompts alone
    // (no session yet, so no builtins), the web `promptSlashName` prefix rule.
    // #EXP-2094: addressed to my Assistant = the chat teams' prompts, team by team.
    val slashPrompts = remember(draft, actionsState, toMyAssistant, chatTeamPrompts) {
        SlashCommands.promptMatches(
            draft,
            if (toMyAssistant) chatTeamPrompts else actionsState.actions.orEmpty().map { SlashPrompt(it.id, it.name, it.icon) },
        )
    }
    val currentOnOpenIssue by rememberUpdatedState(onOpenIssue)
    val issueRefMenu by viewModel.issueRefMenu.collectAsStateWithLifecycle()
    val issueRefHandler = remember(issueRefCandidates, issueRefMenu) {
        IssueRefHandler(
            issueRefCandidates,
            searchServer = viewModel::searchIssueRefs,
            // #EXP-2278: the `#` sheet lists every member team's issues.
            menu = issueRefMenu,
            searchMenuServer = viewModel::searchIssueRefMenu,
        ) { target -> currentOnOpenIssue(target.issueId) }
    }
    val triggers = autocompleteTriggersAt(
        beforeCaret = composerField.text.take(composerField.selection.start),
        mentionsEnabled = mentionMembers.isNotEmpty(),
        refsEnabled = issueRefCandidates.isNotEmpty() || issueRefMenu.targets.isNotEmpty(),
    )
    val mentionCandidates = mentionCandidatesFor(mentionMembers, triggers.mentionQuery)
    // SLOP-28 (EXP-1259 D4): `#` opens THE search list in a bottom sheet
    // ([IssueTypeaheadSheetHost] below), so the rows under the card only ever
    // carry members and emoji.
    val refCandidates = emptyList<IssueRefTarget>()
    val emojiMatch = triggers.emoji
    val emojiData = rememberEmojiData(enabled = emojiMatch != null)
    val emojiPrefs = rememberEmojiPrefs()
    val emojiCandidates = if (emojiMatch != null && emojiData != null) {
        emojiData.search(emojiMatch.query, limit = EMOJI_TYPEAHEAD_LIMIT)
    } else {
        emptyList()
    }
    LaunchedEffect(triggers.none) { if (triggers.none) composerArmed = false }
    fun commitToken(spliced: TextFieldValue?) {
        val next = spliced ?: return
        composerField = next
        viewModel.setDraft(next.text)
        composerArmed = false
    }
    // `:tada:` — the closing colon plus an EXACT shortcode commits at once.
    val closedShortcode = emojiMatch?.takeIf { it.closed }?.query
    LaunchedEffect(closedShortcode, emojiData, composerArmed) {
        val code = closedShortcode ?: return@LaunchedEffect
        if (!composerArmed) return@LaunchedEffect
        val record = emojiData?.findShortcode(code) ?: return@LaunchedEffect
        commitToken(composerField.withEmoji(record, trailingSpace = false))
        emojiPrefs.pushRecent(record.unicode)
    }
    val menuOpen = composerArmed &&
        (mentionCandidates.isNotEmpty() || refCandidates.isNotEmpty() || emojiCandidates.isNotEmpty())
    // EXP-892: the highlighted row — the TOP one while typing, moved by a
    // hardware ↑/↓ and picked by Enter/Tab, exactly like the `/` command menu.
    val candidateCount =
        autocompleteCandidateCount(mentionCandidates, refCandidates, emojiCandidates)
    var menuSelected by remember { mutableIntStateOf(0) }
    LaunchedEffect(mentionCandidates, refCandidates, emojiCandidates) { menuSelected = 0 }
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
    // Back dismisses the menu, and only the menu.
    BackHandler(enabled = menuOpen) { composerArmed = false }
    // The `#` sheet takes the token over and hands focus back to the field.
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

    // The New chat shortcut (app-shortcuts.json `new-chat` = THE composer):
    // focus the field once it is attached; a cold start mounts it a few
    // frames after the tab (the requester throws until then).
    LaunchedEffect(pendingComposerFocus) {
        if (!pendingComposerFocus) return@LaunchedEffect
        repeat(COMPOSER_FOCUS_TRIES) {
            if (runCatching { composerFocus.requestFocus(androidx.compose.ui.focus.FocusDirection.Enter) }.getOrDefault(false)) {
                keyboard?.show()
                onComposerFocused()
                return@LaunchedEffect
            }
            kotlinx.coroutines.delay(COMPOSER_FOCUS_STEP_MS)
        }
        onComposerFocused()
    }

    // ── Feedback (FEED-79, EXP-1271): a refused start and a start that never
    // landed are toasts; Retry re-submits the kept draft ────────────────────
    val toaster = LocalToaster.current
    // Retry re-sends the same draft under the SAME startId (the device
    // starts an id once); a draft changed meanwhile is a fresh start. It
    // passes the Start button's gate (web `submitWith`: a no-op while
    // `blocked`), so a draft emptied or made multi-repo after the failure
    // never reaches the server to be refused a second time.
    val retryStart by rememberUpdatedState {
        if (canSubmit) viewModel.submit(resumeCandidate != null)
    }
    LaunchedEffect(runState) {
        val failed = runState as? ActionRunState.Failed ?: return@LaunchedEffect
        val toastId = toaster.error(
            if (recipientAgent != null) {
                FeedbackStates.errorTitle("send", "the message")
            } else {
                FeedbackStates.errorTitle("start", "the session")
            },
            failed.message,
            ToastAction(FeedbackStates.RETRY) { retryStart() },
        )
        // Recheck R3: a start of unknown fate is still followed; its late
        // row takes this toast down.
        viewModel.clearRunFailure(toastId)
    }
    LaunchedEffect(startTimedOut) {
        val label = startTimedOut ?: return@LaunchedEffect
        val toastId = toaster.error(
            FeedbackStates.STARTING_TIMEOUT_TITLE,
            FeedbackStates.startingTimeoutDescription(label),
            ToastAction(FeedbackStates.RETRY) { retryStart() },
        )
        viewModel.consumeStartTimedOut(toastId)
    }
    // Review #3: the timed-out start's row landed late: its toast goes.
    val dismissToast by viewModel.dismissToast.collectAsStateWithLifecycle()
    LaunchedEffect(dismissToast) {
        val id = dismissToast ?: return@LaunchedEffect
        toaster.dismiss(id)
        viewModel.consumeDismissToast()
    }
    // A start whose attachment upload failed: landed uploads are kept, so
    // Retry uploads the rest and starts (web parity).
    val uploadFailure by viewModel.uploadFailure.collectAsStateWithLifecycle()
    FailedActionToast(uploadFailure, "upload", "the attachment", onShown = viewModel::clearUploadFailure, retry = { retryStart() })

    // ── Attachments (EXP-511, wave D; EXP-1635 Camera | Photos | File): every
    // pick, ANY type, feeds the pending list ────────────────────────────────
    val context = LocalContext.current
    val addPick: (ComposerPick) -> Unit = { picked ->
        when (picked) {
            is ComposerPick.Read -> viewModel.addImage(picked.uri, picked.bytes, picked.filename, picked.mime)
            is ComposerPick.Refused -> viewModel.refuseAttachment(picked.message)
        }
    }
    val attach = rememberComposerAttachPicker(addPick)

    // EXP-1635 (share-targets.json STEP 2): a share picked for a new chat or an
    // agent lands HERE: the row seeded, the composer prefilled, nothing sent
    // until Send.
    run {
        val selection = remember(context) { com.exponential.app.ui.share.shareSelection(context) }
        val chatShare by selection.pendingChatShare.collectAsStateWithLifecycle()
        val shareScope = rememberCoroutineScope()
        LaunchedEffect(chatShare) {
            val waiting = chatShare?.takeIf { it.sessionId == null } ?: return@LaunchedEffect
            // The delivery outlives this effect (taking the share restarts it).
            com.exponential.app.ui.share.takeChatShare(shareScope, { selection.takePendingChatShare(waiting) }) {
                waiting.pick?.let { pick ->
                    agentPick = pick
                    viewModel.applyRowPick(pick)
                }
                waiting.teamId?.let { viewModel.setPlainTeams(listOf(it)) } ?: viewModel.resolveScopeFrom(listOfNotNull(waiting.share.subject, waiting.share.text).joinToString(" "))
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
    }

    // ── Sheets + dialogs ────────────────────────────────────────────────────
    // EXP-1249: the "+" menu and the pickers its submenu rows open (a picker
    // sheet IS the pushed page: two stacked sheets are a dead end here).
    var plusMenuOpen by remember { mutableStateOf(false) }
    var effortPickerOpen by remember { mutableStateOf(false) }
    var mcpPickerOpen by remember { mutableStateOf(false) }
    var skillPickerOpen by remember { mutableStateOf(false) }

    AgentPageFrame(
        onBack = onBack,
        // EXP-1450: the subject headline stays up with an agent picked.
        dawn = promptSubject == AgentComposerPrompt.Subject.None,
        // EXP-1316 (1f): a board-less team's Getting started block sits
        // ABOVE the dawn (the column stands on the bottom).
        lead = {
            if (steerEnabled == true && teamHasBoard == false) {
                item(key = "__home_getting_started__") {
                    GettingStartedSection(
                        onOpenAgent = {
                            runCatching { composerFocus.requestFocus() }
                            keyboard?.show()
                        },
                        modifier = Modifier.padding(bottom = (AgentHome.COMPOSER_TO_GETTING_STARTED - 6).dp),
                    )
                }
            }
        },
    ) {
            when (steerEnabled) {
                // Web parity: without the relay nothing here can be started.
                false -> item(key = "__relay_off__") {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .glassRow()
                            .padding(horizontal = 12.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            ExpIcons.uiDeviceOffline,
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(
                            "Remote start isn't available on this server. Start sessions from the desktop app; live sessions show up in Chats.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        )
                    }
                }
                true -> {
                    // EXP-1038: the run's SUBJECT heads the page — the
                    // contract verb ("Run" · "Implement") with the action or
                    // issue chips beside it, above everything the composer
                    // offers, so a prefilled start reads as a thing about to
                    // be sent, not as a chip. A CHAT emits no item at all
                    // (web `LaunchHeadline` returns null, ×4): the field's
                    // placeholder already says "Ask the agent…", and the same
                    // sentence twice is not a heading.
                    if (promptSubject != AgentComposerPrompt.Subject.None) {
                        item(key = "__composer_headline__") {
                            AgentComposerHeadline(
                                headline = headline,
                                issueChips = checkedOptions,
                                onRemoveIssue = viewModel::toggleIssue,
                                actionChip = selectedAction,
                                onClearAction = viewModel::clearPrompt,
                            )
                        }
                    }
                    // S-3: THE agent row, `rowToCard` over the card.
                    item(key = "__agent_row__") {
                        ComposerAgentRowView(
                            state = agentRow,
                            teams = memberTeams,
                            // EXP-1450 (`pickCases`): a tap keeps the issue
                            // chips; only a prompt goes for an agent.
                            onPick = { id ->
                                agentPick = id
                                viewModel.applyRowPick(id)
                            },
                            modifier = Modifier.padding(bottom = (ComposerAgentRow.ROW_TO_CARD - 6).dp.coerceAtLeast(0.dp)),
                        )
                    }
                    item(key = "__composer__") {
                      Column {
                        // NEW-2: the launch composer's `/` = the team's prompts
                        // alone; a pick is the subject (its chip), never text.
                        // EXP-1649: web's TypeaheadMenu `placement="above"` —
                        // its own menu surface floats over what stands above
                        // the card (the agent row), the card's width, 4dp gap;
                        // it takes no room, so nothing moves.
                        if (slashPrompts.isNotEmpty()) {
                            SlashPromptRows(
                                prompts = slashPrompts,
                                modifier = Modifier
                                    .zIndex(1f)
                                    .layout { measurable, constraints ->
                                        val menu = measurable.measure(constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity))
                                        layout(menu.width, 0) { menu.place(0, -menu.height - 4.dp.roundToPx()) }
                                    },
                                onPick = { prompt ->
                                    viewModel.pickPrompt(prompt.id)
                                    viewModel.setDraft("")
                                },
                            )
                        }
                        AgentComposer(
                            value = composerField,
                            // A user edit is the ONLY write that may arm the
                            // `@`/`#`/`:` menu (web parity: the autocomplete
                            // opens on a document change, never a caret move).
                            onValueChange = { next ->
                                if (next.text != composerField.text) composerArmed = true
                                composerField = next
                                viewModel.setDraft(next.text)
                            },
                            onValueRewrite = { next ->
                                composerField = next
                                viewModel.setDraft(next.text)
                            },
                            // EXP-892: while the `#`/`@`/`:` menu is up it
                            // owns ↑/↓/Enter/Tab/Escape — and only then.
                            fieldModifier = Modifier.focusRequester(composerFocus).onPreviewKeyEvent { event ->
                                if (event.type != KeyEventType.KeyDown) {
                                    return@onPreviewKeyEvent false
                                }
                                if (!menuOpen || candidateCount == 0) {
                                    return@onPreviewKeyEvent false
                                }
                                when (event.key) {
                                    Key.DirectionUp -> {
                                        menuSelected =
                                            (menuSelected - 1 + candidateCount) % candidateCount
                                        true
                                    }
                                    Key.DirectionDown -> {
                                        menuSelected = (menuSelected + 1) % candidateCount
                                        true
                                    }
                                    Key.Enter, Key.NumPadEnter, Key.Tab -> {
                                        pickSelectedToken()
                                        true
                                    }
                                    Key.Escape -> {
                                        composerArmed = false
                                        true
                                    }
                                    else -> false
                                }
                            },
                            // The field's prompt per subject — a chat asks for
                            // the message, anything else what is optional
                            // next to it.
                            placeholder = composerPlaceholder(subject, home = true, recipient = recipientAgent != null),
                            pendingImages = images,
                            imageError = imageError,
                            sending = sending || starting != null,
                            starting = starting,
                            onOpenMenu = { plusMenuOpen = true },
                            attachMenu = { ComposerAttachMenu(attach) },
                            onRemoveImage = viewModel::removeImage,
                            submitLabel = submitLabel,
                            canSubmit = canSubmit,
                            onSubmit = { viewModel.submit(resumeCandidate != null) },
                            onDrop = attach::drop,
                        )
                        // #EXP-2668 (composer-context-row.json): team · device ·
                        // account under the card; the agent row's pick decides
                        // what can change.
                        val context = ComposerContextRow.contextRow(
                            ComposerContextRow.Input(
                                surface = ComposerContextRow.Surface.Launch,
                                recipient = when {
                                    recipientAgent == null -> ComposerContextRow.Recipient.Temporary
                                    toMyAssistant -> ComposerContextRow.Recipient.Assistant
                                    else -> ComposerContextRow.Recipient.Agent
                                },
                                multiTeam = pickTeamRows.size > 1,
                            ),
                        )
                        val startBinding = when (context.start) {
                            ComposerContextRow.Start.Teams -> teamsPick
                            ComposerContextRow.Start.TeamRead -> recipientAgent?.let { agent ->
                                TeamsPickBinding(pickTeamRows, listOf(agent.teamId), {}, TeamsPick.Owner.Home, readOnly = true)
                            }
                            null -> null
                        }
                        val (readDevice, readAccount) = agentReadContext(recipientDefinition, onlineDevices.orEmpty(), syncedDeviceRows)
                        val contextDevice = if (context.device == ComposerContextRow.Device.Pick) {
                            val options = steerDeviceOptions(candidateDevices.orEmpty())
                            ContextSelect(
                                options = options,
                                value = device?.deviceId,
                                // None online = the placeholder, never opening.
                                placeholder = if (options.isEmpty()) ComposerContextRow.COPY_NO_DEVICE else ComposerContextRow.COPY_CHOOSE_DEVICE,
                                readOnly = options.isEmpty(),
                                onPick = viewModel::setDevice,
                            )
                        } else {
                            readDevice
                        }
                        val contextAccount = if (context.account == ComposerContextRow.Account.Pick) {
                            val accountOptions = accountOptionsFor(device, availableAgentsFor(device))
                            val account = accountOptions.firstOrNull { it.key == launch.accountKey } ?: accountOptions.firstOrNull()
                            ContextSelect(
                                options = accountContextOptions(accountOptions.map { it.toPickerAccount() }),
                                value = account?.key,
                                placeholder = ComposerContextRow.COPY_CHOOSE_ACCOUNT,
                                readOnly = accountOptions.isEmpty(),
                                onPick = { key -> accountOptions.firstOrNull { it.key == key }?.let(viewModel::selectAccount) },
                            )
                        } else {
                            readAccount
                        }
                        ComposerContextRowView(
                            start = startBinding?.let { binding ->
                                { ComposerScopePill(binding, enabled = !sending, subtle = true) }
                            },
                            device = contextDevice,
                            account = contextAccount,
                            enabled = !sending && starting == null,
                        )
                      }
                    }
                    if (menuOpen) {
                        item(key = "__autocomplete__") {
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
                    }
                    item(key = "__captions__") {
                        Column(modifier = Modifier.padding(horizontal = 4.dp)) {
                            // EXP-836: the machine a play button named is not
                            // the one this run would go to — say which and why
                            // (web `deviceRequestNote`, same sentences) instead
                            // of silently running on the default machine. It
                            // sits ABOVE the blocker: the request is about the
                            // options line right above it.
                            deviceRequestNote?.let { note ->
                                Text(
                                    note,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = NeedsInputAmber,
                                    modifier = Modifier.testTag("launch-device-request-note"),
                                )
                            }
                            val notReadyDevice = device
                            when {
                                // EXP-1196: the picked agent cannot run on the
                                // picked machine — its failing readiness ROW
                                // (with the action), the sentence as fallback.
                                blocker != null && agentNotReady && notReadyDevice != null &&
                                    teamId != null -> DeviceNotReadyRow(
                                    device = notReadyDevice,
                                    agent = launch.agent,
                                    fallback = blocker,
                                )
                                blocker != null -> Text(
                                    blocker,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                                    modifier = Modifier.testTag("launch-not-ready-note"),
                                )
                                // EXP-1375: nothing blocks, but the machine
                                // is low on disk: its disk row (a warning).
                                notReadyDevice != null &&
                                    notReadyDevice.doctor?.let { DeviceReadiness.warningRow(it) } != null ->
                                    DeviceLowDiskRow(notReadyDevice)
                                checkedCount > LARGE_BATCH_HINT_THRESHOLD -> Text(
                                    "Large batches are token-expensive.",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                                )
                            }
                            // EXP-1271: the start in flight is the CARD's
                            // starting row; a refused or lost start a toast.
                        }
                    }
                }
                null -> Unit
            }
    }

    if (plusMenuOpen) {
        // S-3: Temporary session = today's launch (runner + work rows); an
        // agent picked runs on its definition (add-file and Issue only).
        val temporary = recipientAgent == null
        // #EXP-1434: Prompts › = the `/` menu's prompts, in its order.
        // #EXP-2094: addressed to my Assistant = the chat teams' prompts.
        val teamPrompts = if (toMyAssistant) {
            chatTeamPrompts
        } else {
            actionsState.actions.orEmpty().map { SlashPrompt(it.id, it.name, it.icon) }
        }
        ComposerPlusMenuSheet(
            layout = ComposerMenu.composerMenuLayout(
                ComposerMenuSurface.Launch,
                ComposerMenuConditions(
                    temporary = temporary,
                    model = temporary,
                    repositories = teamRepos.size > 1 || (multiRepo && teamRepos.isNotEmpty()),
                    // EXP-1291: actions no longer carry their own MCP list, so
                    // no subject owns it — the team's servers alone decide.
                    mcp = mcpServers.isNotEmpty(),
                    // #EXP-1793: on launch the MCP pick follows a temporary session.
                    mcpPick = temporary,
                    skills = skills.isNotEmpty(),
                    // #FEED-316: a temporary run's pick off the picked device; a
                    // message to an agent's off THE agent's own device.
                    computerUse = if (temporary) device?.canToggleComputerUse == true else agentComputerUseOffered,
                    computerUsePick = true,
                    prompts = teamPrompts.isNotEmpty(),
                ),
            ),
            codex = launch.agent == "codex",
            effortValue = effortLabel(launch.effort),
            mcpValue = mcpPickValue(mcpServerIds.size),
            computerUse = if (temporary) computerUse else agentComputerUse,
            canAttach = images.count { it.isImage } < MAX_STEER_IMAGES ||
                images.count { !it.isImage } < MAX_STEER_FILES,
            onRow = { row ->
                plusMenuOpen = false
                when (row) {
                    ComposerMenuRowId.AddFile -> attach.open = true
                    ComposerMenuRowId.Effort -> effortPickerOpen = true
                    ComposerMenuRowId.McpServers -> mcpPickerOpen = true
                    ComposerMenuRowId.Skills -> skillPickerOpen = true
                    // The submenus push their page inside the menu.
                    else -> Unit
                }
            },
            onComputerUseChange = { on -> if (temporary) viewModel.setComputerUse(on) else viewModel.setAgentComputerUse(on) },
            onDismiss = { plusMenuOpen = false },
            issuePage = { close ->
                if (temporary) {
                    AgentIssuePickerPage(
                        issues = pool,
                        checkedIds = issueSubject?.ids?.toSet().orEmpty(),
                        onToggle = viewModel::toggleIssue,
                        onDone = close,
                    )
                } else {
                    // A message to an agent: the pick inserts `#IDENT`.
                    AgentIssueInsertPage(
                        // #EXP-2094: my Assistant's = the chat teams' issues
                        // (the `#` vocabulary, as the chat's + › Issue).
                        issues = if (toMyAssistant) {
                            // #ERR-45: once per synced read, not per recomposition.
                            remember(issueRefCandidates) { issueRefCandidates.map(::issueOption) }
                        } else {
                            pool
                        },
                        onPick = { option ->
                            commitToken(insertIssueRef(composerField, option.identifier))
                            close()
                        },
                    )
                }
            },
            values = mapOf(
                ComposerMenuRowId.Skills to skillsMenuValue(skillIds.size),
                ComposerMenuRowId.Model to modelLabel(launch.model),
                ComposerMenuRowId.Repository to teamRepos.firstOrNull { it.id == chatRepoId }?.fullName,
            ),
            // S-3: THE existing pickers' rows, inline in the pushed page.
            pages = mapOf(
                // #EXP-1434: the `/` menu's pick: the prompt becomes the
                // new session's subject.
                ComposerMenuRowId.Prompts to { close ->
                    ComposerPromptsPage(
                        prompts = teamPrompts,
                        onPick = { prompt ->
                            viewModel.pickPrompt(prompt.id)
                            close()
                        },
                    )
                },
                ComposerMenuRowId.Model to { close ->
                    ModelPicker(
                        options = modelOptionsFor(launch.agent).map { ModelPickerOption(it, modelLabel(it)) },
                        value = launch.model,
                        onChange = viewModel::setModel,
                        open = true,
                        onOpenChange = { open -> if (!open) close() },
                    )
                },
                ComposerMenuRowId.Repository to { close ->
                    Picker(
                        items = teamRepos.map { PickerItem(it.id, it.fullName, icon = ExpIcons.settingsRepositories) },
                        mode = PickerMode.Single,
                        value = setOfNotNull(chatRepoId.takeIf { it.isNotEmpty() }),
                        onChange = { picked -> picked.firstOrNull()?.let(viewModel::setChatRepo) },
                        title = "Repository",
                        open = true,
                        onOpenChange = { open -> if (!open) close() },
                    )
                },
            ),
        )
    }
    if (effortPickerOpen) {
        Picker(
            items = (listOf(CLI_DEFAULT_EFFORT) + effortValuesFor(launch.agent)).map { PickerItem(it, effortLabel(it)) },
            mode = PickerMode.Single,
            value = setOf(launch.effort),
            onChange = { picked -> picked.firstOrNull()?.let(viewModel::setEffort) },
            title = if (launch.agent == "codex") "Reasoning" else "Effort",
            open = true,
            onOpenChange = { open -> if (!open) effortPickerOpen = false },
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
 * The Agent page's frame: the transparent "Agent" top bar over the page's one
 * column ([content]) from the top down. EXP-1306 (the approved phone home =
 * iOS `AgentPageView`): [dawn] leads the column — the restored DAWN
 * (FEED-100), the big Exponential mark's upper half, dim — then the composer
 * card + options line. EXP-1316 (1f, composer-home.json `phone.composer:
 * bottom`): the column stands on the BOTTOM (
 * lifted by the keyboard), the dawn on the card; no Running list. [lead]
 * (Getting started) sits above the dawn.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AgentPageFrame(
    onBack: () -> Unit,
    /** The dawn heads the column; false while a picked subject's headline
     *  does (iOS parity). */
    dawn: Boolean = true,
    lead: LazyListScope.() -> Unit = {},
    content: LazyListScope.() -> Unit,
) {
    Box(modifier = Modifier.fillMaxSize().testTag(AgentHome.HOME_TEST_ID)) {
        Scaffold(
            containerColor = Color.Transparent,
            // A pushed page: THE phone detail header.
            topBar = {
                com.exponential.app.ui.components.PageHeader(
                    title = com.exponential.app.domain.Chats.Copy.HEADERS.getValue("agent"),
                    onBack = onBack,
                    modifier = Modifier.statusBarsPadding(),
                )
            },
        ) { padding ->
            LazyColumn(
                modifier = Modifier
                    .padding(padding)
                    .consumeWindowInsets(padding)
                    .imePadding()
                    .fillMaxSize()
                    .testTag("agent-page"),
                contentPadding = PaddingValues(
                    start = 16.dp,
                    end = 16.dp,
                    top = DAWN_TOP.dp,
                    bottom = 24.dp,
                ),
                verticalArrangement = Arrangement.spacedBy(COLUMN_SPACING.dp, Alignment.Bottom),
            ) {
                lead()
                if (dawn) {
                    item(key = "__dawn__") {
                        AgentHomeDawn()
                    }
                }
                content()
            }
        }
    }
}

/** The dawn's geometry (dp, iOS `HomeDawn`): the mark's diameter (the dawn
 *  shows its upper half), the gap under the title, the column's spacing the
 *  dawn swallows to stand on the card. */
private const val DAWN_MARK = 240
/** The New chat shortcut's focus wait for a cold start's composer: 40 × 100 ms. */
private const val COMPOSER_FOCUS_TRIES = 40
private const val COMPOSER_FOCUS_STEP_MS = 100L
private const val DAWN_TOP = 16
private const val COLUMN_SPACING = 6

/** The dawn's foreground alpha (iOS `HomeDawn.opacity`, the IDE's ink). */
private const val DAWN_ALPHA = 0.025f

/**
 * FEED-100: the dawn — [ExponentialMark] in the foreground colour at a low
 * alpha, clipped to its upper half (a half-disc standing on the card) and
 * FADING toward it (EXP-1314: solid for its top third, transparent at the
 * card, no gap — the IDE's `dawn` on every client, ~69% of the column). It reports
 * [COLUMN_SPACING] less height so the column's spacing lands under it and its
 * horizon meets the card's top edge.
 */
@Composable
internal fun AgentHomeDawn(modifier: Modifier = Modifier) {
    Box(
        modifier = modifier
            .layout { measurable, constraints ->
                val placeable = measurable.measure(constraints)
                layout(placeable.width, placeable.height - COLUMN_SPACING.dp.roundToPx()) {
                    placeable.place(0, 0)
                }
            }
            .fillMaxWidth()
            .height((DAWN_MARK / 2).dp)
            .clipToBounds()
            .graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
            .drawWithContent {
                drawContent()
                drawRect(
                    brush = Brush.verticalGradient(0.33f to Color.Black, 1f to Color.Transparent),
                    blendMode = BlendMode.DstIn,
                )
            },
        contentAlignment = Alignment.TopCenter,
    ) {
        ExponentialMark(
            size = DAWN_MARK.dp,
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = DAWN_ALPHA),
            modifier = Modifier
                .wrapContentHeight(align = Alignment.Top, unbounded = true)
                .testTag(AgentHome.MARK_TEST_ID),
        )
    }
}


/** NEW-2: the launch composer's `/` rows — the team's prompts (icon + name).
 *  EXP-1649: web `SlashCommandMenu` = a TypeaheadMenu ABOVE the card, its own
 *  bordered menu surface, the card's width (`w-full`). */
@Composable
private fun SlashPromptRows(prompts: List<SlashPrompt>, modifier: Modifier = Modifier, onPick: (SlashPrompt) -> Unit) {
    com.exponential.app.ui.components.GlassMenuSurface(modifier = modifier.fillMaxWidth().testTag("agent-composer-slash-menu")) {
        Column(modifier = Modifier.padding(vertical = 4.dp)) {
            prompts.forEachIndexed { index, prompt ->
                com.exponential.app.ui.session.SlashPromptRow(
                    prompt = prompt,
                    highlighted = index == 0,
                    onClick = { onPick(prompt) },
                )
            }
        }
    }
}

/** #EXP-2171: issues whose boards default to different repositories (web
 *  `launch-notes.tsx`): the + menu picks the one the session works in. */
internal const val MULTI_REPO_NOTE = "These issues default to different repositories. Pick one in +."
