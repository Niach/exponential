package com.exponential.app.ui.session

import com.exponential.app.data.steer.tailFeedRow
import com.exponential.app.domain.FindInChat
import com.exponential.app.domain.MessageDelivery
import com.exponential.app.data.api.AnswerInput
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.domain.EmptyStateCopy
import androidx.compose.animation.core.tween
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.key
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.PaddingValues
import com.exponential.app.domain.ToastAction
import com.exponential.app.domain.FeedbackStates
import com.exponential.app.domain.TURN_STATE_STARTED
import com.exponential.app.domain.WireTimestamps
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.domain.AskDock
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.components.AgentRunMark
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.domain.openWaits
import com.exponential.app.domain.AgentPhase
import com.exponential.app.domain.AgentUsagePresentation
import com.exponential.app.domain.caption
import com.exponential.app.domain.runningWorkflow
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.HistoryState
import com.exponential.app.domain.SlashCommands
import com.exponential.app.domain.Chats
import com.exponential.app.domain.TranscriptGap
import com.exponential.app.domain.activeQuestionIds
import com.exponential.app.domain.agentWorking
import com.exponential.app.domain.label
import com.exponential.app.domain.localAnswerSummary
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.failedAction
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.domain.TranscriptGrouping
import com.exponential.app.ui.chat.FeedMarkerRow
import com.exponential.app.ui.chat.SurfaceCard
import com.exponential.app.ui.chat.ChatAnswer
import com.exponential.app.ui.chat.ChatAskCard
import com.exponential.app.ui.chat.ChatPlanDecision
import com.exponential.app.ui.markdown.IssueRefHandler
import com.exponential.app.ui.markdown.LocalAppLinks
import com.exponential.app.ui.markdown.LocalAttachmentDims
import com.exponential.app.ui.markdown.rememberAppLinkHandler
import com.exponential.app.ui.markdown.LocalIssueRefBare
import com.exponential.app.ui.markdown.LocalIssueRefs
import com.exponential.app.ui.markdown.LocalMentions
import com.exponential.app.ui.markdown.MentionResolver
import com.exponential.app.ui.markdown.LocalInlineCodeStyle
import com.exponential.app.ui.markdown.LocalMarkdownAutolink
import com.exponential.app.ui.markdown.LocalMarkdownBodyStyle
import com.exponential.app.ui.markdown.MdStyle
import com.exponential.app.data.steer.STEER_NO_FEED_IDLE_TEXT
import com.exponential.app.data.steer.STEER_NO_FEED_IDLE_TITLE
import com.exponential.app.data.steer.SteerNoFeedState
import com.exponential.app.data.steer.steerNoFeedAway
import com.exponential.app.data.steer.steerNoFeedState
import com.exponential.app.data.steer.steerOfflineLine
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.TextEmphasis
import kotlinx.coroutines.delay

// The RUN FACE of the phone Work screen (EXP-32 → EXP-893) — a chat-style
// view of a coding session over the relay's scrubbed activity channel. NO
// terminal rendering: narration bubbles, compact tool rows, collapsible
// subagent groups, question steppers, and message-shaped steering (text +
// \r, perm-gated by the relay). The diff is the Changes face; Stop / Resume,
// the title dot and the face tabs belong to the host (`WorkScreen`).
// Identical UX to the iOS RunFace (glass design system).

internal val LiveGreen get() = DesignTokens.Semantic.Live
internal val ConnectingYellow get() = DesignTokens.Semantic.Yellow

/** EXP-1051: how long the Usage sheet's transient notice (a refused account
 *  switch) stays up — long enough to read one sentence, short enough that it
 *  never becomes the standing caption it replaced. */

/**
 * EXP-550: the phases whose caption is "we are waiting for the publisher".
 * S-3: an offline host is invisible (no Paused state): while it waits on one,
 * no connection banner claims anything either.
 */
internal val AgentPhase.isWaitingForStream: Boolean
    get() = this == AgentPhase.Idle || this == AgentPhase.Connecting ||
        this == AgentPhase.Starting || (this is AgentPhase.Closed && reconnecting)

/**
 * EXP-893: the Work screen's RUN FACE — the transcript directly under the
 * host's top bar, the strips above the composer, and the floating bottom bar
 * (usage ring · `Type / for commands` capsule · the host's trailing circle,
 * EXP-1150: Start coding once the run ended for good) while the run is live;
 * the bare bar with only the trailing circle — or no bar without one — once it
 * ended or a card holds the input. The host (`WorkScreen`) owns the Scaffold,
 * the title dot, Stop / Resume, the kill and resume confirms, the merge
 * (EXP-1191: the glyph-only circle right of this bar's capsule, [mergeBarSlot]) and the
 * ended-edge navigation; this renders INSIDE its
 * content slot, one instance per shown run (`key(shownSessionId)`).
 */
@Composable
internal fun RunFace(
    viewModel: AgentSessionViewModel,
    padding: PaddingValues,
    // EXP-760: a chipped identifier in the feed opens that issue.
    onOpenIssue: (String) -> Unit,
    /** The bar's right circle (EXP-1150: the Start circle once the run
     *  ended for good); null = none. */
    trailingBarSlot: (@Composable () -> Unit)?,
    /** EXP-1191: the bar's Merge circle, directly right of the capsule and
     *  before [trailingBarSlot]; hidden with the circles while the composer
     *  is expanded. */
    mergeBarSlot: (@Composable () -> Unit)? = null,
    /** EXP-933: switches the host to its Guide face — the inline
     *  `sessions_guide` card's `Open Guide` button. Null hides it. */
    onOpenResults: (() -> Unit)? = null,
    /** S-3: the feed's `Started by` / `Reported to` link pushes that session
     *  ([root] = open it as its chat); null = no origin line. */
    onOpenOrigin: ((sessionId: String, root: Boolean) -> Unit)? = null,
    /** #FEED-204 / #EXP-1738: an app editor's Device › row (pick-and-move),
     *  passed through to THE composer; null = every other session. */
    deviceMenu: SessionComposerDevice? = null,
    /** #EXP-1729: an app editor's ENDED root's Account › / Model › picks. */
    accountMenu: SessionComposerAccount? = null,
    modelMenu: SessionComposerModel? = null,
    /** #EXP-1732: a host's Dock over THE composer (the chat root's: its
     *  suggested tasks + a Live child's Queue); null = [SessionDockCards]. */
    dock: (@Composable (SessionDock) -> Unit)? = null,
) {
    // EXP-1172: the run's synced `coding_sessions.results`, read by a settled
    // `exponential_sessions_show` row to draw its picture; live, so the tile
    // appears the moment the upload syncs.
    val results = viewModel.session.collectAsStateWithLifecycle().value?.guide
    val viewer = viewModel.viewer.collectAsStateWithLifecycle().value
    CompositionLocalProvider(
        LocalOpenResults provides onOpenResults,
        LocalSessionResults provides results,
        // #FEED-239: the own bubbles wear the viewer's avatar on the right.
        com.exponential.app.ui.chat.LocalViewer provides viewer,
    ) {
        RunFaceContent(viewModel, padding, onOpenIssue, trailingBarSlot, mergeBarSlot, onOpenOrigin, deviceMenu, dock, accountMenu, modelMenu)
    }
}

/**
 * EXP-1291: the RAW SESSION VIEW (`session/{sessionId}`) — ONE session's live
 * transcript, streamed from the device over eNet (VAPP-43), opened from its card
 * in the chat. Header ([SessionHeaderBar]): back · a back row named after
 * the CHAT (→ [onOpenChat], its root) over the session's own name with
 * its state mark · Stop while it is live and the viewer may stop it (shared
 * or own). No face toggle, no Show work, no device caption. The bottom is THE
 * session composer: a message = `sessions.send({sessionId})` — it resumes an
 * idle session and continues an ended one. Keyed by a `sessions` row id.
 */
@Composable
fun AgentSessionScreen(
    sessionId: String,
    onBack: () -> Unit,
    onOpenIssue: (issueId: String) -> Unit,
    /** The session's chat (its ROOT), `chat/{rootId}`. */
    onOpenChat: (rootSessionId: String) -> Unit,
    /** S-3: an inter-session link to a non-root session (its view, pushed). */
    onOpenSession: (sessionId: String) -> Unit = {},
    /** #EXP-2119: THE not-found state's "Go to Agent". */
    onOpenAgentHome: () -> Unit = {},
) {
    val viewModel = androidx.hilt.navigation.compose.hiltViewModel<AgentSessionViewModel, AgentSessionViewModel.Factory>(
        key = "session:$sessionId",
    ) { factory -> factory.create(sessionId) }
    val session by viewModel.session.collectAsStateWithLifecycle()
    val header by viewModel.header.collectAsStateWithLifecycle()
    // #EXP-2231: the device a sandboxed session's chip names.
    val hostDevice by viewModel.hostDevice.collectAsStateWithLifecycle()
    // #EXP-1943: a call session opens as THE call view.
    val isCall by viewModel.isCall.collectAsStateWithLifecycle()
    if (isCall) {
        CallViewPage(viewModel, onBack)
        return
    }
    val row = session
    if (rememberSessionMissing(sessionId, row != null)) {
        SessionNotFound(onBack = onBack, onOpenAgentHome = onOpenAgentHome)
        return
    }
    // S-3: no Stop/End in the header (the composer's stop-turn is the one).
    val rootId = row?.rootId?.takeIf { it.isNotEmpty() } ?: row?.id
    // #EDE-99 (search-list.json A PICK): a global search hit said in this
    // (child) session opens it with find in chat on the query, at the hit.
    val find = com.exponential.app.ui.chat.rememberFindInChat("session:$sessionId")
    androidx.compose.runtime.LaunchedEffect(find) {
        com.exponential.app.ui.chat.FindInChatSeeds.take(sessionId)?.let { pick -> find.seed(pick.query, pick.target) }
    }
    Scaffold(
        containerColor = Color.Transparent,
        topBar = {
            if (find.open) com.exponential.app.ui.chat.FindInChatHeader(find) else SessionHeaderBar(
                chatTitle = header?.chatTitle,
                sessionName = header?.sessionName ?: row?.title?.takeIf { it.isNotBlank() } ?: "",
                agent = row?.cli,
                state = row?.let { SessionTree.sessionState(SessionTree.session(it)) },
                onBack = onBack,
                onOpenChat = rootId?.let { id -> { onOpenChat(id) } },
                sandboxedOn = if (row?.sandboxed == true) hostDevice.label.orEmpty() else null,
            )
        },
    ) { padding ->
        val agentMarks by viewModel.agentMarks.collectAsStateWithLifecycle()
        CompositionLocalProvider(
            com.exponential.app.ui.components.LocalAgentMarks provides agentMarks,
            com.exponential.app.ui.chat.LocalFindInChat provides find,
        ) {
        RunFace(
            viewModel = viewModel,
            padding = padding,
            onOpenIssue = onOpenIssue,
            trailingBarSlot = null,
            onOpenOrigin = { id, root -> if (root) onOpenChat(id) else onOpenSession(id) },
        )
        }
    }
}

/** How long a session with no synced row waits before "not found" (web `SYNC_GRACE_MS`). */
private const val SESSION_SYNC_GRACE_MS = 4_000L

/** #EXP-2119: whether [sessionId] still has no row after the sync grace (it
 *  was deleted, or the viewer may not see it); a row that arrives ends it. */
@Composable
internal fun rememberSessionMissing(sessionId: String, synced: Boolean): Boolean {
    var graceOver by remember(sessionId) { mutableStateOf(false) }
    LaunchedEffect(sessionId) {
        kotlinx.coroutines.delay(SESSION_SYNC_GRACE_MS)
        graceOver = true
    }
    return graceOver && !synced
}

/** #EXP-2119: a session the viewer does not see (web `sessions/$sessionId` `chat-not-found`). */
@Composable
internal fun SessionNotFound(onBack: () -> Unit, onOpenAgentHome: () -> Unit) {
    Scaffold(
        containerColor = Color.Transparent,
        topBar = {
            com.exponential.app.ui.work.WorkTopBar(
                title = "",
                onBack = onBack,
                verb = null,
                verbEnabled = false,
                onVerb = {},
                menu = null,
            )
        },
    ) { padding ->
        EmptyState(
            EmptyStateCopy.chatNotFound,
            modifier = Modifier.padding(padding).testTag("chat-not-found"),
            action = {
                GlassPill(
                    EmptyStateCopy.chatNotFound.action!!,
                    size = PillSize.Md,
                    mode = PillMode.Action,
                    onClick = onOpenAgentHome,
                )
            },
        )
    }
}

/**
 * EXP-1343: a session chip's page in its CHAT — the raw session view's body
 * ([RunFace]: the session's raw work + THE session composer) without its own
 * [SessionHeaderBar]: the chat's ONE header (the strip) stays on top.
 * The view model lives in the page's own store (the chat pager's
 * `PageViewModelStore`), so only the shown page holds the live session.
 * [onOpenIssue] = the CHAT's handler (EXP-1347: a linked issue opens its tab).
 */
@Composable
internal fun SessionPage(
    sessionId: String,
    padding: PaddingValues,
    onOpenIssue: (issueId: String) -> Unit,
    /** S-3: the page's origin link pushes that session (null = inert line). */
    onOpenOrigin: ((sessionId: String, root: Boolean) -> Unit)? = null,
    /** #EXP-1738: the app editor's Device › row (pick-and-move). */
    deviceMenu: SessionComposerDevice? = null,
    /** #EXP-1729: an app editor's ENDED root: Account › / Model › = the
     *  picks its next send carries; null = the session's own rows. */
    accountMenu: SessionComposerAccount? = null,
    modelMenu: SessionComposerModel? = null,
    /** #EXP-1732: the host's Dock (the chat root's suggested tasks). */
    dock: (@Composable (SessionDock) -> Unit)? = null,
    /** #EXP-1732: the host's rows at the transcript's end / under the
     *  empty-feed placeholder (the chat root's settled suggestions). */
    feedFooter: (@Composable () -> Unit)? = null,
) {
    val viewModel = androidx.hilt.navigation.compose.hiltViewModel<AgentSessionViewModel, AgentSessionViewModel.Factory>(
        key = "session:$sessionId",
    ) { factory -> factory.create(sessionId) }
    androidx.compose.runtime.CompositionLocalProvider(LocalFeedFooter provides feedFooter) {
        RunFace(
            viewModel = viewModel,
            padding = padding,
            onOpenIssue = onOpenIssue,
            trailingBarSlot = null,
            onOpenOrigin = onOpenOrigin ?: { _, _ -> },
            deviceMenu = deviceMenu,
            accountMenu = accountMenu,
            modelMenu = modelMenu,
            dock = dock,
        )
    }
}

/**
 * EXP-1291: the raw session view's header, stateless. The shared [com.exponential.app.ui.work.WorkTopBar]
 * (back · title; S-3: no Stop) whose title is two lines: the back row naming the
 * chat (`session-open-chat`, muted, a chevron) over the session's name
 * with its [AgentRunMark] (the ×4 state on the agent's mark).
 */
@Composable
fun SessionHeaderBar(
    chatTitle: String?,
    sessionName: String,
    agent: String?,
    state: SessionTree.SessionState?,
    onBack: () -> Unit,
    /** Null hides the back row (no chat resolved yet). */
    onOpenChat: (() -> Unit)?,
    /** #EXP-2231: set = the session runs in this device's sandbox (THE chip
     *  after the name). */
    sandboxedOn: String? = null,
) {
    com.exponential.app.ui.work.WorkTopBar(
        title = sessionName,
        titleContent = {
            Column {
                if (onOpenChat != null && !chatTitle.isNullOrBlank()) {
                    Row(
                        modifier = Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .clickable(onClick = onOpenChat)
                            .padding(horizontal = 4.dp, vertical = 1.dp)
                            .testTag("session-open-chat"),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Icon(
                            ExpIcons.uiChevronLeft,
                            contentDescription = null,
                            modifier = Modifier.size(12.dp),
                            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                        )
                        Text(
                            chatTitle,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    AgentRunMark(
                        agent = agent?.takeIf { it.isNotBlank() } ?: DEFAULT_AGENT,
                        state = state,
                        size = 14.dp,
                        badgeSize = 6.dp,
                    )
                    Text(
                        sessionName,
                        style = MaterialTheme.typography.titleSmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.testTag("work-title").weight(1f, fill = false),
                    )
                    if (sandboxedOn != null) com.exponential.app.ui.components.SandboxSessionChip(sandboxedOn)
                }
            }
        },
        onBack = onBack,
        verb = null,
        verbEnabled = false,
        onVerb = {},
        menu = null,
    )
}

/** EXP-1172: the shown run's raw results blob, for the transcript's inline
 *  pictures. Dynamic: only the rows that read it recompose on a sync. */
internal val LocalSessionResults = compositionLocalOf<String?> { null }

/** EXP-933: the host's "show the Guide face" hop, read by the transcript's
 *  `sessions_guide` card deep inside the feed. */
internal val LocalOpenResults = staticCompositionLocalOf<(() -> Unit)?> { null }

@Composable
private fun RunFaceContent(
    viewModel: AgentSessionViewModel,
    padding: PaddingValues,
    onOpenIssue: (String) -> Unit,
    trailingBarSlot: (@Composable () -> Unit)?,
    mergeBarSlot: (@Composable () -> Unit)?,
    onOpenOrigin: ((sessionId: String, root: Boolean) -> Unit)? = null,
    deviceMenu: SessionComposerDevice? = null,
    dockOverride: (@Composable (SessionDock) -> Unit)? = null,
    accountMenu: SessionComposerAccount? = null,
    modelMenu: SessionComposerModel? = null,
) {
    val session by viewModel.session.collectAsStateWithLifecycle()
    // S-3: who started this session, the feed's first line.
    val origin by viewModel.origin.collectAsStateWithLifecycle()
    // #VAPP-229: "via <app>" over the transcript (null = no line).
    val viaAppCaption by viewModel.viaAppCaption.collectAsStateWithLifecycle()
    // #EXP-1736: this session's own name (its agent's bubbles wear it).
    val sessionHeader by viewModel.header.collectAsStateWithLifecycle()
    val phase by viewModel.phase.collectAsStateWithLifecycle()
    // Whether the socket is actually up (EXP-621). The banners read the
    // PHASE — a silent redial must not flicker them — but the composer
    // reads this, so its send button never sits enabled over a dead socket.
    val connected by viewModel.connected.collectAsStateWithLifecycle()
    // EXP-549/550: the host machine via its LIVE devices row — the current
    // label, and "offline" = the run is PAUSED on a machine that went away
    // (lid closed). It is not ended and nothing here stops redialing; only
    // what the screen says changes, and it resumes when the machine returns.
    val hostDevice by viewModel.hostDevice.collectAsStateWithLifecycle()
    val hostOffline by viewModel.hostDeviceOffline.collectAsStateWithLifecycle()
    val activity by viewModel.activity.collectAsStateWithLifecycle()
    // EXP-773: an ENDED run's transcript is republished by the machine that
    // ran it — this is that fetch's status.
    val history by viewModel.history.collectAsStateWithLifecycle()
    // #FEED-237: the viewer's own bubbles at the bottom (their synced rows
    // never repeat in the synced tail below).
    val ownTail by viewModel.ownTail.collectAsStateWithLifecycle()
    // #EXP-1990: the teammates' inputs the device has not consumed yet.
    val teammateTail by viewModel.teammateTail.collectAsStateWithLifecycle()
    // #EXP-2089 (message-delivery.json ORDER): every person's not-consumed
    // rows in ONE list, oldest first, between the held rows and the outbox.
    // #EXP-2129: without the ones a restarted run echoed already.
    val echoedPending by viewModel.echoedPending.collectAsStateWithLifecycle()
    val pendingTail = remember(teammateTail, ownTail, echoedPending) {
        com.exponential.app.domain.MessageDelivery.withoutEchoed(
            com.exponential.app.domain.MessageDelivery.pendingTail(teammateTail, ownTail),
            echoedPending,
        )
    }
    // #FEED-260 (steer-enet.json SYNCED TAIL): a NOT-live feed (the stored
    // tail painted at open, a dropped feed's cache, an empty feed) is
    // followed by the session's synced messages after it, so the agent's
    // answer shows whether or not its device is reachable. A live feed is
    // the authority (its replay holds the same lines).
    // #EXP-1998: read with the loaded window in ONE state (find in chat).
    // #EXP-2061 (find-in-chat.json WHAT IS LOADED): while the bar holds a
    // query the window reads EVERY synced message of the session (this
    // phone holds them all), so a line the screen would not draw is never
    // an unloaded hit, from the first answer on (`more` = false meanwhile:
    // an older drawable one counts once the whole window is read).
    val findSearching = com.exponential.app.ui.chat.LocalFindInChat.current?.query?.isNotBlank() == true
    androidx.compose.runtime.LaunchedEffect(viewModel, findSearching) { viewModel.findLoadsAll(findSearching) }
    val syncedWindow by viewModel.syncedWindow.collectAsStateWithLifecycle()
    val tailMessages = syncedWindow.messages
    // #FEED-327 (steer-enet.json TAIL LIVE): live for the synced tail only
    // once a replay was committed: until then the feed is the painted tail.
    val replayed by viewModel.replayed.collectAsStateWithLifecycle()
    val feedLive = com.exponential.app.data.steer.steerTailLive(phase == AgentPhase.Live, replayed)
    // #FEED-327 (OPEN WAIT): an empty feed draws nothing while the stored
    // tail is still being read, at most `storedTailWaitMs` after the open.
    val tailReading by viewModel.tailReading.collectAsStateWithLifecycle()
    var openWaitOver by remember(viewModel) { mutableStateOf(false) }
    LaunchedEffect(viewModel) {
        kotlinx.coroutines.delay(com.exponential.app.data.steer.STEER_STORED_TAIL_WAIT_MS)
        openWaitOver = true
    }
    val openWaits = tailReading && !openWaitOver
    // An EMPTY feed takes it only while the live transcript cannot be
    // loaded (#EXP-2138: the last dial said NO FEED, whatever the row): a
    // device still being dialled may hold it.
    val tailUnreachable = com.exponential.app.data.steer.steerTailUnreachable(
        ended = session?.isEnded == true,
        noFeed = phase == AgentPhase.Starting || history == HistoryState.DeviceOffline,
        deviceOffline = hostDevice.offline,
    )
    // #EXP-1998 (find-in-chat.json): every message the tail would draw with
    // no cap (find in chat counts them); it shows the newest `syncedTailMax`,
    // or every one from the message find in chat landed on ([findWiden],
    // until the chat closes).
    // #EXP-1990: a teammate's synced input reads as theirs (MEMBER INPUTS).
    val tailViewerId by viewModel.currentUserId.collectAsStateWithLifecycle()
    val tailMembers by viewModel.teamMembers.collectAsStateWithLifecycle()
    val syncedTailAll = remember(activity.feed, feedLive, tailMessages, ownTail, tailUnreachable, tailViewerId, tailMembers) {
        com.exponential.app.data.steer.syncedTailItems(
            activity.feed,
            feedLive,
            tailMessages,
            ownTail.mapNotNullTo(HashSet()) { it.messageId },
            unreachable = tailUnreachable,
            max = Int.MAX_VALUE,
            viewerId = tailViewerId,
            memberName = { id -> tailMembers[id]?.name?.takeIf { it.isNotBlank() } },
        )
    }
    val syncedTailAllIds = remember(syncedTailAll) { syncedTailAll.mapNotNull(::syncedMessageId) }
    var findWiden by remember(viewModel) { mutableStateOf<String?>(null) }
    val syncedTail = remember(syncedTailAll, syncedTailAllIds, findWiden) {
        syncedTailAll.drop(findWidenedSkip(syncedTailAllIds, com.exponential.app.data.steer.STEER_SYNCED_TAIL_MAX, findWiden))
    }
    val feed = if (syncedTail.isEmpty()) activity.feed else activity.feed + syncedTail
    val relayAsks = remember(feed) { relayAskSessions(feed) }
    LaunchedEffect(relayAsks) { viewModel.setRelayAskSessions(relayAsks) }
    val latestDiff = activity.latestDiff
    val killError by viewModel.killError.collectAsStateWithLifecycle()
    // FEED-79 (EXP-1259 D10): a failed kill call (EXP-268) is the error toast
    // with Retry — success needs nothing: the synced row flips to ended.
    val toaster = LocalToaster.current
    val answerFailure by viewModel.answerFailure.collectAsStateWithLifecycle()
    LaunchedEffect(answerFailure) {
        val failure = answerFailure ?: return@LaunchedEffect
        toaster.failedAction(failure.verb, failure.thing, failure.message)
        viewModel.clearAnswerFailure()
    }
    LaunchedEffect(killError) {
        val failure = killError ?: return@LaunchedEffect
        // S-3: chats.json `copy.stopTurn` (the composer's stop-turn).
        if (failure == Chats.Copy.STOP_TURN_NOT_DELIVERED) {
            toaster.error(failure, null)
        } else {
            val title = Chats.Copy.STOP_TURN_FAILED
            toaster.error(
                title,
                failure.takeIf { it != title },
                ToastAction(FeedbackStates.RETRY) { viewModel.stopSession() },
            )
        }
        viewModel.clearKillError()
    }
    val attachmentDims by viewModel.attachmentDims.collectAsStateWithLifecycle()
    // EXP-760: the run's team issues, newest-first — resolves the identifiers
    // the agent names in the feed (IssueFace's handler, same shape).
    val issueRefCandidates by viewModel.issueRefCandidates.collectAsStateWithLifecycle()
    val currentOnOpenIssue by rememberUpdatedState(onOpenIssue)
    // EXP-920: the transcript's entity-preview sheets read the run's team
    // rows off the account DB (the viewer id scopes notifications).
    val currentUserId by viewModel.currentUserId.collectAsStateWithLifecycle()
    // #EXP-1736 (transcript-grouping.json): the raw feed's senders.
    val teamMembers by viewModel.teamMembers.collectAsStateWithLifecycle()
    val feedSenders = remember(session?.id, session?.title, session?.agentId, sessionHeader?.sessionName, origin, onOpenOrigin, currentUserId, teamMembers) {
        session?.let { row ->
            val link = origin
            FeedSenders(
                chat = TranscriptGrouping.Chat(
                    sessionId = row.id,
                    title = sessionHeader?.sessionName ?: row.title.orEmpty(),
                    agentId = row.agentId?.takeIf { it.isNotEmpty() },
                    originSessionId = null,
                ),
                origin = link?.xref,
                onOpen = onOpenOrigin?.let { open ->
                    { id: String -> open(id, link?.takeIf { it.xref.sessionId == id }?.root ?: false) }
                },
                viewerId = currentUserId,
                members = teamMembers,
            )
        }
    }
    // #EXP-1943: the tree's call sessions; a tap opens the call's view.
    val treeCalls by viewModel.treeCalls.collectAsStateWithLifecycle()
    val feedCalls = remember(treeCalls, onOpenOrigin) {
        if (treeCalls.isEmpty()) FeedCalls.None else FeedCalls(treeCalls, onOpenOrigin?.let { open -> { id: String -> open(id, false) } })
    }
    // #EXP-2097: the preview cards read the chat teams, like the lists.
    val entityChatTeamIds by viewModel.chatTeamIds.collectAsStateWithLifecycle()
    val entityRefResolver = remember(viewModel, session?.teamId, currentUserId, entityChatTeamIds) {
        EntityRefResolver(viewModel.accountDb, session?.teamId, currentUserId, entityChatTeamIds.ifEmpty { listOfNotNull(session?.teamId) })
    }
    val issueRefMenu by viewModel.issueRefMenu.collectAsStateWithLifecycle()
    val issueRefHandler = remember(issueRefCandidates, issueRefMenu) {
        IssueRefHandler(
            issueRefCandidates,
            searchServer = viewModel::searchIssueRefs,
            // #EXP-2278: another member team's `#IDENT` pills too.
            menu = issueRefMenu,
            searchMenuServer = viewModel::searchIssueRefMenu,
        ) { target -> currentOnOpenIssue(target.issueId) }
    }
    // Inline `@email` mention pills in the transcript: the run team's
    // members (the composer's `@` vocabulary); unknown addresses stay text.
    val mentionMembers by viewModel.mentionMembers.collectAsStateWithLifecycle()
    val mentionResolver = remember(mentionMembers) { MentionResolver(mentionMembers) }
    // EXP-1188: links the agent writes to this instance open in the app.
    // #EXP-2079: a team-less target resolves against the FIRST chat team.
    val chatTeamIds by viewModel.chatTeamIds.collectAsStateWithLifecycle()
    val appLinkHandler = rememberAppLinkHandler(session?.teamId, chatTeamIds)
    val answerStates = activity.answerLocks
    // EXP-588: per locked card, what this client picked — joined for display.
    val answerLabels = remember(activity.answerLocks, activity.answerLabels) {
        activity.answerLabels.keys.mapNotNull { key ->
            activity.localAnswerSummary(key)?.let { key to it }
        }.toMap()
    }
    // Android 0.14.134 (steer-enet.json SENT INPUTS): under a no-feed placeholder.
    // #EXP-1998 (find-in-chat.json): every loaded sent input (find in chat
    // counts them); the newest `noFeedInputsMax` show, or every one from the
    // message find in chat landed on.
    val newestInputs by viewModel.noFeedInputs.collectAsStateWithLifecycle()
    val noFeedInputsAll = remember(newestInputs, tailMessages) { sentInputBubbles(newestInputs, tailMessages) }
    val noFeedInputs = remember(noFeedInputsAll, findWiden) {
        noFeedInputsAll.drop(
            findWidenedSkip(noFeedInputsAll.map { it.key }, com.exponential.app.data.steer.STEER_NO_FEED_INPUTS_MAX, findWiden),
        )
    }
    val pendingImages by viewModel.pendingImages.collectAsStateWithLifecycle()
    // EXP-621: the draft lives with the connection, not in a `remember` — so a
    // half-typed message survives a reconnect, a back-tap and a rotation.
    val draft by viewModel.draft.collectAsStateWithLifecycle()
    // EXP-484: the host machine's rate-limit usage for the agent this run
    // launched with — absent (and silent) unless the run is live, recorded its
    // agent, and its machine reported fresh numbers.
    val agentUsage by viewModel.agentUsage.collectAsStateWithLifecycle()
    // EXP-688: who that machine is signed in as for this agent — the Usage
    // sheet's caption. Null whenever the machine never reported an account.
    val agentAccount by viewModel.agentAccount.collectAsStateWithLifecycle()
    // EXP-849 phase 3: the logins this run could continue under, and everything
    // the switch gates on but the turn slot (which is right here in `activity`).
    val accountSwitch by viewModel.accountSwitch.collectAsStateWithLifecycle()
    val switchingAccount by viewModel.switchingAccount.collectAsStateWithLifecycle()
    // EXP-849: a refused switch = `Couldn't switch the account`, raised by
    // THE SessionComposer (#EXP-1535: its Account › is the same switch).
    // EXP-746: the run's context/spend meter (null until the agent reports).
    val sessionUsage by viewModel.sessionUsage.collectAsStateWithLifecycle()
    // EXP-1051: …and how that window is laid out — the device's attribution of
    // what it put in the context before the first turn. Null until a device
    // publishes one; the bar then draws the conversation alone.
    val sessionContextLayout by viewModel.sessionContextLayout.collectAsStateWithLifecycle()
    // #EXP-1792: the `/` catalog keys off the run's agent (a cli-less run is
    // claude, `SlashCommands.runAgent`).
    val catalogAgent = SlashCommands.runAgent(session?.cli)

    // Attaching revives the connection (EXP-625): since EXP-621 a return visit
    // re-attaches to the running one and its feed is already there, but a dial
    // loop that died while the screen was away is redialed here instead of
    // leaving the screen on a spinner nothing could clear. Foreground and
    // network revivals are the store's job, not this screen's.
    LaunchedEffect(Unit) { viewModel.ensureConnected() }
    // EXP-1323: opening a session view reads it (bold rows + the nav dot);
    // news landing while it is open is read too, like the chat screen.
    val newestAgentMessage by viewModel.newestAgentMessageAt.collectAsStateWithLifecycle()
    LaunchedEffect(viewModel.codingSessionId, newestAgentMessage) { viewModel.markRead() }
    // EXP-888: a sweep end is not an end — the composer stays live.
    val sessionEnded = session?.isEnded == true
    // A trailing question/plan means the session is blocked on a human — the
    // host's title dot flips amber so it never looks silently stuck.
    val awaitingInput = phase == AgentPhase.Live &&
        remember(feed) { activeQuestionIds(feed) }.isNotEmpty()
    // EXP-389/848: the agent is actively working. ONE rule, shared ×4
    // (`agentWorking`): a live, unended run MID-TURN with nothing parked on it —
    // no active question card, synced needs_input clear, no usage wall, not
    // compacting. Drives the busy footer AND the composer's Stop glyph
    // (EXP-790).
    val agentWorking = agentWorking(
        live = phase == AgentPhase.Live,
        sessionEnded = sessionEnded,
        turnState = activity.turnState,
        awaitingInput = awaitingInput,
        needsInput = session?.needsInput == true,
        blocked = AgentUsagePresentation.parseBlocked(session?.blocked) != null,
        compacting = activity.compacting != null,
    )
    // N-11: no status row over the feed; before the first turn the empty
    // column reads "Starting on <device>" over its placeholder rows.
    // EXP-1524: only a QUEUED row (web parity): an idle session waiting on a
    // question read "Starting on <device>" while its feed was connecting.
    val startingRun = session != null && session?.userId == currentUserId &&
        session?.status == com.exponential.app.domain.DomainContract.sessionStatusQueued &&
        !awaitingInput && !agentWorking &&
        !sessionEnded && feed.isEmpty() &&
        activity.turnState != TURN_STATE_STARTED && history == null &&
        phase !is AgentPhase.Closed && phase !is AgentPhase.Ended
    // EXP-850 (S5/S7): the NEWEST running workflow — its caption is what the
    // working row says while it runs. Only while the run is LIVE: a replayed
    // transcript can end with a workflow frozen mid-flight, and an ended run
    // must never claim to be working on one.
    val workflowCaption = remember(activity.workflows, phase, sessionEnded) {
        if (phase == AgentPhase.Live && !sessionEnded) activity.runningWorkflow()?.caption() else null
    }
    // EXP-850 (S5): whose brand mark pulses beside the working caption. A run
    // that named no agent is claude (the device default, EXP-484).
    val workingAgent = session?.cli?.takeIf { it.isNotBlank() } ?: DEFAULT_AGENT
    // EXP-850 (S1/S2): the strip above the composer — one line per background
    // task the machine is running, plus one per still-open `wait` tool row.
    // EXP-927: a task of kind `agent` is a subagent, and a subagent is a
    // conversation TAB — the strip never lists it.
    // EXP-1321/1324: all three — the agent's own task list, the background
    // tasks and the open waits — are THE Queue now (`TaskQueues.of`, fixture
    // task-queue.json ×4); its folds stick for the session.
    var queueCompletedOpen by rememberSaveable { mutableStateOf(false) }
    // EXP-790: the composer folds to the bar's capsule while it is unfocused
    // and empty (the issue's comment bar rule); a restored draft opens it.
    var composerExpanded by rememberSaveable {
        mutableStateOf(draft.isNotBlank() || pendingImages.isNotEmpty())
    }

    // EXP-784/831: the 30s clock the rate-limit banner ages on.
    val live = phase == AgentPhase.Live
    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(live) {
        if (!live) return@LaunchedEffect
        while (true) {
            nowMs = System.currentTimeMillis()
            delay(STALE_ACTIVITY_TICK_MS)
        }
    }

    // EXP-688/893: the Usage sheet, opened by the bar's ring (and the wall's
    // "Switch account" pill).
    var usageSheetOpen by remember { mutableStateOf(false) }
    // EXP-1051/EXP-1031: a refused account switch says why when its disabled
    // control is tapped, as an error toast — the toast window draws above the
    // Usage sheet, so it is no longer an inline line inside it. (`toaster`
    // is held above, beside the kill toast.)

    // EXP-656: the reader's place in the feed lives at the FACE level, not
    // inside ActivityFeed. Held there, a single frame of empty feed flipped the
    // `when` below to a placeholder, which DISPOSED the LazyColumn's scroll
    // state, the follow flag and the focused subagent tab — so a relay replay
    // (every join gets one) came back with follow re-armed and dumped a reader
    // parked mid-plan at the bottom. Rows carry stable keys, so hoisted state
    // keeps the anchor across a whole feed swap.
    val feedListState = rememberLazyListState()
    var follow by rememberSaveable { mutableStateOf(true) }
    var agentTab by rememberSaveable { mutableStateOf<String?>(null) }
    // Belt-and-braces on top of the staged replay (SteerConnection): once the
    // feed has rendered anything, a momentarily empty one holds the last frame
    // instead of remounting the "Waiting for activity…" placeholder.
    var everRendered by remember { mutableStateOf(false) }
    LaunchedEffect(feed.isEmpty()) { if (feed.isNotEmpty()) everRendered = true }


    // EXP-1162: the transcript runs UNDER the header band. #EXP-1782
    // (dock.json): it ENDS at the bottom band's top edge (the Dock's cards,
    // the composer's when none waits): the transcript column is padded by
    // the band's measured height, so its content clips there and nothing
    // renders below or behind the band; a growing band shrinks the list and
    // a follower re-pins to its newest row.
    val layoutDirection = LocalLayoutDirection.current
    val topInset = padding.calculateTopPadding()
    val bottomInset = padding.calculateBottomPadding()
    var bandHeightPx by remember { mutableIntStateOf(0) }
    val bandClearance = with(LocalDensity.current) { bandHeightPx.toDp() } + bottomInset
    // #EXP-1703 (steer-enet.json A DEVICE THAT IS AWAY): a live row whose host
    // is offline in presence (unknown = online) says so at once, never
    // "starting"; anything cached shows as the transcript instead.
    val noFeedAway = feed.isEmpty() && history == null && phase != AgentPhase.Live &&
        session?.let {
            steerNoFeedState(ended = sessionEnded, busy = it.busy, deviceOffline = hostDevice.offline)
        } == SteerNoFeedState.Away
    // #EXP-2000 (steer-enet.json NEVER HELD): a row no device picked up yet
    // (`startedAt` null) says nothing: no copy, spinner or skeleton, only its
    // sent inputs and the own tail, at the bottom.
    val noFeedWaiting = feed.isEmpty() && history == null && phase != AgentPhase.Live &&
        session?.let {
            steerNoFeedState(
                ended = sessionEnded,
                busy = it.busy,
                deviceOffline = hostDevice.offline,
                started = !it.startedAt.isNullOrEmpty(),
            )
        } == SteerNoFeedState.Waiting
    // The placeholder states (no feed yet) centre in the space between the
    // bands; the feed itself scrolls under both.
    com.exponential.app.navigation.TabProbeMark(
        com.exponential.app.navigation.LocalTabProbe.current,
        com.exponential.app.navigation.TabSwitchProbe.CONTENT,
        feed.isNotEmpty(),
    )
    val feedPlaceholder = noFeedAway || feed.isEmpty() && (
        history != null ||
            phase == AgentPhase.Connecting || phase == AgentPhase.Starting ||
            (!everRendered && phase == AgentPhase.Live && latestDiff == null)
        )
    // Every answer is one semantic `answer` frame keyed by the card's wire
    // id (EXP-249) — shared by the transcript and the chat (EXP-1175).
    val onAnswer: (AgentFeedItem.Question, List<String>, String?) -> Unit = { question, keys, text ->
        // The picked labels (a typed free-text reply
        // wins over its row's "Type something"
        // label) — what the stepper shows for this
        // step until the ask resolves (EXP-588).
        val labels = keys.mapNotNull { key ->
            val option = question.options.firstOrNull { it.key == key }
                ?: return@mapNotNull null
            if (option.freeText && !text.isNullOrBlank()) text else option.label
        }
        viewModel.sendQuestionAnswer(
            question.wireId, question.askId, keys, text, labels,
        )
    }
    // EXP-820: a plan rejected with feedback — the reject key answers the
    // card, the text follows as the next message (iOS/web parity).
    val onPlanFollowUp: (AgentFeedItem.Question, String, String) -> Unit = { question, key, text ->
        val label = question.options.firstOrNull { it.key == key }?.label ?: key
        viewModel.answerThenSend(
            question.wireId, question.askId, listOf(key), listOf(label), text,
        )
    }
    // EXP-1280: a card a TOOL posted (plan_propose / sessions_ask) has no
    // relay ask: THE rich card answers it through `sessions.answer`.
    val answerToolCard: ChatAnswer = { messageId, a, settled ->
        viewModel.answerCard(
            AnswerInput(
                messageId = messageId,
                answer = a.answer,
                answers = a.answers?.let(AnswerInput::questionAnswers),
                surfaceData = a.surfaceData,
                attachmentIds = a.attachmentIds,
                annotations = a.annotations,
            ),
            "question",
            settled,
        )
    }
    val decideToolPlan: ChatPlanDecision = { messageId, d, settled ->
        viewModel.answerCard(
            AnswerInput(
                messageId = messageId,
                decision = if (d.approved) "approved" else "rejected",
                fresh = if (d.approved && d.fresh) true else null,
                feedback = d.feedback,
                answers = d.answers?.let(AnswerInput::planAnswers),
                surfaceData = d.surfaceData,
                attachmentIds = d.attachmentIds,
                annotations = d.annotations,
            ),
            "plan",
            settled,
        )
    }
    // #EXP-1561 (waiting-cards.json DISMISS): THE answer path, dismissed alone.
    val dismissToolCard: (String, (Boolean) -> Unit) -> Unit = { messageId, settled ->
        viewModel.answerCard(AnswerInput.dismiss(messageId), "card", settled)
    }
    // #EXP-2741: a relayed child's WAITING ask = THE decision card, answered
    // on the origin message id (THE answer path, `sessions.answer`).
    val relayOpenPlan = com.exponential.app.ui.plan.LocalOpenPlanPage.current
    val relayAskActions = remember(viewModel, relayOpenPlan) {
        com.exponential.app.ui.components.DecisionActions(
            onAnswer = answerToolCard,
            onDecidePlan = decideToolPlan,
            onDismiss = dismissToolCard,
            onOpenFull = { sessionId, messageId -> relayOpenPlan.open(sessionId, messageId) },
        )
    }
    // EXP-1398 (ask-dock.json `anchorCases`): EVERY session card draws inline
    // after the call that posted it (the rest at the head); a waiting one
    // ALSO sits in the Dock (FEED-140).
    val sessionCards by viewModel.sessionCards.collectAsStateWithLifecycle()
    // #NEW-146: the posted elicitation cards, drawn for their live frames.
    val elicitationCards by viewModel.elicitationCards.collectAsStateWithLifecycle()
    // #EXP-2741 (ASK INPUTS): a relayed child's ask draws THE origin card.
    val askOrigins by viewModel.askOrigins.collectAsStateWithLifecycle()
    // #FEED-327 (ask-dock.json HELD CARDS): while older transcript can
    // still load, an answered card with no call in the feed waits for the
    // page that brings its call (never a pile above the transcript).
    val olderTranscript = viewModel.hasOlderTranscript()
    // #EXP-2293: a WAITING plan or question is the band's (THE decision
    // card), never inline; answered, dismissed or superseded it returns.
    val docked = remember(sessionCards) {
        com.exponential.app.ui.components.waitingDecisionAsks(sessionCards.map { it.second }).map { it.id }.toSet()
    }
    val cardSlots = remember(feed, sessionCards, olderTranscript, docked) {
        val inline = sessionCards.filter { it.first.id !in docked }
        val anchors = AskDock.anchorSessionCards(AskDock.feedCalls(feed), inline.map { it.first }, older = olderTranscript)
        SessionCardSlots(anchors, sessionCards.associate { it.first.id to it.second })
    }
    // #EXP-2293 (dock.json): a waiting plan or question is THE decision
    // card in the band (rememberSessionDock's `asks`), not inline.
    val dock: @Composable (SessionDock) -> Unit = dockOverride ?: { sessionDock -> SessionDockCards(sessionDock) }
    // The placeholder states (no feed yet): connecting, an ended run's
    // history fetch, an old desktop (S-3: no paused host).
    // #EXP-2119: an ended row whose device is ONLINE has no transcript there:
    // the idle copy, never "offline".
    val noFeedIdle = session?.let {
        steerNoFeedState(ended = sessionEnded, busy = it.busy, deviceOnline = hostDevice.online == true)
    } == SteerNoFeedState.Idle
    val placeholderBody: @Composable () -> Unit = {
        when {
            noFeedAway -> {
                val away = steerNoFeedAway(hostDevice.label)
                EmptyState(
                    title = away.title,
                    description = away.text,
                    icon = ExpIcons.uiDeviceOffline,
                    modifier = Modifier.testTag("transcript-device-away"),
                )
            }
            // #EXP-2000: nothing to say yet (the spacer above the bubbles).
            noFeedWaiting -> Unit
            // EXP-773: a finished run's transcript lives on the
            // machine that ran it (VAPP-43: served over eNet). Say
            // plainly when that machine cannot answer — this is not a
            // connection problem the viewer can wait out.
            feed.isEmpty() && history != null && !(sessionEnded && noFeedIdle) -> CenteredState {
                Text(
                    historyStatus(history, hostDevice.displayLabel),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                    textAlign = TextAlign.Center,
                )
            }
            // Android 0.14.134 (steer-enet.json SENT INPUTS, web parity): a
            // QUEUED row (sent, its device not on it yet) reads "Starting on
            // {device}", never the idle state below.
            startingRun ->
                TranscriptPlaceholder(FeedbackStates.startingLabel(hostDevice.displayLabel))
            // EXP-1487 (steer-enet.json "NO FEED, EMPTY TRANSCRIPT"): NO
            // FEED on a row that is neither busy nor ended (idle, or on an
            // open question) is never "starting": the idle empty state, no
            // spinner, while the connection keeps redialing.
            feed.isEmpty() && (phase == AgentPhase.Starting || history != null) && noFeedIdle -> CenteredState {
                Text(
                    STEER_NO_FEED_IDLE_TITLE,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                    textAlign = TextAlign.Center,
                )
                Text(
                    STEER_NO_FEED_IDLE_TEXT,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    textAlign = TextAlign.Center,
                )
            }
            feed.isEmpty() && (phase == AgentPhase.Connecting || phase == AgentPhase.Starting) ->
                TranscriptPlaceholder(
                    if (phase == AgentPhase.Starting) {
                        "The agent is starting. Waiting for the live stream…"
                    } else {
                        "Connecting…"
                    },
                )
            feed.isEmpty() && !everRendered && phase == AgentPhase.Live &&
                latestDiff == null ->
                CenteredState {
                    Text(
                        "Waiting for activity…",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                    )
                    Text(
                        "Update the Exponential desktop app to see the live feed.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    )
                }
            else -> Unit
        }
    }
    val bodyPlaceholder = feedPlaceholder
    // #FEED-237 (message-delivery.json): the viewer's own pending bubbles; a
    // refused Cancel sending is the one toast.
    val cancelError by viewModel.cancelError.collectAsStateWithLifecycle()
    val cancelToaster = LocalToaster.current
    LaunchedEffect(cancelError) {
        val message = cancelError ?: return@LaunchedEffect
        cancelToaster.error(message)
        viewModel.clearCancelError()
    }
    // #EXP-2067 (chat-express.json ACTIONS): every press of a block or a show
    // card = ONE person message into this session (body + action card).
    val expressActions = com.exponential.app.ui.chat.rememberExpressActionSink(viewModel::sendAction)
    val renderSessionCard: @Composable (SessionTree.SessionChatRow) -> Unit = { row ->
        when (row) {
            is SessionTree.SessionChatRow.Surface -> SurfaceCard(
                row = row,
                animate = false,
                onAction = expressActions,
            )
            else -> androidx.compose.runtime.CompositionLocalProvider(
                LocalCardDismiss provides dismissToolCard,
            ) {
                ChatAskCard(row, answerToolCard, decideToolPlan)
            }
        }
    }
    // #EXP-1785 (waiting-cards.json NO FEED): a placeholder has no transcript
    // to hold the cards; the session's WAITING ones draw under it, so a header
    // chip or a Needs-you row always reaches an answerable card.
    // #EXP-2293: NO FEED: the band holds the waiting cards; nothing draws
    // under the placeholder but an ask the band cannot hold (an elicitation).
    val waitingCardRows = remember(sessionCards, docked) {
        sessionCards.map { it.second }.filter { row ->
            row.id !in docked && (
                (row is SessionTree.SessionChatRow.Plan && row.decision == null) ||
                    (row is SessionTree.SessionChatRow.Question && !row.answered)
                )
        }
    }
    // waiting-cards.json NO FEED + DEEP LINKS: a jump into one of the cards
    // under the placeholder (no list to page or centre: they sit in view)
    // rings it at once and settles the link.
    val placeholderLink = LocalCardScrollRequest.current
    val placeholderSettle = LocalCardScrollSettled.current
    var placeholderRing by remember { mutableStateOf<String?>(null) }
    val placeholderHas = bodyPlaceholder && placeholderLink != null && waitingCardRows.any { it.id == placeholderLink.id }
    LaunchedEffect(placeholderLink, placeholderHas) {
        val link = placeholderLink ?: return@LaunchedEffect
        if (!placeholderHas) return@LaunchedEffect
        placeholderRing = link.id
        placeholderSettle?.invoke(link)
        delay(com.exponential.app.domain.WaitingCards.Constants.HIGHLIGHT_MS)
        if (placeholderRing == link.id) placeholderRing = null
    }
    Box(
        modifier = Modifier
            .padding(
                start = padding.calculateStartPadding(layoutDirection),
                end = padding.calculateEndPadding(layoutDirection),
            )
            // The bottom band sits on the nav bar (its own padding below);
            // consuming it keeps imePadding from re-adding it, so the band
            // lands exactly on the keyboard (EXP-336).
            .consumeWindowInsets(PaddingValues(bottom = bottomInset))
            .fillMaxSize()
            .imePadding(),
    ) {
        // EXP-440: the feed renders markdown. Autolink is on — it
        // is a render-only surface, so bare URLs may become links
        // without diverging any stored bytes — and embedded images
        // pre-size from the linked issue's probed attachments.
        CompositionLocalProvider(
            LocalMarkdownAutolink provides true,
            LocalAttachmentDims provides attachmentDims,
            // EXP-760: an identifier the agent names is a chip that
            // opens the issue. Resolution is scoped to the RUN's
            // team (a batch / action / chat run has no issue), and
            // BARE `EXP-758` chips here too — this is the one
            // surface agents write, and they omit the `#`.
            // Display-only: the composer below is outside this
            // provider, so what the user types stays the stored
            // `#IDENTIFIER` contract.
            LocalIssueRefs provides issueRefHandler,
            LocalIssueRefBare provides true,
            LocalMentions provides mentionResolver,
            // EXP-920: what a tool row's entity chips resolve
            // their preview sheets against — the run's team.
            LocalEntityRefResolver provides entityRefResolver,
            // EXP-698: inline `code` is TINTED in a chat feed —
            // narration, the user's own bubbles, plan and ask
            // cards, everything under this provider. Issue
            // descriptions and comments keep the flat wash.
            LocalInlineCodeStyle provides MdStyle.Chat,
            // EXP-787: every markdown surface in the transcript —
            // narration, the user's own bubbles, a plan card —
            // reads at the shared body step (14 sp on a 22 sp
            // line), not the 17 sp document measure an issue
            // description uses.
            LocalMarkdownBodyStyle provides TranscriptBodyStyle,
            // EXP-1188: a link to an issue or run on this instance opens
            // in the app; anything else stays a browser link.
            LocalAppLinks provides appLinkHandler,
            // EXP-1241: a comment call's card names the run's agent and its
            // owner (the author until the comment row syncs).
            LocalRunCards provides RunCards(
                agent = session?.cli?.takeIf { it.isNotBlank() } ?: DEFAULT_AGENT,
                ownerId = session?.userId,
            ),
        ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(horizontal = 12.dp)
                // #EXP-1782: the transcript ends at the band's top edge.
                .padding(bottom = bandClearance)
                // The store-screenshot test waits on this tag so it never
                // captures "Connecting…" / "Waiting for activity…" — the
                // Run face body in BOTH modes, once it has something to show.
                .then(if (bodyPlaceholder) Modifier else Modifier.testTag("agent-feed")),
        ) {
            // #EDE-130 (find-in-chat.json): what find in chat asks of this
            // session (its keys, the store, the device and its name).
            val findHost = remember(viewModel, session?.rootId, hostDevice.displayLabel, hostDevice.online) {
                val findRoot = session?.rootId?.takeIf { it.isNotEmpty() } ?: viewModel.codingSessionId
                TranscriptFindHost(
                    sessionId = viewModel.codingSessionId,
                    rootId = findRoot,
                    deviceOnline = hostDevice.online,
                    deviceName = hostDevice.displayLabel,
                    searchStore = viewModel::findInStore,
                    searchDevice = viewModel::findOnDevice,
                    // #EXP-2021: the store taking in this chat's rows re-asks.
                    storeTaken = viewModel.findStoreTaken(findRoot),
                )
            }
            // EXP-893: the diff is the Changes face and Merge lives in the
            // header. An ended run's byline heads the feed as its first row
            // (so it scrolls with it), or sits above a placeholder.
            if (bodyPlaceholder && openWaits) {
                // #FEED-327 (OPEN WAIT): never the own bubbles alone before
                // the stored tail paints the agent's rows beside them.
                Spacer(Modifier.fillMaxWidth().weight(1f).testTag("transcript-open-wait"))
            } else if (bodyPlaceholder) {
                Spacer(Modifier.height(topInset))
                // #EXP-1975 (find-in-chat.json): the placeholder's loaded
                // rows = the sent inputs above it, then the own tail; find
                // counts and paints them (no transcript to page in).
                // #EXP-1990: + the teammates' inputs still waiting for the device.
                val placeholderInputs = remember(sessionEnded, noFeedInputs) {
                    if (!sessionEnded) noFeedInputs else emptyList()
                }
                val placeholderBubbles = remember(placeholderInputs, pendingTail) { placeholderInputs + pendingTail }
                // #EXP-1998: the sent inputs are the synced messages drawn
                // here (a live or an ended placeholder draws none); an older
                // one pages in by widening them and loading older messages.
                val placeholderSynced = remember(feedLive, sessionEnded, syncedWindow, noFeedInputsAll, placeholderInputs, findSearching) {
                    val drawable = noFeedInputsAll.map { it.key }
                    TranscriptFindSynced(
                        synced = if (feedLive || sessionEnded) {
                            null
                        } else {
                            FindInChat.Synced((syncedWindow.loaded + drawable).distinct(), drawable, syncedWindow.more && !findSearching)
                        },
                        shown = placeholderInputs.mapTo(HashSet()) { it.key },
                        widen = { findWiden = it },
                        loadOlder = viewModel::loadOlderSynced,
                    )
                }
                val placeholderFind = rememberTranscriptFind(
                    find = com.exponential.app.ui.chat.LocalFindInChat.current,
                    host = findHost,
                    feed = emptyList(),
                    workflowIds = emptySet(),
                    liveRowId = null,
                    agent = catalogAgent,
                    canLoadEarlier = false,
                    ownBubbles = placeholderBubbles,
                    synced = placeholderSynced.synced,
                )
                // #EXP-1998: the bubbles are ONE scrolling column (at its
                // bottom until find lands), so a landing centres and rings one.
                val bubbleScroll = rememberScrollState()
                val bubbleColumn = remember { arrayOfNulls<androidx.compose.ui.layout.LayoutCoordinates>(1) }
                val bubbleCentres = remember { HashMap<String, Int>() }
                val bubbleKeys = remember(placeholderBubbles) { placeholderBubbles.mapTo(HashSet(), ::ownBubbleFindKey) }
                val bubbleRing = rememberBubbleFindLanding(
                    request = placeholderFind.request,
                    ring = placeholderFind.ring,
                    scroll = bubbleScroll,
                    centreOf = { key -> if (key in bubbleKeys) bubbleCentres[key] else null },
                    more = { key -> findMessageId(key)?.let(placeholderSynced::canPage) == true },
                    loadedMark = { placeholderSynced.mark },
                    page = { key -> findMessageId(key)?.let(placeholderSynced::page) },
                )
                val bubbleLanding = remember(bubbleRing) {
                    FindBubbleLanding(bubbleRing) { key, coordinates ->
                        val column = bubbleColumn[0]?.takeIf { it.isAttached }
                        if (column != null && coordinates.isAttached) {
                            val top = column.localPositionOf(coordinates, androidx.compose.ui.geometry.Offset.Zero).y
                            bubbleCentres[key] = (top + coordinates.size.height / 2f).toInt()
                        }
                    }
                }
                val findLanded = placeholderFind.request != null
                LaunchedEffect(bubbleScroll.maxValue, findLanded) {
                    if (!findLanded) bubbleScroll.scrollTo(bubbleScroll.maxValue)
                }
                androidx.compose.runtime.CompositionLocalProvider(
                    LocalFindPaint provides placeholderFind.paint,
                    LocalFindBubbleLanding provides bubbleLanding,
                ) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                ) {
                    // Android 0.14.134 (steer-enet.json SENT INPUTS): what
                    // was sent shows at once, the brief a claim consumed
                    // included, until the feed (its replay holds them) lands.
                    // #FEED-237 (message-delivery.json ORDER): ONE own-bubble
                    // mechanism: the consumed inputs stand in for the
                    // transcript (`read`), then the own tail (unconsumed rows,
                    // the outbox) with their marks.
                    // #EXP-2000: a never-held row's bubbles sit at the bottom.
                    if (noFeedWaiting) Spacer(Modifier.fillMaxWidth().weight(1f).testTag("transcript-waiting"))
                    if (placeholderBubbles.isNotEmpty()) {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            // The placeholder's copy keeps its share of the pane.
                            .layout { measurable, constraints ->
                                val max = if (constraints.hasBoundedHeight) constraints.maxHeight * 2 / 3 else constraints.maxHeight
                                val placeable = measurable.measure(constraints.copy(minHeight = 0, maxHeight = max))
                                layout(placeable.width, placeable.height) { placeable.place(0, 0) }
                            }
                            .verticalScroll(bubbleScroll)
                            .onGloballyPositioned { bubbleColumn[0] = it },
                    ) {
                    if (placeholderInputs.isNotEmpty()) {
                        com.exponential.app.ui.chat.OwnTailBubbles(
                            placeholderInputs,
                            viewModel::ownBubbleAction,
                            modifier = Modifier.padding(top = 8.dp).testTag("transcript-sent-inputs"),
                            // #EXP-1990: a teammate's sent input (a group
                            // chat) sits left under their avatar and name.
                            viewerId = tailViewerId,
                            members = tailMembers,
                        )
                    }
                    if (pendingTail.isNotEmpty()) {
                        com.exponential.app.ui.chat.OwnTailBubbles(
                            pendingTail,
                            viewModel::ownBubbleAction,
                            modifier = Modifier.padding(top = 8.dp),
                            viewerId = tailViewerId,
                            members = tailMembers,
                            // #EXP-1876: below the sent inputs = the same own group
                            // (#EXP-1990: unless a teammate's input ends them).
                            startsGroup = placeholderInputs.isEmpty() ||
                                placeholderInputs.last().authorId.let { it != null && tailViewerId != null && it != tailViewerId },
                        )
                    }
                    }
                    }
                    if (!noFeedWaiting) Box(Modifier.fillMaxWidth().weight(1f)) { placeholderBody() }
                    if (waitingCardRows.isNotEmpty()) {
                        Column(Modifier.fillMaxWidth().weight(1f, fill = false).verticalScroll(rememberScrollState())) {
                            CompositionLocalProvider(LocalCardHighlight provides placeholderRing) {
                                for (card in waitingCardRows) SessionCardRow(card, renderSessionCard)
                            }
                        }
                    }
                    // #EXP-1732: the host's rows under the empty-feed placeholder.
                    LocalFeedFooter.current?.invoke()
                }
                }
            } else {
                // #FEED-260 (steer-enet.json OFFLINE LINE): a transcript the
                // live feed cannot reach ENDS with THE inline marker saying
                // so, never silently after its last row.
                val hostFooter = LocalFeedFooter.current
                val offlineLine = steerOfflineLine(
                    live = phase == AgentPhase.Live,
                    rows = feed.size,
                    ended = sessionEnded,
                    noFeed = history == HistoryState.DeviceOffline,
                    deviceOffline = hostDevice.offline,
                    deviceOnline = hostDevice.online == true,
                )
                val offlineTitle = steerNoFeedAway(hostDevice.label).title
                val transcriptFooter: (@Composable () -> Unit)? = if (offlineLine) {
                    {
                        Column {
                            // The marker's own place in the transcript (a Turn gap,
                            // like any row after a bubble).
                            com.exponential.app.ui.chat.FeedMarkerRow(
                                offlineTitle,
                                modifier = Modifier.padding(top = TranscriptGap.Turn.dp),
                                testTag = "transcript-offline-line",
                            )
                            hostFooter?.invoke()
                        }
                    }
                } else {
                    hostFooter
                }
                // #EXP-1998 (find-in-chat.json): the synced tail is the
                // synced messages drawn here (a live transcript holds them
                // as its rows); nothing older than the feed's newest row is
                // ever drawn, so no older load reaches one.
                val tailSynced = remember(feedLive, activity.feed, syncedWindow, syncedTailAllIds, syncedTail, findSearching) {
                    val feedAt = activity.feed.mapNotNull { it.tailFeedRow()?.at }.maxOrNull()
                    val oldestAt = syncedWindow.oldestAt?.let(com.exponential.app.domain.WireTimestamps::parseEpochMs)
                    val reachesFeed = activity.feed.isNotEmpty() && (feedAt == null || (oldestAt != null && oldestAt <= feedAt))
                    TranscriptFindSynced(
                        synced = if (feedLive) null else FindInChat.Synced(syncedWindow.loaded, syncedTailAllIds, syncedWindow.more && !reachesFeed && !findSearching),
                        shown = syncedTail.mapNotNullTo(HashSet(), ::syncedMessageId),
                        widen = { findWiden = it },
                        loadOlder = viewModel::loadOlderSynced,
                    )
                }
                androidx.compose.runtime.CompositionLocalProvider(
                    LocalFeedFooter provides transcriptFooter,
                    LocalTranscriptFindHost provides findHost,
                    LocalTranscriptFindSynced provides tailSynced,
                    // #EXP-2067: the feed's Express blocks: their session, their presses.
                    com.exponential.app.ui.chat.LocalExpressActions provides expressActions,
                    com.exponential.app.ui.chat.LocalExpressSession provides viewModel.codingSessionId,
                ) {
                ActivityFeed(
                    feed = feed,
                    live = phase == AgentPhase.Live,
                    // Hoisted (EXP-656) — see the declarations above.
                    listState = feedListState,
                    follow = follow,
                    onFollowChange = { follow = it },
                    agentTab = agentTab,
                    onAgentTabChange = { agentTab = it },
                    // EXP-783: past the feed's own first row, the next
                    // page comes off the device's journal.
                    onCanLoadEarlier = { viewModel.canLoadEarlier() },
                    onLoadEarlier = { viewModel.loadEarlier() },
                    working = agentWorking,
                    // EXP-850 (S5): the working caption's inputs.
                    // EXP-1521: read by the working row alone, so the
                    // agent's `turn` ticks never recompose the transcript.
                    turnCaption = { WorkingTurn(activity.turnStartedAt, activity.turnTokens, activity.turnWriting) },
                    workflowCaption = workflowCaption,
                    workingAgent = workingAgent,
                    // EXP-850 (S3): the cards, looked up by the id of
                    // the `Workflow` tool row they replace.
                    workflows = activity.workflows,
                    // Question cards are answerable while live (EXP-78;
                    // live implies ownership since EXP-312); the card
                    // itself also checks its own state.
                    answerEnabled = phase == AgentPhase.Live && !sessionEnded,
                    answerStates = answerStates,
                    answerLabels = answerLabels,
                    // EXP-724: filters the command pill's catalog.
                    agent = catalogAgent,
                    // Every answer is one semantic `answer` frame keyed
                    // by the card's wire id (EXP-249).
                    onAnswer = onAnswer,
                    onPlanFollowUp = onPlanFollowUp,
                    // #EXP-1782: the band's height (+ the nav bar): the
                    // list already ends above it, a change re-pins a
                    // follower; the header band's height clears the head.
                    bottomInset = bandClearance,
                    topInset = topInset,
                    // #EXP-1736 (transcript-grouping.json): who sent each
                    // row; the origin's prompt is that session's bubble.
                    senders = feedSenders,
                    header = {
                        val via = viaAppCaption
                        Column {
                            // #VAPP-229 (via-app.json): one muted small line
                            // over the transcript; the chat header stays
                            // caption-free.
                            if (via != null) {
                                Text(
                                    via,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier
                                        .padding(horizontal = 4.dp, vertical = 4.dp)
                                        .testTag("session-via-app"),
                                )
                            }
                        }
                    },
                    sessionCards = cardSlots,
                    renderCard = renderSessionCard,
                    elicitationCards = elicitationCards,
                    askOrigins = askOrigins,
                    askActions = relayAskActions,
                    calls = feedCalls,
                    ownTail = pendingTail,
                    onOwnAction = viewModel::ownBubbleAction,
                )
                }
            }
        }
        }

        // ── The bottom band, under the transcript (#EXP-1782: the list ends
        // at its top edge; no edge fade, no gradient, no backdrop strip).
        Box(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                // #EXP-2376: the band never grows under the header band.
                .padding(top = topInset, bottom = bottomInset),
        ) {
        // THE session composer (shared with the chat + the agent channel);
        // the face hands it its banners and the strips around the menus.
        // #EXP-2974: a reader further up collects arriving asks in one row.
        androidx.compose.runtime.CompositionLocalProvider(com.exponential.app.ui.components.LocalTranscriptFollowing provides follow) {
        SessionComposer(
            viewModel = viewModel,
            expanded = composerExpanded,
            onExpandedChange = { composerExpanded = it },
            onOpenUsage = { usageSheetOpen = true },
            trailing = trailingBarSlot,
            merge = mergeBarSlot,
            dock = dock,
            deviceMenu = deviceMenu,
            accountMenu = accountMenu,
            modelMenu = modelMenu,
            modifier = Modifier.onSizeChanged { if (it.height != bandHeightPx) bandHeightPx = it.height },
        )
        }
        }
    }

    // ── The Usage overlay — THE sheet, shared with the chat's composer ring.
    SessionUsageSheet(
        viewModel = viewModel,
        open = usageSheetOpen,
        onDismiss = { usageSheetOpen = false },
    )
}

/** FEED-26: how often the quiet clock ticks, so the minute count moves on its
 *  own without a feed event. */
private const val STALE_ACTIVITY_TICK_MS = 30_000L

/**
 * EXP-773: what the journal fetch is doing, named after the machine that holds
 * it. Byte-identical ×4 (web `session-history.ts`, iOS `historyStatus`,
 * desktop `session.rs`).
 */
private fun historyStatus(state: HistoryState?, device: String): String = when (state) {
    HistoryState.DeviceOffline ->
        "$device is offline. The transcript lives on that machine."
    null -> ""
}


@Composable
internal fun BannerRow(content: @Composable RowScope.() -> Unit) {
    // Centred in the transcript's reading column, like every row above it —
    // on a tablet the banner no longer runs edge to edge.
    ReadingColumn {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            content = content,
        )
    }
}

@Composable
private fun CenteredState(content: @Composable androidx.compose.foundation.layout.ColumnScope.() -> Unit) {
    Column(
        modifier = Modifier.fillMaxSize().padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
        content = content,
    )
}

/** #EDE-130 (find-in-chat.json LANDING): THE deep-link ring (2dp, the ring
 *  token; lit fast, fading out slow) around a row an output or an older
 *  stop landed on. */
@Composable
internal fun Modifier.findRing(on: Boolean): Modifier {
    val alpha by androidx.compose.animation.core.animateFloatAsState(
        targetValue = if (on) 1f else 0f,
        animationSpec = tween(if (on) 150 else 500),
        label = "find-ring",
    )
    return if (alpha > 0f) {
        this.border(2.dp, DesignTokens.Palette.Ring.copy(alpha = alpha), RoundedCornerShape(8.dp))
    } else {
        this
    }
}

/** #EXP-1998 (find-in-chat.json): every LOADED sent input (steer-enet.json
 *  SENT INPUTS without its max), oldest first: the newest ones the screen
 *  shows ([newest]) and the consumed person inputs of the loaded synced
 *  messages ([loaded]), once each. */
internal fun sentInputBubbles(
    newest: List<MessageDelivery.Bubble>,
    loaded: List<com.exponential.app.data.steer.SyncedTailMessage>,
): List<MessageDelivery.Bubble> {
    val seen = newest.mapTo(HashSet()) { it.key }
    val older = loaded
        // #EXP-2075: the loaded window holds a person's carded rows too; SENT INPUTS are card-less.
        .filter { it.authorKind == "user" && !it.hasCard && it.consumedAt != null && it.body.isNotBlank() && seen.add(it.id) }
        .map { row ->
            MessageDelivery.Bubble(
                key = row.id,
                text = row.body,
                createdAt = row.createdAt,
                state = MessageDelivery.State.Read,
                stored = true,
                clientId = null,
                messageId = row.id,
            )
        }
    return if (older.isEmpty()) newest else (older + newest).sortedWith(compareBy({ it.createdAt }, { it.key }))
}

/** #EXP-2369 (cloud-device.json): the session's cloud limit Alert's testId. */
internal const val CLOUD_SESSION_ALERT_TAG = "cloud-device-limit"
