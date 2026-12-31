package com.exponential.app.ui.chat

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.PullRequestIssueEntity
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.domain.Diff
import com.exponential.app.domain.DiffViewed
import com.exponential.app.domain.EmptyStateCopy
import com.exponential.app.domain.GuideChangeSet
import com.exponential.app.domain.SeenHeads
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.ResultsTab
import com.exponential.app.domain.WireTimestamps
import com.exponential.app.domain.guideFileCountLabel
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.StackRail
import com.exponential.app.ui.components.StackRailMember
import com.exponential.app.ui.components.detailHazeSource
import com.exponential.app.ui.components.failedAction
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.issue.DiffCounts
import com.exponential.app.ui.issue.DiffFileCard
import com.exponential.app.ui.issue.DiffFileListSheet
import com.exponential.app.ui.issue.DiffViewedFooter
import com.exponential.app.ui.issue.DiffViewedMark
import com.exponential.app.ui.issue.diffOpensByDefault
import com.exponential.app.ui.issue.toDiffFile
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.flatRow
import com.exponential.app.ui.work.ChangesLoadState
import com.exponential.app.ui.work.ChangesViewModel
import com.exponential.app.ui.work.PictureViewer
import com.exponential.app.ui.work.PictureViewerSet
import com.exponential.app.ui.work.PullRequestStack
import com.exponential.app.ui.work.StackMergeDialog
import com.exponential.app.ui.work.approvalReady
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch

/**
 * results-tab.json ×Android (web `results-tab.tsx`, iOS `ChatResults`): the
 * chat's last page. ONE scroll: the PR block while the chat has its ONE
 * pull request ([SessionTree.guidePullRequest]): in a linear open stack the
 * `Stack` band over THE [StackRail] (a tap opens that PR's chat, a long-press
 * merges through it), then ONE `Changes` row opening THE review page (the
 * complete diff, back row `‹ Results`, the files sheet); then `leadGap` and the
 * results ([ResultsTabContent]). A thumbnail opens THE [PictureViewer] over that
 * result's pictures at its index.
 */
@Composable
fun ChatResultsPage(
    rootId: String,
    /** THE fold ([ChatViewModel.results]: every result of the root's tree,
     *  never only the chat's loaded window), built off the main thread. */
    results: List<ResultsTab.Result>,
    /** The tree's result cards ([ChatViewModel.resultCards]): a result's
     *  inline surface. */
    cards: List<SessionTree.Message>,
    /** #EXP-2067: an inline surface's press (the session that posted it, the post). */
    onAction: (String, com.exponential.app.domain.ChatExpress.ActionResult.Post) -> Unit,
    pullRequests: List<PullRequestEntity>,
    teamPullRequests: List<PullRequestEntity>,
    pullRequestIssues: List<PullRequestIssueEntity>,
    issues: List<IssueEntity>,
    padding: PaddingValues,
    onOpenChat: (rootSessionId: String) -> Unit,
    /** The PR whose changes the review page shows (the chat's own, or one of
     *  its stack); null = the tab. */
    review: String?,
    /** The tab the review page goes back to. */
    backLabel: String,
    onReview: (pullRequestId: String?) -> Unit,
) {
    val pr = SessionTree.guidePullRequest(pullRequests)
    val stackPool = remember(pullRequests, teamPullRequests) { (teamPullRequests + pullRequests).distinctBy { it.id } }
    val stackView = remember(pr, stackPool, pullRequestIssues, issues) {
        pr?.let { PullRequestStack.stackView(it, stackPool, pullRequestIssues, issues) }
    }
    val filesVm: ChangesViewModel? = pr?.let { row ->
        hiltViewModel<ChangesViewModel, ChangesViewModel.Factory>(key = "changes:${row.id}") { it.create(row.id) }
    }
    val load by (filesVm?.load ?: remember { MutableStateFlow<ChangesLoadState?>(null) }).collectAsStateWithLifecycle()
    NoteLoadedChanges(load)
    val files = remember(load) { (load as? ChangesLoadState.Loaded)?.files?.map { it.toDiffFile() } }
    val changes = remember(files) {
        files?.let { list -> GuideChangeSet(list, list.sumOf { it.additions }, list.sumOf { it.deletions }) }
    }
    val cardsById = remember(cards) { cards.associateBy { it.id } }
    var opened by remember { mutableStateOf<PictureViewerSet?>(null) }

    if (review != null && review != pr?.id) {
        OtherChangesReview(review, backLabel, padding = padding, onBack = { onReview(null) })
        return
    }
    if (review != null && filesVm != null) CloseOnFailure(filesVm, load, onClose = { onReview(null) })
    val loaded = load as? ChangesLoadState.Loaded
    if (review != null && filesVm != null && loaded != null && files != null) {
        ResultsReview(loaded.pullRequestId, loaded.headSha, backLabel, files = files, vm = filesVm, padding = padding, onBack = { onReview(null) })
        return
    }
    if (review != null) {
        ReviewSkeleton(padding, onBack = { onReview(null) })
        return
    }

    // ONE lazy list (large chats: a hundred results never compose in one
    // frame): the page's insets + the 16/16/16/32 margins as content padding,
    // the PR block and the results as items with THE [ResultsTabContent] gaps.
    val direction = LocalLayoutDirection.current
    LazyColumn(
        modifier = Modifier.fillMaxSize().detailHazeSource(),
        contentPadding = PaddingValues(
            start = padding.calculateStartPadding(direction) + 16.dp,
            top = padding.calculateTopPadding() + 16.dp,
            end = padding.calculateEndPadding(direction) + 16.dp,
            bottom = padding.calculateBottomPadding() + 32.dp,
        ),
    ) {
        resultsTabItems(
            results = results,
            onOpenPicture = { result, index -> opened = resultPictureSet(result, index) },
            lead = if (pr != null) {
                {
                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        stackView?.let { view ->
                            ResultsStackCard(view, pr, stackPool, onOpenChat, onLook = { onReview(it) })
                        }
                        if (changes != null && changes.fileCount > 0) {
                            ResultsChangesRow(changes, onOpen = { onReview(pr.id) })
                        }
                    }
                }
            } else {
                null
            },
            surface = { result ->
                cardsById[result.id]?.let(SessionTree::surfaceRow)?.let { row ->
                    SurfaceCard(
                        row = row,
                        animate = false,
                        onAction = rememberExpressActionSink { post -> onAction(result.sessionId, post) },
                        showTitle = false,
                    )
                }
            },
        )
    }
    opened?.let { set -> PictureViewer(items = set.items, start = set.start, onClose = { opened = null }) }
}

/** The fold's input off the tree's synced rows and its card rows. */
internal fun resultsTabInputs(
    sessions: List<SessionEntity>,
    cards: List<SessionTree.Message>,
): Pair<List<ResultsTab.SessionInput>, List<ResultsTab.MessageInput>> = Pair(
    sessions.map { ResultsTab.SessionInput(it.id, it.rootId, it.title.orEmpty()) },
    cards.mapNotNull { message ->
        val created = WireTimestamps.parseEpochMs(message.createdAt) ?: return@mapNotNull null
        ResultsTab.MessageInput(message.id, message.sessionId, message.authorSessionId, created, message.card)
    },
)

/** The `Stack` band (the `pr-stack` glyph) over THE rail, top first. */
@Composable
private fun ResultsStackCard(
    view: PullRequestStack.StackView,
    pr: PullRequestEntity,
    pool: List<PullRequestEntity>,
    onOpenChat: (String) -> Unit,
    /** Opens a PR's changes, before it can be approved. */
    onLook: (pullRequestId: String) -> Unit,
) {
    class Member(val row: PullRequestStack.StackViewRow) :
        StackRailMember(key = row.pullRequestId, identifier = row.identifier, title = row.title, current = row.isCurrent)
    val members = remember(view) { view.rows.map(::Member) }
    // The long-press: Merge through that member, its ONE confirm first; the
    // member stays picked so its merge VM (and refusal toast) outlives it.
    var throughId by remember { mutableStateOf<String?>(null) }
    var confirmOpen by remember { mutableStateOf(false) }
    val throughPr = throughId?.let { id -> pool.firstOrNull { it.id == id } }
    val throughVm: ChangesViewModel? = throughPr?.let { row ->
        hiltViewModel<ChangesViewModel, ChangesViewModel.Factory>(key = "changes:${row.id}") { it.create(row.id) }
    }
    val throughError by (throughVm?.actionError ?: remember { MutableStateFlow<String?>(null) }).collectAsStateWithLifecycle()
    val toaster = LocalToaster.current
    LaunchedEffect(throughError) {
        val message = throughError ?: return@LaunchedEffect
        val vm = throughVm ?: return@LaunchedEffect
        toaster.failedAction("merge", "the stack", message, retry = if (vm.actionRetryable) vm::retryMerge else null)
    }
    val throughConfirm = remember(pr, pool, throughPr) {
        throughPr?.let { PullRequestStack.stackConfirm(pr, pool, through = it) }
    }
    // The stack is gone: a new one never brings the confirm back by itself.
    LaunchedEffect(confirmOpen, throughConfirm == null) {
        if (confirmOpen && throughConfirm == null) confirmOpen = false
    }
    val ready = approvalReady(
        open = confirmOpen && throughConfirm != null,
        vm = throughVm,
        landing = throughConfirm?.landing.orEmpty(),
        stack = true,
        onDismiss = { confirmOpen = false },
        onLook = onLook,
    )
    Column(Modifier.testTag(ResultsTab.Tab.TestIds.STACK)) {
        SectionHeader(
            title = ResultsTab.Tab.Copy.STACK,
            leading = {
                Icon(
                    ExpIcons.prStack,
                    contentDescription = null,
                    modifier = Modifier.size(14.dp),
                    tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                )
            },
        )
        StackRail(
            members = members,
            baseBranch = view.baseBranch,
            onOpen = { member -> if (!member.current) member.row.rootSessionId?.let(onOpenChat) },
            onMergeThrough = { member ->
                throughId = member.row.pullRequestId
                confirmOpen = true
            },
        )
    }
    if (ready && throughConfirm != null) {
        StackMergeDialog(
            confirm = throughConfirm,
            onConfirm = { throughVm?.mergePr(stack = true) },
            onDismiss = { confirmOpen = false },
        )
    }
}

/** THE `Changes` row: the diff glyph, the label, `n files`, `+a −d`, the
 *  chevron; a hairline under it. */
@Composable
private fun ResultsChangesRow(changes: GuideChangeSet, onOpen: () -> Unit) {
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    Column(Modifier.fillMaxWidth().testTag(ResultsTab.Tab.TestIds.CHANGES)) {
        Row(
            Modifier
                .fillMaxWidth()
                .flatRow()
                .clickable(onClick = onOpen)
                .padding(horizontal = 4.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Icon(ExpIcons.guideChanges, contentDescription = null, modifier = Modifier.size(16.dp), tint = muted)
            Text(
                ResultsTab.Tab.Copy.CHANGES,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                modifier = Modifier.weight(1f),
            )
            Text(
                guideFileCountLabel(changes.fileCount),
                style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum"),
                color = muted,
                maxLines = 1,
            )
            DiffCounts(additions = changes.additions, deletions = changes.deletions)
            Icon(ExpIcons.uiChevronRight, contentDescription = null, modifier = Modifier.size(16.dp), tint = muted)
        }
        HorizontalDivider(thickness = GlassTokens.Hairline, color = GlassTokens.StrokeRow)
    }
}

/** #EXP-3000 (`approvalChanges`): the commit of the changes that loaded. */
@Composable
private fun NoteLoadedChanges(load: ChangesLoadState?) {
    LaunchedEffect(load) {
        val loaded = load as? ChangesLoadState.Loaded ?: return@LaunchedEffect
        SeenHeads.loaded(loaded.pullRequestId, loaded.headSha, loaded.files.size)
    }
}

/** THE review page over a PR that is not the chat's own (one of its stack):
 *  it loads the changes itself. */
@Composable
private fun OtherChangesReview(pullRequestId: String, backLabel: String, padding: PaddingValues, onBack: () -> Unit) {
    val vm = hiltViewModel<ChangesViewModel, ChangesViewModel.Factory>(key = "changes:$pullRequestId") {
        it.create(pullRequestId)
    }
    val load by vm.load.collectAsStateWithLifecycle()
    val files = remember(load) { (load as? ChangesLoadState.Loaded)?.files?.map { it.toDiffFile() } }
    NoteLoadedChanges(load)
    CloseOnFailure(vm, load, onClose = onBack)
    val loaded = load as? ChangesLoadState.Loaded
    if (loaded != null && files != null) {
        ResultsReview(loaded.pullRequestId, loaded.headSha, backLabel, files = files, vm = vm, padding = padding, onBack = onBack)
        return
    }
    ReviewSkeleton(padding, onBack)
}

/** The review page while its changes load. */
@Composable
private fun ReviewSkeleton(padding: PaddingValues, onBack: () -> Unit) {
    BackHandler(onBack = onBack)
    Column(Modifier.fillMaxSize().padding(padding).padding(16.dp)) { SkeletonRows() }
}

/** The open review page of [vm]: changes that failed before it opened load
 *  again; a load that fails while it is open says so and closes it. */
@Composable
private fun CloseOnFailure(vm: ChangesViewModel, load: ChangesLoadState?, onClose: () -> Unit) {
    val toaster = LocalToaster.current
    var opening by remember(vm) { mutableStateOf(true) }
    LaunchedEffect(vm, load) {
        val failed = load as? ChangesLoadState.Failed
        when {
            failed == null -> opening = false
            opening -> {
                opening = false
                vm.refresh()
            }
            else -> {
                onClose()
                toaster.failedAction("load", "the changes", failed.message)
            }
        }
    }
}

/** THE review page: `‹ <tab> │ Changes  +a −d  [files]` over one
 *  [DiffFileCard] per file; the files button opens THE files sheet. System
 *  Back returns to the tab. */
@Composable
private fun ResultsReview(
    pullRequestId: String,
    /** The commit [files] are of. */
    headSha: String?,
    backLabel: String,
    files: List<Diff.File>,
    vm: ChangesViewModel,
    padding: PaddingValues,
    onBack: () -> Unit,
) {
    BackHandler(onBack = onBack)
    // #EXP-3000: these changes are what an approval names.
    LaunchedEffect(pullRequestId, headSha) { SeenHeads.shown(pullRequestId, headSha) }
    // The reader's own folds, by path; a refresh keeps them.
    val expanded = remember { mutableStateMapOf<String, Boolean>() }
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    var sheetOpen by remember { mutableStateOf(false) }
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    // #EXP-2975 (fixtures/diff/viewed.json): the reader's viewed marks.
    val marks by vm.marks.collectAsStateWithLifecycle()
    val viewed = marks.viewed
    // Read again on opening and on coming back: a push may have changed a
    // patch, another device may have marked one.
    LifecycleResumeEffect(vm) {
        vm.refresh()
        onPauseOrDispose {}
    }
    fun jumpTo(index: Int) {
        expanded[files[index].path] = true
        // The back row is the list's first item.
        scope.launch { listState.animateScrollToItem(index + 1) }
    }
    // Coming back to a review: the first unread file, once, on opening.
    var resumed by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        if (resumed) return@LaunchedEffect
        resumed = true
        DiffViewed.resume(viewed)?.takeIf { it in files.indices }?.let(::jumpTo)
    }
    /** A mark changes the card's default, so the reader's fold gives way. */
    fun mark(index: Int, on: Boolean) {
        expanded.remove(files[index].path)
        vm.setViewed(index, on)
    }
    val markError by vm.markError.collectAsStateWithLifecycle()
    val toaster = LocalToaster.current
    LaunchedEffect(markError) {
        val error = markError ?: return@LaunchedEffect
        toaster.failedAction(
            "mark",
            if (error.viewed) "the file as viewed" else "the file as unread",
            error.message,
            retry = { vm.setViewed(error.key, error.viewed) },
        )
        vm.markErrorShown()
    }
    LazyColumn(
        modifier = Modifier.fillMaxSize().detailHazeSource().testTag("chat-results-review"),
        state = listState,
        contentPadding = PaddingValues(
            start = 16.dp,
            end = 16.dp,
            top = padding.calculateTopPadding() + 8.dp,
            bottom = padding.calculateBottomPadding() + 32.dp,
        ),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item(key = "__back__") {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(
                    Modifier
                        .clip(RoundedCornerShape(8.dp))
                        .clickable(onClick = onBack)
                        .padding(vertical = 6.dp, horizontal = 2.dp)
                        .testTag("chat-results-review-back"),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Icon(ExpIcons.uiChevronLeft, contentDescription = null, modifier = Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurface)
                    Text(backLabel, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface)
                }
                Box(Modifier.size(width = GlassTokens.Hairline, height = 16.dp).background(GlassTokens.StrokeCard))
                Text(
                    ResultsTab.Tab.Copy.CHANGES,
                    style = MaterialTheme.typography.bodyMedium,
                    color = muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                DiffCounts(additions = files.sumOf { it.additions }, deletions = files.sumOf { it.deletions })
                if (marks.available) {
                    Row(
                        Modifier.testTag("review-viewed-progress"),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        if (marks.all) DiffViewedMark()
                        Text(
                            marks.label,
                            style = MaterialTheme.typography.labelMedium.copy(fontFeatureSettings = "tnum"),
                            color = muted,
                            maxLines = 1,
                        )
                    }
                }
                if (files.size > 1) {
                    Icon(
                        ExpIcons.navFiles,
                        contentDescription = com.exponential.app.domain.DomainContract.diffUiChangedFilesTitle,
                        tint = muted,
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .clickable { sheetOpen = true }
                            .padding(6.dp)
                            .size(18.dp)
                            .testTag("changes-file-list-button"),
                    )
                }
            }
        }
        if (files.isEmpty()) {
            item(key = "__empty__") { EmptyState(EmptyStateCopy.changedFiles) }
        }
        items(files.size, key = { "review_file_$it" }) { index ->
            val file = files[index]
            val isViewed = viewed.getOrNull(index) == true
            val opens = !isViewed && diffOpensByDefault(file, defaultCollapsed = false)
            DiffFileCard(
                file = file,
                expanded = expanded[file.path] ?: opens,
                onToggle = { expanded[file.path] = !(expanded[file.path] ?: opens) },
                viewed = isViewed,
                onMarkUnread = { mark(index, false) },
                footer = if (!isViewed && marks.files.getOrNull(index)?.key != null) {
                    {
                        val next = DiffViewed.next(viewed, index)
                        DiffViewedFooter(
                            position = DiffViewed.position(index, files.size),
                            label = DiffViewed.action(viewed, index),
                            moves = next != null,
                            onClick = {
                                mark(index, true)
                                if (next != null && next in files.indices) jumpTo(next)
                            },
                        )
                    }
                } else {
                    null
                },
            )
        }
    }
    if (sheetOpen) {
        DiffFileListSheet(
            files = files,
            onPick = { path ->
                sheetOpen = false
                val index = files.indexOfFirst { it.path == path }
                if (index >= 0) jumpTo(index)
            },
            onDismiss = { sheetOpen = false },
            viewed = viewed,
        )
    }
}

/** #EXP-1732 (session-screen.json `count`): the Results tab's count = the
 *  fold's results of the root's tree, off its card rows (never the window). */
internal fun chatResultsCount(
    rootId: String,
    sessions: List<SessionEntity>,
    cards: List<SessionTree.Message>,
): Int {
    val inputs = resultsTabInputs(sessions, cards)
    return ResultsTab.resultsTab(System.currentTimeMillis(), rootId, inputs.first, inputs.second).size
}
