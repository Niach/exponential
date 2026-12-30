package com.exponential.app.ui.issue

import android.content.Intent
import com.exponential.app.ui.theme.ExpSans
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.ui.theme.DesignTokens
import androidx.compose.ui.unit.sp
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.TextStyle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.ReporterReply
import com.exponential.app.domain.IssuePriority
import com.exponential.app.domain.IssuePropertySelect
import com.exponential.app.domain.estimateShortLabel
import com.exponential.app.ui.components.PriorityIcon
import com.exponential.app.ui.components.StatusIcon
import com.exponential.app.domain.IssueRelationType
import com.exponential.app.domain.IssueStatusCategory
import com.exponential.app.domain.IssueStatusResolver
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.picker.AssigneePicker
import com.exponential.app.domain.ScopePicker
import com.exponential.app.ui.scope.ScopeSelect
import com.exponential.app.ui.components.toPickerMember
import com.exponential.app.ui.components.toPickerAgent
import com.exponential.app.ui.components.actorRow
import com.exponential.app.ui.components.picker.assigneeFromPickerValue
import com.exponential.app.ui.components.picker.assigneePickerValue
import com.exponential.app.ui.components.BottomBarInset
import com.exponential.app.ui.components.FloatingBarEdge
import com.exponential.app.ui.components.detailHazeSource
import com.exponential.app.ui.work.LocalTitleCollapse
import com.exponential.app.ui.work.reportsTitleRow
import com.exponential.app.ui.components.CircleIconButton
import com.exponential.app.ui.components.GlassDropdownMenu
import com.exponential.app.ui.components.GlassMenuItem
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.IssueChip
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.markdown.EditorModel
import com.exponential.app.ui.markdown.IssueRefHandler
import com.exponential.app.ui.markdown.LocalAttachmentDims
import com.exponential.app.ui.markdown.LocalAttachmentLinkOpener
import com.exponential.app.ui.markdown.LocalAppLinks
import com.exponential.app.ui.markdown.LocalIssueRefs
import com.exponential.app.ui.markdown.LocalMarkdownImageClick
import com.exponential.app.ui.markdown.attachmentIdFromUrl
import com.exponential.app.ui.markdown.rememberAppLinkHandler
import com.exponential.app.ui.markdown.LocalMarkdownToolbarController
import com.exponential.app.ui.markdown.LocalMentions
import com.exponential.app.ui.markdown.MarkdownEditor
import com.exponential.app.ui.markdown.MentionMember
import com.exponential.app.ui.markdown.MentionResolver
import com.exponential.app.ui.markdown.extractDescriptionMarkdown
import com.exponential.app.ui.markdown.stripDraftImages
import com.exponential.app.ui.theme.Motion
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassCard
import com.exponential.app.ui.theme.glassRow
import kotlinx.coroutines.launch
import com.exponential.app.ui.components.PromptAlert
import com.exponential.app.domain.Prompts


// The per-property/combined sheets the Issue face can present (EXP-240).
// One nullable slot: children opened from the Properties sheet stack over it
// (propertiesOpen stays true beneath).
enum class IssueSheet { Status, Priority, Assignee, Labels, DueDate, Estimate, Duplicate, AddRelation, MoveBoard }

/**
 * EXP-893: the sheet + dialog state the Issue face and the host's top-bar
 * `…` menu both drive — the menu opens "Move to board" and "Delete issue",
 * the face's chips and its Properties circle open the rest. Plain snapshot
 * state, remembered by the host so it survives a face switch.
 */
class IssueFaceController {
    var propertiesOpen by mutableStateOf(false)
    var activeSheet by mutableStateOf<IssueSheet?>(null)
    var confirmDelete by mutableStateOf(false)

    fun openMoveBoard() {
        activeSheet = IssueSheet.MoveBoard
    }
}

@Composable
fun rememberIssueFaceController(): IssueFaceController = remember { IssueFaceController() }

/**
 * EXP-893: the Work screen's `…` menu for an issue subject — Share · Move to
 * board · Unmark duplicate · Delete. On the Issue face alone (the host's app
 * bar owns it, gated by `faceShowsContextMenu`, EXP-934); Usage and "Open
 * issue" never lived here. The MENU is available to
 * everyone; only the mutating items are moderator-gated.
 */
@Composable
fun IssueMenuActions(
    viewModel: IssueDetailViewModel,
    controller: IssueFaceController,
    /** EXP-1154: Close PR without merging — the host passes it for a member
     *  while the issue's PR is open (it hosts the confirm); null hides it. */
    onClosePr: (() -> Unit)? = null,
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val permissions by viewModel.permissions.collectAsStateWithLifecycle()
    val shareUrl by viewModel.shareUrl.collectAsStateWithLifecycle()
    val canMove by viewModel.canMove.collectAsStateWithLifecycle()
    val menuStatuses by viewModel.teamStatuses.collectAsStateWithLifecycle()
    val menuEstimation by viewModel.estimationType.collectAsStateWithLifecycle()
    val issue = state.issue ?: return
    val isModerator = permissions.isModerator
    val context = LocalContext.current
    var overflowOpen by remember { mutableStateOf(false) }
    val url = shareUrl
    // The Box anchors the dropdown to the button.
    Box {
        com.exponential.app.ui.components.PageHeaderCircle(
            ExpIcons.uiMore,
            "Issue actions",
            onClick = { overflowOpen = true },
        )
        GlassDropdownMenu(expanded = overflowOpen, onDismissRequest = { overflowOpen = false }) {
            if (url != null) {
                GlassMenuItem(
                    leadingIcon = { Icon(ExpIcons.uiShare, contentDescription = null) },
                    text = { Text("Share") },
                    onClick = {
                        overflowOpen = false
                        val send = Intent(Intent.ACTION_SEND).apply {
                            type = "text/plain"
                            putExtra(Intent.EXTRA_TEXT, "${issue.identifier}: ${issue.title}\n$url")
                        }
                        runCatching {
                            context.startActivity(Intent.createChooser(send, "Share issue"))
                        }
                    },
                )
            }
            // #EXP-2628 (issue-property-select.json): Status, Priority and
            // Estimate are ITEMS carrying the current value at the trailing
            // edge; each opens THE genUI Select (the face mounts it off
            // `activeSheet`), like Move to board.
            if (isModerator) {
                val status = IssueStatusResolver.resolve(issue, menuStatuses)
                GlassMenuItem(
                    leadingIcon = { if (status != null) StatusIcon(status) else Icon(ExpIcons.statusBacklog, contentDescription = null) },
                    text = { Text(IssuePropertySelect.COPY_STATUS) },
                    trailing = { IssueMenuValue(status?.name) },
                    onClick = {
                        overflowOpen = false
                        controller.activeSheet = IssueSheet.Status
                    },
                    modifier = Modifier.testTag("issue-menu-status"),
                )
                val priority = IssuePriority.fromWire(issue.priority)
                GlassMenuItem(
                    leadingIcon = { PriorityIcon(priority) },
                    text = { Text(IssuePropertySelect.COPY_PRIORITY) },
                    trailing = { IssueMenuValue(priority.label) },
                    onClick = {
                        overflowOpen = false
                        controller.activeSheet = IssueSheet.Priority
                    },
                    modifier = Modifier.testTag("issue-menu-priority"),
                )
                if (menuEstimation != DomainContract.issueEstimationNone) {
                    GlassMenuItem(
                        leadingIcon = { Icon(ExpIcons.uiEstimate, contentDescription = null) },
                        text = { Text(IssuePropertySelect.COPY_ESTIMATE) },
                        trailing = { IssueMenuValue(issue.estimate?.let { estimateShortLabel(it, menuEstimation) } ?: "None") },
                        onClick = {
                            overflowOpen = false
                            controller.activeSheet = IssueSheet.Estimate
                        },
                        modifier = Modifier.testTag("issue-menu-estimate"),
                    )
                }
            }
            // Move to another board (EXP-57; #EXP-2274: of any team) — hidden
            // when this is the only board the viewer has.
            if (isModerator && canMove) {
                GlassMenuItem(
                    leadingIcon = { Icon(ExpIcons.navBoards, contentDescription = null) },
                    text = { Text("Move to board") },
                    onClick = {
                        overflowOpen = false
                        controller.openMoveBoard()
                    },
                )
            }
            // Duplicate = status interception (L27): marking a duplicate
            // happens by picking the `duplicate` status, which opens the
            // canonical-issue picker. Only the unmark action lives here.
            if (isModerator && issue.duplicateOfId != null) {
                GlassMenuItem(
                    leadingIcon = { Icon(ExpIcons.uiCopy, contentDescription = null) },
                    text = { Text("Unmark duplicate") },
                    onClick = {
                        overflowOpen = false
                        viewModel.unmarkDuplicate()
                    },
                )
            }
            // EXP-1154: the review page's Close PR, destructive, right
            // above Delete issue (web + desktop + iOS parity).
            if (onClosePr != null) {
                GlassMenuItem(
                    leadingIcon = { Icon(ExpIcons.prClosed, contentDescription = null) },
                    text = { Text(DomainContract.diffUiClosePr) },
                    destructive = true,
                    onClick = {
                        overflowOpen = false
                        onClosePr()
                    },
                    modifier = Modifier.testTag("issue-menu-close-pr"),
                )
            }
            if (isModerator) {
                GlassMenuItem(
                    leadingIcon = { Icon(ExpIcons.uiDelete, contentDescription = null) },
                    text = { Text("Delete issue") },
                    destructive = true,
                    onClick = {
                        overflowOpen = false
                        controller.confirmDelete = true
                    },
                )
            }
        }
    }
}

/** An issue menu item's current value, muted at the trailing edge (web `IssueMenuSlot.value`). */
@Composable
private fun IssueMenuValue(value: String?) {
    if (value == null) return
    Text(
        value,
        style = MaterialTheme.typography.bodyMedium,
        color = Color.White.copy(alpha = TextEmphasis.Tertiary),
        maxLines = 1,
    )
}

// EXP-893: the Work screen's ISSUE FACE — the Linear-mobile-style issue body
// (EXP-240): large editable title, the property chip box, the description
// editor, the PR row, files and the activity timeline, with the floating
// three-element bottom bar (properties circle, expanding comment pill, the
// host's trailing circle: Start coding while it can start). The host
// (`WorkScreen`) owns the Scaffold, the top bar, the markdown toolbar
// provider (errors are toasts, EXP-1031); this renders INSIDE its content slot. The old
// Watch / "Coding now" row is gone — the run is a face of the same screen.
@Composable
fun IssueFace(
    viewModel: IssueDetailViewModel,
    commentViewModel: IssueCommentsViewModel,
    controller: IssueFaceController,
    padding: PaddingValues,
    onBack: () -> Unit,
    onOpenIssue: (String) -> Unit,
    /** The bar's right circle — the host's Start play, else empty. */
    trailingBarSlot: @Composable () -> Unit,
    /** EXP-1191: the bar's Merge circle, directly right of the Comment
     *  capsule; hidden with the other circles while the composer is expanded. */
    mergeBarSlot: (@Composable () -> Unit)? = null,
    /** EXP-1097: the Sub-issues `+` — the create screen with this issue as
     *  the parent. Null hides it (and the empty "Add sub-issues" band). */
    onAddSubIssue: (() -> Unit)? = null,
    /** EXP-1241: scroll to this comment once it renders, then highlight it. */
    focusCommentId: String? = null,
    /** EXP-1284: the `Chats` row's chip — opens that chat. Null hides
     *  the row. */
    onOpenChat: ((String) -> Unit)? = null,
    /** #EXP-2974 (issue-signal.json THE CHATS CHIP): THE Needs you rows; the
     *  chip of a chat one waits in opens it. */
    waitingAsks: List<com.exponential.app.domain.NeedsYou.Row> = emptyList(),
    onOpenAsk: (com.exponential.app.domain.NeedsYou.Row) -> Unit = {},
) {
    val issueId = viewModel.issueId
    val state by viewModel.state.collectAsStateWithLifecycle()
    val permissions by viewModel.permissions.collectAsStateWithLifecycle()
    val widgetSubmission by viewModel.widgetSubmission.collectAsStateWithLifecycle()
    val missing by viewModel.missing.collectAsStateWithLifecycle()
    val duplicateOf by viewModel.duplicateOf.collectAsStateWithLifecycle()
    val duplicateCandidates by viewModel.duplicateCandidates.collectAsStateWithLifecycle()
    val relations by viewModel.relations.collectAsStateWithLifecycle()
    // EXP-1097: the parent line, the Sub-issues section and the sheet's bands.
    val relationsUi by viewModel.relationsUi.collectAsStateWithLifecycle()
    val syncBanner by viewModel.syncBanner.collectAsStateWithLifecycle()
    // The board team's status rows (EXP-314) — picker vocabulary + chip label.
    val teamStatuses by viewModel.teamStatuses.collectAsStateWithLifecycle()
    val isModerator = permissions.isModerator
    // EXP-50: solo teams (one human member) hide the assignee chip/row.
    val soloMemberId by viewModel.soloMemberId.collectAsStateWithLifecycle()
    // EXP-487: the issue team's members — the assignee-picker + @-mention
    // vocabulary. state.users stays account-wide for display lookups.
    val teamUsers by viewModel.teamUsers.collectAsStateWithLifecycle()
    // #EXP-1383: the team's agents (picker rows + an agent assignee), and the
    // solo rule: a solo team keeps the assignee control while it has agents.
    val teamAgents by viewModel.teamAgents.collectAsStateWithLifecycle()
    val assignableAgents by viewModel.assignableAgents.collectAsStateWithLifecycle()
    val assigneeAgent = state.issue?.assigneeAgentId?.let { id -> teamAgents.firstOrNull { it.id == id }?.actorRow() }
    val hideAssignee = soloMemberId != null && teamAgents.isEmpty() && state.issue?.assigneeAgentId == null
    // EXP-630: the team's estimate scale — `none` hides the chip + sheet row.
    val estimationType by viewModel.estimationType.collectAsStateWithLifecycle()
    // EXP-57 / #EXP-2274: every team's boards, the move's targets.
    val moveScope by viewModel.moveScope.collectAsStateWithLifecycle()
    val canMove by viewModel.canMove.collectAsStateWithLifecycle()
    // EXP-1291: the issue's pull requests (PR state left `issues`).
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val issue = state.issue
    // Remote-reconciled title/description: seed on first load, live-apply a remote
    // edit while clean, stash + banner while dirty (field-level last-write-wins).
    // remember(issue?.id) gives the per-issue reset the old seed effect provided.
    val titleSync = remember(issue?.id) { RemoteSyncedText(normalizeForEcho = { it.trim() }) }
    val descriptionSync = remember(issue?.id) { RemoteSyncedText(normalizeForEcho = ::stripDraftImages) }
    // The picked target board, pending the move confirmation (EXP-57).
    var moveTarget by remember { mutableStateOf<com.exponential.app.data.db.BoardEntity?>(null) }
    // The docked comment composer (bottom bar) expansion.
    var composerExpanded by remember { mutableStateOf(false) }

    val descriptionModel = remember(issue?.id) { EditorModel() }

    // The bar's comment half shares the comment list's screen-scoped VM (hoisted
    // draft) — bind before either consumer renders.
    LaunchedEffect(issueId) { commentViewModel.bind(issueId) }
    val commentDraft by commentViewModel.draft.collectAsStateWithLifecycle()
    val commentSending by commentViewModel.sending.collectAsStateWithLifecycle()
    // Files queued for the next comment (EXP-554) — they upload on send.
    val commentAttachments by commentViewModel.pendingAttachments.collectAsStateWithLifecycle()
    // EXP-741: a card's "Leave a reply…" row hands the docked composer a
    // target; the composer expands in reply mode and posts with parentId.
    val commentReplyTarget by commentViewModel.replyTarget.collectAsStateWithLifecycle()
    LaunchedEffect(commentReplyTarget) {
        if (commentReplyTarget != null) composerExpanded = true
    }
    // SLOP-4: the "Reply to reporter" pill exists only while the submission
    // (loaded once by this screen's ViewModel, shared with the comment list) has a
    // reporter email; its ON state lives on the comment ViewModel.
    val reporterAudience by commentViewModel.reporterAudience.collectAsStateWithLifecycle()
    val reporterToggle = widgetSubmission
        ?.takeIf { !it.reporterEmail.isNullOrBlank() }
        ?.let { submission ->
            ReporterToggle(
                reporterName = ReporterReply.displayName(submission.reporterName),
                on = reporterAudience,
                onToggle = commentViewModel::setReporterAudience,
            )
        }

    // Own-save echo recognition (EXP-689): declared BEFORE the remote sync
    // effects so, within one composition, the save is on record by the time
    // its echo is reconciled.
    val lastSavedTitle by viewModel.lastSavedTitle.collectAsStateWithLifecycle()
    LaunchedEffect(titleSync, lastSavedTitle) {
        lastSavedTitle?.let { titleSync.markSaved(it) }
    }
    val lastSavedDescription by viewModel.lastSavedDescription.collectAsStateWithLifecycle()
    LaunchedEffect(descriptionSync, lastSavedDescription) {
        lastSavedDescription?.let { descriptionSync.markSaved(it) }
    }
    LaunchedEffect(titleSync, issue?.title) {
        issue?.title?.let { titleSync.syncRemote(it) }
    }
    val remoteDescription = issue?.let { extractDescriptionMarkdown(it.description) }
    LaunchedEffect(descriptionSync, remoteDescription) {
        remoteDescription?.let { descriptionSync.syncRemote(it) }
        // A clean live-apply supersedes any not-yet-flushed local input: without
        // this, the dispose-time flush would re-save text the user no longer sees.
        if (remoteDescription != null && !descriptionSync.isDirty) viewModel.discardPendingDescription()
    }

    // Surface failed description saves (retries exhausted) — the draft is
    // retained in the ViewModel, so the user knows to stay/retry instead of
    // believing the edit persisted.
    // FEED-79: every failure below is `Couldn't <verb> <thing>` + the
    // server's message (FailedActionToast), Retry where re-running is safe.
    val toaster = LocalToaster.current
    val descriptionSaveError by viewModel.descriptionSaveError.collectAsStateWithLifecycle()
    FailedActionToast(descriptionSaveError, onShown = viewModel::consumeDescriptionSaveError)

    // Surface a failed move (EXP-57) — otherwise the issue silently stays put.
    val moveError by viewModel.moveError.collectAsStateWithLifecycle()
    FailedActionToast(moveError, onShown = viewModel::consumeMoveError)

    // Surface a failed inline label create (EXP-254 duplicate-name CONFLICT) —
    // otherwise the label sheet closes and nothing happens.
    val labelError by viewModel.labelError.collectAsStateWithLifecycle()
    FailedActionToast(labelError, onShown = viewModel::consumeLabelError)

    // Surface a refused property mutation — status/priority/due date/assignee/
    // labels/title, subscribe, duplicate, delete (REV2-50). The screen renders
    // synced state, so without this the tap read as "nothing happened".
    val mutationError by viewModel.mutationError.collectAsStateWithLifecycle()
    FailedActionToast(mutationError, onShown = viewModel::consumeMutationError)

    // Same for the comment list (send / edit / delete / upload) ...
    val commentFailure by commentViewModel.commentFailure.collectAsStateWithLifecycle()
    FailedActionToast(commentFailure, onShown = commentViewModel::consumeCommentFailure)
    // ... and a picked attachment it refused (caps, unreadable): a plain toast.
    val commentError by commentViewModel.commentError.collectAsStateWithLifecycle()
    LaunchedEffect(commentError) {
        commentError?.let {
            toaster.error(it)
            commentViewModel.consumeCommentError()
        }
    }

    // Inline `#IDENTIFIER` pills + editor #-autocomplete (masterplan §5e):
    // resolve against this team's synced issues; a tap navigates to the
    // referenced issue. The CompositionLocal reaches every MarkdownView below
    // (description read view + comment list) and every embedded editor
    // (description, comment composer, comment edit).
    val issueRefCandidates by viewModel.issueRefCandidates.collectAsStateWithLifecycle()
    val currentOnOpenIssue by rememberUpdatedState(onOpenIssue)
    val issueRefMenu by viewModel.issueRefMenu.collectAsStateWithLifecycle()
    val issueRefHandler = remember(issueRefCandidates, issueRefMenu) {
        IssueRefHandler(
            issueRefCandidates,
            // EXP-892: the `#` menu also asks the server's full-text search
            // (comment bodies included) behind the locally ranked rows.
            searchServer = viewModel::searchIssueRefs,
            // #EXP-2278: the `#` sheet lists every member team's issues.
            menu = issueRefMenu,
            searchMenuServer = viewModel::searchIssueRefMenu,
        ) { target -> currentOnOpenIssue(target.issueId) }
    }

    // Inline `@email` mention pills (REV2-42): the same synced team members the
    // @-autocomplete offers, so a written mention renders as the member's name
    // in every read view below (description + comment list) instead of a raw
    // address. Display-only — the stored markdown keeps the `@email` token.
    val mentionMembers = remember(teamUsers) {
        com.exponential.app.ui.markdown.mentionMembers(teamUsers)
    }
    val mentionResolver = remember(mentionMembers) { MentionResolver(mentionMembers) }

    // Probed image sizes for the description + comment images (REV2-79).
    val attachmentDims by viewModel.attachmentDims.collectAsStateWithLifecycle()

    // #EXP-1674: THE opener for a body's links (`~/x`, in-app routes);
    // #EXP-2271: `~/x` = the issue's own team (app-link.json).
    val appLinkHandler = rememberAppLinkHandler(teamId = state.board?.teamId)
    // #VAPP-258: a press on a body's picture opens THE picture viewer.
    var markdownPicture by remember { mutableStateOf<String?>(null) }
    markdownPicture?.let { src ->
        com.exponential.app.ui.work.PictureViewer(
            items = listOf(com.exponential.app.ui.work.PictureViewerItem(id = attachmentIdFromUrl(src) ?: src, src = src, label = "")),
            onClose = { markdownPicture = null },
        )
    }
    CompositionLocalProvider(
        LocalMarkdownImageClick provides { src -> markdownPicture = src },
        LocalIssueRefs provides issueRefHandler,
        LocalAppLinks provides appLinkHandler,
        LocalMentions provides mentionResolver,
        LocalAttachmentDims provides attachmentDims,
        // EXP-824: a media link the renderer could not upgrade (not yet
        // synced, or a non-media type) opens like a Files-rail row.
        LocalAttachmentLinkOpener provides { url ->
            scope.launch {
                val row = viewModel.attachmentForUrl(url) ?: return@launch
                val local = viewModel.downloadToCache(row) ?: return@launch
                openFile(context, local, row.contentType)
            }
        },
    ) {
        if (issue == null) {
            if (missing == MissingIssueState.Unavailable) {
                Column(
                    modifier = Modifier.padding(padding).fillMaxSize().padding(horizontal = 24.dp),
                    verticalArrangement = Arrangement.Center,
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text("Issue not available", style = MaterialTheme.typography.titleMedium)
                    Spacer(Modifier.height(6.dp))
                    Text(
                        "It may have been deleted, or you may not have access.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                    )
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        TextButton(onClick = viewModel::retryFetch) { Text("Retry") }
                        TextButton(onClick = onBack) { Text("Go back") }
                    }
                }
            } else {
                // Still resolving: sync was kicked and the direct fetch may be
                // in flight — skeleton rows (EXP-1275, web parity), not a dead end.
                SkeletonRows(modifier = Modifier.padding(padding).padding(horizontal = 16.dp, vertical = 16.dp))
            }
            return@CompositionLocalProvider
        }

        val status = IssueStatusResolver.resolve(issue, teamStatuses)

        // The bar yields to the title/description keyboard (the markdown
        // toolbar owns that space); its own composer keeps it visible.
        val imeVisible = WindowInsets.ime.getBottom(LocalDensity.current) > 0
        // EXP-568: another markdown editor (the description, or a comment being
        // edited) holding the keyboard. The composer opts out of the floating
        // toolbar, so it never registers as the controller's activeModel — a
        // registered focused model is therefore always some OTHER editor. Two
        // editors used to stack on screen at once because the expanded composer
        // stayed up while the description took focus.
        val toolbarController = LocalMarkdownToolbarController.current
        // EXP-573: the back gesture dismisses the IME WITHOUT blurring the
        // editor, so focus alone must not keep the bar hidden — only an editor
        // that actually holds the keyboard does.
        val otherEditorFocused = toolbarController?.activeModel?.focusedRowId != null
        val barVisible = (composerExpanded || !imeVisible) && !(otherEditorFocused && imeVisible)

        // Tap-outside keyboard dismissal (EXP-246): a tap on dead space clears
        // focus and drops the IME. Children (chips, editors, the bar) consume
        // their own taps, so this only fires on genuinely empty areas; an
        // empty-draft composer then collapses via its own blur logic.
        val focusManager = LocalFocusManager.current
        val keyboard = LocalSoftwareKeyboardController.current

        // EXP-1162: the page runs UNDER the header band and the floating bar
        // — the host's top and bottom insets are CONTENT padding (the scroll
        // column's top, the clearance spacer, the bar's own offset), never
        // the face's. Only the sides pad the face.
        val layoutDirection = LocalLayoutDirection.current
        val topInset = padding.calculateTopPadding()
        val bottomInset = padding.calculateBottomPadding()
        Box(
            modifier = Modifier
                .padding(
                    start = padding.calculateStartPadding(layoutDirection),
                    end = padding.calculateEndPadding(layoutDirection),
                )
                .fillMaxSize()
                .pointerInput(Unit) {
                    detectTapGestures(onTap = {
                        focusManager.clearFocus()
                        keyboard?.hide()
                    })
                },
        ) {
            Column(
                modifier = Modifier
                    // Shrink the scrollport above the keyboard: with
                    // edge-to-edge, adjustResize alone never resizes the
                    // window, so without this the focused editor line stays
                    // hidden behind the IME (EXP-135). Nothing above consumes
                    // the nav-bar inset any more, so this is the whole IME.
                    .imePadding()
                    .detailHazeSource()
                    .verticalScroll(rememberScrollState())
                    .padding(top = topInset)
                    .padding(horizontal = 20.dp, vertical = 8.dp)
                    .fillMaxWidth(),
            ) {
                SyncBannerRow(syncBanner)
                if (syncBanner != SyncBanner.None) Spacer(Modifier.height(8.dp))
                // Header: the origin chip only — the identifier titles the nav
                // bar (EXP-568). Origin chip: issues filed via the feedback
                // widget (source == "widget") or by a coding agent over MCP
                // (source == "agent", EXP-496) carry no user creator. Read-only
                // indicator.
                if (issue.source == DomainContract.issueSourceWidget ||
                    issue.source == DomainContract.issueSourceAgent
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        OriginChip(isAgent = issue.source == DomainContract.issueSourceAgent)
                    }
                }

                // Conflict affordance: a remote edit to the title or description
                // arrived while that field was dirty/focused, so it was stashed rather
                // than clobbering the local edit. Tapping discards local text for the
                // remote value (until then it's last-write-wins — the local save
                // still overwrites the remote, matching iOS).
                if (titleSync.pendingRemote != null || descriptionSync.pendingRemote != null) {
                    Spacer(Modifier.height(8.dp))
                    RemoteEditBanner(onReload = {
                        titleSync.reloadPending()
                        if (descriptionSync.reloadPending()) viewModel.discardPendingDescription()
                    })
                }

                // Canonical-issue banner (masterplan §5e): "Duplicate of {IDENTIFIER}"
                // with a clickable pill through to the canonical issue + Unmark.
                if (issue.duplicateOfId != null) {
                    Spacer(Modifier.height(8.dp))
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .glassCard()
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            ExpIcons.statusDuplicate,
                            contentDescription = null,
                            modifier = Modifier.size(14.dp),
                            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(
                            "Duplicate of",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                        )
                        Spacer(Modifier.width(6.dp))
                        val canonical = duplicateOf
                        if (canonical != null) {
                            // EXP-885: the shared issue badge — the canonical issue
                            // named the way every other badge names one (glyph ·
                            // identifier · title), not as a bare mono capsule.
                            IssueChip(
                                identifier = canonical.identifier,
                                title = canonical.title,
                                status = IssueStatusResolver.resolve(canonical, teamStatuses),
                                onClick = { onOpenIssue(canonical.id) },
                            )
                        } else {
                            Text(
                                "another issue",
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                            )
                        }
                        Spacer(Modifier.weight(1f))
                        if (isModerator) {
                            GlassPill(
                                "Unmark",
                                size = PillSize.Sm,
                                onClick = { viewModel.unmarkDuplicate() },
                            )
                        }
                    }
                }

                // EXP-1097: "Sub-issue of [chip]" above the title.
                relationsUi.view.parent?.let { parent ->
                    Spacer(Modifier.height(8.dp))
                    SubIssueOfLine(
                        parent = parent,
                        parentIssue = relationsUi.issuesById[parent.id],
                        statuses = teamStatuses,
                        onOpen = { onOpenIssue(parent.id) },
                        onRemove = if (isModerator) {
                            {
                                relations.firstOrNull {
                                    it.otherIssueId == parent.id &&
                                        it.type == IssueRelationType.Parent && it.inverse
                                }?.let(viewModel::removeRelation)
                            }
                        } else {
                            null
                        },
                    )
                }

                Spacer(Modifier.height(8.dp))
                // Large title (borderless, save on focus-loss) — the ONE
                // title field the New issue page shares (EXP-1170).
                IssueTitleField(
                    text = titleSync.text,
                    onChange = { titleSync.onUserEdit(it) },
                    placeholder = "Title",
                    readOnly = !isModerator,
                    onFocusChanged = { focused ->
                        titleSync.setFocused(focused)
                        // Dirty is measured against the seed BASELINE, not the live
                        // row: a remote rename the user never touched leaves the
                        // field clean, so blur fires no save and the rename stands.
                        if (isModerator && !focused && titleSync.text.isNotBlank() && titleSync.isDirty) {
                            viewModel.updateTitle(titleSync.text)
                        }
                    },
                )

                Spacer(Modifier.height(12.dp))
                // The top property chip box (EXP-240) — replaces the stacked
                // property/times cards + labels section.
                IssuePropertyChips(
                    subject = IssuePropertySubject.fromIssue(issue),
                    status = status,
                    assignee = state.assignee,
                    assigneeAgent = assigneeAgent,
                    issueLabels = state.issueLabels,
                    isModerator = isModerator,
                    hideAssignee = hideAssignee,
                    estimationType = estimationType,
                    onOpenStatus = { controller.activeSheet = IssueSheet.Status },
                    onOpenPriority = { controller.activeSheet = IssueSheet.Priority },
                    onOpenAssignee = { controller.activeSheet = IssueSheet.Assignee },
                    onOpenDueDate = { controller.activeSheet = IssueSheet.DueDate },
                    onOpenEstimate = { controller.activeSheet = IssueSheet.Estimate },
                    onOpenLabels = { controller.activeSheet = IssueSheet.Labels },
                    onOpenProperties = { controller.propertiesOpen = true },
                    // P46: the face carries the board chip too (last).
                    board = state.board?.name,
                    boardEntity = state.board,
                    onOpenBoard = if (isModerator) { { controller.openMoveBoard() } } else null,
                )

                // EXP-1284: the issue names its chats — one chip per
                // chat holding it (a live mark while it runs).
                if (onOpenChat != null) {
                    IssueChatsRow(viewModel = viewModel, onOpen = onOpenChat, waiting = waitingAsks, onOpenAsk = onOpenAsk)
                }

                // EXP-893: no Coding-now / Watch row under the chips any more —
                // the run is the Run face of this very screen, one tab away,
                // and the top bar's dot says its state.
                Spacer(Modifier.height(16.dp))
                MarkdownEditor(
                    model = descriptionModel,
                    markdown = descriptionSync.text,
                    editable = isModerator,
                    onChange = {
                        descriptionSync.onUserEdit(it)
                        viewModel.updateDescription(it)
                    },
                    onUploadImage = if (isModerator) { uri -> viewModel.uploadImage(uri) } else null,
                    // EXP-824: videos from either picker become inline media blocks.
                    onUploadMedia = if (isModerator) { media -> viewModel.uploadMedia(media) } else null,
                    imageUploadEnabled = isModerator,
                    mentionMembers = mentionMembers,
                    onFocusChanged = { descriptionSync.setFocused(it) },
                    // EXP-327: the description editor is the ONE attach affordance;
                    // non-image picks land in the Files section below.
                    onAttachFile = if (isModerator) { uri -> viewModel.uploadFile(uri) } else null,
                    // EXP-627: the store slide's pop-out rect is measured off this
                    // block (`PopRects`), iOS parity.
                    modifier = Modifier.testTag("issue-description"),
                )
                DisposableEffect(Unit) {
                    onDispose { viewModel.flushDescription() }
                }

                // EXP-1097: the Sub-issues section — ring · title · `done/total`
                // · `+` over flat hairline rows; "Add sub-issues" when none.
                val subIssues = relationsUi.view.subIssues
                val addSubIssue = onAddSubIssue?.takeIf { isModerator }
                if (subIssues.rows.isNotEmpty() || addSubIssue != null) {
                    Spacer(Modifier.height(20.dp))
                    SubIssuesSection(
                        subIssues = subIssues,
                        issuesById = relationsUi.issuesById,
                        users = state.users,
                        statuses = teamStatuses,
                        agents = teamAgents.map { it.actorRow() },
                        onAdd = addSubIssue,
                        onOpenIssue = onOpenIssue,
                        onRemove = if (isModerator) {
                            { childId ->
                                relations.firstOrNull {
                                    it.otherIssueId == childId &&
                                        it.type == IssueRelationType.Parent && !it.inverse
                                }?.let(viewModel::removeRelation)
                            }
                        } else {
                            null
                        },
                    )
                }

                // EXP-1647: NO pull-request row on the issue page ×4 (web
                // issue-coding-rows.tsx, EXP-1293): a PR is the chat's
                // (its Results tab / header Merge), never the issue's.

                // Widget/agent submission metadata (EXP-496): expandable card,
                // default collapsed; renders nothing without a submission row.
                widgetSubmission?.let { submission ->
                    WidgetSubmissionCard(
                        submission = submission,
                        isAgent = issue.source == DomainContract.issueSourceAgent,
                        modifier = Modifier.padding(top = 20.dp),
                    )
                }

                // Non-image attachments (EXP-297) — they never appear in the
                // markdown, so this is the only surface they exist on. EXP-327:
                // it renders (and pads) nothing at all when there are no files;
                // attaching happens from the description editor's attach menu.
                IssueFilesSection(
                    viewModel = viewModel,
                    canDelete = permissions.isMember,
                    modifier = Modifier.padding(top = 20.dp),
                )

                Spacer(Modifier.height(20.dp))
                IssueComments(
                    issueId = issue.id,
                    viewModel = commentViewModel,
                    // SLOP-4: a reporter's comment names the submission's
                    // reporter; members moderate (delete) those comments.
                    reporterName = widgetSubmission?.reporterName,
                    reporterEmail = widgetSubmission?.reporterEmail,
                    canModerate = permissions.isMember,
                    focusCommentId = focusCommentId,
                )

                // Clearance so the last timeline row scrolls out from under the
                // floating bar (kept in sync with the nav pill inset, EXP-36),
                // plus the navigation bar the column now runs under.
                Spacer(
                    Modifier.height(BottomBarInset + bottomInset),
                )
            }

            // The floating bottom bar / docked composer. Lives INSIDE the
            // ProvideMarkdownToolbar content (which bottom-insets by the
            // toolbar height), with a single imePadding — so the stack is
            // IME → markdown toolbar → composer.
            // EXP-1162: the bottom edge strip behind the bar (hidden with it,
            // and under an expanded composer card, which is its own surface).
            FloatingBarEdge(
                bottomInset = bottomInset,
                visible = barVisible && !composerExpanded,
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    // Sits on the nav bar; the IME's own inset takes over
                    // (minus that nav bar) while the keyboard is up.
                    .padding(bottom = bottomInset)
                    .consumeWindowInsets(PaddingValues(bottom = bottomInset))
                    .imePadding(),
            ) {
                AnimatedVisibility(
                    visible = barVisible,
                    // EXP-523: the shared `standard` token (180ms, unchanged).
                    enter = fadeIn(Motion.standard()),
                    exit = fadeOut(Motion.standard()),
                ) {
                  Column {
                    IssueDetailBottomBar(
                        expanded = composerExpanded,
                        onExpandedChange = {
                            composerExpanded = it
                            // A folded composer replies to nothing (EXP-741)
                            // and to no reporter (SLOP-4: the pill is per
                            // composer, OFF by default).
                            if (!it) {
                                commentViewModel.setReplyTarget(null)
                                commentViewModel.setReporterAudience(false)
                            }
                        },
                        showProperties = isModerator,
                        onOpenProperties = { controller.propertiesOpen = true },
                        trailing = trailingBarSlot,
                        merge = mergeBarSlot,
                        draft = commentDraft,
                        onDraftChange = commentViewModel::updateDraft,
                        sending = commentSending,
                        onSend = {
                            commentViewModel.send { reporterEmailed ->
                                composerExpanded = false
                                // SLOP-4: the reporter-audience result, via
                                // the shared toast stack (null = a team
                                // comment, nothing to say).
                                when (reporterEmailed) {
                                    true -> toaster.success(ReporterReply.SENT_TOAST)
                                    false -> toaster.info(ReporterReply.NOT_SENT_TOAST)
                                    null -> {}
                                }
                            }
                        },
                        pendingAttachments = commentAttachments,
                        onAddAttachment = commentViewModel::addPendingAttachment,
                        onRemoveAttachment = commentViewModel::removePendingAttachment,
                        mentionMembers = mentionMembers,
                        showMentionButton = soloMemberId == null,
                        otherEditorFocused = otherEditorFocused,
                        replyTarget = commentReplyTarget,
                        onClearReply = commentViewModel::cancelReply,
                        reporterToggle = reporterToggle,
                    )
                  }
                }
            }
        }
    }

    // ── Sheets ────────────────────────────────────────────────────────────────

    val activeSheet = controller.activeSheet
    if (controller.propertiesOpen && issue != null && isModerator) {
        PropertiesSheet(
            issue = issue,
            status = IssueStatusResolver.resolve(issue, teamStatuses),
            priority = IssuePriority.fromWire(issue.priority),
            assignee = state.assignee,
            hideAssignee = hideAssignee,
            assigneeAgent = assigneeAgent,
            teamLabels = state.teamLabels,
            issueLabels = state.issueLabels,
            currentBoard = state.board,
            hasMoveTargets = canMove,
            estimationType = estimationType,
            onOpenStatus = { controller.activeSheet = IssueSheet.Status },
            onOpenPriority = { controller.activeSheet = IssueSheet.Priority },
            onOpenAssignee = { controller.activeSheet = IssueSheet.Assignee },
            onOpenDueDate = { controller.activeSheet = IssueSheet.DueDate },
            onOpenEstimate = { controller.activeSheet = IssueSheet.Estimate },
            onOpenLabels = { controller.activeSheet = IssueSheet.Labels },
            onOpenMoveBoard = { controller.activeSheet = IssueSheet.MoveBoard },
            relationBands = relationsUi.view.bands,
            relationIssues = relationsUi.issuesById,
            users = state.users,
            teamStatuses = teamStatuses,
            agents = teamAgents.map { it.actorRow() },
            onOpenRelations = { controller.activeSheet = IssueSheet.AddRelation },
            onToggleRelationBand = viewModel::toggleRelationBand,
            onShowAllRelations = viewModel::setRelationBandShowAll,
            onOpenIssue = { id ->
                controller.propertiesOpen = false
                onOpenIssue(id)
            },
            onRemoveRelation = { key, otherId ->
                viewModel.relationForBandRow(relations, key, otherId)?.let(viewModel::removeRelation)
            },
            onDismiss = { controller.propertiesOpen = false },
        )
    }

    if (activeSheet == IssueSheet.Status && issue != null && isModerator) {
        val currentStatus = IssueStatusResolver.resolve(issue, teamStatuses)
        StatusSelect(
            statuses = teamStatuses,
            value = currentStatus?.id,
            onPick = { status ->
                // Duplicate = status interception (L27): picking a
                // duplicate-CATEGORY status opens the canonical-issue picker
                // instead of writing the status directly; markDuplicate sets
                // duplicateOfId + status='duplicate' atomically (still the enum
                // path — EXP-314). Cancelling leaves the status untouched.
                if (status.category == IssueStatusCategory.Duplicate) {
                    controller.activeSheet = IssueSheet.Duplicate
                } else {
                    viewModel.updateStatus(status)
                }
            },
            // The duplicate interception has already moved the sheet on;
            // only a dismiss that still owns the Status sheet closes it.
            onDismiss = { if (controller.activeSheet == IssueSheet.Status) controller.activeSheet = null },
        )
    }

    if (activeSheet == IssueSheet.Priority && issue != null && isModerator) {
        val currentPriority = IssuePriority.fromWire(issue.priority)
        PrioritySelect(
            value = currentPriority,
            onPick = viewModel::updatePriority,
            onDismiss = { if (controller.activeSheet == IssueSheet.Priority) controller.activeSheet = null },
        )
    }

    if (activeSheet == IssueSheet.Assignee && issue != null && isModerator) {
        AssigneePicker(
            members = teamUsers.map { it.toPickerMember() },
            agents = assignableAgents.map { it.toPickerAgent() },
            value = assigneePickerValue(issue.assigneeId, issue.assigneeAgentId),
            // An empty set IS unassigned (the contract's single-mode arm).
            onChange = { picked -> viewModel.updateAssignee(assigneeFromPickerValue(picked.firstOrNull())) },
            open = true,
            onOpenChange = { open -> if (!open) controller.activeSheet = null },
        )
    }

    if (activeSheet == IssueSheet.DueDate && issue != null && isModerator) {
        DueDateSheet(
            dueDate = issue.dueDate,
            onSetDate = { viewModel.updateDueDate(it) },
            onDismiss = { controller.activeSheet = null },
        )
    }

    if (activeSheet == IssueSheet.Estimate && issue != null && isModerator) {
        EstimateSelect(
            scale = estimationType,
            value = issue.estimate,
            onPick = { viewModel.updateEstimate(it) },
            onDismiss = { if (controller.activeSheet == IssueSheet.Estimate) controller.activeSheet = null },
        )
    }

    if (activeSheet == IssueSheet.Labels && issue != null && isModerator) {
        LabelPickerSheet(
            teamLabels = state.teamLabels,
            selectedLabelIds = state.issueLabels.map { it.id }.toSet(),
            onToggle = { id, assigned -> viewModel.toggleLabel(id, assigned) },
            onCreate = { name, color -> viewModel.createAndAssignLabel(name, color) },
            onDismiss = { controller.activeSheet = null },
        )
    }

    if (activeSheet == IssueSheet.Duplicate && issue != null && isModerator) {
        DuplicatePickerSheet(
            candidates = duplicateCandidates,
            onPick = { viewModel.markDuplicate(it.id) },
            onDismiss = { controller.activeSheet = null },
            searchServer = viewModel::searchTeamIssues,
        )
    }

    // EXP-736: "Add relation" — the relation KIND, then the issue it points
    // at. Duplicate picks route through the same lockstep write the status
    // interception uses, so there is one duplicate path, not two.
    if (activeSheet == IssueSheet.AddRelation && issue != null && isModerator) {
        RelationPickerSheet(
            candidates = duplicateCandidates,
            onPick = { pick, other -> viewModel.addRelation(pick, other.id) },
            onDismiss = { controller.activeSheet = null },
            searchServer = viewModel::searchTeamIssues,
        )
    }

    // Move to board (EXP-57): pick a target, then confirm: the move renumbers
    // the issue (new identifier), so it's consequential. #EXP-2274: THE
    // ScopePicker over every team's boards.
    if (activeSheet == IssueSheet.MoveBoard && issue != null && isModerator) {
        ScopeSelect(
            source = moveScope,
            mode = ScopePicker.Mode.TEAM_BOARD,
            value = ScopePicker.Value(teamId = state.board?.teamId, boardId = issue.boardId),
            onChange = { next ->
                if (next.boardId != issue.boardId) moveTarget = next.boardId?.let { moveScope.boards[it] }
            },
            title = ScopePicker.SELECT_COPY_MOVE_TITLE,
            open = true,
            hidden = true,
            onOpenChange = { if (!it) controller.activeSheet = null },
        )
    }

    val pendingMoveTarget = moveTarget
    if (pendingMoveTarget != null && issue != null) {
        val move = {
            moveTarget = null
            viewModel.moveToBoard(pendingMoveTarget.id)
        }
        if (state.board == null || pendingMoveTarget.teamId == state.board?.teamId) {
            PromptAlert(
                prompt = Prompts.MoveIssue.prompt(issue.identifier, pendingMoveTarget.name),
                onDismiss = { moveTarget = null },
                handlers = mapOf("move" to move),
            )
        } else {
            MoveIssueDialog(
                identifier = issue.identifier,
                team = moveScope.world.teams.firstOrNull { it.id == pendingMoveTarget.teamId }?.name
                    ?: pendingMoveTarget.name,
                board = pendingMoveTarget,
                loadPreview = viewModel::movePreview,
                userName = { id -> state.users.firstOrNull { it.id == id }?.let { it.name ?: it.email } },
                agentName = { id -> teamAgents.firstOrNull { it.id == id }?.name },
                onMove = move,
                onDismiss = { moveTarget = null },
            )
        }
    }

    // The prompt needs the row for its identifier; once the row is gone (the
    // delete landed, the issue left the shape) the request is void too, so
    // it does not pop back up should a row return under the same id.
    LaunchedEffect(issue == null) {
        if (issue == null) controller.confirmDelete = false
    }
    if (controller.confirmDelete && issue != null) {
        PromptAlert(
            prompt = Prompts.DeleteIssue.prompt(issue.identifier),
            onDismiss = { controller.confirmDelete = false },
            handlers = mapOf(
                "delete" to {
                    controller.confirmDelete = false
                    viewModel.delete(onBack)
                },
            ),
            testTags = mapOf("delete" to "issue-delete-confirm"),
        )
    }
}

// Non-blocking conflict banner: a teammate changed the title or description
// while this field was being edited, so the remote value was stashed. Tapping
// discards the local edit and loads the remote value. Matches the SyncBannerRow
// glass-row idiom.
@Composable
private fun RemoteEditBanner(onReload: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .glassRow()
            .clickable { onReload() }
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Icon(
            ExpIcons.uiRefresh,
            contentDescription = null,
            modifier = Modifier.size(16.dp),
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        )
        Text(
            "Updated by someone else. Tap to reload",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        )
    }
}

// Origin pill for issues without a user creator: "Feedback widget"
// (source == "widget") or "Agent" (source == "agent", EXP-496) — a muted,
// read-only indicator built on the shared glass chip idiom.
@Composable
private fun OriginChip(isAgent: Boolean) {
    GlassPill(
        if (isAgent) "Agent" else "Feedback widget",
        size = PillSize.Sm,
        mode = PillMode.Readonly,
        icon = if (isAgent) ExpIcons.uiAgentSource else ExpIcons.uiWidget,
    )
}

/** EXP-1676: the big title on a phone is web's `max-md:!text-xl` (20/28 semibold). */
private val IssueTitleTextStyle = TextStyle(
    fontFamily = ExpSans,
    fontWeight = FontWeight.SemiBold,
    fontSize = DesignTokens.Typography.Size.Xl.sp,
    lineHeight = 28.sp,
)

/**
 * The issue's large borderless title — the Issue face's and the New issue
 * page's ONE title field (EXP-1170). Reports itself as the header's
 * title-collapse row ([reportsTitleRow]).
 */
@Composable
fun IssueTitleField(
    text: String,
    onChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    readOnly: Boolean = false,
    /** Every focus transition; a blur is `false`. */
    onFocusChanged: (Boolean) -> Unit = {},
) {
    val titleCollapse = LocalTitleCollapse.current
    BasicTextField(
        value = text,
        onValueChange = onChange,
        readOnly = readOnly,
        textStyle = IssueTitleTextStyle.copy(color = MaterialTheme.colorScheme.onSurface),
        cursorBrush = SolidColor(MaterialTheme.colorScheme.onSurface),
        modifier = modifier
            .fillMaxWidth()
            // EXP-1162: the row the header's title collapse keys on.
            .reportsTitleRow(titleCollapse)
            .onFocusChanged { focus -> onFocusChanged(focus.isFocused) },
        decorationBox = { inner ->
            if (text.isEmpty()) {
                Text(
                    placeholder,
                    style = IssueTitleTextStyle,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                )
            }
            inner()
        },
    )
}

/** EXP-1291: the issue page's `Chats` row — the chat roots linking
 *  this issue, one tappable title each. */
@Composable
private fun IssueChatsRow(
    viewModel: IssueDetailViewModel,
    onOpen: (String) -> Unit,
    waiting: List<com.exponential.app.domain.NeedsYou.Row>,
    onOpenAsk: (com.exponential.app.domain.NeedsYou.Row) -> Unit,
) {
    val chats by viewModel.chats.collectAsStateWithLifecycle()
    if (chats.isEmpty()) return
    Spacer(Modifier.height(12.dp))
    IssueChatsChips(chats = chats, onOpen = onOpen, waiting = waiting, onOpenAsk = onOpenAsk)
}

/**
 * EXP-1291 (draft 7): the muted `Chats` label, then one glass chip per
 * chat holding this issue — its title, led by the session mark. Stateless for the capture.
 */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
fun IssueChatsChips(
    chats: List<IssueDetailViewModel.IssueChat>,
    onOpen: (String) -> Unit,
    waiting: List<com.exponential.app.domain.NeedsYou.Row> = emptyList(),
    onOpenAsk: (com.exponential.app.domain.NeedsYou.Row) -> Unit = {},
) {
    val asks = remember(waiting) {
        waiting.map { com.exponential.app.domain.IssueSignal.Waiting(it.messageId, it.kind, it.rootId) }
    }
    if (chats.isEmpty()) return
    Row(
        modifier = Modifier.fillMaxWidth().testTag("issue-chats-row"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(
            com.exponential.app.domain.SessionTree.ListCopy.TITLE,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        )
        androidx.compose.foundation.layout.FlowRow(
            modifier = Modifier.weight(1f),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            chats.forEach { chat ->
                // #EXP-2974: a waiting decision names the chip, which opens there.
                val ask = com.exponential.app.domain.IssueSignal.issueChatAsk(asks, chat.rootId, chat.title)
                val askRow = ask?.let { waiting.first { row -> row.messageId == it.messageId } }
                com.exponential.app.ui.components.GlassPill(
                    ask?.label ?: chat.title,
                    size = com.exponential.app.ui.components.PillSize.Sm,
                    onClick = { if (askRow != null) onOpenAsk(askRow) else onOpen(chat.rootId) },
                    dot = if (ask != null) com.exponential.app.ui.theme.DesignTokens.Semantic.Yellow else null,
                    // EXP-1554: the session mark (web `ChatChip`, iOS
                    // IssueChatsStrip): working while it works, the brand
                    // mark at rest, dimmed once every session in it ended.
                    leading = if (ask != null) null else ({
                        com.exponential.app.ui.components.AgentRunMark(
                            agent = chat.cli,
                            state = if (chat.live && chat.busy) {
                                com.exponential.app.domain.SessionTree.SessionState.Working
                            } else {
                                null
                            },
                            size = 14.dp,
                            badgeSize = 0.dp,
                            ended = !chat.live,
                        )
                    }),
                    modifier = Modifier.testTag("issue-chat-chip"),
                )
            }
        }
    }
}
