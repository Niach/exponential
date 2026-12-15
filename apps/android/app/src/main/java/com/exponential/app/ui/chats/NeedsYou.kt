package com.exponential.app.ui.chats

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.InstallApprovalView
import com.exponential.app.domain.NavBadges
import com.exponential.app.domain.NeedsYou
import com.exponential.app.ui.components.ChatEntryRow
import com.exponential.app.ui.components.CountBadge
import com.exponential.app.ui.components.DecisionActions
import com.exponential.app.ui.components.DecisionCardShell
import com.exponential.app.ui.components.DecisionCardView
import com.exponential.app.ui.components.DecisionListEntry
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PinnedHeaderColumn
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.decisionActions
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.markdown.IssueRefHandler
import com.exponential.app.ui.markdown.LocalAppLinks
import com.exponential.app.ui.markdown.LocalIssueRefs
import com.exponential.app.ui.markdown.LocalMentions
import com.exponential.app.ui.markdown.MentionResolver
import com.exponential.app.ui.markdown.mentionMembers
import com.exponential.app.ui.markdown.rememberAppLinkHandler
import com.exponential.app.ui.session.InstallTrustViewModel
import com.exponential.app.ui.session.InstallWaiting
import com.exponential.app.ui.session.LivePendingInstalls
import com.exponential.app.ui.theme.DesignTokens
import kotlinx.coroutines.flow.collectLatest

// #FEED-191 NEEDS YOU ×Android (fixtures/needs-you.json; web
// `packages/ui/src/needs-you.tsx`, iOS ExpUI `NeedsYou.swift`): the model is
// [NeedsYou.needsYou]; these only paint it.
//
//   NeedsYouEntryRow  the first row of Chats (the Archived row's box)
//   needsYouList      one reading column of THE decision card (#EXP-2779:
//                     each entry answerable in place), else THE EmptyState
//   NeedsYouPage      the pushed page: the page header with back over the list

/** THE ENTRY on phones: as tall as the Archived row, the glyph in the needs-you
 *  tone centred in the lead disc's column (no disc), the title `copy.entry`,
 *  the count Badge in the needs-you tone trailing. */
@Composable
fun NeedsYouEntryRow(count: Int, onClick: (() -> Unit)?, modifier: Modifier = Modifier) {
    ChatEntryRow(
        glyph = ExpIcons.navNeedsYou,
        glyphTint = DesignTokens.Semantic.Yellow,
        title = NeedsYou.Copy.ENTRY,
        onClick = onClick,
        modifier = modifier,
        testTag = NeedsYou.TestIds.ENTRY,
    ) {
        CountBadge(count, NavBadges.Tone.Attention, testTag = "needs-you-count")
    }
}

private fun itemKey(messageId: String) = "needs_you_$messageId"

/** The list's side inset. */
private const val INSET = 16

/** THE list's items (#EXP-2779 LIST): THE decision cards, `layout.gap` apart;
 *  no entry = THE EmptyState. [viewport] = the list's height in px, read at
 *  layout (0 = not known yet). */
fun LazyListScope.needsYouList(
    entries: List<NeedsYouEntry>,
    actions: DecisionActions,
    onOpen: (NeedsYou.Row) -> Unit,
    viewport: () -> Int,
    teamOf: (NeedsYou.Row) -> TeamEntity? = { null },
) {
    if (entries.isEmpty()) {
        item(key = "__empty__") {
            Box(Modifier.fillMaxWidth().height(320.dp)) {
                EmptyState(title = NeedsYou.Copy.EMPTY, icon = ExpIcons.navNeedsYou)
            }
        }
    } else {
        items(entries, key = { itemKey(it.row.messageId) }) { entry ->
            NeedsYouCard(
                entry,
                actions,
                onOpen = onOpen,
                viewport = viewport,
                team = teamOf(entry.row),
                modifier = Modifier.padding(horizontal = INSET.dp).padding(bottom = NeedsYou.Layout.GAP.dp),
            )
        }
    }
}

/**
 * One entry: THE decision card, answered in place; its corner button (a
 * plan's full page, a question's chat) = [onOpen], a press elsewhere opens
 * nothing. The card never outgrows the list's [viewport], so with the
 * keyboard up its header, the open answer field and its footer stay in view
 * together (the body gives way, decision-card.json KEYBOARD-SAFE).
 */
@Composable
private fun NeedsYouCard(
    entry: NeedsYouEntry,
    actions: DecisionActions,
    onOpen: (NeedsYou.Row) -> Unit,
    viewport: () -> Int,
    team: TeamEntity?,
    modifier: Modifier = Modifier,
) {
    val row = entry.row
    val currentRow by rememberUpdatedState(row)
    val list = DecisionListEntry(age = row.age, team = team, onOpenChat = { onOpen(currentRow) })
    val ask = entry.ask
    if (ask == null) {
        Box(modifier.testTag(NeedsYou.TestIds.ROW)) {
            DecisionCardShell(
                kind = if (row.kind == NeedsYou.Kind.Plan) DecisionCard.Kind.Plan else DecisionCard.Kind.Question,
                title = row.title,
                sessionName = row.chat,
                list = list,
                loading = entry.loading,
                onDismiss = actions.onDismiss?.let { dismiss -> { settled -> dismiss(row.messageId, settled) } },
            )
        }
        return
    }
    val requester = remember { BringIntoViewRequester() }
    var typing by remember { mutableStateOf(false) }
    var height by remember { mutableIntStateOf(0) }
    // An answer field opens, the card grows, the keyboard comes up: the whole
    // card follows into what is left of the list.
    LaunchedEffect(typing) {
        if (typing) snapshotFlow { viewport() to height }.collectLatest { requester.bringIntoView() }
    }
    val screen = LocalConfiguration.current.screenHeightDp.dp
    Box(modifier.testTag(NeedsYou.TestIds.ROW)) {
        DecisionCardView(
            ask = ask,
            actions = remember(actions, onOpen) {
                DecisionActions(actions.onAnswer, actions.onDecidePlan, actions.onDismiss, onOpenFull = { _, _ -> onOpen(currentRow) })
            },
            modifier = Modifier
                .layout { measurable, constraints ->
                    val room = viewport().takeIf { it > 0 } ?: screen.roundToPx()
                    val max = (room - NeedsYou.Layout.GAP.dp.roundToPx()).coerceAtLeast(0)
                    val placeable = measurable.measure(constraints.copy(minHeight = 0, maxHeight = minOf(max, constraints.maxHeight)))
                    layout(placeable.width, placeable.height) { placeable.place(0, 0) }
                }
                .bringIntoViewRequester(requester)
                .onFocusChanged { typing = it.hasFocus }
                .onSizeChanged { height = it.height },
            initialStep = entry.initialStep,
            list = list,
        )
    }
}

/** The page's stateless body (the `needs-you` walk, the `install-approval`
 *  and `install-waiting` specimens and the live route). #EXP-1950: the
 *  pending installs' band ([band], [pendingInstalls] rows) above the list;
 *  an install waiting for approval ([waitingCode]) shows THE waiting
 *  EmptyState instead. [target] = the deep link's card (needs-you.json
 *  `deepLink`), scrolled to the top once. */
@Composable
fun NeedsYouPageContent(
    /** Null = no read yet. */
    entries: List<NeedsYouEntry>?,
    actions: DecisionActions,
    onBack: () -> Unit,
    onOpen: (NeedsYou.Row) -> Unit,
    modifier: Modifier = Modifier,
    target: String? = null,
    waitingCode: String? = null,
    pendingInstalls: Int = 0,
    teamOf: (NeedsYou.Row) -> TeamEntity? = { null },
    band: @Composable () -> Unit = {},
) {
    val installs = waitingCode != null || pendingInstalls > 0
    val state = rememberLazyListState()
    var viewport by remember { mutableIntStateOf(0) }
    // Once, with the card at its real height; a card that is gone = the list.
    var reached by rememberSaveable { mutableStateOf<String?>(null) }
    val at = entries?.indexOfFirst { it.row.messageId == target && !it.loading } ?: -1
    LaunchedEffect(target, at >= 0) {
        if (target == null || at < 0 || reached == target) return@LaunchedEffect
        // The installs' band and its gap stand over the cards.
        state.scrollToItem(at + if (installs) 2 else 0)
        reached = target
    }
    PinnedHeaderColumn(
        modifier = modifier.fillMaxSize(),
        header = { PageHeader(title = NeedsYou.Copy.ENTRY, onBack = onBack) },
    ) {
        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                // KEYBOARD-SAFE: the list ends over the keyboard; the focused
                // answer field scrolls into what is left.
                .imePadding()
                .navigationBarsPadding()
                .onSizeChanged { viewport = it.height }
                .testTag(NeedsYou.TestIds.LIST),
            state = state,
            contentPadding = PaddingValues(bottom = 16.dp),
        ) {
            if (waitingCode != null) {
                item(key = "__install_waiting__") { InstallWaiting(waitingCode, Modifier.padding(horizontal = 16.dp)) }
            } else if (pendingInstalls > 0) {
                item(key = "__pending_installs__") { Box(Modifier.padding(horizontal = 16.dp)) { band() } }
            }
            when {
                entries == null -> item(key = "__loading__") { SkeletonRows() }
                entries.isEmpty() && installs -> Unit
                else -> {
                    if (installs) {
                        item(key = "__install_gap__") { Spacer(Modifier.height(InstallApprovalView.Waiting.LIST_GAP.dp)) }
                    }
                    needsYouList(entries, actions, onOpen, { viewport }, teamOf)
                }
            }
        }
    }
}

/** #FEED-191: the pushed page (needs-you.json THE LIST), every member team's
 *  plans and questions, answered right here. */
@Composable
fun NeedsYouPage(
    onBack: () -> Unit,
    onOpen: (NeedsYou.Row) -> Unit,
    onOpenIssue: (issueId: String) -> Unit,
    /** needs-you.json `deepLink`: the card a home widget's row names. */
    target: String? = null,
    viewModel: ChatsModel = hiltViewModel<ChatsViewModel>(),
    trustViewModel: InstallTrustViewModel = hiltViewModel(),
) {
    val needsYou by viewModel.needsYou.collectAsStateWithLifecycle()
    val entries by viewModel.needsYouEntries.collectAsStateWithLifecycle()
    val teams by viewModel.teams.collectAsStateWithLifecycle()
    // #EXP-1950: the installs waiting for this install's approval sit on top;
    // this install waiting itself shows its code.
    val trust by trustViewModel.snapshot.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    FailedActionToast(failure, onShown = viewModel::clearFailure)
    val actions = remember(viewModel) { decisionActions(onOpenFull = null, send = viewModel::answerCard) }
    // The cards' links and pills resolve over every member team.
    val issueRefs by viewModel.issueRefs.collectAsStateWithLifecycle()
    val members by viewModel.members.collectAsStateWithLifecycle()
    val currentOnOpenIssue by rememberUpdatedState(onOpenIssue)
    val issueRefHandler = remember(issueRefs) { IssueRefHandler(issueRefs) { currentOnOpenIssue(it.issueId) } }
    val mentions = remember(members) { MentionResolver(mentionMembers(members)) }
    Scaffold(containerColor = Color.Transparent) { padding ->
        CompositionLocalProvider(
            LocalIssueRefs provides issueRefHandler,
            LocalMentions provides mentions,
            LocalAppLinks provides rememberAppLinkHandler(),
        ) {
            NeedsYouPageContent(
                entries = entries,
                actions = actions,
                onBack = onBack,
                onOpen = onOpen,
                modifier = Modifier.padding(top = padding.calculateTopPadding()),
                target = target,
                waitingCode = trust.code?.takeIf { trust.waiting },
                pendingInstalls = trust.installs,
                teamOf = { row -> teams.firstOrNull { it.id == needsYou.teamOf[row.messageId] } },
                band = { LivePendingInstalls(viewModel = trustViewModel) },
            )
        }
    }
}
