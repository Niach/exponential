package com.exponential.app.ui.session

import com.exponential.app.data.steer.tailFeedRow
import com.exponential.app.domain.FindInChat
import com.exponential.app.domain.MessageDelivery
import com.exponential.app.domain.TaskQueue
import com.exponential.app.ui.theme.ExpMono
import com.exponential.app.domain.contentType
import androidx.compose.runtime.Stable
import androidx.compose.foundation.shape.CircleShape
import com.exponential.app.data.api.AnswerInput
import com.exponential.app.ui.components.ComposerDraftSync
import com.exponential.app.ui.components.TranscriptLoadEarlierButton
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.ExpCheckbox
import com.exponential.app.domain.EmptyStateCopy
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.FlowRowScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import com.exponential.app.domain.DetailChrome
import com.exponential.app.ui.components.GlassAlert
import com.exponential.app.ui.components.GlassAlertAction
import com.exponential.app.ui.components.detailHazeSource
import com.exponential.app.ui.components.FadeEdge
import com.exponential.app.ui.components.EdgeFade
import com.exponential.app.ui.components.InlineSpinner
import com.exponential.app.ui.components.SkeletonRows
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.layout.PaddingValues
import com.exponential.app.domain.PLAN_MODE_LABEL
import com.exponential.app.domain.STEER_COMPOSER_PLACEHOLDER
import com.exponential.app.domain.OPEN_RESULTS_LABEL
import com.exponential.app.domain.SESSION_INLINE_TILE_HEIGHT
import com.exponential.app.domain.sessionResultPicture
import com.exponential.app.domain.SessionResultEntry
import com.exponential.app.domain.ToastAction
import com.exponential.app.domain.FeedbackStates
import com.exponential.app.domain.TURN_STATE_STARTED
import com.exponential.app.domain.SessionTurn
import com.exponential.app.domain.SessionTurns
import com.exponential.app.domain.TurnFeedRow
import com.exponential.app.domain.WireTimestamps
import com.exponential.app.domain.recordFeedMessages
import com.exponential.app.domain.recordTurnSlot
import com.exponential.app.domain.sessionTurns
import com.exponential.app.domain.turnEventsOf
import com.exponential.app.domain.firstTurnEndKnown
import com.exponential.app.domain.turnLogFor
import com.exponential.app.domain.userMessageCaption
import com.exponential.app.domain.sessionResultTileCaption
import com.exponential.app.domain.sessionResultTileHeightFitting
import com.exponential.app.ui.work.ResultPreviewDialog
import com.exponential.app.ui.work.ResultTile
import com.exponential.app.domain.composerModel
import com.exponential.app.ui.components.BarCapsule
import com.exponential.app.ui.components.ContextRing
import com.exponential.app.ui.components.FloatingBottomBar
import com.exponential.app.ui.components.FloatingComposer
import com.exponential.app.ui.components.modelLabel
import com.exponential.app.ui.components.modelOptionsFor
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.domain.AskDock
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.PlanCard
import com.exponential.app.ui.components.AgentRunMark
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.domain.BACKGROUND_TASK_KIND_AGENT
import com.exponential.app.domain.TaskQueueBackgroundInput
import com.exponential.app.domain.TaskQueueInput
import com.exponential.app.domain.TaskQueueTaskInput
import com.exponential.app.domain.TaskQueues
import com.exponential.app.domain.Trace as TraceModels
import com.exponential.app.domain.TraceStatus
import com.exponential.app.domain.TraceSpec
import com.exponential.app.domain.SUBAGENT_FALLBACK_TYPE
import com.exponential.app.domain.durationMs
import com.exponential.app.domain.openWaits
import com.exponential.app.ui.components.CodeBlock
import com.exponential.app.ui.components.CodeBlockLanguage
import com.exponential.app.ui.components.TaskQueueView
import com.exponential.app.ui.components.Trace
import com.exponential.app.ui.components.TraceCollapsible
import com.exponential.app.ui.components.TraceLine
import com.exponential.app.ui.components.TraceSize
import com.exponential.app.ui.components.rememberTickingNow
import com.exponential.app.ui.components.traceTitleWithSubject
import com.exponential.app.domain.AgentFeedRow
import com.exponential.app.domain.AgentHealthRules
import com.exponential.app.domain.AgentPhase
import com.exponential.app.domain.AgentRowClass
import com.exponential.app.domain.ActivityFeedState
import com.exponential.app.domain.AgentUsagePresentation
import com.exponential.app.domain.ContextLayoutPresentation
import com.exponential.app.domain.ToolCallSummary
import com.exponential.app.domain.ExpToolDisplay
import com.exponential.app.domain.ExpToolGroup
import com.exponential.app.domain.ExpToolRow
import com.exponential.app.domain.ToolResultPreview
import com.exponential.app.domain.ToolGroupSummary
import com.exponential.app.domain.AnswerState
import com.exponential.app.domain.BackgroundTask
import com.exponential.app.domain.TaskListEntry
import com.exponential.app.domain.WorkflowAgent
import com.exponential.app.domain.WorkflowState
import com.exponential.app.domain.caption
import com.exponential.app.domain.runningWorkflow
import com.exponential.app.domain.ScriptCards
import com.exponential.app.domain.foldedPhases
import com.exponential.app.domain.isScriptCall
import com.exponential.app.domain.laneAgent
import com.exponential.app.domain.scriptCardInput
import com.exponential.app.domain.workCard
import com.exponential.app.domain.workflowDuplicates
import com.exponential.app.domain.splitWorkflowToolRows
import com.exponential.app.domain.WORKFLOW_STATUS_COMPLETED
import com.exponential.app.domain.WORKFLOW_STATUS_FAILED
import com.exponential.app.domain.WORKFLOW_STATUS_STOPPED
import com.exponential.app.domain.workingCaption
import com.exponential.app.domain.WorkingWriting
import com.exponential.app.domain.WORKFLOW_AGENT_STATE_DONE
import com.exponential.app.domain.WORKFLOW_AGENT_STATE_ERROR
import com.exponential.app.domain.WORKFLOW_AGENT_STATE_RUNNING
import com.exponential.app.domain.COMPACTED_LABEL
import com.exponential.app.domain.COMPACTING_LABEL
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.HistoryState
import com.exponential.app.domain.rateLimitBannerShows
import com.exponential.app.domain.SteerMessageSegment
import com.exponential.app.domain.imageMarker
import com.exponential.app.domain.parseSteerMessage
import com.exponential.app.domain.escapeSteerFileName
import com.exponential.app.ui.agent.ComposerPick
import com.exponential.app.ui.agent.ComposerPlusMenuSheet
import com.exponential.app.ui.agent.AgentIssuePickerPage
import com.exponential.app.ui.agent.AgentIssueInsertPage
import com.exponential.app.ui.agent.insertIssueRef
import com.exponential.app.ui.agent.IssueOption
import com.exponential.app.ui.agent.issueOption
import com.exponential.app.domain.ComposerMenuConditions
import com.exponential.app.domain.ComposerMenuEntry
import com.exponential.app.domain.ComposerMenuRowId
import com.exponential.app.domain.McpServerOption
import com.exponential.app.domain.mcpPickValue
import com.exponential.app.domain.MAX_STEER_FILES
import com.exponential.app.domain.MAX_STEER_IMAGES
import com.exponential.app.ui.components.CLI_DEFAULT_EFFORT
import com.exponential.app.ui.components.effortLabel
import com.exponential.app.ui.components.effortValuesFor
import com.exponential.app.ui.components.picker.DevicePicker
import com.exponential.app.ui.components.picker.DevicePickerDevice
import com.exponential.app.ui.components.deviceIcon
import com.exponential.app.domain.SessionDeviceMove
import com.exponential.app.ui.components.picker.McpServerPicker
import com.exponential.app.ui.components.picker.Picker
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.components.picker.PickerMode
import com.exponential.app.ui.agent.readComposerPick
import com.exponential.app.domain.steerMessageSegments
import com.exponential.app.domain.PendingAttachment
import com.exponential.app.domain.QuestionOption
import com.exponential.app.domain.SessionAccountOption
import com.exponential.app.domain.SessionAccountSwitch
import com.exponential.app.domain.SlashCommand
import com.exponential.app.domain.SlashCommands
import com.exponential.app.domain.Chats
import com.exponential.app.ui.components.TranscriptDivider
import com.exponential.app.domain.TranscriptGap
import com.exponential.app.domain.activeQuestionIds
import com.exponential.app.domain.agentWorking
import com.exponential.app.domain.askComplete
import com.exponential.app.domain.BACK_TO_CURRENT_STEP_LABEL
import com.exponential.app.domain.FREE_TEXT_ANSWER_PLACEHOLDER
import com.exponential.app.domain.PLAN_FEEDBACK_PLACEHOLDER
import com.exponential.app.domain.collectSubagents
import com.exponential.app.domain.projectLaneRows
import com.exponential.app.domain.currentStepperStep
import com.exponential.app.domain.FEED_WINDOW
import com.exponential.app.domain.FEED_WINDOW_STEP
import com.exponential.app.domain.groupFeedRows
import com.exponential.app.domain.awaitsAnswer
import com.exponential.app.domain.label
import com.exponential.app.domain.liveToolRowId
import com.exponential.app.domain.localAnswerSummary
import com.exponential.app.domain.rowClass
import com.exponential.app.domain.transcriptGap
import com.exponential.app.domain.locksCard
import com.exponential.app.domain.visibleSubagentTabs
import com.exponential.app.ui.components.ComposerSubmitButton
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.ui.components.CircleIconButton
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.SegmentedTrack
import com.exponential.app.ui.components.contextToneColor
import com.exponential.app.ui.components.AgentWorkingMark
import com.exponential.app.ui.components.agentIconPainter
import com.exponential.app.ui.components.agentIconTint
import com.exponential.app.ui.components.ExponentialMark
import com.exponential.app.ui.components.ComposerToolButton
import com.exponential.app.ui.components.IssueChip
import com.exponential.app.ui.components.GlassComposer
import com.exponential.app.ui.components.GlassDropdownMenu
import com.exponential.app.ui.components.GlassMenuItem
import com.exponential.app.ui.components.GlassMenuSurface
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.JumpToBottomButton
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.GlassSheet
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.components.PendingAttachmentStrip
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.domain.AskDock as AskDockModel
import com.exponential.app.domain.Dock
import com.exponential.app.ui.components.DockAutoOpen
import com.exponential.app.ui.components.DockCards
import com.exponential.app.ui.components.DockSheetBody
import com.exponential.app.ui.components.DockSheetScope
import com.exponential.app.ui.chat.PlanAskCard
import com.exponential.app.domain.TranscriptGrouping
import com.exponential.app.ui.chat.MessageBubble
import com.exponential.app.ui.chat.SenderAvatar
import com.exponential.app.ui.chat.TranscriptBubbleRow
import com.exponential.app.ui.chat.authorLine
import com.exponential.app.ui.chat.hasTail
import com.exponential.app.ui.chat.FeedMarkerRow
import com.exponential.app.ui.chat.RelayBubble
import com.exponential.app.ui.chat.isRelay
import com.exponential.app.ui.chat.SurfaceCard
import com.exponential.app.ui.chat.ChatAnswer
import com.exponential.app.ui.chat.ChatAskCard
import com.exponential.app.ui.chat.ChatPlanDecision
import com.exponential.app.ui.emoji.rememberEmojiData
import com.exponential.app.ui.emoji.rememberEmojiPrefs
import com.exponential.app.ui.issue.NeedsInputAmber
import com.exponential.app.ui.issue.relativeTime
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
import com.exponential.app.ui.markdown.LocalAppLinks
import com.exponential.app.ui.markdown.LocalAttachmentDims
import com.exponential.app.ui.markdown.rememberAppLinkHandler
import com.exponential.app.ui.markdown.LocalIssueRefBare
import com.exponential.app.ui.markdown.LocalIssueRefs
import com.exponential.app.ui.markdown.LocalMentions
import com.exponential.app.ui.markdown.MentionResolver
import com.exponential.app.ui.markdown.annotate
import com.exponential.app.ui.markdown.LocalInlineCodeStyle
import com.exponential.app.ui.markdown.LocalMarkdownAutolink
import com.exponential.app.ui.markdown.LocalMarkdownBodyStyle
import com.exponential.app.ui.markdown.MarkdownView
import com.exponential.app.ui.markdown.MdStyle
import com.exponential.app.data.steer.STEER_NO_FEED_IDLE_TEXT
import com.exponential.app.data.steer.STEER_NO_FEED_IDLE_TITLE
import com.exponential.app.data.steer.SteerNoFeedState
import com.exponential.app.data.steer.steerNoFeedAway
import com.exponential.app.data.steer.steerNoFeedState
import com.exponential.app.data.steer.steerOfflineLine
import com.exponential.app.ui.steer.ActionRunState
import com.exponential.app.ui.steer.SteerRunCaptionRow
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.fullBleed
import com.exponential.app.ui.theme.LocalReduceMotion
import com.exponential.app.ui.theme.Motion
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassButton
import com.exponential.app.ui.theme.glassCard
import com.exponential.app.ui.theme.glassRow
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

// The RUN FACE of the phone Work screen (EXP-32 → EXP-893) — a chat-style
// view of a coding session over the relay's scrubbed activity channel. NO
// terminal rendering: narration bubbles, compact tool rows, collapsible
// subagent groups, question steppers, and message-shaped steering (text +
// \r, perm-gated by the relay). The diff is the Changes face; Stop / Resume,
// the title dot and the face tabs belong to the host (`WorkScreen`).
// Identical UX to the iOS RunFace (glass design system).

private val LiveGreen = Color(0xFF34D399)
private val ConnectingYellow = DesignTokens.Semantic.Yellow

/** EXP-1051: how long the Usage sheet's transient notice (a refused account
 *  switch) stays up — long enough to read one sentence, short enough that it
 *  never becomes the standing caption it replaced. */

/**
 * EXP-550: the phases whose caption is "we are waiting for the publisher".
 * S-3: an offline host is invisible (no Paused state): while it waits on one,
 * no connection banner claims anything either.
 */
private val AgentPhase.isWaitingForStream: Boolean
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
private val LocalSessionResults = compositionLocalOf<String?> { null }

/** EXP-933: the host's "show the Guide face" hop, read by the transcript's
 *  `sessions_guide` card deep inside the feed. */
private val LocalOpenResults = staticCompositionLocalOf<(() -> Unit)?> { null }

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
    val latestDiff = activity.latestDiff
    val killError by viewModel.killError.collectAsStateWithLifecycle()
    // FEED-79 (EXP-1259 D10): a failed kill call (EXP-268) is the error toast
    // with Retry — success needs nothing: the synced row flips to ended.
    val toaster = LocalToaster.current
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
            ),
            "plan",
            settled,
        )
    }
    // #EXP-1561 (waiting-cards.json DISMISS): THE answer path, dismissed alone.
    val dismissToolCard: (String, (Boolean) -> Unit) -> Unit = { messageId, settled ->
        viewModel.answerCard(AnswerInput.dismiss(messageId), "card", settled)
    }
    // EXP-1398 (ask-dock.json `anchorCases`): EVERY session card draws inline
    // after the call that posted it (the rest at the head); a waiting one
    // ALSO sits in the Dock (FEED-140).
    val sessionCards by viewModel.sessionCards.collectAsStateWithLifecycle()
    // #NEW-146: the posted elicitation cards, drawn for their live frames.
    val elicitationCards by viewModel.elicitationCards.collectAsStateWithLifecycle()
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
                val placeholderSynced = remember(feedLive, sessionEnded, syncedWindow, noFeedInputsAll, placeholderInputs) {
                    val drawable = noFeedInputsAll.map { it.key }
                    TranscriptFindSynced(
                        synced = if (feedLive || sessionEnded) {
                            null
                        } else {
                            FindInChat.Synced((syncedWindow.loaded + drawable).distinct(), drawable, syncedWindow.more)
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
                val tailSynced = remember(feedLive, activity.feed, syncedWindow, syncedTailAllIds, syncedTail) {
                    val feedAt = activity.feed.mapNotNull { it.tailFeedRow()?.at }.maxOrNull()
                    val oldestAt = syncedWindow.oldestAt?.let(com.exponential.app.domain.WireTimestamps::parseEpochMs)
                    val reachesFeed = activity.feed.isNotEmpty() && (feedAt == null || (oldestAt != null && oldestAt <= feedAt))
                    TranscriptFindSynced(
                        synced = if (feedLive) null else FindInChat.Synced(syncedWindow.loaded, syncedTailAllIds, syncedWindow.more && !reachesFeed),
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

    // ── The Usage overlay — THE sheet, shared with the chat's composer ring.
    SessionUsageSheet(
        viewModel = viewModel,
        open = usageSheetOpen,
        onDismiss = { usageSheetOpen = false },
    )
}

/**
 * THE Usage sheet (EXP-688/EXP-909) behind a session composer's ring and the
 * rate-limit wall's "Switch account": the run's account, its windows, the
 * context window and the other logins to switch to. The session view and the
 * chat / agent channel (the ROOT's view model) open the same one.
 */
@Composable
internal fun SessionUsageSheet(
    viewModel: AgentSessionViewModel,
    open: Boolean,
    onDismiss: () -> Unit,
) {
    val activity by viewModel.activity.collectAsStateWithLifecycle()
    val agentUsage by viewModel.agentUsage.collectAsStateWithLifecycle()
    val agentAccount by viewModel.agentAccount.collectAsStateWithLifecycle()
    val accountSwitch by viewModel.accountSwitch.collectAsStateWithLifecycle()
    val switchingAccount by viewModel.switchingAccount.collectAsStateWithLifecycle()
    val sessionUsage by viewModel.sessionUsage.collectAsStateWithLifecycle()
    val sessionContextLayout by viewModel.sessionContextLayout.collectAsStateWithLifecycle()
    val toaster = LocalToaster.current
    // EXP-1051: the context-window legend is folded by default — the bar and
    // its headline are the glance, the per-layer numbers the follow-up.
    var contextLayoutExpanded by rememberSaveable { mutableStateOf(false) }
    // The header's brand mark: the run's agent (claude when it named none).
    val session by viewModel.session.collectAsStateWithLifecycle()
    val workingAgent = session?.cli?.takeIf { it.isNotBlank() } ?: DEFAULT_AGENT
    // ── The Usage overlay (EXP-688/EXP-909) — behind the bar's ring
    // (EXP-893). It retires with the run: an ended row reports no windows, so
    // nothing here has anything to show. Stale numbers are NOT a reason to
    // hide it — they dim and date themselves instead.
    val sheetUsage = agentUsage
    // EXP-746: this run's own context/spend meter — a second, independent
    // source, so the sheet stays reachable while EITHER has something.
    val contextUsage = sessionUsage
    val switchOptions = accountSwitch.options
    // #EXP-2370: the Exponential AI account's week (the composer polls it).
    val weekly = rememberWeeklyUsage(viewModel)
    LaunchedEffect(sheetUsage, contextUsage, switchOptions, weekly) {
        if (sheetUsage == null && contextUsage == null && switchOptions.isEmpty() && weekly == null) {
            onDismiss()
        }
    }
    // EXP-909: one on-demand refresh of the run's login when the overlay
    // opens — the machine answers by re-reporting, which arrives through sync.
    // Once per open; the VM refuses it when there is nothing to ask.
    // #EXP-2370: the weekly figures are re-read on the same open.
    LaunchedEffect(open) {
        if (open) {
            viewModel.refreshRunUsage()
            viewModel.refreshWeeklyUsage()
        }
    }
    if (open && (sheetUsage != null || contextUsage != null || switchOptions.isNotEmpty() || weekly != null)) {
        // EXP-909: THE overlay, identical ×4 — the run's account as the
        // header, its windows, the Context line, then only the OTHER accounts.
        val nowMs = rememberUsageClock()
        val runAccount = switchOptions.firstOrNull { it.current }
        val otherAccounts = switchOptions.filter { it != runAccount }
        // Whose limits the header names — read one block early, so the context
        // window above it knows whether anything follows it (EXP-1051).
        val headerCaption = runAccount?.caption
            ?: agentAccount?.let(AgentUsagePresentation::accountCaption)
        GlassSheet(title = "Usage", onDismiss = onDismiss) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    // EXP-698: 16dp — the group inset every other sheet uses.
                    .padding(horizontal = 16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                // ── #EXP-2370 (weekly-usage.json): the Exponential AI
                // account's week FIRST, above the context window.
                if (weekly != null) {
                    WeeklyUsageSection(weekly)
                    if (contextUsage != null || headerCaption != null || sheetUsage != null || otherAccounts.isNotEmpty()) {
                        GroupDivider()
                    }
                }
                // ── EXP-1051: where this run's context window actually GOES.
                // FIRST, above the machine's plan limits: the window is the
                // thing the person can act on (compact, start fresh), and the
                // layers say whether acting would even help. Folded to the bar
                // + headline; the legend is the tap.
                val contextWindow = ContextLayoutPresentation.contextWindowView(
                    contextUsage,
                    sessionContextLayout,
                )
                if (contextWindow != null) {
                    val fg = MaterialTheme.colorScheme.onSurface
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("session-context-window"),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { contextLayoutExpanded = !contextLayoutExpanded },
                        ) {
                            Text(
                                ContextLayoutPresentation.TITLE.uppercase(),
                                style = MaterialTheme.typography.labelSmall,
                                color = fg.copy(alpha = TextEmphasis.Tertiary),
                            )
                            Spacer(Modifier.weight(1f))
                            // The spend rides beside the numbers, where the
                            // old one-line Context block carried it.
                            AgentUsagePresentation.formatUsageCost(contextUsage)?.let { cost ->
                                Text(
                                    cost,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = fg.copy(alpha = TextEmphasis.Tertiary),
                                    maxLines = 1,
                                )
                                Spacer(Modifier.width(8.dp))
                            }
                            Text(
                                contextWindow.headline,
                                style = MaterialTheme.typography.bodyMedium,
                                color = fg,
                                maxLines = 1,
                            )
                            Spacer(Modifier.width(6.dp))
                            Icon(
                                if (contextLayoutExpanded) {
                                    ExpIcons.uiChevronDown
                                } else {
                                    ExpIcons.uiChevronRight
                                },
                                contentDescription = null,
                                modifier = Modifier.size(12.dp),
                                tint = fg.copy(alpha = TextEmphasis.Tertiary),
                            )
                        }
                        SegmentedTrack(
                            slices = contextWindow.bar.map { slice ->
                                contextToneColor(slice.tone, fg) to slice.percent
                            },
                            ticks = contextWindow.ticks,
                        )
                        if (contextLayoutExpanded) {
                            contextWindow.legend.forEach { row ->
                                Column(
                                    modifier = Modifier.fillMaxWidth(),
                                    verticalArrangement = Arrangement.spacedBy(2.dp),
                                ) {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        Box(
                                            modifier = Modifier
                                                .size(10.dp)
                                                .clip(RoundedCornerShape(3.dp))
                                                .background(contextToneColor(row.tone, fg)),
                                        )
                                        Spacer(Modifier.width(8.dp))
                                        Text(
                                            row.label,
                                            style = MaterialTheme.typography.bodySmall,
                                            color = fg.copy(alpha = TextEmphasis.Secondary),
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                            modifier = Modifier.weight(1f),
                                        )
                                        Text(
                                            // `≈` on every layer the device
                                            // guessed rather than counted.
                                            if (row.estimated) "≈${row.tokens}" else row.tokens,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = fg.copy(alpha = TextEmphasis.Tertiary),
                                            maxLines = 1,
                                        )
                                        Spacer(Modifier.width(10.dp))
                                        Text(
                                            row.percent,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = fg.copy(alpha = TextEmphasis.Secondary),
                                            maxLines = 1,
                                        )
                                    }
                                    // What the layer is made of, when the
                                    // device named it (`project`'s CLAUDE.md
                                    // list) — under the label, not beside it.
                                    row.detail?.let { detail ->
                                        Text(
                                            detail,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = fg.copy(alpha = TextEmphasis.Quaternary),
                                            maxLines = 2,
                                            overflow = TextOverflow.Ellipsis,
                                            modifier = Modifier.padding(start = 18.dp),
                                        )
                                    }
                                }
                            }
                        }
                    }
                    if (headerCaption != null || sheetUsage != null) GroupDivider()
                }
                // ── Header: whose limits these are. The brand mark says the
                // agent, the caption the login, and the trailing slot carries
                // the health badge when there is one — else the plan, which is
                // then the only place the plan string appears.
                if (headerCaption != null) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Icon(
                            agentIconPainter(workingAgent),
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                            tint = agentIconTint(workingAgent),
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(
                            headerCaption,
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurface,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                        val headerBadge = runAccount
                            ?.let { AgentHealthRules.badgeLabel(it.health) }
                        val headerPlan = runAccount?.plan
                            ?.takeIf { it != headerCaption }
                            ?: agentAccount?.plan?.takeIf { it != headerCaption }
                        when {
                            headerBadge != null -> Text(
                                headerBadge,
                                style = MaterialTheme.typography.labelSmall,
                                color = NeedsInputAmber,
                                maxLines = 1,
                            )
                            headerPlan != null -> Text(
                                headerPlan,
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurface.copy(
                                    alpha = TextEmphasis.Tertiary,
                                ),
                                maxLines = 1,
                            )
                        }
                    }
                }
                // ── The run's own windows. "Checking…" while its login has
                // reported none yet: a machine still working must not read as
                // a machine with nothing to say.
                if (sheetUsage != null && sheetUsage.windows.isNotEmpty()) {
                    UsageWindows(usage = sheetUsage)
                } else if (headerCaption != null) {
                    Text(
                        "Checking…",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    )
                }
                // EXP-1051: the old one-line "Context" block (title · numbers ·
                // cost + a single-fill meter) is GONE — the block at the top of
                // this sheet is the same reading, broken down.
                // ── EXP-849 phase 3 / EXP-909: the OTHER logins this machine
                // holds for the agent — the readout IS the switch control.
                // Claude only, idle only, owner only; a refused row keeps its
                // button and says why rather than hiding it mid-run.
                if (otherAccounts.isNotEmpty()) {
                    GroupDivider()
                    Text(
                        SessionAccountSwitch.SECTION_TITLE.uppercase(),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    )
                    otherAccounts.forEach { option ->
                        SessionAccountRow(
                            option = option,
                            refusal = accountSwitch.refusal(option, activity.turnState),
                            switching = switchingAccount == option.profileId,
                            nowMs = nowMs,
                            // EXP-849: `sessions.send({sessionId, account})`;
                            // the host resumes the same row on that login.
                            onSwitch = {
                                viewModel.switchAccount(option)
                                onDismiss()
                            },
                            // EXP-1051: a refused row no longer carries its
                            // reason as a permanent caption — tapping the
                            // disabled control says it, once.
                            onRefused = { toaster.error(it) },
                        )
                    }
                }
                Spacer(Modifier.height(8.dp))
            }
        }
    }
}

// ── Status captions (FEED-26; the host's title dot reads `sessionDotTone`) ──

/**
 * FEED-26: a live run whose feed has been silent this long stops reading as a
 * healthy "Live" — the caption counts the quiet minutes and the dot goes the
 * steady amber of "Needs your input". Byte-identical across the four clients.
 */
internal const val STALE_ACTIVITY_AFTER_MS = 10L * 60L * 1000L

/** FEED-26: how often the quiet clock ticks, so the minute count moves on its
 *  own without a feed event. */
private const val STALE_ACTIVITY_TICK_MS = 30_000L

/**
 * FEED-26: whole minutes of silence once a live run crosses
 * [STALE_ACTIVITY_AFTER_MS] — null while it still reads as healthy (and
 * whenever nothing has dated the feed yet). [lastActivityMs] is OUR
 * observation of the last feed change, never a wire `at` (they are optional).
 */
internal fun staleActivityMinutes(lastActivityMs: Long?, nowMs: Long): Int? {
    val quiet = nowMs - (lastActivityMs ?: return null)
    if (quiet < STALE_ACTIVITY_AFTER_MS) return null
    return (quiet / 60_000L).toInt()
}

/** `Live · macbook` / `Needs your input · macbook` / `No activity for 27 min ·
 *  macbook` / `Session ended` — the caption under the identity line (S-3: no
 *  Paused). */
internal fun sessionStatusLine(
    phase: AgentPhase,
    deviceLabel: String?,
    awaiting: Boolean,
    /** FEED-26: minutes of silence, already thresholded (see
     *  [staleActivityMinutes]); null = the run reads as healthy. Awaiting
     *  and compacting runs never get one. */
    staleMinutes: Int? = null,
): String {
    val label = deviceLabel?.takeIf { it.isNotBlank() }
    return when (phase) {
        AgentPhase.Live -> {
            val prefix = when {
                awaiting -> "Needs your input"
                staleMinutes != null -> "No activity for $staleMinutes min"
                else -> "Live"
            }
            if (label != null) "$prefix · $label" else prefix
        }
        AgentPhase.Connecting, AgentPhase.Starting, AgentPhase.Idle -> "Connecting…"
        is AgentPhase.Ended -> "Session ended"
        is AgentPhase.Closed -> if (phase.reconnecting) "Reconnecting…" else "Disconnected"
    }
}

// ── The feed ─────────────────────────────────────────────────────────────────

/** EXP-795 — the window anchor that means "the feed's first row, whatever it
 *  is": set when the reader asks for a page the feed does not hold yet, so a
 *  prepended page is inside the window the moment it lands. Below every real
 *  id (ids only ever count down at the front by a finite amount). */
private const val WINDOW_FROM_START = Long.MIN_VALUE

// ── EXP-787: the transcript's measure, rhythm and type steps ────────────────
//
// The ladder itself is `transcriptGap` in domain/AgentFeed.kt — ONE derivation,
// mirrored ×4. These are its Compose end: the dp per step, the reading measure
// a row is capped at, and the two type steps the transcript reads at. All five
// numbers come from the shared `DesignTokens.Transcript` group; none of them is
// spelled out at a call site.

/** The space a ladder step is worth. */
private val TranscriptGap.dp: Dp
    get() = when (this) {
        TranscriptGap.Turn -> DesignTokens.Transcript.GapTurn.dp
        TranscriptGap.Block -> DesignTokens.Transcript.GapBlock.dp
        TranscriptGap.Tool -> DesignTokens.Transcript.GapTool.dp
        TranscriptGap.Default -> DesignTokens.Transcript.GapDefault.dp
        TranscriptGap.None -> 0.dp
    }

/** The transcript's reading measure — prose stops widening here however wide
 *  the window gets (landscape, a tablet, an unfolded foldable), instead of
 *  running a paragraph across the whole screen. */
private val TranscriptMaxWidth = DesignTokens.Transcript.MaxWidth.dp

/**
 * One row of the transcript: the gap ABOVE it, and its content held to
 * [TranscriptMaxWidth] and centred in whatever width is left. The screen's own
 * horizontal inset is outside this — the cap only bounds how wide a row may
 * get, never how narrow.
 */
@Composable
private fun TranscriptRow(gap: TranscriptGap, content: @Composable () -> Unit) {
    TranscriptRow(gap.dp, content)
}

/** [TranscriptRow] with the gap in dp (#EXP-1736: two bubbles' group gap). */
@Composable
private fun TranscriptRow(gap: Dp, content: @Composable () -> Unit) {
    ReadingColumn(modifier = Modifier.padding(top = gap), content = content)
}

/**
 * EXP-927: the transcript's reading column, on its own — [TranscriptMaxWidth]
 * centred in whatever width is left, inside the face's own horizontal inset.
 * The conversation tabs and every strip block above the composer (task list,
 * background tasks, waits, queue) take it too, so on a tablet they sit in the
 * SAME column as the rows they describe instead of running the panel's width.
 * On a phone it is a no-op: nothing is wider than the measure anyway, and the
 * gutter is the face's.
 */
@Composable
private fun ReadingColumn(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Box(modifier = modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
        Box(modifier = Modifier.widthIn(max = TranscriptMaxWidth).fillMaxWidth()) { content() }
    }
}

/** Prose in the transcript — narration, a sent message, a card's markdown.
 *  DERIVED from the markdown body style, so the family, the colour and every
 *  other document affordance stay exactly as they are and only the measure
 *  changes: this is a wall of agent prose, not an issue description. */
internal val TranscriptBodyStyle: TextStyle = MdStyle.body.copy(
    fontSize = DesignTokens.Transcript.BodySize.sp,
    lineHeight = DesignTokens.Transcript.BodyLineHeight.sp,
)

/** Everything the transcript says ABOUT the run — tool rows, group captions,
 *  the permission headline, "Working…". One step down from prose. */
@Composable
private fun transcriptToolStyle(): TextStyle = MaterialTheme.typography.labelMedium.copy(
    fontSize = DesignTokens.Transcript.ToolSize.sp,
    lineHeight = DesignTokens.Transcript.ToolLineHeight.sp,
)

@Composable
private fun ActivityFeed(
    feed: List<AgentFeedItem>,
    live: Boolean,
    /** Hoisted to the screen (EXP-656): the reader's scroll anchor, whether
     *  the feed auto-follows its tail, and the focused subagent tab. They
     *  outlive this composable so no placeholder flip can reset them. */
    listState: LazyListState,
    follow: Boolean,
    onFollowChange: (Boolean) -> Unit,
    agentTab: String?,
    onAgentTabChange: (String?) -> Unit,
    /** EXP-783: whether the DEVICE still holds transcript below this feed's
     *  first row, and the ask that fetches it. */
    onCanLoadEarlier: () -> Boolean = { false },
    onLoadEarlier: () -> Unit = {},
    /** EXP-389: show the trailing "Working…" indicator — the session is live
     *  and nothing waits on the user. */
    working: Boolean,
    /** EXP-850 (S5): the working row's caption inputs — the turn's start (the
     *  clock AND the verb's seed), its output tokens so far, and the caption
     *  of the running workflow, which REPLACES the verb while one runs. */
    /** EXP-1501: + the tool call whose input is streaming, if any.
     *  EXP-1521: a provider, read inside the working row only. */
    turnCaption: () -> WorkingTurn = { WorkingTurn(null, null, null) },
    workflowCaption: String? = null,
    /** EXP-850 (S5): whose brand mark pulses beside that caption. */
    workingAgent: String? = null,
    /** EXP-850 (S3): the workflow cards, latest-wins per id. Each one is drawn
     *  IN PLACE OF the `tool` row carrying the same id, never as a second
     *  row; its own settle folds into the card. */
    workflows: List<WorkflowState> = emptyList(),
    answerEnabled: Boolean,
    answerStates: Map<String, AnswerState>,
    /** EXP-588: lock key → the locally picked answer summary. */
    answerLabels: Map<String, String>,
    /** (question, keys, text) — the option keys chosen on that card (a
     *  multi-select step sends all of them at once); `text` is the typed
     *  reply for a `freeText` option (EXP-513), else null. */
    onAnswer: (AgentFeedItem.Question, List<String>, String?) -> Unit,
    /** EXP-820: (plan, reject key, feedback) — the plan's reject row sent
     *  WITH text: the key answers the card, the text is the next message. */
    onPlanFollowUp: (AgentFeedItem.Question, String, String) -> Unit,
    /** EXP-724: this run's agent (null = the default one) — a steered message
     *  whose first token is one of ITS catalog commands renders as a command
     *  pill instead of prose. */
    agent: String? = null,
    /** #EXP-1782: the bottom band's height. The host already ends this list
     *  at the band's top edge (nothing scrolls under it); a change re-pins a
     *  follower to the newest row. */
    bottomInset: Dp = 0.dp,
    /** EXP-1162: the header band the list's head scrolls under. */
    topInset: Dp = 0.dp,
    /** EXP-1162: the feed's leading row (an ended run's byline). */
    header: @Composable () -> Unit = {},
    /** THE ask dock (ask-dock.json): the card row waiting on the viewer,
     *  drawn in the composer's slot instead of here; null = none. */
    docked: AgentFeedRow? = null,
    /** EXP-1398: the session's own cards, where each draws ([renderCard]). */
    sessionCards: SessionCardSlots = SessionCardSlots.None,
    renderCard: @Composable (SessionTree.SessionChatRow) -> Unit = {},
    /** #NEW-146: the posted elicitation cards a question frame draws as
     *  ([renderCard]) instead of its bare options. */
    elicitationCards: ElicitationFeedCards = ElicitationFeedCards.None,
    /** #EXP-1736: who sent each row (null = no grouping: every row full). */
    senders: FeedSenders? = null,
    /** #FEED-237: the viewer's own pending bubbles at the very bottom
     *  (#EXP-1990: after the teammates' pending ones, which name their author). */
    ownTail: List<com.exponential.app.domain.MessageDelivery.Bubble> = emptyList(),
    onOwnAction: (com.exponential.app.domain.MessageDelivery.Bubble, com.exponential.app.domain.MessageDelivery.Action) -> Unit = { _, _ -> },
    /** #EXP-1943: the tree's call sessions (their reports draw as their cards). */
    calls: FeedCalls = FeedCalls.None,
) {
    // A card with a wire id stays answerable until it resolves; an id-less one
    // (a pre-EXP-249 desktop) is read-only (EXP-672).
    val activeQuestionIds = remember(feed) { activeQuestionIds(feed) }
    // Subagent groups, askId steppers and consecutive tool runs are all
    // render-time projections only — the flat feed stays the state.
    // EXP-783: the transcript keeps the WHOLE run, and this screen paints a
    // WINDOW over it. `windowFrom` is the id of the oldest rendered row — null
    // means the newest FEED_WINDOW rows, WINDOW_FROM_START the feed's own
    // first row whatever it is. An id rather than an index, so a byte-budget
    // eviction or a replay swap cannot slide the window under the reader.
    var windowFrom by remember { mutableStateOf<Long?>(null) }
    val windowStart = remember(feed, windowFrom) {
        val tail = maxOf(0, feed.size - FEED_WINDOW)
        val from = windowFrom ?: return@remember tail
        val at = feed.indexOfFirst { it.id >= from }
        minOf(if (at == -1) tail else at, tail)
    }
    // EXP-850 (S3): a `Workflow` tool row never collapses into a tool group —
    // it IS the card.
    val workflowIds = remember(workflows) { workflows.mapTo(mutableSetOf()) { it.id } }
    // EXP-895: the ONE row the transcript keeps EXPANDED — the last feed item
    // while it is an unsettled tool call, and only in a LIVE run (an ended run's
    // trailing unsettled row is history, not a tail). The rule is shared ×4.
    val liveRowId = remember(feed, live) { if (live) liveToolRowId(feed) else null }
    // #EDE-130 (find-in-chat.json): find in chat over the WHOLE loaded feed
    // plus the store's and the device's older hits (the chat's root only).
    val findSynced = LocalTranscriptFindSynced.current
    val transcriptFind = rememberTranscriptFind(
        find = com.exponential.app.ui.chat.LocalFindInChat.current,
        host = LocalTranscriptFindHost.current,
        feed = feed,
        workflowIds = workflowIds,
        liveRowId = liveRowId,
        agent = agent,
        canLoadEarlier = onCanLoadEarlier(),
        // #EXP-1975: the own tail drawn after the rows is loaded rows too.
        ownBubbles = ownTail,
        synced = findSynced?.synced,
    )
    val shownRows = remember(feed, windowStart, workflowIds, docked) {
        // #EXP-1772: a hidden marker (a system input the agent answered with
        // no reply) and a blank agent turn are no rows at all.
        dropHiddenFeedRows(
            splitWorkflowToolRows(groupFeedRows(feed, windowStart, workflowIds), workflowIds)
                .filterNot { docked != null && isSameAskRow(it, docked) },
            workflowIds,
        )
    }
    // #EXP-1943 (session-card.json THE LIVE CHAT): a call's FIRST report
    // relay = its call card, every later one of the same call nothing.
    val callFeed = remember(feed, calls) { feedCallFold(feed, calls.ids) }
    val rows = if (callFeed.hidden.isEmpty()) {
        shownRows.rows
    } else {
        shownRows.rows.filterNot { it is AgentFeedRow.Single && it.item.id in callFeed.hidden }
    }
    // The call cards' clock: ticks every second while a call runs.
    val callsRunning = calls.sessions.any { SessionTree.callRunning(it) }
    val callNow = androidx.compose.runtime.produceState(SessionTree.nowIso(), callsRunning) {
        value = SessionTree.nowIso()
        while (callsRunning) {
            delay(1_000)
            value = SessionTree.nowIso()
        }
    }
    val callCard: @Composable (String) -> Unit = { callId ->
        calls.sessions.firstOrNull { it.id == callId }?.let { call ->
            com.exponential.app.ui.chat.SessionCard(
                SessionTree.callCard(call, callFeed.summaries[callId], callNow.value),
                onClick = calls.onOpen?.let { open -> { open(callId) } },
                chevron = calls.onOpen != null,
            )
        }
    }
    // #EXP-1736 (transcript-grouping.json): the main stream's senders and
    // groups; the EXP-787 ladder keeps the gaps except between two bubbles.
    // ONE origin rule (data first): the feed's first prompt is the origin's
    // while the window holds the feed's start (nothing earlier on the device).
    val fromStart = windowStart == 0 && !onCanLoadEarlier()
    val feedLayouts = remember(rows, sessionCards, senders, agent, fromStart, workflowIds, callFeed, shownRows) {
        if (senders == null) {
            emptyMap()
        } else {
            feedTranscriptLayout(
                rows, sessionCards, senders, agent, fromStart = fromStart, workflowIds = workflowIds,
                callRows = callFeed.first.keys,
                checkInRows = shownRows.checkIns.keys,
            )
        }
    }
    // Cards whose tool row this window does not hold (see the tail items).
    val orphanWorkflows = remember(rows, workflows) {
        val shown = rows.flatMapTo(mutableSetOf()) { row ->
            when (row) {
                is AgentFeedRow.Single -> listOfNotNull((row.item as? AgentFeedItem.Tool)?.callId)
                is AgentFeedRow.ToolRun -> row.items.mapNotNull { it.callId }
                else -> emptyList()
            }
        }
        workflows.filter { it.id !in shown }
    }
    val canLoadEarlier = windowStart > 0 || onCanLoadEarlier()
    // THE Load earlier action (chats.json WINDOW): grow the window by a step,
    // and past the feed's own first row ask the device for an older page.
    val loadEarlierMessages = LocalLoadEarlierMessages.current
    val loadEarlier: () -> Unit = {
        loadEarlierMessages?.invoke()
        if (windowStart > 0) {
            windowFrom = feed[maxOf(0, windowStart - FEED_WINDOW_STEP)].id
        } else {
            // Past the feed's own first row: pin the window to the FRONT
            // before asking, so the page the device sends is inside it the
            // moment it lands (EXP-795).
            windowFrom = WINDOW_FROM_START
            onLoadEarlier()
        }
    }
    // EXP-356: conversation tabs — null is the main agent; a subagent id
    // focuses that agent's stream. Falls back to Main whenever the id
    // vanishes from the feed (an activity_reset replay). EXP-387: the strip
    // only shows the still-running subagents (plus the focused tab).
    val agents = remember(feed) { collectSubagents(feed) }
    val visibleTabs = remember(agents, agentTab) { visibleSubagentTabs(agents, agentTab) }
    val focused = visibleTabs.firstOrNull { it.subagentId == agentTab }
    // waiting-cards.json DEEP LINKS: THE pending jump into a card (a Needs you
    // row, a waiting chip, `?card=`), driven frame by frame: one older page
    // at a time until the card is loaded, its layout, the centre, the ring.
    // The main stream only: feed-header · load-earlier · the head cards · the
    // rows, each row carrying the cards its calls posted.
    val chatMessagesMore = LocalChatMessagesMore.current
    val deepLink = rememberDeepLink(
        listState = listState,
        request = LocalCardScrollRequest.current,
        indexOf = { id ->
            if (focused != null) {
                null
            } else {
                val lead = if (canLoadEarlier) 1 else 0
                val head = sessionCards.head.indexOfFirst { it.id == id }
                if (head >= 0) {
                    lead + head
                } else {
                    val at = rows.indexOfFirst { row -> sessionCards.after(row).any { it.id == id } }
                    val tail = sessionCards.tail.indexOfFirst { it.id == id }
                    when {
                        at >= 0 -> lead + sessionCards.head.size + at
                        // #EXP-2087: an open card after the last row.
                        tail >= 0 -> lead + sessionCards.head.size + rows.size + orphanWorkflows.size + tail
                        else -> null
                    }
                }
            }
        },
        more = { canLoadEarlier || chatMessagesMore },
        loadedMark = { listOf(feed.size, windowStart, rows.size, sessionCards.head.size, sessionCards.tail.size).hashCode() },
        page = loadEarlier,
        onTake = {
            onFollowChange(false)
            if (agentTab != null) onAgentTabChange(null)
        },
    )
    // #EDE-130: find in chat's landing = THE deep-link scroll path: page
    // older until the stop's row is loaded, centre it, ring it (an output
    // or an older stop).
    // #EXP-1975: the own tail's stops land on its item (the list's last but
    // the host's footer).
    val ownFindKeys = remember(ownTail) { ownTail.mapTo(HashSet(), ::ownBubbleFindKey) }
    val hasFeedFooter = LocalFeedFooter.current != null
    // #EXP-2051: the own tail is ONE list item holding every own bubble, so a
    // stop on one of them lands on THAT bubble (its place inside the item),
    // never the item's centre (75 own bubbles centred on their middle: every
    // stop "landed" on the same stretch).
    val ownTailItem = remember { arrayOfNulls<androidx.compose.ui.layout.LayoutCoordinates>(1) }
    val ownBubbleCoords = remember { HashMap<String, androidx.compose.ui.layout.LayoutCoordinates>() }
    val findTarget: (String) -> FindListTarget? = { key ->
        if (focused != null) {
            null
        } else {
            val total = listState.layoutInfo.totalItemsCount
            findListTarget(
                key, rows, transcriptFind.keys,
                lead = (if (canLoadEarlier) 1 else 0) + sessionCards.head.size,
                ownKeys = ownFindKeys,
                ownTailIndex = (total - 1 - (if (hasFeedFooter) 1 else 0)).takeIf { total > 0 },
            )
        }
    }
    val findLink = rememberDeepLink(
        listState = listState,
        request = transcriptFind.request,
        indexOf = { key -> findTarget(key)?.index },
        itemKeyOf = { key -> findTarget(key)?.itemKey },
        innerOf = { key -> findTarget(key)?.inner == true },
        spanOf = { key ->
            val item = ownTailItem[0]?.takeIf { it.isAttached }
            val bubble = ownBubbleCoords[key]?.takeIf { it.isAttached }
            if (item == null || bubble == null) {
                null
            } else {
                val top = item.localPositionOf(bubble, androidx.compose.ui.geometry.Offset.Zero).y.toInt()
                ItemSpan(top, bubble.size.height)
            }
        },
        // #EXP-1998: an older synced MESSAGE stop pages in by widening the
        // tail to it (loading older messages first); one the tail draws
        // outside the painted window grows the window.
        more = {
            val id = findSynced?.let { findMessageId(transcriptFind.request?.id) }
            when {
                id == null -> canLoadEarlier
                id in findSynced.shown -> windowStart > 0
                else -> findSynced.canPage(id)
            }
        },
        loadedMark = { listOf(feed.size, windowStart, rows.size, sessionCards.head.size, findSynced?.mark).hashCode() },
        page = {
            val id = findSynced?.let { findMessageId(transcriptFind.request?.id) }
            when {
                id == null -> loadEarlier()
                id in findSynced.shown -> windowFrom = feed[maxOf(0, windowStart - FEED_WINDOW_STEP)].id
                else -> findSynced.page(id)
            }
        },
        onTake = {
            onFollowChange(false)
            if (agentTab != null) onAgentTabChange(null)
        },
        reportSettled = false,
    )
    val findRing = findLink.ringing?.takeIf { transcriptFind.ring }
    // While a link is pending the transcript never follows its newest row.
    val following = follow && !deepLink.pending && !findLink.pending
    val followState = rememberUpdatedState(following)
    val linkPending = rememberUpdatedState(deepLink.pending || findLink.pending)
    // While the reader follows the tail the window may SLIDE with the stream
    // (invisible, and it keeps the projection bounded). The moment they scroll
    // up it stays pinned: rows vanishing above a reader is exactly the jump
    // this change exists to avoid.
    LaunchedEffect(following) { if (following) windowFrom = null }
    // THE ring: the card the link settled on wears the highlight.
    val ringing = deepLink.ringing
    val ringCard: @Composable (SessionTree.SessionChatRow) -> Unit = remember(ringing, renderCard) {
        { card -> CompositionLocalProvider(LocalCardHighlight provides ringing) { renderCard(card) } }
    }
    // A HOLDING lock counts as answered for stepper advance — a Sending lock
    // advances the stepper the moment the tap goes out (claude-TUI-snappy; web
    // parity). A Failed lock (5s no-ack timeout, EXP-334) does NOT: its step
    // re-surfaces with a retry hint.
    val answered = remember(answerStates) {
        answerStates.filterValues { it.locksCard() }.keys
    }
    // EXP-1175: the card inputs, shared with the chat's pending cards.
    // EXP-1521: one instance per input change, so the card rows can skip.
    // #NEW-146: read through a state, so a fresh card lambda never re-keys the cards.
    val elicitationRender = rememberUpdatedState(ringCard)
    val cards = remember(answered, activeQuestionIds, answerEnabled, answerStates, answerLabels, onAnswer, onPlanFollowUp, elicitationCards) {
        AnswerCards(
            answered = answered,
            activeQuestionIds = activeQuestionIds,
            answerEnabled = answerEnabled,
            answerStates = answerStates,
            answerLabels = answerLabels,
            onAnswer = onAnswer,
            onPlanFollowUp = onPlanFollowUp,
            elicitationCards = elicitationCards,
            renderCard = { card -> elicitationRender.value(card) },
        )
    }

    // steer-enet.json REPLAY TAIL: a reader who scrolls within one viewport
    // of the transcript's top pages older events in, the same action as the
    // button (no new UI). Re-armed whenever the window or the feed's first
    // row moves, so a reader still near the top keeps paging.
    val loadEarlierState = rememberUpdatedState(loadEarlier)
    val firstFeedId = feed.firstOrNull()?.id
    LaunchedEffect(listState, windowStart, firstFeedId, canLoadEarlier, focused == null) {
        if (!canLoadEarlier || focused != null) return@LaunchedEffect
        snapshotFlow {
            val info = listState.layoutInfo
            nearTranscriptTop(
                firstVisibleIndex = listState.firstVisibleItemIndex,
                visibleCount = info.visibleItemsInfo.size,
                // Only a reader who LEFT the bottom (a drag up): a short,
                // pinned transcript never pages by itself.
                scrolledUp = !followState.value && listState.canScrollForward,
            )
        }.distinctUntilChanged().collect { near ->
            // A pending deep link pages ONE page at a time itself.
            if (near && !linkPending.value) loadEarlierState.value()
        }
    }

    // Only user drags flip follow-mode; programmatic scrolls keep it.
    // EXP-529 batch: "at the bottom" carries slack — the pixel-exact
    // canScrollForward check dropped follow-mode (and surfaced the "Jump to
    // bottom" chip) while the list sat a few px shy of the true bottom, which
    // visually IS the bottom. Near-bottom counts as bottom, so the chip only
    // appears after a real scroll-up and hides again within the same slack.
    // #EXP-1383: the chats' slack (chats.json `transcript.followSlack`), so
    // the run view and a chat show THE jump button at the same scroll.
    val followSlackPx = with(LocalDensity.current) { Chats.Transcript.FOLLOW_SLACK.dp.toPx() }
    val jumpScope = rememberCoroutineScope()
    // EXP-1521: leaving the bottom drops follow at once, but reaching it only
    // re-arms follow once the scroll SETTLES: re-arming mid-drag fired the
    // re-pin below while the finger was still down and yanked the list.
    LaunchedEffect(listState, followSlackPx) {
        var wasScrolling = false
        snapshotFlow { listState.isScrollInProgress to listState.isNearBottom(followSlackPx) }
            .distinctUntilChanged()
            .collect { (scrolling, nearBottom) ->
                // A deep link's own scrolls never re-arm follow.
                if (linkPending.value) {
                    wasScrolling = scrolling
                    return@collect
                }
                if (scrolling && !nearBottom) onFollowChange(false)
                if (!scrolling && wasScrolling) onFollowChange(nearBottom)
                wasScrolling = scrolling
            }
    }
    // Keyed on feed.size (not rows.size) — a growing trailing tool run adds
    // feed items without adding rows. scrollToItem alone lands on the last
    // item's TOP, which for a long message is nowhere near the end — the
    // scrollBy finishes the scroll to the true bottom (EXP-197). agentTab is a
    // key too: switching conversations re-pins to the newest event (EXP-356),
    // and `working` re-pins when the EXP-389 footer appears/disappears.
    LaunchedEffect(feed.size, following, agentTab, working, orphanWorkflows.size, ownTail.size) {
        val visible = if (focused != null) {
            focused.items.size + 1
        } else {
            rows.size + orphanWorkflows.size + sessionCards.tail.size + (if (working) 1 else 0) +
                (if (ownTail.isNotEmpty()) 1 else 0)
        }
        if (following && visible > 0) {
            listState.scrollToItem(visible - 1)
            listState.scrollBy(1_000_000f)
        }
    }

    val feedFooter = LocalFeedFooter.current
    // #PERF-9: the FIRST layout of a following feed starts at its newest row.
    // Started at index 0 it composed and measured the window's oldest rows
    // (never on screen) before the re-pin above moved to the end; requested
    // here, in composition, the first measure already lands on the end.
    val firstPin = remember(listState) { booleanArrayOf(false) }
    if (!firstPin[0] && following && focused == null && rows.isNotEmpty()) {
        firstPin[0] = true
        if (listState.firstVisibleItemIndex == 0 && listState.firstVisibleItemScrollOffset == 0) {
            val count = (if (canLoadEarlier) 1 else 0) + sessionCards.head.size + rows.size +
                orphanWorkflows.size + sessionCards.tail.size + (if (working) 1 else 0) +
                (if (ownTail.isNotEmpty()) 1 else 0) +
                (if (feedFooter != null) 1 else 0)
            listState.requestScrollToItem(count - 1, Int.MAX_VALUE / 2)
        }
    }
    // EXP-1162: the bottom band grew or shrank (a banner, the queue, the
    // keyboard's composer), so the list did — a follower stays on the true end.
    LaunchedEffect(bottomInset) {
        if (following) listState.scrollBy(1_000_000f)
    }
    // EXP-1316: a follower sits on the TRUE end whatever moved it off: the
    // newest row growing after its first layout (a card's markdown, a late
    // option row) or the pinned band (the Tasks panel, the composer)
    // changing height. Whenever the list could still scroll forward while
    // following and nobody drags, it re-pins, so the newest row always
    // clears what is pinned at the bottom.
    LaunchedEffect(listState) {
        snapshotFlow {
            followState.value && !listState.isScrollInProgress && listState.canScrollForward
        }.collect { behind -> if (behind) listState.scrollBy(1_000_000f) }
    }

    // Only composed once real activity has arrived (the placeholder states are
    // siblings). EXP-1175: the `agent-feed` tag moved to the Run face body.
    Column(modifier = Modifier.fillMaxSize()) {
        // N-11: no status row; the subagent tabs stay put above the list
        // (under the header band, not beneath it); the list starts below.
        Spacer(Modifier.height(topInset))
        // S-3: who started the session stays pinned over the transcript (web
        // `InPlaceSession`'s header, desktop's), it never scrolls away.
        header()
        if (visibleTabs.isNotEmpty()) {
            AgentTabStrip(
                agents = visibleTabs,
                selected = focused?.subagentId,
                onSelect = { id ->
                    onAgentTabChange(id)
                    onFollowChange(true)
                },
            )
        }
        Box(modifier = Modifier.fillMaxWidth().weight(1f)) {
        CompositionLocalProvider(
            LocalFindPaint provides transcriptFind.paint,
            LocalFindOpenGroups provides transcriptFind.openGroups,
        ) {
        LazyColumn(
            state = listState,
            modifier = Modifier.fillMaxSize().detailHazeSource(),
            // Bottom-anchored: a short feed sits above the input bar, not at
            // the top of the screen.
            verticalArrangement = Arrangement.Bottom,
            contentPadding = PaddingValues(
                top = 8.dp,
                bottom = 8.dp,
            ),
        ) {
            if (focused != null) {
                // EXP-356: the focused subagent's conversation — its
                // delegation summary, then (EXP-773) its prose, the turns
                // addressed to it and its tool calls, in publish order.
                item(key = "agent-summary") {
                    TranscriptRow(TranscriptGap.None) {
                        SubagentWorkCard(run = focused, onOpen = null)
                    }
                }
                if (focused.items.isEmpty()) {
                    item(key = "agent-empty") {
                        EmptyState(EmptyStateCopy.transcript)
                    }
                } else {
                    val laneRows = subagentLaneRows(focused, workflowIds)
                    // #EXP-1736: the same grouping as the main stream, the
                    // subagent as the chat's own sender.
                    val laneLayouts = laneTranscriptLayout(laneRows, focused)
                    itemsIndexed(
                        laneRows,
                        key = { _, laneRow -> laneRow.id },
                        contentType = { _, laneRow -> laneRow.contentType },
                    ) { index, _ ->
                        SubagentLaneItem(laneRows, index, laneLayouts, focused, liveRowId = liveRowId, live = live, working = working)
                    }
                }
            } else {
            if (canLoadEarlier) {
                item(key = "load-earlier") {
                    // THE Load earlier ×4 (chats.json WINDOW), shared with the chats.
                    TranscriptLoadEarlierButton(onClick = loadEarlier)
                }
            }
            // EXP-1398: the session cards whose call is not in the feed.
            items(sessionCards.head, key = { "session-card-${it.id}" }, contentType = { "session-card" }) { card ->
                SessionCardRow(card, ringCard)
            }
            // EXP-787: the row's space comes from the row BEFORE it — the one
            // gap ladder, shared with web, iOS and the desktop. Keys stay the
            // row ids: the follow/scroll logic is anchored on them.
            // EXP-1521: a contentType per row kind, so a scrolled-off slot is
            // reused by a row of the same shape instead of rebuilt.
            itemsIndexed(rows, key = { _, row -> row.id }, contentType = { _, row -> row.contentType }) { index, row ->
                val feedLayout = feedLayouts[row.id]
                val layout = feedLayout?.layout
                // #EDE-130: an output or an older stop rings its row.
                Column(modifier = Modifier.findRing(findRing != null && findRowHolds(row, findRing, transcriptFind.keys))) {
                TranscriptRow(
                    if (feedLayout?.groupGap == true) {
                        layout?.gap?.dp ?: 0.dp
                    } else {
                        transcriptGap(rows.getOrNull(index - 1)?.rowClass, row.rowClass).dp
                    },
                ) {
                    TranscriptBubbleRow(
                        layout = layout?.copy(gap = 0),
                        avatar = { layout?.sender?.let { SenderAvatar(it, user = senders?.memberOf(it)) } },
                    ) {
                    when (row) {
                        is AgentFeedRow.ToolRun -> ToolGroupRow(
                            items = row.items,
                            liveTail = liveRowId != null && row.items.last().id == liveRowId,
                        )
                        // EXP-916: a run of edits is ONE card, one row per
                        // path, the live one open with its patch inline.
                        is AgentFeedRow.Edits -> EditedFilesCard(
                            items = row.items,
                            liveItemId = liveRowId,
                        )
                        // EXP-948: a run of consecutive calls to ONE of our own
                        // MCP tools is ONE captioned row ("Read 3 issues") —
                        // our tools never hide inside "N other tools".
                        is AgentFeedRow.ExpRun -> ExpToolGroupRow(items = row.items)
                        // EXP-1324: a subagent is its Trace line (the duration
                        // as the outline badge); its rows are its own tab's,
                        // which the line opens.
                        is AgentFeedRow.SubagentRun -> SubagentLineRow(
                            run = row,
                            live = live,
                            onOpen = {
                                onAgentTabChange(row.subagentId)
                                onFollowChange(true)
                            },
                        )
                        is AgentFeedRow.QuestionStepper -> AnswerCardRow(row, cards)
                        is AgentFeedRow.Single -> when (val item = row.item) {
                            // #VAPP-258: the live tail is the reply being written.
                            is AgentFeedItem.Narration -> if (!TranscriptGrouping.isBlankText(item.text)) {
                                // #EXP-2067: a row is FINAL once another row
                                // follows it or its turn has ended.
                                val streaming = working && index == rows.lastIndex
                                ExpressNarration(item, final = !streaming, author = layout.authorLine(), tail = layout.hasTail()) { text, last ->
                                    // #EXP-1888: the whole reply, never folded.
                                    MarkdownView(
                                        text,
                                        softBreaksAsNewlines = true,
                                        streaming = streaming && last,
                                        // #EDE-130: find in chat's marks.
                                        highlight = LocalFindPaint.current?.highlightOf(item.id),
                                    )
                                }
                            } else {
                                Unit
                            }
                            is AgentFeedItem.ApiError -> ApiErrorRow(item.message, item.errorType)
                            // EXP-850 (S3): the `Workflow` call renders as its
                            // card — name, phases, agents, summary — and never
                            // as a tool row beside it.
                            is AgentFeedItem.Tool ->
                                when (val workflow = workflows.firstOrNull { it.id == item.callId }) {
                                    // EXP-916: such a call may still CARRY a
                                    // patch (an edit tagged with a workflow).
                                    // The card is the only place a patch
                                    // renders now, so a one-member card draws
                                    // it rather than a row that drops it.
                                    null -> if (!item.diff.isNullOrEmpty()) {
                                        EditedFilesCard(
                                            items = listOf(item),
                                            liveItemId = liveRowId,
                                        )
                                    } else {
                                        ToolRow(item, live = item.id == liveRowId)
                                    }
                                    else -> WorkflowWorkCard(
                                        workflow = workflow,
                                        duplicates = workflowDuplicates(feed, workflow.id),
                                        onOpenAgent = { id ->
                                            onAgentTabChange(id)
                                            onFollowChange(true)
                                        },
                                    )
                                }
                            // EXP-856: a second copy of a live agent, inline —
                            // a workflow's own duplicates render under its card.
                            is AgentFeedItem.DuplicateAgent -> DuplicateAgentRow(item)
                            is AgentFeedItem.UserMessage -> {
                                // Session 58cb32df (chats.json): a person's
                                // `/new` or `/compact` line is the centred
                                // divider pill, never a bubble.
                                val divider = Chats.commandDivider(item.text)
                                // EXP-724: a steered catalog command reads as one.
                                val command =
                                    SlashCommands.commandFor(item.text, agent)
                                val time = item.at?.let(::feedClock)
                                // #EXP-1772: a system input = THE inline marker.
                                val input = TranscriptGrouping.feedInput(item.text)
                                // #EXP-1873 + #FEED-317: a quiet tick (or a
                                // run of them) = ONE tool-group line.
                                val checkIns = shownRows.checkIns[row.id]
                                val callId = callFeed.first[item.id]
                                // #EXP-2067: a press's input = its body's bubble, else THE marker.
                                // #EXP-2075: a teammate's press (the synced tail) is member-worded.
                                val memberLine = TranscriptGrouping.memberInputOf(item.text)
                                val action = com.exponential.app.domain.ChatExpress.parseActionInput(memberLine?.body ?: item.text)
                                val presser = memberLine?.takeIf { action != null && it.userId != senders?.viewerId }
                                when {
                                    // #EXP-1943: a call's report relay = THE call card.
                                    callId != null -> callCard(callId)
                                    action != null && action.body.isBlank() ->
                                        FeedMarkerRow(
                                            com.exponential.app.domain.ChatExpress.actionMarker(
                                                action.card.name,
                                                presser?.let { senders?.members?.get(it.userId)?.name?.takeIf(String::isNotBlank) ?: it.name },
                                            ),
                                            testTag = "express-action-marker",
                                        )
                                    action != null && presser != null && layout?.side == TranscriptGrouping.Side.Other -> MessageBubble(
                                        own = false,
                                        time = time,
                                        author = layout.authorLine(),
                                        tail = layout.hasTail(),
                                    ) { UserMessageBody(action.body, LocalFindPaint.current?.highlightOf(item.id)) }
                                    action != null -> MessageBubble(
                                        own = true,
                                        time = time,
                                        status = com.exponential.app.domain.MessageDelivery.State.Read,
                                        tail = layout.hasTail(),
                                    ) { UserMessageBody(action.body, LocalFindPaint.current?.highlightOf(item.id)) }
                                    checkIns != null -> com.exponential.app.ui.chat.ScheduleTicksRow(
                                        ticks = checkIns.map { at -> at?.let(::feedClock) },
                                    )
                                    divider != null -> TranscriptDivider(divider, time)
                                    command != null -> CommandRow(command, item.text)
                                    input is TranscriptGrouping.FeedInput.Marker -> FeedMarkerRow(input.label)
                                    // #EXP-1990 (MEMBER INPUTS): a teammate's
                                    // line in a team agent's group chat: THE
                                    // bubble left under their avatar and name,
                                    // holding the body alone.
                                    layout?.side == TranscriptGrouping.Side.Other &&
                                        layout.sender?.kind == TranscriptGrouping.SenderKind.Member &&
                                        input is TranscriptGrouping.FeedInput.Member -> MessageBubble(
                                        own = false,
                                        time = time,
                                        author = layout.authorLine(),
                                        tail = layout.hasTail(),
                                    ) { UserMessageBody(input.body, LocalFindPaint.current?.highlightOf(item.id)) }
                                    layout?.side == TranscriptGrouping.Side.Other -> {
                                        // #EXP-1736: a parent's / child's message
                                        // = that session's bubble (its body);
                                        // #EXP-1772: a relay, its name above,
                                        // only the name opens it; #FEED-238:
                                        // it folds like every bubble.
                                        val link = layout?.sender?.link
                                        val open = senders?.onOpen
                                        val relay = (input as? TranscriptGrouping.FeedInput.Relay)
                                            ?.takeIf { it.sessionId == link }
                                        RelayBubble(
                                            author = layout.authorLine(),
                                            time = time,
                                            onOpen = if (link != null && open != null) ({ open(link) }) else null,
                                            tail = layout.hasTail(),
                                        ) { UserMessageBody(relay?.body ?: item.text, LocalFindPaint.current?.highlightOf(item.id)) }
                                    }
                                    // #FEED-237: the live echo of the person's
                                    // turn = processed into the session (two checks).
                                    else -> MessageBubble(
                                        own = true,
                                        time = time,
                                        status = com.exponential.app.domain.MessageDelivery.State.Read,
                                        tail = layout.hasTail(),
                                    ) {
                                        // #EXP-1990: the viewer's own member input = its body.
                                        UserMessageBody(
                                            (input as? TranscriptGrouping.FeedInput.Member)?.body ?: item.text,
                                            LocalFindPaint.current?.highlightOf(item.id),
                                        )
                                    }
                                }
                            }
                            is AgentFeedItem.Compaction -> CompactionMarkerRow()
                            // EXP-1324: the reasoning line; open only while
                            // the run lives.
                            is AgentFeedItem.Thought -> ThoughtRow(item, running = live && !item.ended)
                            is AgentFeedItem.Permission -> PermissionRow(
                                tool = item.tool,
                                detail = item.detail,
                                // The reply-to-continue hint only while the prompt
                                // is plausibly still up: live session, trailing row.
                                showHint = live && row.id == rows.last().id,
                            )
                            // Unreachable in practice — groupFeedRows folds every
                            // subagent marker into a SubagentRun — kept for `when`
                            // exhaustiveness.
                            is AgentFeedItem.Subagent -> SubagentLineRow(
                                live = live,
                                run = AgentFeedRow.SubagentRun(
                                    id = item.id,
                                    subagentId = item.subagentId,
                                    agentType = item.agentType,
                                    completed = item.completed,
                                    detail = item.detail,
                                    title = item.title,
                                    items = emptyList(),
                                ),
                                onOpen = {},
                            )
                            is AgentFeedItem.Question -> AnswerCardRow(row, cards)
                        }
                    }
                    }
                }
                // EXP-1398: the session cards the row's calls posted.
                for (card in sessionCards.after(row)) SessionCardRow(card, ringCard)
                }
            }
            // EXP-850 (S3): a card whose `Workflow` tool row is not in the
            // rendered window (evicted, or below it) still has to be seen —
            // it lands at the tail as a row of its own rather than taking its
            // agents and its warnings down with it.
            if (orphanWorkflows.isNotEmpty()) {
                items(orphanWorkflows, key = { "workflow-${it.id}" }, contentType = { "workflow" }) { workflow ->
                    TranscriptRow(TranscriptGap.Tool) {
                        WorkflowWorkCard(
                            workflow = workflow,
                            duplicates = workflowDuplicates(feed, workflow.id),
                            onOpenAgent = { id ->
                                onAgentTabChange(id)
                                onFollowChange(true)
                            },
                        )
                    }
                }
            }
            // #EXP-2087 (ask-dock.json `tail`): an open card with no call
            // in the feed draws after the last row, never above the first.
            items(sessionCards.tail, key = { "session-card-${it.id}" }, contentType = { "session-card" }) { card ->
                SessionCardRow(card, ringCard)
            }
            // #EXP-1943: a RUNNING call with no report in the loaded feed
            // draws its card after the feed's last row.
            val pendingCalls = calls.sessions.filter { SessionTree.callRunning(it) && it.id !in callFeed.reported }
            if (pendingCalls.isNotEmpty()) {
                items(pendingCalls, key = { "call-card-${it.id}" }, contentType = { "session-card" }) { call ->
                    TranscriptRow(TranscriptGap.Block) { callCard(call.id) }
                }
            }
            // EXP-389: the agent-is-busy footer under the newest event (iOS
            // parity) — main conversation only, subagent chips carry their
            // own spinner.
            if (working) {
                item(key = "working-indicator") {
                    TranscriptRow(
                        transcriptGap(rows.lastOrNull()?.rowClass, AgentRowClass.Tool),
                    ) {
                        val turn = turnCaption()
                        // #EXP-1736: the agent's work sits in its bubble column.
                        WorkingIndicatorRow(
                            modifier = if (senders != null) {
                                Modifier.padding(start = (TranscriptGrouping.Layout.AVATAR + TranscriptGrouping.Layout.AVATAR_GAP).dp)
                            } else {
                                Modifier
                            },
                            startedAt = turn.startedAt,
                            tokens = turn.tokens,
                            writing = turn.writing,
                            workflowCaption = workflowCaption,
                            agent = workingAgent,
                        )
                    }
                }
            }
            // #FEED-237 (message-delivery.json ORDER): the viewer's own rows
            // the device has not consumed, then the outbox entries.
            if (ownTail.isNotEmpty()) {
                item(key = OWN_TAIL_ITEM_KEY, contentType = "own-tail") {
                    // #EXP-2051: each bubble's place inside the item (find
                    // in chat lands on the bubble) and the ring of an own stop.
                    val ownLanding = remember(findRing, ownFindKeys) {
                        FindBubbleLanding(findRing?.takeIf { it in ownFindKeys }) { key, coordinates -> ownBubbleCoords[key] = coordinates }
                    }
                    Box(Modifier.fillMaxWidth().onGloballyPositioned { ownTailItem[0] = it }) {
                        CompositionLocalProvider(LocalFindBubbleLanding provides ownLanding) {
                            TranscriptRow(TranscriptGap.Turn) {
                                com.exponential.app.ui.chat.OwnTailBubbles(
                                    ownTail,
                                    onOwnAction,
                                    viewerId = senders?.viewerId,
                                    members = senders?.members.orEmpty(),
                                )
                            }
                        }
                    }
                }
            }
            // #EXP-1732: the host's rows at the end of the main transcript
            // (a chat root's settled suggestions card).
            if (feedFooter != null) {
                item(key = "feed-footer") {
                    TranscriptRow(TranscriptGap.None) { feedFooter() }
                }
            }
            }
        }
        }
        // EXP-1191: the shared round scroll-to-bottom button, centred 12dp
        // above the bar's rung (the list ends at the band's top edge, whose
        // top 8dp is the bar's own padding). The tap animates to the true
        // end, then re-pins follow-mode.
        JumpToBottomButton(
            visible = !follow && feed.isNotEmpty(),
            onClick = {
                jumpScope.launch {
                    val last = listState.layoutInfo.totalItemsCount - 1
                    if (last >= 0) {
                        listState.animateScrollToItem(last)
                        listState.scrollBy(1_000_000f)
                    }
                    onFollowChange(true)
                }
            },
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(bottom = 4.dp),
        )
        // EXP-1162: the EXP-698 top fade is the header band's edge strip now
        // (`HeaderEdgeChrome`), over every face alike. EXP-1175: the list
        // starts below the status row (and the tabs), so its own head dissolves.
        run {
            // EXP-1256: the chat's edge in the page's own ground, no tint.
            EdgeFade(
                FadeEdge.Top,
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .fillMaxWidth()
                    .height(DetailChrome.EDGE_TOP.dp),
                ground = true,
            )
        }
        }
    }
}

/** #EXP-1736 (transcript-grouping.json): who the raw feed's senders are:
 *  this session (its title, its agent), who started it (the S-3 origin, from
 *  the synced rows) and how a cross-session bubble opens its session (null =
 *  inert). */
internal data class FeedSenders(
    val chat: TranscriptGrouping.Chat,
    val origin: SessionTree.SessionXref?,
    val onOpen: ((sessionId: String) -> Unit)?,
    /** #EXP-1990 (MEMBER INPUTS): the viewer, and the team's members by id:
     *  a member's line in a team agent's group chat is theirs. */
    val viewerId: String? = null,
    val members: Map<String, com.exponential.app.data.db.UserEntity> = emptyMap(),
) {
    /** The member a row's sender is (their avatar); null = not a member. */
    fun memberOf(sender: TranscriptGrouping.Sender): com.exponential.app.data.db.UserEntity? =
        if (sender.kind == TranscriptGrouping.SenderKind.Member) members[sender.id] else null
}

/** #EXP-1943: the tree's call sessions a feed draws as cards; [onOpen]
 *  opens one (its call view), null = inert. */
internal class FeedCalls(val sessions: List<SessionTree.Session>, val onOpen: ((sessionId: String) -> Unit)?) {
    val ids: Set<String> = sessions.mapTo(HashSet()) { it.id }

    companion object {
        val None = FeedCalls(emptyList(), null)
    }
}

/** #EXP-1943 (session-card.json THE LIVE CHAT): the feed's call report
 *  relays ([SessionTree.feedCallSession]): [first] = the row drawing each
 *  call's card (its FIRST report), [hidden] = every later report,
 *  [summaries] = each call's newest report body, [reported] = the calls
 *  with a report in the feed. */
internal data class FeedCallFold(
    val first: Map<Long, String>,
    val hidden: Set<Long>,
    val summaries: Map<String, String>,
) {
    val reported: Set<String> get() = summaries.keys + first.values
}

internal fun feedCallFold(feed: List<AgentFeedItem>, callIds: Set<String>): FeedCallFold {
    if (callIds.isEmpty()) return FeedCallFold(emptyMap(), emptySet(), emptyMap())
    val first = LinkedHashMap<Long, String>()
    val hidden = HashSet<Long>()
    val summaries = HashMap<String, String>()
    val seen = HashSet<String>()
    for (item in feed) {
        val text = (item as? AgentFeedItem.UserMessage)?.text ?: continue
        val callId = SessionTree.feedCallSession(text, callIds) ?: continue
        if (seen.add(callId)) first[item.id] = callId else hidden += item.id
        val body = TranscriptGrouping.crossSessionInput(text)?.body?.trim().orEmpty()
        if (body.isNotEmpty()) summaries[callId] = body
    }
    return FeedCallFold(first, hidden, summaries)
}

/** A main-stream row's layout; [groupGap] = it and the row above it are
 *  both bubbles (the group's gaps replace the EXP-787 ladder there). */
internal data class FeedRowLayout(val layout: TranscriptGrouping.RowLayout, val groupGap: Boolean)

/** steer-enet.json REPLAY TAIL: the reader is within one viewport of the
 *  transcript's top: fewer items above the first visible one than the
 *  viewport shows, after scrolling up. */
internal fun nearTranscriptTop(firstVisibleIndex: Int, visibleCount: Int, scrolledUp: Boolean): Boolean =
    scrolledUp && visibleCount > 0 && firstVisibleIndex < visibleCount

/** The main feed's drawn rows; [checkIns] = a quiet tick line's ticks by row
 *  id, each tick's `at` oldest first (#EXP-1873 + #FEED-317: THE tool-group
 *  line covering that many ticks). */
internal data class ShownFeedRows(val rows: List<AgentFeedRow>, val checkIns: Map<Long, List<Long?>> = emptyMap())

/**
 * #EXP-1772 (transcript-grouping.json `markersShown`): the main feed's rows
 * without the markers nobody answered (a system input shows only when an
 * agent reply follows it before the next input or marker) and without the
 * blank agent turns, BEFORE the transcript layout (a hidden marker never
 * breaks a group). #EXP-1873 + #FEED-317 (`feedRows`): a quiet tick (a
 * schedule firing whose turn called quiet and said nothing visible: its work
 * folds in) is ONE line, consecutive ones collapse onto the last.
 */
internal fun dropHiddenFeedRows(rows: List<AgentFeedRow>, workflowIds: Set<String> = emptySet()): ShownFeedRows {
    val kinds = rows.map { row ->
        // #FEED-317: the agent's work (a tool line or run, an Exponential
        // tool run, a thought, a subagent line) folds into a quiet tick.
        when (row) {
            is AgentFeedRow.ToolRun, is AgentFeedRow.ExpRun, is AgentFeedRow.SubagentRun ->
                return@map TranscriptGrouping.FeedRowRole.Work
            else -> Unit
        }
        when (val item = (row as? AgentFeedRow.Single)?.item) {
            is AgentFeedItem.UserMessage -> when (val input = TranscriptGrouping.feedInput(item.text)) {
                is TranscriptGrouping.FeedInput.Marker ->
                    if (input.key == "schedule") TranscriptGrouping.FeedRowRole.Schedule else TranscriptGrouping.FeedRowRole.Marker
                // #FEED-254: another session's relayed line with a blank body draws nothing.
                is TranscriptGrouping.FeedInput.Relay ->
                    if (TranscriptGrouping.isBlankText(input.body)) TranscriptGrouping.FeedRowRole.Blank else TranscriptGrouping.FeedRowRole.Input
                // #EXP-1990: so does a member's line with a blank body.
                is TranscriptGrouping.FeedInput.Member ->
                    if (TranscriptGrouping.isBlankText(input.body)) TranscriptGrouping.FeedRowRole.Blank else TranscriptGrouping.FeedRowRole.Input
                else -> TranscriptGrouping.FeedRowRole.Input
            }
            is AgentFeedItem.Narration ->
                if (!TranscriptGrouping.isBlankText(item.text)) TranscriptGrouping.FeedRowRole.Reply else TranscriptGrouping.FeedRowRole.Blank
            is AgentFeedItem.Tool -> when {
                TranscriptGrouping.traceNotice(item.name) != null -> TranscriptGrouping.FeedRowRole.Quiet
                // A card stays drawn: a Workflow call, an edit's patch, a `show` call.
                item.callId?.let { it in workflowIds } == true || !item.diff.isNullOrEmpty() ||
                    ExpToolDisplay.row(item.name) == com.exponential.app.domain.AskDock.SHOW_CARD_CALL -> TranscriptGrouping.FeedRowRole.Other
                else -> TranscriptGrouping.FeedRowRole.Work
            }
            is AgentFeedItem.Thought, is AgentFeedItem.Subagent -> TranscriptGrouping.FeedRowRole.Work
            else -> TranscriptGrouping.FeedRowRole.Other
        }
    }
    if (kinds.none { it == TranscriptGrouping.FeedRowRole.Schedule || it == TranscriptGrouping.FeedRowRole.Marker || it == TranscriptGrouping.FeedRowRole.Blank }) {
        return ShownFeedRows(rows)
    }
    val shown = TranscriptGrouping.feedRows(kinds)
    val checkIns = HashMap<Long, List<Long?>>()
    val kept = rows.filterIndexed { index, row ->
        when (val drawn = shown[index]) {
            TranscriptGrouping.FeedRowShown.Hidden -> false
            TranscriptGrouping.FeedRowShown.Row -> true
            is TranscriptGrouping.FeedRowShown.CheckIn -> {
                // The schedule UserMessages are the ticks: keep each one's `at`.
                checkIns[row.id] = TranscriptGrouping.checkInTicks(kinds, index, drawn.count).map { tick ->
                    ((rows[tick] as? AgentFeedRow.Single)?.item as? AgentFeedItem.UserMessage)?.at
                }
                true
            }
        }
    }
    return ShownFeedRows(kept, checkIns)
}

/** The raw feed's viewer: every typed prompt there is the viewer's own
 *  turn (web `FEED_VIEWER`). */
internal const val FEED_VIEWER = "feed-viewer"

/**
 * #EXP-1736: the raw feed's rows as transcript items: narration = the
 * agent's message, a prompt = the viewer's own unless it parses as another
 * session's input ([TranscriptGrouping.crossSessionInput]: that session's
 * message; with [fromStart] the first one is the origin's: the fixture's
 * ONE origin rule over [FeedSenders.origin]), thoughts / tool calls /
 * edits / subagent lines = the agent's trace, every other row and every
 * session card = full.
 */
internal fun feedTranscriptLayout(
    rows: List<AgentFeedRow>,
    cards: SessionCardSlots,
    senders: FeedSenders,
    agent: String?,
    /** The rows begin at the feed's very first item (nothing earlier to load). */
    fromStart: Boolean,
    /** EXP-850 (S3): a `Workflow` call draws as its card (a full row). */
    workflowIds: Set<String> = emptySet(),
    /** #EXP-1943: the rows drawn as a call's card (full rows). */
    callRows: Set<Long> = emptySet(),
    /** #FEED-317: the quiet ticks' lines (the chat's own agent's trace). */
    checkInRows: Set<Long> = emptySet(),
): Map<Long, FeedRowLayout> {
    val sessions = LinkedHashMap<String, TranscriptGrouping.SessionRef>()
    senders.origin?.let { sessions[it.sessionId] = TranscriptGrouping.SessionRef(it.sessionId, it.name, it.agentId) }
    val members = LinkedHashMap<String, String>()
    val items = ArrayList<TranscriptGrouping.Item>()
    val bubbleIds = HashSet<String>()
    cards.head.forEach { items += TranscriptGrouping.Item("card:${it.id}", TranscriptGrouping.ItemKind.Full) }
    for (row in rows) {
        val id = "row:${row.id}"
        val item = when (row) {
            is AgentFeedRow.ToolRun, is AgentFeedRow.Edits, is AgentFeedRow.ExpRun, is AgentFeedRow.SubagentRun ->
                TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
            is AgentFeedRow.QuestionStepper -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
            is AgentFeedRow.Single -> when (val feedItem = row.item) {
                is AgentFeedItem.Narration -> if (!TranscriptGrouping.isBlankText(feedItem.text)) {
                    bubbleIds += id
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Message, authorKind = "agent")
                } else {
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
                }
                // #FEED-317: a quiet tick line = the agent's trace, beside its avatar.
                is AgentFeedItem.UserMessage -> if (row.id in checkInRows) {
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
                } else if (
                    row.id in callRows ||
                    Chats.commandDivider(feedItem.text) != null || SlashCommands.commandFor(feedItem.text, agent) != null
                ) {
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
                } else if (TranscriptGrouping.feedInput(feedItem.text) is TranscriptGrouping.FeedInput.Marker ||
                    // #EXP-2075: a teammate's press too (member-worded): a bodiless one is THE marker.
                    com.exponential.app.domain.ChatExpress.parseActionInput(
                        TranscriptGrouping.memberInputOf(feedItem.text)?.body ?: feedItem.text,
                    )?.body?.isBlank() == true
                ) {
                    // #EXP-1772: a system input is THE marker (full, never grouped).
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
                } else {
                    bubbleIds += id
                    val input = TranscriptGrouping.feedInput(feedItem.text)
                    val cross = input as? TranscriptGrouping.FeedInput.Relay
                    if (cross != null) {
                        sessions.getOrPut(cross.sessionId) {
                            TranscriptGrouping.SessionRef(cross.sessionId, cross.name, null)
                        }
                    }
                    // #EXP-1990: a member's line in a team agent's group
                    // chat: theirs (the viewer's own = their own bubble).
                    val member = (input as? TranscriptGrouping.FeedInput.Member)?.takeIf { it.userId != senders.viewerId }
                    if (member != null) {
                        members.getOrPut(member.userId) { senders.members[member.userId]?.name?.takeIf { it.isNotBlank() } ?: member.name }
                    }
                    TranscriptGrouping.Item(
                        id,
                        TranscriptGrouping.ItemKind.Message,
                        authorKind = "user",
                        authorId = member?.userId ?: FEED_VIEWER,
                        authorSessionId = cross?.sessionId,
                    )
                }
                // #EXP-1864: a notice (`Ended turn quietly`) is THE marker:
                // full, never beside the avatar.
                is AgentFeedItem.Tool -> TranscriptGrouping.Item(
                    id,
                    if (feedItem.callId?.let { it in workflowIds } == true || TranscriptGrouping.traceNotice(feedItem.name) != null) {
                        TranscriptGrouping.ItemKind.Full
                    } else {
                        TranscriptGrouping.ItemKind.Trace
                    },
                )
                is AgentFeedItem.Thought -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
                is AgentFeedItem.Subagent -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
                else -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
            }
        }
        items += item
        cards.after(row).forEach { items += TranscriptGrouping.Item("card:${row.id}:${it.id}", TranscriptGrouping.ItemKind.Full) }
    }
    val layouts = TranscriptGrouping.transcriptLayout(
        TranscriptGrouping.Input(
            viewerId = FEED_VIEWER,
            chat = senders.chat.copy(originSessionId = senders.origin?.sessionId, fromStart = fromStart),
            members = members.map { TranscriptGrouping.Named(it.key, it.value) },
            sessions = sessions.values.toList(),
            items = items,
        ),
    )
    val out = HashMap<Long, FeedRowLayout>(rows.size)
    var prev: String? = null
    val byRow = rows.associateBy { "row:${it.id}" }
    for (layout in layouts) {
        val row = byRow[layout.id]
        if (row != null) {
            out[row.id] = FeedRowLayout(layout, groupGap = layout.id in bubbleIds && prev != null && prev in bubbleIds)
        }
        prev = layout.id
    }
    return out
}

/**
 * EXP-916: a subagent lane's own projection: its consecutive edits fold into
 * ONE edited-files card, exactly as they do in the main transcript.
 * #FEED-256: a blank narration (a lone U+200B) draws no bubble.
 */
internal fun subagentLaneRows(run: AgentFeedRow.SubagentRun, workflowIds: Set<String>): List<AgentFeedRow> =
    projectLaneRows(
        run.items.filter { it !is AgentFeedItem.Narration || !TranscriptGrouping.isBlankText(it.text) },
        workflowIds,
    )

/**
 * EXP-356: one row of the focused subagent's tab ([subagentLaneRows],
 * [laneTranscriptLayout]): the same gap ladder as the main feed (two bubbles
 * in a row take the group's gaps), the grouping's avatar and name, the row.
 * #EXP-2074: its narration takes THE main lane's Express path
 * ([ExpressNarration] under the feed's [com.exponential.app.ui.chat.LocalExpressSession]
 * / [com.exponential.app.ui.chat.LocalExpressActions]), FINAL by
 * [laneNarrationFinal].
 */
@Composable
internal fun SubagentLaneItem(
    laneRows: List<AgentFeedRow>,
    index: Int,
    laneLayouts: Map<Long, FeedRowLayout>,
    run: AgentFeedRow.SubagentRun,
    liveRowId: Long?,
    live: Boolean,
    working: Boolean,
) {
    val laneRow = laneRows[index]
    val laneLayout = laneLayouts[laneRow.id]
    val layout = laneLayout?.layout
    TranscriptRow(
        if (laneLayout?.groupGap == true) {
            layout?.gap?.dp ?: 0.dp
        } else {
            transcriptGap(laneRows.getOrNull(index - 1)?.rowClass, laneRow.rowClass).dp
        },
    ) {
        TranscriptBubbleRow(
            layout = layout?.copy(gap = 0),
            avatar = { layout?.sender?.let { SenderAvatar(it) } },
        ) {
            LaneRow(
                laneRow,
                liveItemId = liveRowId,
                live = live,
                author = layout.authorLine(),
                tail = layout.hasTail(),
                final = laneNarrationFinal(index, laneRows.size, working, run.completed),
            )
        }
    }
}

/**
 * #EXP-2074 (chat-express.json STREAMING): a lane narration row is FINAL by
 * the main lane's rule, per lane: another row of its OWN lane follows it
 * ([index] < [count] - 1), or its turn ended (the session not [working]) or
 * the subagent is [done]. (The old `!live` held every row of a live
 * transcript's lane open forever: an unclosed block never read `Unclosed`,
 * a trailing `<a2ui` prefix line stayed hidden.)
 */
internal fun laneNarrationFinal(index: Int, count: Int, working: Boolean, done: Boolean): Boolean =
    index < count - 1 || !working || done

/**
 * #EXP-1736: a subagent's own tab as transcript items, the subagent as the
 * chat's own sender (its label, the session avatar): its prose = its
 * bubbles, the turns addressed to it = the viewer's own, its calls and
 * thoughts its trace, anything else full. No origin: the tab is no
 * conversation another session started.
 */
internal fun laneTranscriptLayout(
    rows: List<AgentFeedRow>,
    run: AgentFeedRow.SubagentRun,
): Map<Long, FeedRowLayout> {
    val bubbleIds = HashSet<String>()
    val items = rows.map { row ->
        val id = "row:${row.id}"
        when (row) {
            is AgentFeedRow.Edits, is AgentFeedRow.ExpRun, is AgentFeedRow.ToolRun ->
                TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
            is AgentFeedRow.Single -> when (val feedItem = row.item) {
                is AgentFeedItem.Narration -> if (!TranscriptGrouping.isBlankText(feedItem.text)) {
                    bubbleIds += id
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Message, authorKind = "agent")
                } else {
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
                }
                is AgentFeedItem.UserMessage -> {
                    bubbleIds += id
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Message, authorKind = "user", authorId = FEED_VIEWER)
                }
                // #EXP-1864: a notice is THE marker (full, never grouped).
                is AgentFeedItem.Tool -> TranscriptGrouping.Item(
                    id,
                    if (TranscriptGrouping.traceNotice(feedItem.name) != null) TranscriptGrouping.ItemKind.Full else TranscriptGrouping.ItemKind.Trace,
                )
                is AgentFeedItem.Thought ->
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
                else -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
            }
            else -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
        }
    }
    val layouts = TranscriptGrouping.transcriptLayout(
        TranscriptGrouping.Input(
            viewerId = FEED_VIEWER,
            chat = TranscriptGrouping.Chat(
                sessionId = "subagent:${run.subagentId}",
                title = run.label,
                agentId = null,
                originSessionId = null,
            ),
            items = items,
        ),
    )
    val out = HashMap<Long, FeedRowLayout>(rows.size)
    var prev: String? = null
    val byRow = rows.associateBy { "row:${it.id}" }
    for (layout in layouts) {
        val row = byRow[layout.id]
        if (row != null) {
            out[row.id] = FeedRowLayout(layout, groupGap = layout.id in bubbleIds && prev != null && prev in bubbleIds)
        }
        prev = layout.id
    }
    return out
}

/** EXP-1398: where the session's own cards draw in its transcript
 *  ([AskDock.anchorSessionCards]) and the rows they draw as. */
internal class SessionCardSlots(
    private val anchors: AskDock.Anchors,
    private val rows: Map<String, SessionTree.SessionChatRow>,
) {
    /** The cards with no call in the feed, at the transcript's head. */
    val head: List<SessionTree.SessionChatRow> get() = anchors.unanchored.mapNotNull(rows::get)

    /** #EXP-2087: the WAITING cards with no call in the feed, after the
     *  transcript's last row. */
    val tail: List<SessionTree.SessionChatRow> get() = anchors.tail.mapNotNull(rows::get)

    /** The cards a feed row's calls posted, oldest first. */
    fun after(row: AgentFeedRow): List<SessionTree.SessionChatRow> {
        if (anchors.after.isEmpty()) return emptyList()
        val ids = when (row) {
            is AgentFeedRow.Single -> listOf(row.item.id)
            is AgentFeedRow.ToolRun -> row.items.map { it.id }
            is AgentFeedRow.Edits -> row.items.map { it.id }
            is AgentFeedRow.ExpRun -> row.items.map { it.id }
            else -> emptyList()
        }
        return ids.flatMap { anchors.after[it].orEmpty() }.mapNotNull(rows::get)
    }

    companion object {
        val None = SessionCardSlots(AskDock.Anchors(emptyMap(), emptyList()), emptyMap())
    }
}

/** #NEW-146 (elicitation-card.json LIVE): this session's engine-posted
 *  elicitation cards (opened) and their rows by message id. */
data class ElicitationFeedCards(
    val messages: List<SessionTree.Message>,
    val rows: Map<String, SessionTree.SessionChatRow>,
) {
    /** THE card a question frame draws as ([ElicitationCard.feedCard]);
     *  null = the frame stays. */
    fun rowFor(questionId: String, resolved: Boolean): SessionTree.SessionChatRow? {
        if (messages.isEmpty()) return null
        return com.exponential.app.domain.ElicitationCard.feedCard(messages, questionId, resolved)?.let(rows::get)
    }

    companion object {
        val None = ElicitationFeedCards(emptyList(), emptyMap())
    }
}

/** One session card in the transcript, the block gap above it. */
@Composable
private fun SessionCardRow(row: SessionTree.SessionChatRow, render: @Composable (SessionTree.SessionChatRow) -> Unit) {
    TranscriptRow(TranscriptGap.Block) {
        Box(Modifier.testTag("session-tool-card")) { render(row) }
    }
}

/**
 * EXP-1175: everything a plan/question card needs, held once so the
 * transcript and the chat draw the SAME cards from the same inputs.
 */
private class AnswerCards(
    /** Lock keys of the steps whose answer is out (sent or acknowledged). */
    val answered: Set<String>,
    val activeQuestionIds: Set<Long>,
    val answerEnabled: Boolean,
    val answerStates: Map<String, AnswerState>,
    /** EXP-588: lock key → the locally picked answer summary. */
    val answerLabels: Map<String, String>,
    val onAnswer: (AgentFeedItem.Question, List<String>, String?) -> Unit,
    val onPlanFollowUp: (AgentFeedItem.Question, String, String) -> Unit,
    /** #NEW-146: the posted elicitation cards and how a card row draws. */
    val elicitationCards: ElicitationFeedCards = ElicitationFeedCards.None,
    val renderCard: @Composable (SessionTree.SessionChatRow) -> Unit = {},
)

/** EXP-1175: one card row — an ask's stepper or a single question/plan card;
 *  any other row draws nothing. */
@Composable
private fun AnswerCardRow(row: AgentFeedRow, cards: AnswerCards) {
    // S-3: the relay's ask lives inline only now (dock.json); the store
    // shot's pop-out (`4_steering`) finds it by this tag.
    Box(Modifier.testTag("feed-question")) { AnswerCardRowBody(row, cards) }
}

@Composable
private fun AnswerCardRowBody(row: AgentFeedRow, cards: AnswerCards) {
    // #NEW-146 (elicitation-card.json LIVE): a third-party MCP server's
    // elicitation draws THE posted card (its form or URL review, answered
    // via `sessions.answer`, the × = cancel), never the frame's bare options:
    // a lone question frame or a one-step ask.
    val lone = when (row) {
        is AgentFeedRow.QuestionStepper -> row.steps.singleOrNull()
        is AgentFeedRow.Single -> row.item as? AgentFeedItem.Question
        else -> null
    }
    val elicitation = lone?.let { cards.elicitationCards.rowFor(it.wireId, it.resolved) }
    if (elicitation != null) {
        cards.renderCard(elicitation)
        return
    }
    when (row) {
        is AgentFeedRow.QuestionStepper -> QuestionStepperCard(
            askId = row.askId,
            steps = row.steps,
            answered = cards.answered,
            activeQuestionIds = cards.activeQuestionIds,
            answerEnabled = cards.answerEnabled,
            answerStates = cards.answerStates,
            answerLabels = cards.answerLabels,
            onAnswer = cards.onAnswer,
        )
        is AgentFeedRow.Single -> {
            val item = row.item as? AgentFeedItem.Question ?: return
            QuestionCard(
                item = item,
                active = item.id in cards.activeQuestionIds,
                answerEnabled = cards.answerEnabled,
                state = cards.answerStates[item.wireId],
                stepLabel = null,
                onAnswer = { keys, text -> cards.onAnswer(item, keys, text) },
                onPlanFollowUp = { key, text -> cards.onPlanFollowUp(item, key, text) },
            )
        }
        else -> Unit
    }
}
/** THE ask dock ×session view: the ONE card row waiting on this viewer (the
 *  newest stepper or question/plan card with an active step), drawn in the
 *  composer's slot; null = nothing waits. */
internal fun dockedAskRow(rows: List<AgentFeedRow>, active: Set<Long>): AgentFeedRow? =
    rows.lastOrNull { row ->
        when (row) {
            is AgentFeedRow.QuestionStepper -> row.steps.any { it.id in active }
            is AgentFeedRow.Single -> (row.item as? AgentFeedItem.Question)?.id?.let { it in active } == true
            else -> false
        }
    }

/** Whether [row] is the docked card row (a stepper by its ask, a card by id). */
private fun isSameAskRow(row: AgentFeedRow, docked: AgentFeedRow): Boolean = when {
    row is AgentFeedRow.QuestionStepper && docked is AgentFeedRow.QuestionStepper -> row.askId == docked.askId
    row is AgentFeedRow.Single && docked is AgentFeedRow.Single -> row.item.id == docked.item.id
    else -> false
}

/** Visually-at-the-bottom, with slack: the last item's bottom edge sits within
 *  [slackPx] of the viewport end (an empty list counts as bottom). A last item
 *  taller than the slack correctly reads as NOT near while its tail is off
 *  screen. */


internal fun LazyListState.isNearBottom(slackPx: Float): Boolean {
    val info = layoutInfo
    val last = info.visibleItemsInfo.lastOrNull() ?: return true
    if (last.index < info.totalItemsCount - 1) return false
    // #EXP-1383: measured from the CONTENT's end — the bottom content
    // padding is not slack (it was the floating composer band, ~150dp,
    // before #EXP-1782 ended the list at the band); counting
    // it kept a reader "at the bottom" for a screen-third, re-pinned short
    // flicks and hid the jump button.
    return last.offset + last.size - (info.viewportEndOffset - info.afterContentPadding) <= slackPx
}

/** EXP-356: conversation tabs — Main plus one chip per RUNNING subagent
 *  (ended tabs are dropped, EXP-387), labeled with the run's DESCRIPTION when
 *  the spawning call gave one and its agent type otherwise (EXP-847), and a
 *  spinner while it works. */
@Composable
private fun AgentTabStrip(
    agents: List<AgentFeedRow.SubagentRun>,
    selected: String?,
    onSelect: (String?) -> Unit,
) {
    // EXP-927: the tabs read in the transcript's own column — they name the
    // conversations the rows below belong to, so they may not start anywhere
    // else (their horizontal inset is the face's, like every row's).
    ReadingColumn {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            AgentTabChip(label = "Main", running = false, selected = selected == null) {
                onSelect(null)
            }
            agents.forEach { run ->
                AgentTabChip(
                    label = run.label,
                    running = !run.completed,
                    selected = selected == run.subagentId,
                ) {
                    onSelect(run.subagentId)
                }
            }
        }
    }
}

@Composable
private fun AgentTabChip(
    label: String,
    running: Boolean,
    selected: Boolean,
    onClick: () -> Unit,
) {
    GlassPill(
        label,
        size = PillSize.Sm,
        mode = PillMode.Select,
        selected = selected,
        maxLines = 1,
        onClick = onClick,
        leading = if (running) {
            {
                CircularProgressIndicator(
                    modifier = Modifier.size(10.dp),
                    strokeWidth = 1.5.dp,
                    color = LocalContentColor.current,
                )
            }
        } else {
            null
        },
    )
}

// #EXP-1736: a subagent's prose in its own tab = THE message bubble on the
// incoming side, under the subagent's avatar + name ([laneTranscriptLayout]),
// like the main stream's prose.
@Composable
private fun NarrationBubble(
    text: String,
    /** The bubble's name line (the group's first bubble only). */
    author: String? = null,
    /** #EXP-1864: the first fragment's relay stamp (ms); null = no footer. */
    at: Long? = null,
    /** Inside a subagent group, where the surrounding rows keep their own
     *  compact rhythm — the feed's rows get theirs from the gap ladder
     *  (EXP-787), so a top-level bubble carries no outer padding. */
    nested: Boolean = false,
    /** #EXP-1876: the bubble's tail (a group's first message). */
    tail: Boolean = false,
) {
    // MarkdownView renders nothing for blank input.
    if (TranscriptGrouping.isBlankText(text)) return
    // EXP-440: GFM; EXP-430 bare URLs stay tappable.
    MessageBubble(
        own = false,
        time = at?.let(::feedClock),
        author = author,
        modifier = if (nested) Modifier.padding(vertical = 5.dp) else Modifier,
        testTag = "session-agent-narration",
        tail = tail,
    ) {
        MarkdownView(text, softBreaksAsNewlines = true)
    }
}

/**
 * #EXP-2067 / #EXP-2073 (chat-express.json DRAW): an agent's narration row:
 * a text without a block = THE bubble as before; with blocks = its segments,
 * each prose run THE bubble ([content] paints its markdown; `last` = the
 * row's last segment), each block THE surface card frames, ONE sender group:
 * name + tail on the first segment, the `HH:mm` on the last prose bubble.
 */
@Composable
private fun ExpressNarration(
    item: AgentFeedItem.Narration,
    final: Boolean,
    author: String?,
    tail: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable (text: String, last: Boolean) -> Unit,
) {
    val sessionId = com.exponential.app.ui.chat.LocalExpressSession.current
    val segments = if (sessionId != null) {
        val key = com.exponential.app.ui.chat.feedExpressRowKey(sessionId.orEmpty(), item.messageId, item.seq ?: item.id)
        com.exponential.app.ui.chat.rememberExpressSegments(key, item.text, final)?.let { key to it }
    } else {
        null
    }
    if (segments == null) {
        MessageBubble(
            own = false,
            // #EXP-1864: its first fragment's time.
            time = item.at?.let(::feedClock),
            author = author,
            modifier = modifier,
            testTag = "session-agent-narration",
            tail = tail,
        ) { content(item.text, true) }
        return
    }
    val (key, list) = segments
    val lastIndex = list.lastIndex
    com.exponential.app.ui.chat.ExpressSegments(rowKey = key, segments = list, modifier = modifier) { text, first, lastProse ->
        MessageBubble(
            own = false,
            time = if (lastProse) item.at?.let(::feedClock) else null,
            author = if (first) author else null,
            testTag = "session-agent-narration",
            tail = first && tail,
        ) { content(text, lastProse && list.indexOfLast { it is com.exponential.app.domain.ChatExpress.RowSegment.Prose } == lastIndex) }
    }
}

private val FEED_CLOCK_FORMAT: java.time.format.DateTimeFormatter =
    java.time.format.DateTimeFormatter.ofPattern("HH:mm")

/** EXP-1521: the working row's caption inputs off the `turn` slot. */
internal data class WorkingTurn(val startedAt: Long?, val tokens: Long?, val writing: WorkingWriting?)

/** A relay stamp (epoch ms) as the local `HH:mm` a bubble / divider shows. */
private fun feedClock(at: Long): String =
    java.time.Instant.ofEpochMilli(at).atZone(java.time.ZoneId.systemDefault()).format(FEED_CLOCK_FORMAT)

/**
 * The trailing "agent is busy" row (EXP-389/EXP-850): the running agent's own
 * brand mark, pulsing, beside what the agent is doing —
 * `{verb}… ({duration} · ↓ {tokens} tokens)`, or the running workflow's
 * caption in place of the verb. The clock ticks here, once a second, so the
 * transcript around it is never recomposed for it.
 *
 * The PULSE is the mark alone (EXP-850 S5): the caption is text somebody is
 * reading and must not breathe under them. Reduced motion pins the mark at
 * full opacity.
 */
@Composable
private fun WorkingIndicatorRow(
    modifier: Modifier = Modifier,
    startedAt: Long? = null,
    tokens: Long? = null,
    writing: WorkingWriting? = null,
    workflowCaption: String? = null,
    agent: String? = null,
) {
    // One tick a second, only while a start is known — with no clock to show
    // there is nothing to recompose for. EXP-1501: a streaming tool call runs
    // its own clock, with or without a turn start.
    val clockStart = writing?.startedAt ?: startedAt
    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(clockStart) {
        if (clockStart == null) return@LaunchedEffect
        while (true) {
            nowMs = System.currentTimeMillis()
            delay(WORKING_CLOCK_TICK_MS)
        }
    }
    Row(
        modifier = modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        // EXP-850: WHICH agent is working, not a generic assistant glyph.
        // EXP-1184: claude steps its own spark; any other agent pulses its
        // brand mark (the neutral `settings-agents` concept when unknown).
        AgentWorkingMark(
            agent,
            13.dp,
            fallbackTint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        )
        Text(
            workingCaption(startedAt, tokens, nowMs, workflowCaption, writing),
            style = transcriptToolStyle(),
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/**
 * The working mark's alpha (EXP-850 S5): 1 → 0.4 and back, [WORKING_PULSE_MS]
 * each way. Shared with the Work tabs' Run mark (EXP-1162), so the two beat
 * alike. Reduced motion pins it at 1.
 */
@Composable
internal fun rememberWorkingMarkPulse(): androidx.compose.runtime.State<Float> {
    val reduceMotion = LocalReduceMotion.current
    // A State, read in the draw phase (`graphicsLayer`): reading the value in
    // composition would recompose the caller on every animation frame.
    val pulse = rememberInfiniteTransition(label = "working").animateFloat(
        initialValue = 1f,
        targetValue = if (reduceMotion) 1f else 0.4f,
        animationSpec = infiniteRepeatable(
            tween(WORKING_PULSE_MS, easing = FastOutSlowInEasing),
            RepeatMode.Reverse,
        ),
        label = "workingAlpha",
    )
    return pulse
}

/** EXP-850 (S5): the working caption's clock tick, and the brand mark's
 *  pulse (1.4s each way, ease-in-out — the ×4 number). */
private const val WORKING_CLOCK_TICK_MS = 1_000L

/** The closed stream banner's one button (iOS `SessionDock.reconnect`). */
private const val RECONNECT_LABEL = "Reconnect"
private const val WORKING_PULSE_MS = 1_400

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
    // #NEW-49 (dock.json `watches`): what the session waits on, each
    // cancellable in the sheet; an ended session waits on nothing.
    val watches = remember(session?.watching, sessionEnded) {
        if (sessionEnded) emptyList() else SessionTree.parseWatching(session?.watching).map { Dock.Watch(it.id, it.label) }
    }
    val sources = buildList<Dock.Source> {
        add(Dock.Source.Tasks(taskQueue))
        if (watches.isNotEmpty()) add(Dock.Source.Watches(watches))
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
            add(
                Dock.Source.Banner(
                    "blocked", "ui-usage", "Usage limit", blockedLabel, Dock.Tint.Warning,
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
        sheet = { row, _, _ ->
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
                Dock.Kind.Watches -> DockWatchesSheet(watches, onCancel = viewModel::unwatch)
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
                            description = move.reason,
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


/**
 * EXP-856: a SECOND copy of an agent that is still running — messaging a live
 * agent resumes it from its transcript, and both copies then edit the same
 * files. The engine writes the sentence; every client renders it verbatim in
 * amber, and a workflow's own warnings stay under its card even when the card
 * is collapsed.
 */
@Composable
private fun DuplicateAgentRow(item: AgentFeedItem.DuplicateAgent) {
    Row(
        modifier = Modifier.fillMaxWidth().testTag("duplicate-agent-row"),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            ExpIcons.uiWarning,
            contentDescription = null,
            modifier = Modifier.size(13.dp).padding(top = 1.dp),
            tint = NeedsInputAmber,
        )
        Text(
            item.detail,
            style = transcriptToolStyle(),
            color = NeedsInputAmber,
            modifier = Modifier.weight(1f),
        )
    }
}

/**
 * EXP-850 (S3) / EXP-1240: a claude `Workflow` call as THE Work card — drawn
 * IN PLACE OF the `Workflow` tool row with the same id: the phases as a
 * segment bar, the finished ones folded into one row, the running phase's
 * lanes one line each. A lane opens that agent's own tab (EXP-1225: a
 * workflow agent is a conversation tab like any subagent). EXP-856: the
 * duplicate warnings stay under the card whatever it is doing.
 */
@Composable
private fun WorkflowWorkCard(
    workflow: WorkflowState,
    duplicates: List<AgentFeedItem.DuplicateAgent>,
    onOpenAgent: (subagentId: String) -> Unit,
) {
    val card = remember(workflow) { workflow.workCard() }
    val folded = remember(workflow, card) { workflow.foldedPhases(card) }
    WorkCardView(
        card = card,
        foldedPhases = folded,
        onOpenLane = { target -> workflow.laneAgent(target)?.agentId?.let(onOpenAgent) },
    ) {
        if (duplicates.isNotEmpty()) {
            Column(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                duplicates.forEach { DuplicateAgentRow(it) }
            }
        }
    }
}

/**
 * EXP-1240: a subagent's work as THE Work card — its name, the calls it made,
 * done or running. [onOpen] opens the subagent's own tab, where its rows live
 * (null = the card heading that tab). EXP-748: the count is the publisher's.
 */
@Composable
private fun SubagentWorkCard(run: AgentFeedRow.SubagentRun, onOpen: (() -> Unit)?) {
    val card = remember(run.label, run.completed, run.toolCount) { run.workCard() }
    WorkCardView(card = card, onOpenSubagent = onOpen)
}

/** EXP-1259 D8.3: the transcript's first load — skeleton rows in its own
 *  column, the phase as a muted caption under them (web
 *  `transcript-placeholder`). */
@Composable
private fun TranscriptPlaceholder(caption: String) {
    ReadingColumn {
        Column(
            modifier = Modifier.padding(vertical = 16.dp).testTag("transcript-placeholder"),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            SkeletonRows(rowHeight = 36.dp)
            Text(
                caption,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            )
        }
    }
}

/** Fold threshold for user/question text — the initial prompt can be 16 KiB. */
private const val CLAMP_LINES = 6

/** EXP-698: the fold is ONE height on every card, not six lines of whatever
 *  text style happened to be in scope — web's `max-h-40`, iOS's `maxHeight:
 *  160`. Six body lines came out a different height per card and made the feed
 *  look ragged. */
private val FOLD_HEIGHT = 160.dp
private const val CLAMP_CHARS = 600

private fun clampable(text: String): Boolean =
    text.length > CLAMP_CHARS || text.count { it == '\n' } >= CLAMP_LINES

/** A card body's Show more / Show less text button. */
@Composable
private fun ShowMoreToggle(expanded: Boolean, onToggle: () -> Unit) {
    Text(
        if (expanded) "Show less" else "Show more",
        style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        modifier = Modifier
            .clickable(onClick = onToggle)
            .padding(top = 2.dp)
            .testTag("show-more-toggle"),
    )
}

/** Markdown body folded behind Show more (EXP-440): maxLines can't clamp a block
 *  Column, so the fold is a height clamp + clip at [FOLD_HEIGHT]; the fold
 *  decision stays the source-text heuristic. */
@Composable
private fun FoldableMarkdown(
    text: String,
    expanded: Boolean,
    softBreaks: Boolean = false,
    onToggle: () -> Unit,
) {
    val folds = remember(text) { clampable(text) }
    // MarkdownView brings its own SelectionContainer (EXP-534, `selectable`).
    MarkdownView(
        text,
        modifier = if (folds && !expanded) {
            Modifier.foldedTo(FOLD_HEIGHT)
        } else {
            Modifier
        },
        softBreaksAsNewlines = softBreaks,
    )
    if (folds) {
        ShowMoreToggle(expanded, onToggle)
    }
}

/** The fold CLIPS naturally-laid-out content instead of constraining its
 *  measurement — iOS `.frame(maxHeight:).clipped()` / web `max-h-40
 *  overflow-hidden` parity. A max-height CONSTRAINT squeezes every block's
 *  measure pass, and an `aspectRatio` image whose width is pinned by
 *  `fillMaxWidth` degenerates under a too-small max height (EXP-605: prompt
 *  images collapsing onto the surrounding text). */
private fun Modifier.foldedTo(clampHeight: Dp): Modifier =
    clipToBounds().layout { measurable, constraints ->
        val placeable = measurable.measure(
            constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity),
        )
        val height = minOf(placeable.height, clampHeight.roundToPx())
        layout(placeable.width, height) { placeable.placeRelative(0, 0) }
    }

// A human turn (EXP-78): the initial prompt or a steered message — rendered
// end-aligned like the sender's own chat bubble, whole (#EXP-1888).
//
// EXP-698: a steered message WITH images (EXP-511) splits into its prose —
// whose `[Image #N]` references render as pills inline with the words — and
// the embeds, which sit below it.
@Composable
private fun UserMessageBubble(text: String, nested: Boolean = false, at: Long? = null, tail: Boolean = false) {
    // #EXP-1736: THE message bubble, the viewer's side; EXP-787: inside a
    // subagent group the turn keeps the group's own rhythm; #EXP-1864: its
    // relay stamp as the footer.
    MessageBubble(
        own = true,
        time = at?.let(::feedClock),
        modifier = if (nested) Modifier.padding(vertical = 5.dp) else Modifier,
        tail = tail,
    ) { UserMessageBody(text) }
}

/** A human turn's body inside its bubble: the prose (its `[Image #N]`
 *  markers as pills), the images, the file tiles. */
@Composable
private fun UserMessageBody(text: String, highlight: at.exponential.ui.primitives.MarkdownHighlight? = null) {
    val parsed = remember(text) { parseSteerMessage(text) }
    val hasImages = parsed.attachmentIds.isNotEmpty()
    // Wave D: file lines peel off too — rendered as file tiles below.
    val hasFiles = parsed.files.isNotEmpty()
    val prose = if (hasImages || hasFiles) parsed.text else text
    Column {
        when {
            // Markers are only meaningful against embeds that exist —
            // an `[Image #2]` typed into an image-less message is
            // prose, and rendering it as a pill would promise a
            // preview there is nothing to preview.
            hasImages && parsed.markers.isNotEmpty() ->
                MarkerProse(parsed.text, count = parsed.attachmentIds.size)
            prose.isNotEmpty() ->
                MarkdownView(prose, softBreaksAsNewlines = true, highlight = highlight)
        }
    }
    if (hasImages) {
        MarkdownView(
            parsed.attachmentIds.joinToString("\n") {
                "![image](/api/attachments/$it)"
            },
            softBreaksAsNewlines = true,
        )
    }
    if (hasFiles) {
        SteerFileRows(parsed.files)
    }
}

/**
 * A user message's prose with its `[Image #N]` markers drawn as pills
 * (EXP-698). One FlowRow per LINE (so hard breaks survive), each contract
 * segment one child, so a pill wraps with the sentence around it instead of
 * forcing its own line.
 *
 * Text segments go through [annotate] with autolink on — the same linkifying
 * the feed gives every other message — but NOT through the block markdown
 * renderer: a document is a stack of blocks and blocks cannot flow around an
 * inline pill. Web's marker renderer makes the identical trade (it linkifies
 * the segments and no more), so `**bold**` stays literal in a message that
 * names its images, on both clients. A `#IDENT` here renders as its styled
 * span rather than a painted chip — the chip painter needs MarkdownView's own
 * per-line layout callback.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MarkerProse(text: String, count: Int) {
    val issueRefs = LocalIssueRefs.current
    val mentions = LocalMentions.current
    val inlineCode = LocalInlineCodeStyle.current
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        text.split("\n").forEach { line ->
            if (line.isBlank()) {
                Spacer(Modifier.height(4.dp))
                return@forEach
            }
            FlowRow(
                // NO horizontal gap: a segment carries its own spaces (the
                // composer always inserts a marker space-separated), so an
                // arrangement gap on top of them doubled the air around every
                // pill. Web renders the same split as one `pre-wrap` flow.
                horizontalArrangement = Arrangement.Start,
                verticalArrangement = Arrangement.spacedBy(2.dp),
                // TalkBack reads the line as ONE sentence; without the merge
                // it announces every segment and pill as a separate node.
                modifier = Modifier.semantics(mergeDescendants = true) {},
            ) {
                steerMessageSegments(line).forEach { segment ->
                    when (segment) {
                        // A marker outside 1..count — hand-typed, or left
                        // behind by an edit — is PROSE, not a pill.
                        is SteerMessageSegment.Marker ->
                            if (segment.index in 1L..count.toLong()) {
                                GlassPill(
                                    "Image ${segment.index}",
                                    size = PillSize.Sm,
                                    mode = PillMode.Readonly,
                                    icon = ExpIcons.editorImage,
                                    modifier = Modifier.align(Alignment.CenterVertically),
                                )
                            } else {
                                ProseText(
                                    imageMarker(segment.index),
                                    issueRefs,
                                    mentions,
                                    inlineCode,
                                )
                            }
                        is SteerMessageSegment.Text ->
                            ProseText(segment.text, issueRefs, mentions, inlineCode)
                    }
                }
            }
        }
    }
}

/** One text run of a [MarkerProse] line — a single [Text], linkified. */
@Composable
private fun FlowRowScope.ProseText(
    text: String,
    issueRefs: IssueRefHandler?,
    mentions: MentionResolver?,
    inlineCode: MdStyle.InlineCodeStyle,
) {
    if (text.isEmpty()) return
    val bare = LocalIssueRefBare.current
    Text(
        remember(text, issueRefs, mentions, inlineCode, bare) {
            annotate(
                text, emptyList(), issueRefs, mentions,
                autolink = true, inlineCode = inlineCode, bare = bare,
            )
        },
        style = LocalMarkdownBodyStyle.current,
        modifier = Modifier.align(Alignment.CenterVertically),
    )
}

// One multi-question ask (EXP-249): a claude-style stepper that shows ONE step
// at a time — "Question 2 of 3" — and advances the moment a step's answer is
// sent (web parity; the 5s no-ack timeout rolls it back), ending on the ask's
// final submit step. Once every step is answered the card collapses into the
// answered summary.
// EXP-820: back and forth — while the ask is still OPEN (`askComplete` false)
// an answered step row re-opens for a new answer: it renders expanded with the
// recorded answer pre-selected, the current step folds to one muted line, and
// the new answer goes out on the EDITED step's wire id (the engine re-records
// it and resolves that step again without moving the stepper).
@Composable
private fun QuestionStepperCard(
    askId: String,
    steps: List<AgentFeedItem.Question>,
    /** Lock keys of the steps whose answer is out (sent or acknowledged). */
    answered: Set<String>,
    activeQuestionIds: Set<Long>,
    answerEnabled: Boolean,
    answerStates: Map<String, AnswerState>,
    /** EXP-588: lock key → the locally picked answer summary. */
    answerLabels: Map<String, String>,
    onAnswer: (AgentFeedItem.Question, List<String>, String?) -> Unit,
) {
    val complete = remember(steps) { askComplete(steps) }
    // A finished (or dismissed) ask shows its summary whatever its locks say.
    val current = remember(steps, answered, complete) {
        if (complete) null else currentStepperStep(steps, answered)
    }
    // EXP-820: the wire id of the answered step re-opened for editing.
    var editingStep by remember(askId) { mutableStateOf<String?>(null) }
    // The rows that may be re-answered: answered here or resolved by the
    // engine, not the one showing, and not mid-send (a locked card refuses a
    // second frame anyway) — only while the ask is open and this viewer may
    // answer at all.
    val editable = remember(steps, answered, answerStates, current, complete, answerEnabled) {
        if (!answerEnabled || complete) {
            emptySet()
        } else {
            steps.filter { step ->
                step.id != current?.id &&
                    (step.resolved || step.wireId in answered) &&
                    !answerStates[step.wireId].locksCard()
            }.map { it.wireId }.toSet()
        }
    }
    val editing = editingStep?.takeIf { it in editable }?.let { id -> steps.first { it.wireId == id } }
    val onEditStep: (AgentFeedItem.Question) -> Unit = { editingStep = it.wireId }
    val total = steps.firstOrNull { it.total != null }?.total ?: steps.count { it.index != null }
    if (editing != null) {
        val at = steps.indexOf(editing)
        val answeredHere = { step: AgentFeedItem.Question -> step.resolved || step.wireId in answered }
        val before = steps.subList(0, at).filter(answeredHere)
        val after = steps.subList(at + 1, steps.size).filter { it.id != current?.id && answeredHere(it) }
        QuestionCard(
            item = editing,
            // Answerable although resolved: the engine re-records the step.
            active = true,
            answerEnabled = answerEnabled,
            state = answerStates[editing.wireId],
            stepLabel = editing.index?.takeIf { total > 1 }?.let { "$it of $total" },
            stepHeading = "Question",
            priorSteps = before,
            priorAnswers = before.map { stepAnswer(it, answerLabels) },
            trailingSteps = after,
            trailingAnswers = after.map { stepAnswer(it, answerLabels) },
            editableSteps = editable,
            onEditStep = onEditStep,
            editing = true,
            foldedCurrent = current,
            onBackToCurrent = { editingStep = null },
            localAnswer = answerLabels[editing.wireId],
            onAnswer = { keys, text ->
                onAnswer(editing, keys, text)
                editingStep = null
            },
        )
        return
    }
    if (current == null) {
        AnsweredAskCard(steps, answerLabels, complete, editable, onEditStep)
        return
    }
    // EXP-588 (web/iOS parity): the steps already answered stay visible above
    // the current one — the question folded to one line next to its answer.
    val prior = remember(steps, current) { steps.takeWhile { it.id != current.id } }
    QuestionCard(
        item = current,
        active = current.id in activeQuestionIds,
        answerEnabled = answerEnabled,
        state = answerStates[current.wireId],
        // Web `AskStepperCard`: "k of n" beside the heading, the review step
        // (no index) says how many questions it closes.
        stepLabel = when {
            total <= 1 -> null
            current.index != null -> "${current.index} of $total"
            else -> "$total questions"
        },
        stepHeading = if (current.index != null) "Question" else "Review answers",
        priorSteps = prior,
        priorAnswers = prior.map { stepAnswer(it, answerLabels) },
        editableSteps = editable,
        onEditStep = onEditStep,
        localAnswer = answerLabels[current.wireId],
        onAnswer = { keys, text -> onAnswer(current, keys, text) },
    )
}

/** A step's answer for display: the desktop-resolved text, else what this
 *  client picked (EXP-588); null = answered elsewhere, unknown here. */
private fun stepAnswer(step: AgentFeedItem.Question, answerLabels: Map<String, String>): String? =
    step.answer?.takeIf { it.isNotBlank() } ?: answerLabels[step.wireId]

/** One already-answered step of a stepper: the question on the left, folded
 *  to one line, the answer on the right (web `AnsweredStepRow` parity).
 *  EXP-820: with [onEdit] the row is a button that re-opens the step, and
 *  says so with a trailing pencil. */
@Composable
private fun AnsweredStepRow(
    step: AgentFeedItem.Question,
    answer: String?,
    onEdit: (() -> Unit)? = null,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .then(
                if (onEdit != null) {
                    Modifier
                        .clip(RoundedCornerShape(DesignTokens.Radius.Sm))
                        .clickable(role = Role.Button, onClick = onEdit)
                } else {
                    Modifier
                },
            ),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(
            ExpIcons.uiCheck,
            contentDescription = null,
            modifier = Modifier.size(13.dp).padding(top = 1.dp),
            tint = LiveGreen,
        )
        Text(
            step.header?.takeIf { it.isNotBlank() } ?: step.text,
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            answer?.takeIf { it.isNotBlank() } ?: PlanCard.Copy.ANSWERED,
            modifier = Modifier.widthIn(max = 180.dp),
            style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.Medium),
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            textAlign = TextAlign.End,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        if (onEdit != null) {
            Icon(
                ExpIcons.uiEdit,
                contentDescription = "Change answer",
                modifier = Modifier.size(12.dp).padding(top = 1.dp),
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            )
        }
    }
}

/** EXP-820: the ask's CURRENT step folded to one muted line while an earlier
 *  step is being re-answered; tapping it returns to the current step. */
@Composable
private fun FoldedStepRow(step: AgentFeedItem.Question, onClick: (() -> Unit)?) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .then(
                if (onClick != null) {
                    Modifier
                        .clip(RoundedCornerShape(DesignTokens.Radius.Sm))
                        .clickable(role = Role.Button, onClick = onClick)
                } else {
                    Modifier
                },
            ),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(
            ExpIcons.uiChevronRight,
            contentDescription = null,
            modifier = Modifier.size(13.dp),
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        )
        Text(
            step.header?.takeIf { it.isNotBlank() } ?: step.text,
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

// Every step of a fully answered ask, each with the answer it got. EXP-820:
// until the ask COMPLETES (its submit step resolves) the agent is still
// working through it — the spinner says so — and a step can still be
// re-opened for a new answer ([editable]).
@Composable
private fun AnsweredAskCard(
    steps: List<AgentFeedItem.Question>,
    answerLabels: Map<String, String>,
    complete: Boolean,
    editable: Set<String>,
    onEditStep: (AgentFeedItem.Question) -> Unit,
) {
    AskCard(
        plan = false,
        heading = "Question",
        meta = steps.size.takeIf { it > 1 }?.let { "$it questions" },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            steps.forEach { step ->
                val onEdit = if (step.wireId in editable) ({ onEditStep(step) }) else null
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .then(
                            if (onEdit != null) {
                                Modifier
                                    .clip(RoundedCornerShape(DesignTokens.Radius.Sm))
                                    .clickable(role = Role.Button, onClick = onEdit)
                            } else {
                                Modifier
                            },
                        ),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Text(
                        step.header?.takeIf { it.isNotBlank() } ?: step.text,
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.Top,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Box(modifier = Modifier.weight(1f)) {
                            AnsweredRow(stepAnswer(step, answerLabels))
                        }
                        if (onEdit != null) {
                            Icon(
                                ExpIcons.uiEdit,
                                contentDescription = "Change answer",
                                modifier = Modifier.size(12.dp).padding(top = 1.dp),
                                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                            )
                        }
                    }
                }
            }
            if (!complete) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(12.dp),
                        strokeWidth = 2.dp,
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                    Text(
                        "Waiting for the agent…",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    )
                }
            }
        }
    }
}

/** N-12: an AskCard drawn inside THE Dock's sheet: no glass, no header. */
internal val LocalAskCardPlain = androidx.compose.runtime.staticCompositionLocalOf { false }

/** #EXP-1464 (chat-row-action.json): the trailing slot of an [AskCard]'s
 *  label line (an expanded session row's `Open chat`); null = none. */
internal val LocalAskCardTrailing = androidx.compose.runtime.compositionLocalOf<(@Composable () -> Unit)?> { null }

/**
 * EXP-1191: the ask's chrome, web `AskCard` parity — ONE glass card (12dp
 * padding) holding ONE top-aligned row: the 14dp glyph (a question's semantic
 * yellow help, a plan's glyph in the primary paint — EXP-820: never blue)
 * nudged 2dp down onto the first text line, then the column every line of
 * the card lives in, so the options indent under the text, not the glyph.
 * [heading] (12sp medium, tinted like the glyph) and the stepper's [meta]
 * caption sit 4dp above the content.
 */
@Composable
internal fun AskCard(
    plan: Boolean,
    heading: String?,
    meta: String?,
    modifier: Modifier = Modifier,
    /** #EXP-1561 (waiting-cards.json DISMISS): THE × at the top-right. */
    onDismiss: (() -> Unit)? = null,
    /** #EXP-1562: a header chip scrolled here: the focus ring, fading out. */
    highlighted: Boolean = false,
    /** #NEW-146 (elicitation-card.json): a glyph before [heading] (the
     *  asking server's `icons.server`), in the heading's tint. */
    headingIcon: androidx.compose.ui.graphics.vector.ImageVector? = null,
    headingTestTag: String? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    // N-12: inside THE Dock's sheet the header is the sheet's own; the card
    // draws its content alone.
    if (LocalAskCardPlain.current) {
        Column(modifier = modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) { content() }
        return
    }
    val tint = if (plan) MaterialTheme.colorScheme.primary else DesignTokens.Semantic.Yellow
    // #EXP-1562: the 2dp focus ring; lit fast, fading out slow (web 150 / 500 ms).
    val ringAlpha by androidx.compose.animation.core.animateFloatAsState(
        targetValue = if (highlighted) 1f else 0f,
        animationSpec = tween(if (highlighted) 150 else 500),
        label = "card-highlight",
    )
    val ringShape = RoundedCornerShape(GlassTokens.CardRadius)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .glassCard()
            .then(
                if (ringAlpha > 0f) {
                    Modifier.border(2.dp, DesignTokens.Palette.Ring.copy(alpha = ringAlpha), ringShape)
                } else {
                    Modifier
                },
            )
            .padding(12.dp),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            if (plan) ExpIcons.codingPlan else ExpIcons.uiHelp,
            contentDescription = null,
            modifier = Modifier.padding(top = 2.dp).size(14.dp),
            tint = tint,
        )
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            val trailing = LocalAskCardTrailing.current
            // #EXP-1464: a question card carrying a trailing link names
            // itself (`Question`, the glyph's tint) left of it.
            val heading = heading ?: if (trailing != null && !plan) com.exponential.app.domain.AskDock.Copy.QUESTION else null
            if (heading != null || meta != null || trailing != null) {
                Row(
                    modifier = if (trailing != null) Modifier.fillMaxWidth() else Modifier,
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (heading != null && headingIcon != null) {
                        Row(
                            modifier = Modifier.weight(1f, fill = trailing != null)
                                .then(if (headingTestTag != null) Modifier.testTag(headingTestTag) else Modifier),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Icon(headingIcon, contentDescription = null, modifier = Modifier.size(12.dp), tint = tint)
                            Text(
                                heading,
                                style = MaterialTheme.typography.labelSmall.copy(
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.Medium,
                                ),
                                color = tint,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    } else if (heading != null) {
                        Text(
                            heading,
                            // A trailing link sits at the line's end.
                            modifier = Modifier.weight(1f, fill = trailing != null),
                            style = MaterialTheme.typography.labelSmall.copy(
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium,
                            ),
                            color = tint,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (meta != null) {
                        Text(
                            meta,
                            modifier = Modifier.weight(1f, fill = false),
                            style = MaterialTheme.typography.labelSmall.copy(fontSize = 11.sp),
                            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (trailing != null) {
                        if (heading == null) Spacer(Modifier.weight(1f))
                        trailing()
                    }
                }
            }
            // The slot is this card's own: nothing inside inherits it.
            androidx.compose.runtime.CompositionLocalProvider(LocalAskCardTrailing provides null) { content() }
        }
        if (onDismiss != null) CardDismissButton(onDismiss)
    }
}

/** #EXP-1561 (waiting-cards.json DISMISS): the card's ONE small ghost ×
 *  (`icons.dismiss`, `copy.dismiss`, `testIds.dismiss`), the unqueue ×'s size;
 *  a press dismisses at once. */
@Composable
internal fun CardDismissButton(
    onDismiss: () -> Unit,
    /** Into a card's corner; off in a row (#EXP-1662's plan row). */
    corner: Boolean = true,
) {
    Box(
        modifier = Modifier
            .then(if (corner) Modifier.offset(x = 4.dp, y = (-4).dp) else Modifier)
            .size(24.dp)
            .clip(CircleShape)
            .clickable(
                role = Role.Button,
                onClickLabel = com.exponential.app.domain.WaitingCards.Copy.DISMISS,
                onClick = onDismiss,
            )
            .testTag(com.exponential.app.domain.WaitingCards.TestIds.DISMISS),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            ExpIcons.uiClose,
            contentDescription = com.exponential.app.domain.WaitingCards.Copy.DISMISS,
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            modifier = Modifier.size(12.dp),
        )
    }
}

/** #EXP-1561: a DISMISSED card = ONE quiet muted line in THE card frame
 *  (`testIds.dismissed`): the kind icon, `copy.dismissed`, the card's title,
 *  truncated; no body, no ×, no options (the superseded line's look). */
@Composable
internal fun DismissedCardLine(plan: Boolean, title: String, modifier: Modifier = Modifier) {
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
    val tint = if (plan) MaterialTheme.colorScheme.primary else DesignTokens.Semantic.Yellow
    Row(
        modifier = modifier
            .fillMaxWidth()
            .glassCard()
            .alpha(0.8f)
            .padding(horizontal = 12.dp, vertical = 10.dp)
            .testTag(com.exponential.app.domain.WaitingCards.TestIds.DISMISSED),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            if (plan) ExpIcons.codingPlan else ExpIcons.uiHelp,
            contentDescription = null,
            tint = tint,
            modifier = Modifier.size(14.dp),
        )
        Row(
            modifier = Modifier.weight(1f),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                com.exponential.app.domain.WaitingCards.Copy.DISMISSED,
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Medium),
                color = muted,
                maxLines = 1,
            )
            if (title.isNotEmpty()) {
                Text(
                    title,
                    modifier = Modifier.weight(1f, fill = false),
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp),
                    color = muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** #EXP-1561: THE dismiss path a host offers its WAITING cards
 *  (`sessions.answer({messageId, dismissed: true})`); null = no ×. */
internal val LocalCardDismiss =
    androidx.compose.runtime.compositionLocalOf<((messageId: String, settled: (Boolean) -> Unit) -> Unit)?> { null }

/** #EXP-1562 (waiting-cards.json CHIPS): the card id a waiting chip scrolled
 *  to; THE card with that id wears the focus ring (null = none). */
internal val LocalCardHighlight = androidx.compose.runtime.compositionLocalOf<String?> { null }

/** #EXP-1562: a waiting chip's pick: scroll the conversation to card [id]
 *  ([nonce] = a fresh pick of the same card scrolls again). waiting-cards.json
 *  DEEP LINKS: THE pending deep link, taken at [takenAtMs] (uptime): the
 *  transcript drives it ([rememberDeepLink]) and reports it settled through
 *  [LocalCardScrollSettled]. */
data class CardScrollRequest(
    val id: String,
    val nonce: Int,
    val takenAtMs: Long = android.os.SystemClock.uptimeMillis(),
)

/** DEEP LINKS: the transcript's word that the pending link settled (rang,
 *  missing, or dropped by the reader's own scroll); the host clears it. */
internal val LocalCardScrollSettled = androidx.compose.runtime.compositionLocalOf<((CardScrollRequest) -> Unit)?> { null }

/** DEEP LINKS: whether the chat around this feed holds older MESSAGES than it
 *  loaded (a card older than the newest page pages in through Load earlier). */
val LocalChatMessagesMore = androidx.compose.runtime.compositionLocalOf { false }

/** #EXP-1562: the pending scroll request the conversation list consumes. */
/** #EXP-1732: rows a host draws at the END of a session view's main
 *  transcript, and under its empty-feed placeholder (a chat root's settled
 *  suggestions card); null = none. */
internal val LocalFeedFooter = androidx.compose.runtime.compositionLocalOf<(@Composable () -> Unit)?> { null }

/** #EXP-1380: the chat around this feed widens its loaded MESSAGES with every
 *  Load earlier here (TS `loadEarlierMessages`); null = no chat (a raw session). */
val LocalLoadEarlierMessages = androidx.compose.runtime.compositionLocalOf<(() -> Unit)?> { null }

internal val LocalCardScrollRequest = androidx.compose.runtime.compositionLocalOf<CardScrollRequest?> { null }

// An interactive question (EXP-78): AskUserQuestion step / plan approval. While
// the card is answerable, option rows send their keys in ONE semantic `answer`
// frame keyed by the card's wire id; stale, view-only and id-less cards render
// options as plain rows. A tapped card locks IMMEDIATELY (EXP-249) and stays
// locked through the desktop's answer_ack, so an answer can never be
// double-sent. planMode cards (EXP-97) get a dedicated "Plan ready"
// presentation with the first option as the primary approve action and the plan
// rendered as markdown — labels/keys always come from the wire options.
// EXP-820: the card is the WHOLE input while it waits (the composer hides): a
// free-text row ("Type something.") and a plan's reject row expand an inline
// field in place of the composer, and an answered step of an open ask
// re-opens for a new answer ([editing]).
@Composable
internal fun QuestionCard(
    item: AgentFeedItem.Question,
    /** Still answerable per the feed — the session is blocked on this card. */
    active: Boolean,
    /** Live (and not ended) — whether this client may answer at all. */
    answerEnabled: Boolean,
    /** This client's send state — non-null means the card is locked. */
    state: AnswerState?,
    /** The stepper's "2 of 3" caption beside the heading (web `meta`). */
    stepLabel: String?,
    onAnswer: (List<String>, String?) -> Unit,
    /** EXP-820: (reject key, feedback) — a plan rejected WITH text: the key
     *  answers the card and the text goes out as the next message. */
    onPlanFollowUp: (String, String) -> Unit = { _, _ -> },
    /** The ask's already-answered steps, summarized above this one (EXP-588). */
    priorSteps: List<AgentFeedItem.Question> = emptyList(),
    /** Per prior step: its answer text, or null when unknown here. */
    priorAnswers: List<String?> = emptyList(),
    /** EXP-820: answered steps AFTER this one (an earlier step re-opened for
     *  editing sits above them), summarized under the options. */
    trailingSteps: List<AgentFeedItem.Question> = emptyList(),
    trailingAnswers: List<String?> = emptyList(),
    /** EXP-820: wire ids of the answered steps that may be re-opened. */
    editableSteps: Set<String> = emptySet(),
    onEditStep: (AgentFeedItem.Question) -> Unit = {},
    /** EXP-820: this card is an already-answered step re-opened for a new
     *  answer — the options render although resolved, the recorded answer
     *  pre-selected. */
    editing: Boolean = false,
    /** EXP-820: while editing, the ask's current step folded to one line. */
    foldedCurrent: AgentFeedItem.Question? = null,
    onBackToCurrent: (() -> Unit)? = null,
    /** What this client picked for THIS card — the resolved row's fallback
     *  when the desktop's resolution carried no answer text (EXP-588). */
    localAnswer: String? = null,
    /** A stepper step's heading when the question carries no header (web
     *  `Question` / `Review answers`). */
    stepHeading: String? = null,
) {
    // Both keyed on the card id: the stepper reuses ONE card slot across the
    // ask's steps, so an unkeyed `expanded` leaked a "Show more" from a long
    // step onto the next one (EXP-274).
    var expanded by remember(item.id) { mutableStateOf(false) }
    val recorded = item.answer?.takeIf { it.isNotBlank() } ?: localAnswer
    // EXP-820: a re-opened step starts from what it was answered with — the
    // matching rows selected, a typed answer back in its inline field.
    val typed = if (editing) typedAnswer(item, recorded) else null
    var picked by remember(item.id, editing) {
        mutableStateOf(if (editing) recordedKeys(item, recorded) else emptySet())
    }
    // EXP-820: the option whose inline field is open, and its text.
    var inlineKey by remember(item.id, editing) {
        mutableStateOf(if (typed != null) item.options.firstOrNull { it.freeText }?.key else null)
    }
    var inlineText by remember(item.id, editing) { mutableStateOf(typed.orEmpty()) }
    // A Failed state does NOT lock (EXP-334) — the card is answerable again
    // and renders the retry hint below instead of the sent row.
    val locked = state.locksCard()
    val answerable = active && answerEnabled && !locked
    // N-12: inside THE Dock's sheet the whole body shows (the sheet scrolls).
    val docked = LocalAskCardPlain.current
    // Web `AskCard` parity (EXP-1191): ONE glass card, the glyph INSIDE it
    // beside the text, everything else — heading, body, options, status
    // lines — in the column the glyph leads, so options indent under the text.
    AskCard(
        plan = item.planMode,
        heading = if (item.planMode) "Plan ready" else item.header?.takeIf { it.isNotBlank() } ?: stepHeading,
        meta = stepLabel,
        // EXP-627: the store slide's pop-out rect is measured off the
        // question card (`PopRects`), iOS parity.
        modifier = Modifier.testTag("agent-feed-question"),
    ) {
        if (priorSteps.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                priorSteps.forEachIndexed { position, step ->
                    AnsweredStepRow(
                        step,
                        priorAnswers.getOrNull(position),
                        onEdit = if (step.wireId in editableSteps) ({ onEditStep(step) }) else null,
                    )
                }
            }
        }
        if (docked || item.planMode) {
            // The plan is GFM markdown — always fully rendered, never
            // folded behind a Show more (EXP-197).
            MarkdownView(item.text)
        } else {
            FoldableMarkdown(item.text, expanded) { expanded = !expanded }
        }
        if (item.resolved && !editing) {
            // Resolved (EXP-197/EXP-249): the answer replaces the options.
            Box(Modifier.padding(top = 4.dp)) { AnsweredRow(recorded) }
        } else Column(
            // Web `mt-2 gap-1`: the options 8dp under the body (the
            // column's 4dp + this 4dp), stacked 4dp apart.
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            // EXP-788: ONE option list on every client — full-width
            // buttons with a numbered chip (1..9, the row's POSITION, the
            // digit a keyboard client presses), the description under the
            // label, and the plan's plain "Yes" (index 0 since EXP-788)
            // promoted as the primary button. EXP-820: a free-text row
            // and the plan's reject row (its LAST option) open an inline
            // field under themselves instead of sending at once.
            val options = item.options
            options.forEachIndexed { index, option ->
                val selected = option.key in picked
                val planReject = item.planMode && index == options.lastIndex
                val inline = option.freeText || planReject
                val fieldOpen = inline && inlineKey == option.key
                QuestionOptionButton(
                    option = option,
                    ordinal = index + 1,
                    primary = item.planMode && index == 0,
                    selected = selected || fieldOpen,
                    checked = if (item.multiSelect) selected else null,
                    enabled = answerable,
                    dimmed = locked,
                    onClick = {
                        when {
                            // Tapping the row again folds its field.
                            inline -> inlineKey = if (fieldOpen) null else option.key
                            item.multiSelect -> {
                                // Every picked key goes out at once when the
                                // card submits.
                                picked = if (selected) picked - option.key
                                else picked + option.key
                            }
                            else -> {
                                picked = setOf(option.key)
                                onAnswer(listOf(option.key), null)
                            }
                        }
                    },
                )
                if (fieldOpen) {
                    val text = inlineText.trim()
                    InlineAnswerField(
                        value = inlineText,
                        onValueChange = { inlineText = it },
                        placeholder = if (planReject) PLAN_FEEDBACK_PLACEHOLDER else FREE_TEXT_ANSWER_PLACEHOLDER,
                        // A plan's reject sends with or without feedback
                        // (empty = the plain reject the row used to be); a
                        // typed answer needs text.
                        sendEnabled = answerable && (planReject || text.isNotEmpty()),
                        onSend = {
                            when {
                                planReject && text.isNotEmpty() -> onPlanFollowUp(option.key, text)
                                planReject -> onAnswer(listOf(option.key), null)
                                item.multiSelect -> onAnswer((picked + option.key).toList(), text)
                                else -> onAnswer(listOf(option.key), text)
                            }
                        },
                    )
                }
            }
            if (item.multiSelect && (answerable || locked)) {
                // One frame carrying every picked key — plus the free-text
                // row when its field holds a reply (EXP-820).
                val freeKey = inlineKey?.takeIf { inlineText.isNotBlank() }
                val keys = picked.toList() + listOfNotNull(freeKey)
                val enabled = answerable && keys.isNotEmpty()
                GlassPill(
                    "Submit",
                    size = PillSize.Sm,
                    mode = PillMode.Select,
                    selected = true,
                    enabled = enabled,
                    onClick = { onAnswer(keys, freeKey?.let { inlineText.trim() }) },
                )
            }
            if (editing && onBackToCurrent != null) {
                TextButton(
                    onClick = onBackToCurrent,
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                    modifier = Modifier.height(28.dp),
                ) {
                    Text(
                        BACK_TO_CURRENT_STEP_LABEL,
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                    )
                }
            }
        }
        if (trailingSteps.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                trailingSteps.forEachIndexed { position, step ->
                    AnsweredStepRow(
                        step,
                        trailingAnswers.getOrNull(position),
                        onEdit = if (step.wireId in editableSteps) ({ onEditStep(step) }) else null,
                    )
                }
            }
        }
        if (foldedCurrent != null) {
            FoldedStepRow(foldedCurrent, onClick = onBackToCurrent)
        }
        if (locked) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                // Locked until the synced row flips: ONE in-flight caption
                // ×4 (plan-card.json `copy.answering`, web `AskPrompt`).
                CircularProgressIndicator(
                    modifier = Modifier.size(12.dp),
                    strokeWidth = 2.dp,
                    color = MaterialTheme.colorScheme.onSurface,
                )
                Text(
                    PlanCard.Copy.ANSWERING,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                )
            }
        } else if (state == AnswerState.Failed && answerable) {
            // The optimistic lock expired with no `answer_ack` — say WHY
            // the step re-surfaced instead of silently rolling back
            // (EXP-334, web parity).
            Text(
                "No confirmation from the desktop. Pick again to retry.",
                style = MaterialTheme.typography.labelSmall,
                color = ConnectingYellow,
            )
        } else if (active && !answerEnabled) {
            Text(
                if (item.planMode) {
                    "Waiting for approval. You're viewing read-only."
                } else {
                    "Waiting for an answer. You're viewing read-only."
                },
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            )
        }
    }
}

/** EXP-820: the option keys a recorded answer names — the rows whose label
 *  equals it (a multi-select answer lists its labels joined by ", ") — or,
 *  when no label matches, the free-text row that carried a typed answer. */
private fun recordedKeys(item: AgentFeedItem.Question, answer: String?): Set<String> {
    if (answer.isNullOrBlank()) return emptySet()
    val parts = if (item.multiSelect) answer.split(", ") else listOf(answer)
    val keys = item.options.filter { it.label in parts }.map { it.key }.toSet()
    if (keys.isNotEmpty()) return keys
    return setOfNotNull(item.options.firstOrNull { it.freeText }?.key)
}

/** EXP-820: the recorded answer when it was TYPED — no option label matches
 *  it and the card has a free-text row to hold it; null otherwise. */
private fun typedAnswer(item: AgentFeedItem.Question, answer: String?): String? {
    if (answer.isNullOrBlank()) return null
    if (item.options.none { it.freeText }) return null
    val parts = if (item.multiSelect) answer.split(", ") else listOf(answer)
    return if (item.options.any { it.label in parts }) null else answer
}

/**
 * EXP-820: the inline field a free-text or plan-reject row opens — the
 * composer's own look (a borderless glass field, the round Send glyph), taking
 * focus (and the keyboard) as it appears; the IME's Send action is the button.
 */
@Composable
private fun InlineAnswerField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    sendEnabled: Boolean,
    onSend: () -> Unit,
) {
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(Unit) { focusRequester.requestFocus() }
    val shape = RoundedCornerShape(GlassTokens.RowRadius)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(GlassTokens.RowFill, shape)
            .border(GlassTokens.Hairline, GlassTokens.StrokeActive, shape)
            .padding(start = 4.dp, end = 2.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        GlassTextField(
            value = value,
            onValueChange = onValueChange,
            modifier = Modifier
                .weight(1f)
                .focusRequester(focusRequester),
            placeholder = placeholder,
            maxLines = 4,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
            keyboardActions = KeyboardActions(onSend = { if (sendEnabled) onSend() }),
            containerColor = Color.Transparent,
            // The row owns the chrome; the field is just its text.
            bordered = false,
        )
        ComposerSubmitButton(
            ExpIcons.uiSubmit,
            contentDescription = "Send",
            onClick = onSend,
            enabled = sendEnabled,
        )
    }
}

// The chosen answer of a resolved card — a dismissed ask carries none.
@Composable
internal fun AnsweredRow(answer: String?) {
    Row(
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(
            ExpIcons.uiCheck,
            contentDescription = null,
            modifier = Modifier.size(13.dp).padding(top = 1.dp),
            tint = LiveGreen,
        )
        SelectionContainer {
            Text(
                answer?.takeIf { it.isNotBlank() } ?: PlanCard.Copy.ANSWERED,
                style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.Medium),
                color = MaterialTheme.colorScheme.onSurface,
            )
        }
    }
}

/**
 * EXP-788: one option of a question or plan card as a REAL button — the same
 * row web, iOS and the IDE draw. [ordinal] is the row's 1-based position; it
 * is chipped for 1..9 only (the digits a keyboard client can press), a longer
 * list keeps its rows bare. EXP-820 (styleguide, no blue): [primary] (the
 * plan's plain "Yes") is the app's ONE emphatic paint — the solid primary fill
 * with dark content, like `glassButton(primary = true)` — and a [selected]
 * row lifts to the glass active fill + stroke. A multi-select row leads with
 * its checkbox ([checked]); the number chip TRAILS every row (EXP-1191).
 */
@Composable
internal fun QuestionOptionButton(
    option: QuestionOption,
    ordinal: Int,
    primary: Boolean,
    selected: Boolean,
    checked: Boolean?,
    enabled: Boolean,
    /** Locked: the answer is out and the row waits on the ack. */
    dimmed: Boolean,
    onClick: () -> Unit,
    /** EXP-1280 (plan-card.json `card`): a picked SINGLE-choice row trails a
     *  foreground check (no leading dot). */
    trailingCheck: Boolean = false,
    /** EXP-1280: a CLOSED card's row — true = a pick (a leading emerald check
     *  on the active fill), false = the rest (muted at `inertOpacity`, no
     *  fill); null = a live row. */
    closed: Boolean? = null,
) {
    val shape = RoundedCornerShape(PlanCard.Look.ROW_RADIUS.dp)
    val content = if (primary) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface
    val rest = closed == false
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .alpha(if (dimmed) PlanCard.Look.INERT_OPACITY else 1f)
            .clip(shape)
            .background(
                when {
                    primary -> MaterialTheme.colorScheme.primary
                    rest -> Color.Transparent
                    selected || closed == true -> GlassTokens.RowFillActive
                    else -> GlassTokens.RowFill
                },
                shape,
            )
            .then(
                // The solid primary fill has no hairline (the pill's rule);
                // an outline row wears the glass card stroke (web `outline`).
                if (primary || rest) {
                    Modifier
                } else {
                    Modifier.border(
                        GlassTokens.Hairline,
                        if (selected || closed == true) GlassTokens.StrokeActive else GlassTokens.StrokeCard,
                        shape,
                    )
                },
            )
            .then(
                if (enabled && closed == null) Modifier.clickable(role = Role.Button, onClick = onClick) else Modifier,
            )
            .heightIn(min = PlanCard.Look.ROW_MIN_HEIGHT.dp)
            .padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (closed != null) {
            // The closed look (web `PlanCardOptions` closed): the check slot
            // stays reserved so the labels line up.
            Box(Modifier.size(14.dp), contentAlignment = Alignment.Center) {
                if (closed) {
                    Icon(ExpIcons.uiCheck, contentDescription = null, modifier = Modifier.size(14.dp), tint = LiveGreen)
                }
            }
        } else if (checked != null) {
            // Multi-select: THE square checkbox (web `CheckboxMark`).
            ExpCheckbox(checked)
        }
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                option.label,
                style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.Medium),
                color = if (rest) MaterialTheme.colorScheme.onSurfaceVariant else content,
                modifier = if (rest) Modifier.alpha(PlanCard.Look.INERT_OPACITY) else Modifier,
            )
            option.description?.takeIf { it.isNotBlank() }?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.labelSmall,
                    color = content.copy(alpha = if (primary) TextEmphasis.Secondary else TextEmphasis.Tertiary),
                    modifier = if (rest) Modifier.alpha(PlanCard.Look.INERT_OPACITY) else Modifier,
                )
            }
        }
        if (trailingCheck) {
            Icon(ExpIcons.uiCheck, contentDescription = null, modifier = Modifier.size(14.dp), tint = content)
        }
        if (ordinal in 1..9) {
            // EXP-1191 (web `kbd` parity): the number key TRAILS the row — a
            // small outlined chip (radius 4, 1dp stroke), monospace 10sp,
            // 16dp tall, muted; on the primary row primary-foreground /30.
            val chipShape = RoundedCornerShape(4.dp)
            Box(
                modifier = Modifier
                    .height(16.dp)
                    .border(
                        1.dp,
                        if (primary) content.copy(alpha = 0.3f) else GlassTokens.StrokeCard,
                        chipShape,
                    )
                    .padding(horizontal = 4.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    "$ordinal",
                    // The digit a keyboard client presses — monospace, like
                    // every other key in the app (web `font-mono`).
                    style = MaterialTheme.typography.labelSmall.copy(
                        fontFamily = ExpMono,
                        fontWeight = FontWeight.Normal,
                        fontSize = 10.sp,
                        lineHeight = 16.sp,
                    ),
                    color = if (primary) content.copy(alpha = 0.8f) else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

// A permission prompt the agent hit (EXP-249) — the card itself has nothing to
// press (the desktop TUI owns the decision), but a reply typed below reaches
// the same prompt, so say so instead of dead-ending the viewer (EXP-529).
/**
 * A transient API error the agent hit mid-turn (`api_error`): a quiet inline
 * row — never the rate-limit banner, never a wall. The message is the CLI's
 * own words, shown as plain text (not markdown); [errorType] trails it dimmer.
 */
@Composable
private fun ApiErrorRow(message: String, errorType: String?) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            ExpIcons.uiWarning,
            contentDescription = null,
            modifier = Modifier.padding(top = 2.dp).size(12.dp),
            tint = MaterialTheme.colorScheme.error.copy(alpha = 0.7f),
        )
        Text(
            message,
            style = MaterialTheme.typography.bodySmall,
            color = muted,
            modifier = Modifier.weight(1f),
        )
        if (!errorType.isNullOrBlank()) {
            Text(
                remember(errorType) { errorType.replace('_', ' ') },
                style = MaterialTheme.typography.labelSmall,
                color = muted.copy(alpha = TextEmphasis.Tertiary),
                modifier = Modifier.padding(top = 1.dp),
            )
        }
    }
}

@Composable
private fun PermissionRow(tool: String, detail: String?, showHint: Boolean) {
    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(
                ExpIcons.uiPrivate,
                contentDescription = null,
                modifier = Modifier.size(12.dp),
                tint = ConnectingYellow,
            )
            Text(
                "Permission · $tool",
                style = transcriptToolStyle(),
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (!detail.isNullOrBlank()) {
                Text(
                    remember(detail) { middleTruncate(detail) },
                    style = MaterialTheme.typography.labelSmall.copy(fontFamily = ExpMono),
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
            }
        }
        if (showHint) {
            Text(
                "Approve on the desktop, or reply below to continue.",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                modifier = Modifier.padding(start = 20.dp),
            )
        }
    }
}

/**
 * EXP-916: one row of a LANE's projection ([projectLaneRows]) — an
 * edited-files card, a run of our own MCP calls (EXP-948), or the single item's
 * own row. A lane holds no generic tool runs and no nested subagents, so those
 * never reach here.
 */
@Composable
private fun LaneRow(
    row: AgentFeedRow,
    liveItemId: Long?,
    live: Boolean,
    nested: Boolean = false,
    /** #EXP-1736: the bubble's name line ([laneTranscriptLayout]). */
    author: String? = null,
    /** #EXP-1876: the bubble's tail (a group's first message). */
    tail: Boolean = false,
    /** #EXP-2074: a narration's Express FINAL ([laneNarrationFinal]). */
    final: Boolean = !live,
) {
    when (row) {
        is AgentFeedRow.Edits -> EditedFilesCard(items = row.items, liveItemId = liveItemId)
        is AgentFeedRow.ExpRun -> ExpToolGroupRow(items = row.items, nested = nested)
        is AgentFeedRow.Single -> SubagentItemRow(row.item, live = live, nested = nested, author = author, tail = tail, final = final)
        else -> Unit
    }
}

// EXP-773: one row of a subagent's conversation — its prose, a turn addressed
// to it, or one of its tool calls. Anything else a group somehow collected
// renders nothing rather than breaking the feed. `live` = the RUN still
// lives: an ended session's open reasoning never shimmers (main-site rule).
@Composable
private fun SubagentItemRow(
    item: AgentFeedItem,
    live: Boolean,
    nested: Boolean = false,
    author: String? = null,
    tail: Boolean = false,
    /** #EXP-2074: the narration's Express FINAL ([laneNarrationFinal]). */
    final: Boolean = !live,
) {
    when (item) {
        is AgentFeedItem.Tool -> ToolRow(item, nested = nested)
        // #EXP-2074 (chat-express.json WHICH ROWS): a subagent's narration
        // is agent text: THE main lane's path (key `n:<session>:<messageId>`,
        // one sender group, presses through the feed's handler).
        is AgentFeedItem.Narration -> ExpressNarration(
            item,
            final = final,
            author = author,
            tail = tail,
            modifier = if (nested) Modifier.padding(vertical = 5.dp) else Modifier,
        ) { text, _ -> MarkdownView(text, softBreaksAsNewlines = true) }
        is AgentFeedItem.ApiError -> ApiErrorRow(item.message, item.errorType)
        is AgentFeedItem.UserMessage -> UserMessageBubble(item.text, nested = nested, at = item.at, tail = tail)
        is AgentFeedItem.Thought -> ThoughtRow(item, running = live && !item.ended)
        else -> Unit
    }
}

/**
 * One tool call. EXP-846: a call to one of OUR tools renders as itself
 * ([ExpToolCallRow]) — the Exponential mark, the caption in the tense the call
 * is in, and what came back; every other tool keeps the generic wrench row.
 */
@Composable
private fun ToolRow(
    item: AgentFeedItem.Tool,
    nested: Boolean = false,
    /** EXP-895: this call is the ONE still running ([liveToolRowId]). The
     *  transcript runs inside the flow, so this row — and only this row — opens
     *  itself. */
    live: Boolean = false,
) {
    // #EXP-1864 (`notices`): `Ended turn quietly` is THE inline marker on its
    // own line, never a trace beside the avatar.
    val notice = remember(item.name) { TranscriptGrouping.traceNotice(item.name) }
    if (notice != null) {
        FeedMarkerRow(notice, testTag = "session-notice-marker")
        return
    }
    // EXP-1279: a code-mode call is its Script card, the calls it made
    // grouped by tool.
    if (item.isScriptCall) {
        val card = remember(item) { ScriptCards.of(item.scriptCardInput()) }
        ScriptCardView(
            card = card,
            running = !item.settled,
            failed = item.failed,
            source = item.script?.source,
            modifier = if (nested) Modifier.padding(vertical = 2.dp) else Modifier,
        )
        return
    }
    // EXP-1241: a SETTLED comment call is the comment itself, in the comment
    // look; running or failed it keeps its ordinary row.
    if (isCommentCallCard(item)) {
        Box(modifier = if (nested) Modifier.padding(vertical = 2.dp) else Modifier) { CommentCallRow(item) }
        return
    }
    val exp = remember(item.name, item.settled) {
        ExpToolDisplay.forName(item.name, item.settled)
    }
    if (exp != null) {
        ExpToolCallRow(item = item, display = exp, nested = nested, live = live)
        return
    }
    TraceToolRow(item = item, live = live)
}

/**
 * EXP-1324: one tool call as its Trace line (`Trace.tool`): the kind's icon,
 * "Running ./gradlew …" (shimmering) → "Ran ./gradlew …", rose when it
 * failed. A settled call that printed is COLLAPSIBLE and opens onto its
 * output in THE CodeBlock (`execute` = the `ansi` Terminal pattern, a failed
 * call the destructive block). A settled `execute` whose output parses as a
 * test run with failures IS the failed-tests line instead ("Failed: 1 of 12
 * tests in StartupBenchmark"), its content the output.
 *
 * EXP-1206: [live] — the ONE call still running ([liveToolRowId]) — is the
 * line ALONE: nothing streams under it, so the transcript never jumps; a
 * settled row's output stays folded until the reader's tap. A call that
 * never settled and is not live reads settled.
 */
@Composable
private fun TraceToolRow(item: AgentFeedItem.Tool, live: Boolean) {
    var open by remember { mutableStateOf(false) }
    val model = remember(item.toolKind, item.settled, item.output, item.name, item.detail, item.failed, live) {
        traceToolModel(item, live)
    }
    val output = item.output
    // #EDE-130: find in chat's marks on the title, and the output's hint.
    val find = LocalFindPaint.current
    val highlight = find?.highlightOf(item.id)
    val hint = find?.outputHint(item.id)
    Trace(size = TraceSize.Sm, modifier = Modifier.testTag("session-tool-line")) {
        if (output == null || live) {
            TraceLine(model, highlight = highlight)
        } else {
            TraceCollapsible(
                open = open,
                onOpenChange = { open = it },
                trigger = { isOpen, toggle ->
                    TraceLine(
                        model,
                        open = isOpen,
                        onClick = toggle,
                        onClickLabel = if (isOpen) "Hide the output" else "Show the output",
                        highlight = highlight,
                        hint = hint,
                    )
                },
            ) {
                CodeBlock(
                    code = output,
                    language = if (item.toolKind == "execute") CodeBlockLanguage.Ansi else CodeBlockLanguage.Plain,
                    destructive = item.failed || model.icon == TraceSpec.ICON_FAILED,
                    scrollToEnd = true,
                    modifier = Modifier.testTag("session-tool-output"),
                )
            }
        }
    }
}

/**
 * EXP-1324: the reasoning line — "Thinking" (shimmering) while the thought
 * is open, "Thought for 5s" once its `ended` landed (`Trace.reasoning`).
 * Never collapsible: no text rides the wire.
 */
@Composable
private fun ThoughtRow(item: AgentFeedItem.Thought, running: Boolean) {
    Trace(size = TraceSize.Sm, modifier = Modifier.testTag("session-thought-line")) {
        TraceLine(TraceModels.reasoning(running, item.durationMs))
    }
}

/**
 * EXP-1324: a subagent as its Trace line — "Running the Explore agent"
 * (shimmering) → "Ran the Explore agent" with the duration as the outline
 * badge (`Trace.subagent`, ticking while it runs); the line opens the
 * subagent's own tab, where its rows live. The label is the agent's TYPE.
 */
@Composable
private fun SubagentLineRow(run: AgentFeedRow.SubagentRun, live: Boolean, onOpen: () -> Unit) {
    val running = live && !run.completed
    val now = rememberTickingNow(running)
    val type = run.agentType.trim()
    val model = TraceModels.subagent(
        label = if (type == SUBAGENT_FALLBACK_TYPE) "" else type,
        running = running,
        failed = false,
        durationMs = if (run.completed || running) run.durationMs(now) else null,
    )
    Trace(size = TraceSize.Sm) {
        TraceLine(
            model,
            badge = true,
            chevron = true,
            onClick = onOpen,
            onClickLabel = run.label,
            modifier = Modifier.testTag("session-subagent-line"),
        )
    }
}

/**
 * EXP-846: one call to an EXPONENTIAL MCP tool. The product's own mark instead
 * of the generic wrench, the contract caption in the tense the call is in
 * ("Creating issue" → "Created issue"), the subject the call named, and — once
 * it settles — a small preview of the row it touched. Nothing is forced: a call
 * whose answer named nothing is the mark and the caption, which already says
 * more than `mcp__exponential__exponential_issues_create` ever did.
 *
 * A FAILED call keeps the generic failed styling (the rose caption): what it
 * was trying to do still reads, what came back is nothing to preview.
 */
@Composable
private fun ExpToolCallRow(
    item: AgentFeedItem.Tool,
    display: ExpToolRow,
    nested: Boolean,
    live: Boolean = false,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .then(if (nested) Modifier.padding(vertical = 2.dp) else Modifier),
    ) {
        // EXP-1324: our call is a Trace line too — the mark, the sentence,
        // the call's `detail` muted after it (#EXP-1756: whatever the
        // publisher put there, a `subjectKey`-less list's `Product Feedback ·
        // 2 new` too, as web, desktop and iOS draw it); rose when it failed,
        // shimmering while it runs.
        val subject = item.detail?.takeIf { it.isNotBlank() }
        Trace(size = TraceSize.Sm, modifier = Modifier.testTag("session-exp-tool-line")) {
            TraceLine(
                title = remember(display.caption, subject) {
                    traceTitleWithSubject(display.caption, subject?.let { middleTruncate(it, EXP_TOOL_SUBJECT_MAX) })
                },
                leading = { ExponentialMark(size = 14.dp) },
                status = when {
                    item.failed -> TraceStatus.Error
                    live && !item.settled -> TraceStatus.Running
                    else -> null
                },
            )
        }
        if (item.settled && !item.failed) {
            if (display.result == ExpToolDisplay.RESULT_RESULTS) {
                // EXP-933: the run published its report — one tap to the
                // Work screen's Results face, not a preview of it.
                val openResults = LocalOpenResults.current
                if (openResults != null) {
                    ExpToolPreviewRow(onClick = openResults) {
                        Icon(
                            ExpIcons.workResults,
                            contentDescription = null,
                            modifier = Modifier.size(12.dp),
                            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                        )
                        Text(
                            OPEN_RESULTS_LABEL,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurface,
                            maxLines = 1,
                        )
                    }
                }
            } else if (display.result == ExpToolDisplay.RESULT_PICTURE) {
                ExpToolPicture(attachmentId = item.preview?.id)
            } else {
                ExpToolPreview(display = display, preview = item.preview)
            }
        }
    }
}

/**
 * EXP-1172: the picture an `exponential_sessions_show` call filed — ONE tile
 * under the row, the run's synced results looked up by the call's answer id
 * (`preview.id`). The Results face's tile at the inline base height, fitted to
 * the column by the same one-factor rule; caption = the call's text, else the
 * label; a tap opens the same full-size viewer. Nothing until the picture
 * synced (an upload in flight) or once it was removed.
 */
@Composable
private fun ExpToolPicture(attachmentId: String?) {
    val results = LocalSessionResults.current
    val entry = remember(results, attachmentId) { sessionResultPicture(results, attachmentId) } ?: return
    InlineResultPicture(
        entry = entry,
        modifier = Modifier
            .padding(start = EXP_TOOL_PREVIEW_INSET, top = 6.dp)
            .testTag("exp-tool-picture"),
    )
}

/**
 * One published picture as the transcript's inline tile (EXP-1172) — fitted to
 * the width at the inline height, opening the full preview. Shared by a
 * settled `sessions_show` row and the chat's pictures (EXP-1175).
 */
@Composable
private fun InlineResultPicture(entry: SessionResultEntry, modifier: Modifier = Modifier) {
    var open by remember { mutableStateOf(false) }
    BoxWithConstraints(
        modifier = Modifier
            .fillMaxWidth()
            .then(modifier),
    ) {
        val available = maxWidth.value.toInt()
        val tileHeight = remember(entry, available) {
            sessionResultTileHeightFitting(listOf(entry), available, SESSION_INLINE_TILE_HEIGHT)
        }
        ResultTile(
            entry = entry,
            tileHeight = tileHeight,
            onOpen = { open = true },
            caption = sessionResultTileCaption(entry),
        )
    }
    if (open) ResultPreviewDialog(entry = entry, onDismiss = { open = false })
}

/** How much of a subject a row shows before it middle-truncates — a title is
 *  not a path, so it gets less room than a file does. */
private const val EXP_TOOL_SUBJECT_MAX = 48

/**
 * EXP-846: what came back, per the contract's result kind — the issue preview
 * an issue-ref pill opens, a PR's link, `N results` for a list, a name chip for
 * everything else that names a row, and nothing at all for `none`.
 */
@Composable
private fun ExpToolPreview(display: ExpToolRow, preview: ToolResultPreview?) {
    val result = preview ?: return
    // EXP-920: an answer that named its entities renders them as chips — one
    // per group, each opening a preview sheet. A pre-EXP-920 publisher sends
    // no refs and the single-subject rendering below stays exactly as it was.
    if (result.refs.isNotEmpty()) {
        EntityRefChips(
            refs = result.refs,
            modifier = Modifier.padding(start = EXP_TOOL_PREVIEW_INSET, top = 4.dp),
        )
        return
    }
    when (display.result) {
        ExpToolDisplay.RESULT_ISSUE -> ExpToolIssuePreview(result)
        ExpToolDisplay.RESULT_PR -> {
            val url = result.url?.takeIf { it.isNotBlank() } ?: return
            val uriHandler = LocalUriHandler.current
            ExpToolPreviewRow(onClick = { uriHandler.openUri(url) }) {
                Icon(
                    ExpIcons.prOpen,
                    contentDescription = null,
                    modifier = Modifier.size(12.dp),
                    tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                )
                Text(
                    remember(url) { middleTruncate(url, EXP_TOOL_SUBJECT_MAX) },
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        ExpToolDisplay.RESULT_LIST -> {
            val count = result.count ?: return
            Text(
                "$count " + if (count == 1) "result" else "results",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                modifier = Modifier.padding(start = EXP_TOOL_PREVIEW_INSET, top = 2.dp),
            )
        }
        // A row that has a NAME: the session, board, action or comment the
        // call touched. Its identifier wins when it has one.
        ExpToolDisplay.RESULT_SESSION,
        ExpToolDisplay.RESULT_BOARD,
        ExpToolDisplay.RESULT_ACTION,
        ExpToolDisplay.RESULT_COMMENT,
        -> {
            val label = result.identifier?.takeIf { it.isNotBlank() }
                ?: result.title?.takeIf { it.isNotBlank() }
                ?: return
            ExpToolPreviewRow(onClick = null) {
                Text(
                    remember(label) { middleTruncate(label, EXP_TOOL_SUBJECT_MAX) },
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        // `results` renders its `Open Results` button in [ExpToolCallRow],
        // `picture` its tile (EXP-1172).
        ExpToolDisplay.RESULT_RESULTS, ExpToolDisplay.RESULT_PICTURE -> Unit
        // `none`, and any result kind a newer contract invents: the caption
        // already said what happened.
        else -> Unit
    }
}

/**
 * EXP-846: the issue a call answered with, as the SAME preview an issue-ref
 * pill opens — the synced row's status glyph, its identifier and title, tapping
 * through to the issue. A preview naming an issue this client has not synced
 * (another team's, a board in the trash) still renders what the answer said,
 * inert: the agent did the thing, and a blank row would deny it.
 */
@Composable
private fun ExpToolIssuePreview(preview: ToolResultPreview) {
    val identifier = preview.identifier?.takeIf { it.isNotBlank() }
    val target = identifier?.let { LocalIssueRefs.current?.resolve(it) }
    val title = target?.title?.takeIf { it.isNotBlank() }
        ?: preview.title?.takeIf { it.isNotBlank() }
    if (identifier == null && title == null) return
    val refs = LocalIssueRefs.current
    // EXP-885: the SHARED chip, so a tool result names an issue exactly like
    // the `#IDENTIFIER` chip in the line above it does — this used to be the
    // preview shell's glass row with its own glyph size and label rung.
    IssueChip(
        identifier = identifier.orEmpty(),
        title = title,
        status = target?.resolvedStatus,
        onClick = if (target != null && refs?.canOpen == true) {
            { refs.onOpen(target) }
        } else {
            null
        },
        modifier = Modifier.padding(start = EXP_TOOL_PREVIEW_INSET, top = 4.dp),
    )
}

/** The shell every settled-call preview sits in: a glass row under the
 *  caption, inset past the mark, tappable only when it has somewhere to go. */
@Composable
private fun ExpToolPreviewRow(
    onClick: (() -> Unit)?,
    content: @Composable RowScope.() -> Unit,
) {
    Row(
        modifier = Modifier
            .padding(start = EXP_TOOL_PREVIEW_INSET, top = 4.dp)
            .glassRow()
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        content = content,
    )
}

/** Aligned under the caption, past the mark (12dp) and its 8dp gap. */
private val EXP_TOOL_PREVIEW_INSET = 20.dp

/** The folded-open output's ceiling — the contract's number (web `max-h-72`). */
private val ToolDiffMaxHeight = DomainContract.diffUiInlineDiffMaxHeight.dp

// A run of ≥2 consecutive tool calls collapsed into one row (EXP-97),
// expandable to the individual rows. EXP-785: the caption says what happened
// ("Ran 4 commands · edited 2 files · 1 failed") — `ToolGroupSummary`, the
// derivation shared ×4 — instead of counting calls. While the run is the
// trailing row of a live session, the latest call stays visible under the
// caption so the viewer still sees live progress.
@Composable
private fun ToolGroupRow(items: List<AgentFeedItem.Tool>, liveTail: Boolean) {
    var expanded by remember { mutableStateOf(false) }
    // #EDE-130: a stop inside the fold opens it (it stays open, like a tap).
    val findOpened = findGroupKey(items) in LocalFindOpenGroups.current
    LaunchedEffect(findOpened) { if (findOpened) expanded = true }
    val caption = remember(items) {
        ToolGroupSummary.summarize(
            items.map { ToolCallSummary(it.toolKind ?: "other", it.detail, it.failed) },
        )
    }
    // EXP-1324: the fold is a TraceCollapsible over the members' own lines;
    // while it is the live tail the caption shimmers and the latest call's
    // LINE stays under it while folded (EXP-1206: never its output).
    Trace(size = TraceSize.Sm, modifier = Modifier.testTag("session-tool-group")) {
        TraceCollapsible(
            open = expanded,
            onOpenChange = { expanded = it },
            trigger = { isOpen, toggle ->
                TraceLine(
                    title = caption,
                    icon = ExpIcons.traceTool,
                    status = if (liveTail) TraceStatus.Running else null,
                    open = isOpen,
                    onClick = toggle,
                )
            },
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(TraceSize.Sm.geometry.lineGap.dp)) {
                items.forEach {
                    ToolRow(it, nested = true, live = liveTail && it.id == items.last().id)
                }
            }
        }
        if (!expanded && liveTail) {
            Box(modifier = Modifier.padding(start = TraceSize.Sm.geometry.contentInset.dp)) {
                ToolRow(items.last(), nested = true, live = true)
            }
        }
    }
}

/**
 * EXP-948: a run of consecutive calls to ONE of our own MCP tools, as ONE row.
 * The generic group's fold — chevron, caption, expands to the individual rows —
 * but under the Exponential mark the single call rows already wear, and
 * captioned from the contract ("Reading 3 issues" → "Read 3 issues", plus
 * ` · N failed`): our tools are the most meaningful rows a transcript has, and
 * a pile of them used to disappear inside "N other tools".
 */
@Composable
private fun ExpToolGroupRow(items: List<AgentFeedItem.Tool>, nested: Boolean = false) {
    var expanded by remember { mutableStateOf(false) }
    val caption = remember(items) { ExpToolGroup.expToolGroupCaption(items) }
    Trace(
        size = TraceSize.Sm,
        modifier = Modifier
            .fillMaxWidth()
            .then(if (nested) Modifier.padding(vertical = 2.dp) else Modifier)
            .testTag("session-exp-tool-group"),
    ) {
        TraceCollapsible(
            open = expanded,
            onOpenChange = { expanded = it },
            trigger = { isOpen, toggle ->
                TraceLine(
                    title = caption,
                    leading = { ExponentialMark(size = 14.dp) },
                    open = isOpen,
                    onClick = toggle,
                )
            },
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(TraceSize.Sm.geometry.lineGap.dp)) {
                items.forEach { ToolRow(it, nested = true) }
            }
        }
        if (!expanded) {
            // EXP-1172: a picture never hides in a fold — a folded run of
            // `exponential_sessions_show` calls draws its calls' tiles in call
            // order under the caption (expanded, each row draws its own).
            items.forEach { item ->
                if (!item.settled || item.failed) return@forEach
                val display = ExpToolDisplay.forName(item.name, settled = true) ?: return@forEach
                if (display.result == ExpToolDisplay.RESULT_PICTURE) {
                    ExpToolPicture(attachmentId = item.preview?.id)
                }
            }
        }
    }
}

// Middle-truncate a tool detail (paths etc.) so head AND tail stay readable.
// (TextOverflow.MiddleEllipsis needs a newer Compose than the pinned BOM.)
private fun middleTruncate(s: String, max: Int = 72): String {
    if (s.length <= max) return s
    val head = max * 2 / 3
    val tail = max - head - 1
    return s.take(head) + "…" + s.takeLast(tail)
}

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
    val plusMenu = SessionComposerMenu(
        agent = composerAgent,
        effort = picks.effort ?: session?.effort.orEmpty(),
        computerUse = if (agentChat) agentComputerUse else picks.computerUse ?: (session?.computerUse == true),
        canComputerUse = canComputerUse,
        mcpServers = mcpServers,
        // Until `sessions.mcpPicks` lands the row reads empty (web parity),
        // never the team defaults. #EXP-1793: an agent chat's = its pick.
        mcpServerIds = if (agentChat) agentMcpServerIds else picks.mcpServerIds ?: emptyList(),
        issues = issueRefCandidates.map(::issueOption),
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
    // #EXP-2382 (decision-card.json ANSWER MODE): while a waiting card's
    // answer field is typed here, the field, the "+" (surface `answer`), the
    // strip and Send are the card's; the chat's draft and files wait aside,
    // untouched. Nothing else: no menus, replies, model, ring, teams.
    val answer = com.exponential.app.ui.components.DecisionAnswerMode.binding
    val answerStarts = com.exponential.app.ui.components.DecisionAnswerMode.starts
    LaunchedEffect(answerStarts) {
        if (answerStarts > 0 && com.exponential.app.ui.components.DecisionAnswerMode.target != null) onExpandedChange(true)
    }
    BackHandler(enabled = answer != null) { com.exponential.app.ui.components.DecisionAnswerMode.leave() }
    val composerMenu = when {
        // EXP-1291: an ended session's composer still sends (the server
        // continues it), so only a card waiting on the viewer retires it.
        composerHidden -> ComposerMenu.None
        answer != null -> ComposerMenu.None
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
            weekly?.alert?.let { alert ->
                WeeklyLimitAlert(
                    alert = alert,
                    onOwnAccount = onOpenUsage,
                    modifier = Modifier.padding(bottom = 6.dp),
                )
            }
            // EXP-1211: the quick replies sit directly above the card, and
            // hide whenever the composer does (the ask dock). Web's `/` menu
            // floats over them: here they yield while it is up.
            val replies = composerReplies
            if (!composerHidden && answer == null && replies != null && composerMenu != ComposerMenu.Slash) {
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
                // #EXP-2382: Escape leaves answer mode (the text stays in the card).
                if (answer != null) {
                    if (event.key != Key.Escape) return@onFieldKey false
                    com.exponential.app.ui.components.DecisionAnswerMode.leave()
                    return@onFieldKey true
                }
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
            if (answer != null) {
                AnswerComposer(
                    answer = answer,
                    focusKey = answerStarts,
                    expanded = expanded,
                    onExpandedChange = onExpandedChange,
                    fieldModifier = fieldKeyModifier,
                    capsuleTestTag = capsuleTestTag,
                    trailing = trailing,
                    merge = merge,
                )
            } else {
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
                    sendDisabled = weekly?.sendDisabled == true,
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
            }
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
 * The steering composer (EXP-511) restyled to the comment composer's chrome
 * (EXP-554): ONE rounded card — the near-opaque bottom-bar pill fill under a
 * hairline stroke — holding the pending-image strip, a transparent text field,
 * and the footer row.
 *
 * EXP-790: it folds while it is unfocused and empty (the issue's comment bar
 * rule) — since EXP-893 into the Work screen's floating bar, whose capsule
 * reopens it — the send glyph is the shared `ui-submit` concept, and while
 * the agent works with nothing typed that glyph is a Stop that interrupts the
 * turn. EXP-893: the footer is the desktop composer's — attach, the model (a `/model <alias>` picker on claude), and
 * the context ring into the Usage sheet.
 *
 * Chrome only: the image cap, the upload-on-send path and the frozen steer
 * message wire format are untouched.
 *
 * EXP-621: the text is NOT owned here — it belongs to the connection, so the
 * composer is a pure function of a draft that outlives the screen. It also
 * renders while the stream is down ([live] false), with sending disabled: a
 * reconnect must never eat what the user was typing.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun SteerComposer(
    /**
     * EXP-802/EXP-805: the value is a TextFieldValue owned by the FACE, not
     * a string owned here — the `@`/`#`/`:` menu is a sibling above this
     * composer and splices at the caret, so the caret has to be visible up
     * there. The draft text itself still belongs to the connection.
     */
    value: TextFieldValue,
    /** A user edit — the only write that may arm the autocomplete. */
    onValueChange: (TextFieldValue) -> Unit,
    /** The composer's own rewrites (image markers, renumbering): the same
     *  state, but never arming — nobody typed a trigger. */
    onValueRewrite: (TextFieldValue) -> Unit,
    /** EXP-724: the face's key handling for the open `/` menu (↑/↓/Enter/
     *  Escape) — the composer itself knows nothing about commands. */
    fieldModifier: Modifier = Modifier,
    pendingImages: List<PendingAttachment>,
    sending: Boolean,
    /** The relay stream is up — only then can a message actually go out. */
    live: Boolean,
    /** EXP-790: the agent is mid-turn — with nothing typed, the send glyph
     *  is a Stop that interrupts it. */
    working: Boolean,
    onInterrupt: () -> Unit,
    /** #EXP-2370 (weekly-usage.json `sendDisabled`): Send off, Stop kept. */
    sendDisabled: Boolean = false,
    /** EXP-790: expanded (the card with its field) or folded to the bar. */
    expanded: Boolean,
    onExpandedChange: (Boolean) -> Unit,
    /** EXP-1635: the "+"'s add-file row, hosted above the folding card. */
    attach: com.exponential.app.ui.agent.ComposerAttachPicker,
    /** EXP-1334: the "+" menu's rows and the live picks. */
    menu: SessionComposerMenu,
    onRemoveImage: (Int) -> Unit,
    onSend: () -> Unit,
    /** EXP-893: the footer — the run's model (a picker on claude, a label
     *  elsewhere; hidden when the engine named none), and the context ring
     *  that opens the Usage sheet. S-3: no Plan switch. */
    model: String?,
    modelPickable: Boolean,
    onPickModel: (String) -> Unit,
    contextPercent: Int?,
    hasUsage: Boolean,
    onOpenUsage: () -> Unit,
    /** The collapsed bar's right circle — the host's Start (EXP-1150);
     *  null = none. The expanded composer carries no switcher:
     *  the face tabs sit above it, under the top bar. */
    trailing: (@Composable () -> Unit)?,
    /** EXP-1191: the collapsed bar's Merge circle, right of the capsule. */
    merge: (@Composable () -> Unit)? = null,
    /** The host's copy (the chat's `Reply…`, an agent channel's). */
    placeholder: String = STEER_COMPOSER_PLACEHOLDER,
    capsuleTestTag: String = "steer-composer-capsule",
    /** #EXP-2382 ANSWER MODE: what the composer is while it types a waiting
     *  card's answer (the chip over the field, the card's strip and Send). */
    answering: SteerAnswering? = null,
) {
    // EXP-893: ONE placeholder ×4 (`STEER_COMPOSER_PLACEHOLDER`); typing is
    // always allowed while the stream is down, the message just waits for it
    // to come back (EXP-621), and the placeholder says so.
    val shownPlaceholder = if (live) placeholder else "$placeholder (reconnecting…)"
    // EXP-1316: the fold / expand / collapse-on-blur machinery is THE
    // [FloatingComposer] the chat wears too; this keeps the steer card.
    // EXP-893: the folded composer IS the Work screen's bar — the placeholder
    // capsule that opens the card, the host's circle on the right.
    // #EXP-2109: a composer coming back (another tab, a popped page) takes the
    // keyboard only if it had it: the Assistant tab must not open over its own
    // bar. An empty one folds.
    // #EXP-2382: answering keeps the card open (its chip says what it types).
    val hasDraft = value.text.isNotBlank() || pendingImages.isNotEmpty() || answering != null
    var keyboard by rememberSaveable { mutableStateOf(false) }
    var takeFocus by remember { mutableStateOf(keyboard) }
    val imeVisible = WindowInsets.isImeVisible
    LaunchedEffect(Unit) { if (expanded && !hasDraft && !takeFocus) onExpandedChange(false) }
    LaunchedEffect(imeVisible) { keyboard = imeVisible }
    FloatingComposer(
        expanded = expanded,
        onExpandedChange = { open ->
            // A draft that arrives opens the card without the keyboard.
            if (open && !hasDraft) takeFocus = true
            onExpandedChange(open)
        },
        placeholder = shownPlaceholder,
        hasDraft = hasDraft,
        working = working,
        capsuleTestTag = capsuleTestTag,
        // The folded bar is the capsule alone: the ring lives in the card.
        left = null,
        right = trailing,
        afterCentre = merge,
    ) {
        ExpandedSteerComposer(
            value = value,
            takeFocus = takeFocus,
            onValueChange = onValueChange,
            onValueRewrite = onValueRewrite,
            fieldModifier = fieldModifier.then(this.fieldModifier),
            placeholder = shownPlaceholder,
            pendingImages = pendingImages,
            sending = sending,
            live = live,
            working = working,
            onInterrupt = onInterrupt,
            sendDisabled = sendDisabled,
            attach = attach,
            menu = menu,
            onRemoveImage = onRemoveImage,
            onSend = onSend,
            model = model,
            modelPickable = modelPickable,
            onPickModel = onPickModel,
            contextPercent = contextPercent,
            hasUsage = hasUsage,
            onOpenUsage = onOpenUsage,
            onMenuOpenChange = onMenuOpenChange,
            answering = answering,
        )
    }
}

/**
 * #EXP-2382: THE session composer ([SteerComposer], no second composer) in
 * ANSWER MODE over [answer]: the card draft's field, its strip and picker,
 * the "+" = composer-menu surface `answer` (Photo or file only), Send = the
 * field's step action; no model, ring, Stop, teams, prompts or menus.
 */
@Composable
internal fun AnswerComposer(
    answer: com.exponential.app.ui.components.AnswerBinding,
    focusKey: Int,
    expanded: Boolean,
    onExpandedChange: (Boolean) -> Unit,
    fieldModifier: Modifier = Modifier,
    capsuleTestTag: String = "steer-composer-capsule",
    trailing: (@Composable () -> Unit)? = null,
    merge: (@Composable () -> Unit)? = null,
) {
    SteerComposer(
        value = answer.value,
        onValueChange = answer::setValue,
        onValueRewrite = answer::setValue,
        fieldModifier = fieldModifier,
        pendingImages = answer.attachments.toList(),
        sending = answer.sending,
        live = true,
        working = false,
        onInterrupt = {},
        expanded = expanded,
        onExpandedChange = onExpandedChange,
        attach = answer.picker,
        menu = ANSWER_COMPOSER_MENU,
        onRemoveImage = answer::removeAttachment,
        onSend = answer.send,
        model = null,
        modelPickable = false,
        onPickModel = {},
        contextPercent = null,
        hasUsage = false,
        onOpenUsage = {},
        placeholder = com.exponential.app.domain.DecisionCard.Copy.ANSWER_PLACEHOLDER,
        capsuleTestTag = capsuleTestTag,
        trailing = trailing,
        merge = merge,
        answering = SteerAnswering(
            label = answer.label,
            onLeave = { com.exponential.app.ui.components.DecisionAnswerMode.leave() },
            onRemoveAttachment = answer::removeAttachment,
            sendEnabled = answer.sendEnabled,
            focusKey = focusKey,
        ),
    )
}

/** composer-menu.json surface `answer`: its layout is Photo or file alone. */
private val ANSWER_COMPOSER_MENU = SessionComposerMenu(
    agent = DEFAULT_AGENT,
    effort = "",
    computerUse = false,
    canComputerUse = false,
    mcpServers = emptyList(),
    mcpServerIds = emptyList(),
    issues = emptyList(),
    readOnly = false,
    onConfigure = {},
    surface = com.exponential.app.domain.ComposerMenuSurface.Answer,
)

/**
 * #EXP-2382 (decision-card.json ANSWER MODE): THE composer typing a waiting
 * card's answer field: the answering chip above its field ([label], X =
 * [onLeave]), the card's strip (an X drops over EVERY card field:
 * [onRemoveAttachment]), Send = the field's step action ([sendEnabled]); the
 * markers are the card's own (no composer re-marking); [focusKey] = a new
 * start takes the field's focus.
 */
@Immutable
internal data class SteerAnswering(
    val label: String,
    val onLeave: () -> Unit,
    val onRemoveAttachment: (Int) -> Unit,
    val sendEnabled: Boolean,
    val focusKey: Int,
)

/** EXP-931: the expanded composer's own menus, as the keys of its open set. */
private const val COMPOSER_MENU_PLUS = "plus"
private const val COMPOSER_MENU_ATTACH = "attach"
private const val COMPOSER_MENU_SCOPE = "scope"

/**
 * EXP-1334: what THE session composer's "+" offers in a running session —
 * composer-menu.json's rows, the live picks (the synced row, overridden by
 * the person's changes until they land) and the `sessions.configure` call.
 * Immutable and value-equal, so the composer skips the feed's ticks.
 */
@Immutable
internal data class SessionComposerMenu(
    val agent: String,
    val effort: String,
    val computerUse: Boolean,
    val canComputerUse: Boolean,
    val mcpServers: List<McpServerOption>,
    val mcpServerIds: List<String>,
    val issues: List<IssueOption>,
    /** An ended session: the option rows are read-only. */
    val readOnly: Boolean,
    /** #FEED-204: an app editor's Device ›; null = no row. */
    val device: SessionComposerDevice? = null,
    val onConfigure: (AgentSessionViewModel.ConfigurePicks) -> Unit,
    /** S-3: which composer this is (composer-menu.json `surfaces`). */
    val surface: com.exponential.app.domain.ComposerMenuSurface = com.exponential.app.domain.ComposerMenuSurface.Session,
    /** #EXP-1434: Prompts › = the team's prompts (the `/` menu's list) ... */
    val prompts: List<com.exponential.app.domain.SlashPrompt> = emptyList(),
    /** ... and its pick = the `/` menu's pick (the body into the draft). */
    val onPickPrompt: (com.exponential.app.domain.SlashPrompt) -> Unit = {},
    /** #EXP-1535: Account ›, while the session's device is online and the
     *  viewer steers it; null = no row. */
    val account: SessionComposerAccount? = null,
    /** #EXP-1715: the viewer's Assistant's Teams pick; null = no row, no chips. */
    val teams: com.exponential.app.ui.agent.TeamsPickBinding? = null,
    /** #EXP-1793 (`mcpPick`): an agent chat's MCP servers › toggle (THE
     *  launch composer's picker rows over [mcpServers]); null = no row. */
    val onToggleMcp: ((String) -> Unit)? = null,
    /** #FEED-316 (`computerUsePick`): an agent chat's Computer use toggle
     *  (the next send's pick, [computerUse] its value, shown while
     *  [canComputerUse]); null = no row. */
    val onComputerUse: ((Boolean) -> Unit)? = null,
)

/**
 * #FEED-204 (apps.json EDITOR DEVICE): an app editor's Device › = THE device
 * picker's rows, the value = the device's name.
 */
@Immutable
data class SessionComposerDevice(
    val devices: List<DevicePickerDevice>,
    val value: String?,
    val onPick: (String) -> Unit,
) {
    val label: String? get() = devices.firstOrNull { it.id == value }?.name
}

/**
 * #EXP-1535: the session composer's Account › = THE AccountPicker rows over
 * the session's agent's logins (the current one checked, a refused one
 * disabled), and a pick = THE usage wall's switch
 * ([AgentSessionViewModel.switchAccount]: `sessions.send {sessionId,
 * account}`, no text).
 */
/** #EXP-1729: an app editor's Model › (an ended root's pick for its next
 *  send): the model shown and the pick. */
@Immutable
internal data class SessionComposerModel(
    val value: String,
    val onPick: (String) -> Unit,
)

@Immutable
internal data class SessionComposerAccount(
    val options: List<com.exponential.app.ui.components.picker.AccountPickerOption>,
    /** The current login's key, null when the run's login is unknowable. */
    val value: String?,
    val onPick: (String) -> Unit,
    /** #EXP-1729: why the whole switch is refused right now (an app editor's
     *  live root: offline, not steerable, no login); non-null = the row
     *  draws disabled and a tap says this. */
    val refusal: String? = null,
)

@Composable
private fun ExpandedSteerComposer(
    /** Opened by the person (or back with its keyboard): the field takes focus. */
    takeFocus: Boolean,
    value: TextFieldValue,
    onValueChange: (TextFieldValue) -> Unit,
    onValueRewrite: (TextFieldValue) -> Unit,
    fieldModifier: Modifier,
    placeholder: String,
    pendingImages: List<PendingAttachment>,
    sending: Boolean,
    live: Boolean,
    working: Boolean,
    onInterrupt: () -> Unit,
    sendDisabled: Boolean,
    attach: com.exponential.app.ui.agent.ComposerAttachPicker,
    menu: SessionComposerMenu,
    onRemoveImage: (Int) -> Unit,
    onSend: () -> Unit,
    model: String?,
    modelPickable: Boolean,
    onPickModel: (String) -> Unit,
    contextPercent: Int?,
    hasUsage: Boolean,
    onOpenUsage: () -> Unit,
    /** EXP-931: this composer's own menus, so the host never collapses under
     *  one — keyed per menu, so two menus never clear each other's guard. */
    onMenuOpenChange: (id: String, open: Boolean) -> Unit = { _, _ -> },
    answering: SteerAnswering? = null,
) {
    val canSend = if (answering != null) {
        answering.sendEnabled && !sending
    } else {
        (value.text.isNotBlank() || pendingImages.isNotEmpty()) && !sending && live && !sendDisabled
    }
    // EXP-790: nothing to send and the agent mid-turn — the glyph is a Stop.
    val stop = working && live && value.text.isBlank() && pendingImages.isEmpty()
    // EXP-698: the value carries its SELECTION, because picking an image drops
    // an `[Image #k]` marker at the caret. Since EXP-802/EXP-805 that value —
    // and its reconciliation with the connection's draft string — lives on the
    // FACE, where the autocomplete menu can splice at the caret; this
    // composer only reads it and reports its edits back.
    // Each newly picked image inserts its own marker, so the writer can say
    // "crop [Image #2]" without typing the token. Removing one renumbers the
    // draft (below), so the markers always name images the composer still has.
    // Wave D: only IMAGES are numbered — a file tile carries no marker.
    // #EXP-1841: THE placeholders of every composer (composer-attachments.json).
    // #EXP-2382: a card's staging places its own markers.
    if (answering == null) com.exponential.app.ui.agent.ComposerImageMarkers(pendingImages, value, onValueRewrite)
    // Opening the card is what a tap on the folded capsule means: the field
    // takes focus (and the keyboard) at once.
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (takeFocus) focusRequester.requestFocus() }
    // #EXP-2382: an answer row's tap: the composer's field takes the focus.
    val answerFocus = answering?.focusKey ?: 0
    LaunchedEffect(answerFocus) { if (answerFocus != 0) focusRequester.requestFocus() }
    // EXP-893: the model menu = THE model list (all four claude models, no
    // Default: every model is explicit); a pick sends `/model <alias>` as a
    // plain message and the re-emitted `config_state` is the confirmation,
    // so nothing here waits or locks.
    // The model in force leads the list when this build has no row for it (a
    // legacy alias still renders checked), as on web.
    // S-3: the Model › row on claude AND codex (composer-menu.json `model`).
    val modelSwitches = menu.agent == DEFAULT_AGENT || menu.agent == "codex"
    val modelChoices = remember(model, menu.agent) {
        val options = modelOptionsFor(if (modelSwitches) menu.agent else DEFAULT_AGENT)
        if (model != null && model.isNotEmpty() && model !in options) listOf(model) + options else options
    }
    var plusOpen by remember { mutableStateOf(false) }
    // #EXP-1793: an agent chat's MCP servers › (THE launch composer's picker).
    var mcpPickerOpen by remember { mutableStateOf(false) }
    Column(modifier = Modifier.fillMaxWidth()) {
    GlassComposer(
        // The composer floats over the scrolling activity feed.
        opaque = true,
        modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 8.dp),
        // #EXP-2253: dropped files stage like a pick.
        onDrop = attach::drop,
        strip = {
            if (answering != null) {
                com.exponential.app.ui.components.AnsweringChip(answering.label, onLeave = answering.onLeave)
            }
            PendingAttachmentStrip(
                items = pendingImages,
                enabled = !sending,
                onRemove = { index ->
                    if (answering != null) {
                        answering.onRemoveAttachment(index)
                    } else {
                        com.exponential.app.ui.agent.removeComposerAttachment(pendingImages, index, value, onValueRewrite, onRemoveImage)
                    }
                },
            )
        },
        // #EXP-1762: THE flat one-line card (web's `<Composer flat>`): the
        // "+" (composer-menu.json's rows) LEFT of the field, the context ring
        // + send RIGHT, bottom-aligned while the field grows upward.
        flat = true,
        tools = {
            Box {
                ComposerToolButton(
                    ExpIcons.uiAdd,
                    contentDescription = com.exponential.app.domain.ComposerMenu.PLUS_LABEL,
                    onClick = {
                        plusOpen = true
                        onMenuOpenChange(COMPOSER_MENU_PLUS, true)
                    },
                    enabled = !sending,
                    modifier = Modifier.testTag(com.exponential.app.domain.ComposerMenu.PLUS_TEST_ID),
                )
                com.exponential.app.ui.agent.ComposerAttachMenu(attach) {
                    onMenuOpenChange(COMPOSER_MENU_ATTACH, false)
                }
            }
            // #EXP-2249: the scope pill, right of the "+".
            com.exponential.app.ui.agent.ComposerScopePill(
                menu.teams,
                enabled = !sending,
                modifier = Modifier.widthIn(max = 128.dp),
                onOpenChange = { onMenuOpenChange(COMPOSER_MENU_SCOPE, it) },
            )
        },
        // S-3 (composer-menu.json): the "+" is the card's ONLY tool; the
        // model is its Model › row, the device never moves here.
        submit = {
            Row(
                modifier = Modifier.testTag("steer-options-line"),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (hasUsage) {
                    Box(
                        modifier = Modifier
                            .size(32.dp)
                            .clip(CircleShape)
                            .clickable(role = Role.Button, onClick = onOpenUsage)
                            .testTag("steer-context-ring"),
                        contentAlignment = Alignment.Center,
                    ) {
                        ContextRing(percent = contextPercent, size = 16.dp)
                    }
                }
                ComposerSubmitButton(
                    if (stop) ExpIcons.uiStop else ExpIcons.uiSubmit,
                    contentDescription = if (stop) "Stop" else "Send",
                    // The draft is cleared by the send itself, and only once the
                    // message is out (EXP-621) — a failed image upload leaves the
                    // whole composition intact to retry.
                    onClick = {
                        when {
                            stop -> onInterrupt()
                            canSend -> onSend()
                        }
                    },
                    enabled = stop || canSend,
                    sending = sending,
                )
            }
        },
    ) {
        GlassTextField(
            value = value,
            onValueChange = onValueChange,
            modifier = Modifier
                .fillMaxWidth()
                .focusRequester(focusRequester)
                .then(fieldModifier),
            placeholder = placeholder,
            // #EXP-1762: one line at rest, growing with the input up to
            // web's max-h-60 (~8 lines) before it scrolls.
            maxLines = 8,
            // The composer card owns the chrome; the field is just its text.
            bordered = false,
        )
    }
    }

    if (plusOpen) {
        val closePlus = {
            plusOpen = false
            onMenuOpenChange(COMPOSER_MENU_PLUS, false)
        }
        ComposerPlusMenuSheet(
            layout = com.exponential.app.domain.ComposerMenu.composerMenuLayout(
                menu.surface,
                // S-3: a session / an agent chat changes its model only (on a
                // model-switching agent); its device only in an app editor.
                ComposerMenuConditions(
                    device = menu.device != null,
                    // #EXP-1535: the login its NEXT turn runs on.
                    account = menu.account != null,
                    model = model != null && (modelPickable || modelSwitches),
                    prompts = menu.prompts.isNotEmpty(),
                    mcp = menu.mcpServers.isNotEmpty(),
                    mcpPick = menu.onToggleMcp != null,
                    computerUsePick = menu.onComputerUse != null,
                    computerUse = menu.onComputerUse != null && menu.canComputerUse,
                ),
            ),
            codex = menu.agent == "codex",
            effortValue = null,
            // #EXP-1793: an agent chat's MCP pick rides its next send, which
            // continues an ended conversation: never read-only there.
            rowsReadOnly = menu.readOnly && menu.onToggleMcp == null,
            // #EXP-1729: a refused Account › stays, disabled, saying why.
            refusedRows = menu.account?.refusal?.let { mapOf(ComposerMenuRowId.Account to it) }.orEmpty(),
            mcpValue = if (menu.onToggleMcp != null) mcpPickValue(menu.mcpServerIds.size) else null,
            computerUse = menu.computerUse,
            canAttach = pendingImages.count { it.isImage } < MAX_STEER_IMAGES ||
                pendingImages.count { !it.isImage } < MAX_STEER_FILES,
            onRow = { row ->
                closePlus()
                when (row) {
                    ComposerMenuRowId.AddFile -> {
                        onMenuOpenChange(COMPOSER_MENU_ATTACH, true)
                        attach.open = true
                    }
                    ComposerMenuRowId.McpServers -> mcpPickerOpen = true
                    else -> Unit
                }
            },
            onComputerUseChange = { on -> menu.onComputerUse?.invoke(on) },
            onDismiss = closePlus,
            // S-3: Issue › on a session's / an agent chat's composer = THE
            // issue search list; a pick inserts `#IDENT` at the caret.
            issuePage = { close ->
                AgentIssueInsertPage(
                    issues = menu.issues,
                    onPick = { option ->
                        onValueRewrite(insertIssueRef(value, option.identifier))
                        close()
                    },
                )
            },
            values = mapOf(
                ComposerMenuRowId.Device to menu.device?.label,
                ComposerMenuRowId.Account to menu.account?.let { account ->
                    account.options.firstOrNull { it.key == account.value }?.email
                },
                ComposerMenuRowId.Model to model?.let(::modelLabel),
            ),
            pages = mapOf(
                // #EXP-1434: the `/` menu's pick, from the "+".
                ComposerMenuRowId.Prompts to { close ->
                    com.exponential.app.ui.agent.ComposerPromptsPage(
                        prompts = menu.prompts,
                        onPick = { prompt ->
                            menu.onPickPrompt(prompt)
                            close()
                        },
                    )
                },
                // #FEED-204: THE device picker's rows (the launch composer's).
                ComposerMenuRowId.Device to { close ->
                    DevicePicker(
                        devices = menu.device?.devices.orEmpty(),
                        value = menu.device?.value,
                        onChange = { id -> menu.device?.onPick?.invoke(id) },
                        open = true,
                        onOpenChange = { open -> if (!open) close() },
                    )
                },
                // #EXP-1535: THE account picker's rows (the launch
                // composer's); a pick = the session account switch.
                ComposerMenuRowId.Account to { close ->
                    val account = menu.account
                    com.exponential.app.ui.components.picker.AccountPicker(
                        options = account?.options.orEmpty(),
                        value = account?.value,
                        onChange = { key -> if (key != account?.value) account?.onPick?.invoke(key) },
                        open = true,
                        onOpenChange = { open -> if (!open) close() },
                    )
                },
                ComposerMenuRowId.Model to { close ->
                    // THE model picker's rows inline in the pushed page.
                    com.exponential.app.ui.components.picker.ModelPicker(
                        options = modelChoices.map { com.exponential.app.ui.components.picker.ModelPickerOption(it, modelLabel(it)) },
                        value = model,
                        onChange = { alias -> if (live && alias != model) onPickModel(alias) },
                        open = true,
                        onOpenChange = { open -> if (!open) close() },
                    )
                },
            ),
        )
    }
    val toggleMcp = menu.onToggleMcp
    if (mcpPickerOpen && toggleMcp != null) {
        McpServerPicker(
            servers = menu.mcpServers,
            value = menu.mcpServerIds,
            onToggle = toggleMcp,
            open = true,
            onOpenChange = { open -> if (!open) mcpPickerOpen = false },
        )
    }
}

/**
 * EXP-849 phase 3 / EXP-909: ONE OTHER login of this run's agent on its
 * machine — the identity line, its health, its own numbers in the mini form,
 * and an ICON-ONLY switch. A refused switch keeps the button — the reason is
 * nearly always something the person can change (wait for the turn, sign in on
 * the machine), and a control that vanishes mid-run reads as a bug.
 *
 * EXP-1051: the reason is no longer a caption UNDER the row. Three of those
 * stacked under three rows pushed the sheet's real content off a phone, and
 * the reason is only wanted by whoever just tried: tapping the disabled
 * control hands it to [onRefused], which floats it once.
 *
 * No "Active login" / "Default" caption: the header above names the login the
 * run is ON, so every row here is by definition another one.
 */
@Composable
private fun SessionAccountRow(
    option: SessionAccountOption,
    refusal: String?,
    switching: Boolean,
    nowMs: Long,
    onSwitch: () -> Unit,
    onRefused: (String) -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            // Per-profile, matching iOS's a11y ids: two account rows in one
            // overlay have to be tellable apart from a test.
            .testTag("session-account-${option.profileId}"),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
            Text(
                option.caption,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            AgentHealthRules.badgeLabel(option.health)?.let { badge ->
                Spacer(Modifier.width(6.dp))
                Text(
                    badge,
                    style = MaterialTheme.typography.labelSmall,
                    color = NeedsInputAmber,
                    maxLines = 1,
                )
            }
            Spacer(Modifier.width(8.dp))
            if (switching) {
                CircularProgressIndicator(
                    modifier = Modifier.size(16.dp),
                    strokeWidth = 1.5.dp,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                )
            } else {
                // A refused switch: the button stays, disabled, and the AREA
                // around it takes the tap so the reason has somewhere to come
                // from (a disabled control swallows nothing).
                Box(
                    modifier = if (refusal != null) {
                        Modifier.clickable { onRefused(refusal) }
                    } else {
                        Modifier
                    },
                ) {
                    CircleIconButton(
                        ExpIcons.uiSwap,
                        contentDescription = SessionAccountSwitch.SWITCH_LABEL,
                        onClick = onSwitch,
                        enabled = refusal == null,
                        borderless = true,
                        modifier = Modifier.testTag("switch-account-${option.profileId}"),
                    )
                }
            }
        }
        AgentUsageMini(usage = option.usage)
        AgentUsagePresentation.usageAge(option.usage, nowMs)?.let { age ->
            Text(
                age,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Quaternary),
            )
        }
    }
}

/**
 * EXP-784/818: the rate-limit banner's two strings, web `rateLimitBanner`: the
 * agent's own message (trimmed, else `Rate limit reached`) and, when it named
 * a reset, the RELATIVE countdown (`resets in 2h 57m`, the usage cards'
 * wording) shown as a separate muted caption, never joined. Mirrored ×4.
 */
internal data class RateLimitCaption(val message: String, val countdown: String?) {
    /** The banner's accessibility label: `"<message> <countdown>"`. */
    val accessibilityLabel: String
        get() = if (countdown == null) message else "$message $countdown"

    /**
     * FEED-61: the muted caption: the countdown when a reset is known, then
     * the wall's scope, `resets in 2h 10m · per account`, or the bare note
     * (web `rateLimitDetail`).
     */
    val detail: String
        get() = if (countdown == null) RATE_LIMIT_ACCOUNT_NOTE else "$countdown · $RATE_LIMIT_ACCOUNT_NOTE"
}

/**
 * FEED-61: what a wall is scoped to. A usage window belongs to the ACCOUNT,
 * so a model switch never lifts it; another account does (the pill beside
 * it). Byte-identical ×4 (web `RATE_LIMIT_ACCOUNT_NOTE`).
 */
internal const val RATE_LIMIT_ACCOUNT_NOTE = "per account"

internal fun rateLimitCaption(message: String?, resetsAtMs: Long?, nowMs: Long): RateLimitCaption {
    val head = message?.trim()?.takeIf { it.isNotEmpty() } ?: "Rate limit reached"
    val countdown = resetsAtMs?.takeIf { it > 0 }?.let {
        AgentUsagePresentation.resetCountdownAt(it, nowMs)
    }
    return RateLimitCaption(head, countdown)
}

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

// ── Misc rows ────────────────────────────────────────────────────────────────

/** EXP-724: what a finished compaction leaves behind — a quiet centered
 *  divider, so "why did it forget what we discussed" has an answer later. */
@Composable
private fun CompactionMarkerRow() {
    // #EXP-1772: THE inline marker ([FeedMarkerRow]), a system input's too.
    FeedMarkerRow(COMPACTED_LABEL, testTag = "session-compaction-marker")
}

/** EXP-724: a steered message that IS a catalog command — the pill says a
 *  command ran instead of pretending the human typed prose. */
@Composable
private fun CommandRow(command: SlashCommand, text: String) {
    val args = text.trim().drop(1 + command.name.length).trim()
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.End,
    ) {
        Row(
            modifier = Modifier
                .glassButton(active = false)
                .padding(horizontal = 10.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(
                ExpIcons.codingCommand,
                contentDescription = null,
                modifier = Modifier.size(12.dp),
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            )
            Text(
                "/${command.name}",
                style = MaterialTheme.typography.labelMedium,
                fontFamily = ExpMono,
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (args.isNotEmpty()) {
                Text(
                    args,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(
                        alpha = TextEmphasis.Secondary,
                    ),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun BannerRow(content: @Composable RowScope.() -> Unit) {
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

/**
 * #NEW-49 (dock.json `watches`): the watches card's sheet = one row per
 * watch (its label, then the close glyph as a ghost button labelled
 * `copy.cancelWatch`); a tap = `sessions.unwatch {sessionId, ids: [id]}`.
 * The suggestions sheet's rows and hairlines.
 */
@Composable
private fun ColumnScope.DockWatchesSheet(watches: List<Dock.Watch>, onCancel: (String) -> Unit) {
    DockSheetBody {
        Column(modifier = Modifier.fillMaxWidth().fullBleed(12.dp).testTag(Dock.TestIds.WATCHES)) {
            watches.forEachIndexed { index, watch ->
                if (index > 0) HorizontalDivider(thickness = GlassTokens.Hairline, color = GlassTokens.StrokeRow)
                Row(
                    modifier = Modifier.fillMaxWidth().heightIn(min = 36.dp).padding(horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        watch.label,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurface,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    CircleIconButton(
                        ExpIcons.uiClose,
                        Dock.Copy.CANCEL_WATCH,
                        onClick = { onCancel(watch.id) },
                        borderless = true,
                        size = 24.dp,
                        glyphSize = 14.dp,
                        modifier = Modifier.testTag("dock-watch-cancel"),
                    )
                }
            }
        }
    }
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
