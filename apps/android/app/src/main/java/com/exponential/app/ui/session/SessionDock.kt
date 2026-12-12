package com.exponential.app.ui.session

import com.exponential.app.domain.TaskQueue
import androidx.compose.runtime.Stable
import com.exponential.app.data.api.AnswerInput
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.domain.BACKGROUND_TASK_KIND_AGENT
import com.exponential.app.domain.TaskQueueBackgroundInput
import com.exponential.app.domain.TaskQueueInput
import com.exponential.app.domain.TaskQueueTaskInput
import com.exponential.app.domain.TaskQueues
import com.exponential.app.domain.openWaits
import com.exponential.app.ui.components.TaskQueueView
import com.exponential.app.ui.components.rememberTickingNow
import com.exponential.app.domain.AgentPhase
import com.exponential.app.domain.ActivityFeedState
import com.exponential.app.domain.AgentUsagePresentation
import com.exponential.app.domain.BackgroundTask
import com.exponential.app.domain.TaskListEntry
import com.exponential.app.domain.caption
import com.exponential.app.domain.runningWorkflow
import com.exponential.app.domain.COMPACTING_LABEL
import com.exponential.app.domain.rateLimitBannerShows
import com.exponential.app.ui.components.picker.DevicePicker
import com.exponential.app.ui.components.picker.DevicePickerDevice
import com.exponential.app.domain.SessionDeviceMove
import com.exponential.app.domain.SessionAccountSwitch
import com.exponential.app.domain.Chats
import com.exponential.app.domain.agentWorking
import com.exponential.app.domain.label
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.domain.Dock
import com.exponential.app.ui.components.DockAutoOpen
import com.exponential.app.ui.components.DockCards
import com.exponential.app.ui.components.DockSheetBody
import com.exponential.app.ui.components.DockSheetScope

/** The closed stream banner's one button (iOS `SessionDock.reconnect`). */
private const val RECONNECT_LABEL = "Reconnect"
/**
 * EXP-1321/1324: THE Queue's model (N-12: a DockCard, its sheet the Trace) — the agent's own
 * task list, the machine's background tasks (their elapsed time ticking each
 * second; the wire's `startedAt`, else the first time this client saw the
 * id) and the open `wait` calls, as ONE [TaskQueueView]. Absent when nothing
 * is left to do.
 */
@Composable
internal fun rememberSessionTaskQueue(
    feed: List<AgentFeedItem>,
    taskList: List<TaskListEntry>,
    backgroundTasks: List<BackgroundTask>,
): TaskQueue? {
    // First sight per background id, for a publisher that sends no start:
    // stamped off the wall clock as the list arrives (the ticking `now` may
    // stand still between ticks), and never inside a remember calculation.
    val firstSeen = remember { mutableMapOf<String, Long>() }
    for (task in backgroundTasks) {
        if (task.startedAt == null && task.id !in firstSeen) firstSeen[task.id] = System.currentTimeMillis()
    }
    val ticking = backgroundTasks.any { it.kind != BACKGROUND_TASK_KIND_AGENT }
    val now = rememberTickingNow(ticking)
    val waits = remember(feed) { openWaits(feed) }
    return remember(taskList, backgroundTasks, waits, now) {
        TaskQueues.of(
            TaskQueueInput(
                tasks = taskList.map { TaskQueueTaskInput(it.content, it.status) },
                backgroundTasks = backgroundTasks.map {
                    TaskQueueBackgroundInput(
                        id = it.id,
                        kind = it.kind,
                        description = it.description,
                        startedAt = it.startedAt ?: firstSeen[it.id] ?: now,
                    )
                },
                waits = waits,
                now = now,
            ),
        )
    }
}

/**
 * N-12: THE session's own DockCards (web `useSessionDock`): THE Queue
 * (task-queue.json, its sheet = the Trace), the queued messages (its sheet =
 * the list with the remove glyphs) and the status banners (the lost
 * connection, the usage wall + Switch account,
 * compacting, the rate-limit window, starting) in the host's words. The
 * session view and the chat (its ROOT's view model) share it.
 */
@Stable
internal class SessionDock(
    val sources: List<Dock.Source>,
    val sheet: @Composable ColumnScope.(Dock.Row, DockSheetScope, () -> Unit) -> Unit,
    val action: @Composable (Dock.Row) -> Unit,
    /** #EXP-2293: the session's waiting plans/questions = THE decision card(s). */
    val asks: List<com.exponential.app.ui.components.DecisionAsk> = emptyList(),
    val decide: com.exponential.app.ui.components.DecisionActions? = null,
)

/** #EXP-1538 (dock.json LOCAL FIRST): whether the Dock draws the stream's
 *  last-known slots (THE Queue, the relay queue): connecting, reconnecting
 *  or parked; never over, nor a final disconnect that nothing restates. */
internal fun dockStreamSlots(phase: AgentPhase, sessionEnded: Boolean): Boolean =
    phase !is AgentPhase.Ended && !(phase is AgentPhase.Closed && !phase.reconnecting) && !sessionEnded

@Composable
internal fun rememberSessionDock(viewModel: AgentSessionViewModel, onOpenUsage: (() -> Unit)?): SessionDock {
    val session by viewModel.session.collectAsStateWithLifecycle()
    val phase by viewModel.phase.collectAsStateWithLifecycle()
    // EXP-1521: the Dock's slice only (a `turn` tick changes none of it).
    val activity by viewModel.dockActivity.collectAsStateWithLifecycle()
    val hostDevice by viewModel.hostDevice.collectAsStateWithLifecycle()
    val hostOffline by viewModel.hostDeviceOffline.collectAsStateWithLifecycle()
    val accountSwitch by viewModel.accountSwitch.collectAsStateWithLifecycle()
    val agentDefinition by viewModel.agentDefinition.collectAsStateWithLifecycle()
    val sessionEnded = session?.isEnded == true
    val feed = activity.feed
    val nowMs = rememberUsageClock()
    var completedOpen by rememberSaveable { mutableStateOf(false) }
    // #EXP-1538 (dock.json LOCAL FIRST): the stream's slots are the session's
    // last-known values (the connection outlives the screen), drawn at once
    // while it (re)joins instead of after the replay; over = none of them.
    // #FEED-237: no `queued` source any more: a sent message is the viewer's
    // own bubble at the transcript's bottom (message-delivery.json).
    val streamSlots = dockStreamSlots(phase, sessionEnded)
    // EXP-1321/1324: THE Queue, while the run is not over.
    val taskQueue = rememberSessionTaskQueue(feed, activity.taskList, activity.backgroundTasks)
        .takeIf { streamSlots }
    // EXP-1374 (session-card.json `banner`): a background or queued
    // session's own Dock banner. S-3: an interruption draws nothing (no
    // Paused, no interrupted banner); #EXP-1703: a device that stayed away
    // names itself (the synced devices row's label), with Move.
    val sessionBanner = session?.let { SessionTree.sessionBanner(SessionTree.session(it), hostDevice.label) }
    val deviceMove by viewModel.deviceMove.collectAsStateWithLifecycle()
    val hostAway = hostOffline && phase.isWaitingForStream
    val persistedBlock = AgentUsagePresentation.parseBlocked(session?.blocked)
    val blockedLabel = AgentUsagePresentation.blockedBadgeLabel(persistedBlock, nowMs)
    val rateLimit = activity.rateLimit
    // #NEW-49 + #EXP-2443 (waits.json): what the session waits on, resolved
    // LIVE from the synced subjects; an ended session waits on nothing.
    val waits = rememberSessionWaits(viewModel, session, sessionEnded, nowMs)
    val sources = buildList<Dock.Source> {
        add(Dock.Source.Tasks(taskQueue))
        waits.view?.let { view ->
            add(Dock.Source.Watches(waits.watches.map { Dock.Watch(it.id, it.label) }, strip = view.strip))
        }
        if (sessionBanner != null) add(sessionBanner.source)
        val p = phase
        if (p is AgentPhase.Closed && !hostAway) {
            add(
                Dock.Source.Banner(
                    "closed", "ui-refresh", "Connection lost",
                    p.detail ?: if (p.reconnecting) "Connection lost. Reconnecting…" else "Disconnected",
                    // Release train 2026-10-23 (N-12 F3): the banner's one
                    // button, as on web, iOS and desktop.
                    Dock.Tint.Muted, RECONNECT_LABEL,
                ),
            )
        }
        if (blockedLabel != null) {
            val canSwitch = !sessionEnded && AgentUsagePresentation.isUsageWall(persistedBlock) &&
                accountSwitch.canSwitchAny(activity.turnState)
            // #FEED-350: a watchdog flag is no usage limit.
            val (headLabel, headIcon) = AgentUsagePresentation.blockedBannerHead(persistedBlock)
            add(
                Dock.Source.Banner(
                    "blocked", headIcon, headLabel, blockedLabel, Dock.Tint.Warning,
                    if (canSwitch) SessionAccountSwitch.WALL_SWITCH_LABEL else null,
                ),
            )
        }
        val compacting = activity.compacting
        if (compacting != null && phase !is AgentPhase.Ended) {
            add(
                Dock.Source.Banner(
                    "compacting", "coding-compact", "Compacting",
                    if (compacting.trigger == "manual") "$COMPACTING_LABEL · requested" else COMPACTING_LABEL,
                    Dock.Tint.Muted, null,
                ),
            )
        }
        if (rateLimit != null && phase !is AgentPhase.Ended && rateLimitBannerShows(rateLimit, nowMs)) {
            val caption = rateLimitCaption(rateLimit.message, rateLimit.resetsAt, nowMs)
            add(
                Dock.Source.Banner(
                    "rate-limit", "ui-usage", "Rate limit", "${caption.message} · ${caption.detail}",
                    Dock.Tint.Warning, null,
                ),
            )
        }
        // #EXP-1383 (chats.json `agentHint`): an agent chat's ROOT still on
        // instructions older than the agent's → ONE more banner row.
        val root = session
        if (root != null && root.parentId == null && agentDefinition != null &&
            Chats.agentInstructionsChanged(root.agentInstructionsAt, agentDefinition?.instructionsUpdatedAt)
        ) {
            add(Chats.AgentHint.banner)
        }
        // #EXP-1405: an idle row's transcript waits for its next turn, not
        // for a start: only a busy run is "starting".
        if (phase == AgentPhase.Starting && !hostAway && feed.isNotEmpty() && session?.busy == true) {
            add(
                Dock.Source.Banner(
                    "starting", "ui-loading", "Starting", "The agent is starting. Waiting for the live stream…",
                    Dock.Tint.Muted, null,
                ),
            )
        }
    }
    // #EXP-2293: the session's OWN waiting cards are the band's decision
    // card(s), answered through THE answer path (`sessions.answer`).
    val cardRows by viewModel.sessionCards.collectAsStateWithLifecycle()
    val asks = remember(cardRows) { com.exponential.app.ui.components.waitingDecisionAsks(cardRows.map { it.second }) }
    val openPlan = com.exponential.app.ui.plan.LocalOpenPlanPage.current
    val decide = remember(viewModel, openPlan) {
        com.exponential.app.ui.components.DecisionActions(
            onAnswer = { messageId, a, settled ->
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
            },
            onDecidePlan = { messageId, d, settled ->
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
            },
            onDismiss = { messageId, settled -> viewModel.answerCard(AnswerInput.dismiss(messageId), "card", settled) },
            onOpenFull = { sessionId, messageId -> openPlan.open(sessionId, messageId) },
        )
    }
    return SessionDock(
        asks = asks,
        decide = decide,
        sources = sources,
        sheet = { row, scope, _ ->
            when (row.kind) {
                Dock.Kind.Tasks -> DockSheetBody {
                    if (taskQueue != null) {
                        TaskQueueView(
                            queue = taskQueue,
                            completedOpen = completedOpen,
                            onCompletedOpenChange = { completedOpen = it },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                }
                Dock.Kind.Watches -> WaitsSheet(waits, scope, surfaceId = "waits-${session?.id.orEmpty()}")
                else -> Unit
            }
        },
        action = { row ->
            if (row.id == "banner:closed" && row.action != null) {
                GlassPill(
                    row.action,
                    onClick = viewModel::reconnect,
                    size = PillSize.Sm,
                    mode = PillMode.Action,
                    icon = ExpIcons.uiRefresh,
                    modifier = Modifier.testTag("session-reconnect"),
                )
            }
            // #EXP-1383: the action sends `/new` exactly like the agent
            // menu's New conversation (`agentMenu.sends.newConversation`).
            if (row.id == Chats.AgentHint.ROW_ID && row.action != null) {
                GlassPill(
                    row.action,
                    onClick = { viewModel.sendCommand(Chats.AgentHint.SENDS) },
                    size = PillSize.Sm,
                    mode = PillMode.Action,
                    modifier = Modifier.testTag("dock-instructions-new"),
                )
            }
            // #EXP-1703 (session-card.json `bannerActions`): Move opens THE
            // device-move picker (SessionDeviceMove rows + refusals); a pick =
            // `sessions.send({sessionId, deviceId})`, a refusal the move toast.
            if (row.id == "banner:offline" && row.action != null &&
                deviceMove.visible && deviceMove.blockedReason == null
            ) {
                DevicePicker(
                    devices = deviceMove.rows.map { move ->
                        DevicePickerDevice(
                            id = move.id,
                            name = move.name,
                            icon = move.icon,
                            isServer = move.isServer,
                            // #EXP-2473: a refusal, else a cloud device's state badge label.
                            description = move.reason ?: move.badge,
                            disabled = move.reason != null,
                        )
                    },
                    value = deviceMove.deviceId,
                    onChange = viewModel::moveToDevice,
                    title = SessionDeviceMove.PICKER_TITLE,
                    trigger = { open ->
                        GlassPill(
                            row.action,
                            onClick = open,
                            size = PillSize.Sm,
                            mode = PillMode.Action,
                            icon = ExpIcons.uiSwap,
                            modifier = Modifier.testTag("session-device-move"),
                        )
                    },
                )
            }
            if (row.id == "banner:blocked" && row.action != null && onOpenUsage != null) {
                GlassPill(
                    row.action,
                    onClick = onOpenUsage,
                    size = PillSize.Sm,
                    mode = PillMode.Action,
                    icon = ExpIcons.uiSwap,
                    modifier = Modifier.testTag("blocked-switch-account"),
                )
            }
        },
    )
}

/**
 * N-12: THE Dock's cards in a session view: [asks] (the relay's own card, a
 * tool-posted plan or question; [askSheet] opens them) in front of the
 * session's own sources; a plan or question that arrives while the view is
 * in front opens its sheet ([DockAutoOpen]).
 */
@Composable
internal fun SessionDockCards(
    sessionDock: SessionDock,
    asks: List<Dock.Source> = emptyList(),
    askSheet: (@Composable ColumnScope.(Dock.Row, DockSheetScope, () -> Unit) -> Unit)? = null,
    autoOpen: Boolean = true,
    autoOpenReady: Boolean = true,
) {
    val decide = sessionDock.decide
    if (decide != null && asks.isEmpty()) {
        // #EXP-2293: the waiting asks = THE decision card over the composer.
        val band = remember { com.exponential.app.ui.components.DecisionBandState() }
        DecisionBandFocus(band, sessionDock.asks)
        com.exponential.app.ui.components.DecisionDock(
            asks = sessionDock.asks,
            sources = sessionDock.sources,
            actions = decide,
            state = band,
            action = sessionDock.action,
        ) { row, scope, close -> sessionDock.sheet(this, row, scope, close) }
        return
    }
    val rows = Dock.dockRows(asks + sessionDock.sources)
    var openId by rememberSaveable { mutableStateOf<String?>(null) }
    DockAutoOpen(rows, autoOpen, autoOpenReady) { openId = it }
    DockCards(
        rows = rows,
        openId = openId,
        onOpenChange = { openId = it },
        action = sessionDock.action,
    ) { row, scope, close ->
        if (row.kind.isAsk && askSheet != null) askSheet(row, scope, close) else sessionDock.sheet(this, row, scope, close)
    }
}

/** waiting-cards.json (#EXP-2293): a pending deep link naming one of the
 *  band's asks makes it the front card, unfolded, and settles the link. */
@Composable
internal fun DecisionBandFocus(
    band: com.exponential.app.ui.components.DecisionBandState,
    asks: List<com.exponential.app.ui.components.DecisionAsk>,
) {
    val link = LocalCardScrollRequest.current
    val settle = LocalCardScrollSettled.current
    val has = link != null && asks.any { it.id == link.id }
    LaunchedEffect(link, has) {
        if (link == null || !has) return@LaunchedEffect
        band.bringToFront(link.id)
        settle?.invoke(link)
    }
}

/**
 * EXP-1323: a chat's live tail — THE Queue (EXP-1324: the same block as the
 * session view's transcript bottom) and its working status line (mid-turn,
 * nothing parked), both off [activity] = that session's relay state. Nothing
 * shows while neither has anything to say.
 */
@Composable
internal fun SessionLiveTail(activity: ActivityFeedState, session: SessionEntity?) {
    val working = agentWorking(
        live = true,
        sessionEnded = session?.isEnded == true,
        turnState = activity.turnState,
        awaitingInput = false,
        needsInput = session?.needsInput == true,
        blocked = AgentUsagePresentation.parseBlocked(session?.blocked) != null,
        compacting = activity.compacting != null,
    )
    // N-12: THE Queue moved into THE Dock; the tail keeps the Working row.
    Column(
        modifier = Modifier.fillMaxWidth().testTag("chat-live-tail"),
    ) {
        if (working) {
            WorkingIndicatorRow(
                startedAt = activity.turnStartedAt,
                tokens = activity.turnTokens,
                writing = activity.turnWriting,
                workflowCaption = activity.runningWorkflow()?.caption(),
                agent = session?.cli?.takeIf { it.isNotBlank() } ?: DEFAULT_AGENT,
            )
        }
    }
}
