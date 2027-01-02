import { InstallWaiting, useChatWaits } from "@/components/devices/install-approval"
import { ASK_DOCK_COPY } from "@exp/domain-contract/ask-dock"
import { parseBodyEnvelope } from "@exp/domain-contract/sealed-content"
import { workCardHold } from "@exp/domain-contract/work-card"
import {
  actionMarker,
  feedRowKey as expressFeedRowKey,
  parseActionInput,
  plainProse,
  type ActionEvent,
  type ActionOrigin,
} from "@exp/domain-contract/chat-express"
import { postSurfaceAction } from "@/lib/surface-action"
import {
  FIND_IN_CHAT_TEST_IDS,
  findEventKey,
  findInChatOutputHint,
  findMessageKey,
  type FindStop,
  type FindSynced,
} from "@exp/domain-contract/find-in-chat"
import { highlightCount } from "@exponential_app/eui"
import { markdownHighlightCount } from "@exponential_app/eui/web"
import { FindInChatContext, FindPaintContext, FindRow, type FindPaint } from "@/components/chat/find-in-chat"
import { useTranscriptFind, type TimedFindHit, type TranscriptFindRow } from "@/components/chat/use-transcript-find"
import { useWaits } from "@/components/session-waits"
import {
  AGENT_HINT_BANNER,
  AGENT_MENU_SENDS,
  agentInstructionsChanged,
  commandDivider,
} from "@exp/domain-contract/chats"
import {
  CHAT_QUEUE_CLOSED_TTL_MS,
  CHAT_QUEUE_PROBE_DEADLINE_MS,
  chatDockQueue,
  chatQueueChildState,
  chatQueueProbe,
  type DockRow,
  type DockSource,
  type ChatQueueProbe,
} from "@exp/domain-contract/dock"
import { PLAN_CARD_COPY } from "@exp/domain-contract/plan-card"
import type { ReactNode } from "react"
import {
  createContext,
  Fragment,
  memo,
  startTransition,
  useContext,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react"
import { editCard } from "@exp/domain-contract/edit-card"
import {
  parseTestResults,
  traceFailedTests,
  traceReasoning,
  traceSubagent,
  traceTool,
  TRACE_COPY,
  type TraceLineModel,
} from "@exp/domain-contract/trace"
import { expToolGroupCaption } from "@exp/domain-contract/exp-tool-group"
import { linkSegments } from "@/lib/linkify"
import {
  AskCard,
  TranscriptMarker,
  ScheduleRunRow,
  DockSheetBody,
  markDockOpen,
  AskPrompt,
  ChatDock,
  ChatConversation,
  chatDockedIds,
  type ChatSuggestionActions,
  TranscriptDivider,
  useLiveArrivals,
  ASK_CARD_COPY,
  conceptIcon,
  EditedFilesCard,
  JumpToBottomButton,
  JUMP_TO_BOTTOM_GAP,
  LoadEarlierButton,
  Button,
  Pill,
  IssueChip as IssueChipView,
  AgentWorkingMark,
  SessionInlineResultTile,
  sessionResultPicture,
  CHAT_COLUMN_CLASS,
  ExponentialLogo,
  ImagePreviewDialog,
  AttachmentFileLink,
  AttachmentThumb,
  EncryptedChatProvider,
  DisclosureHeader,
  EmptyState,
  WorkCard,
  Trace,
  TraceLine,
  TraceIcon,
  TraceTitle,
  TraceDescription,
  TraceCollapsible,
  TraceCollapsibleTrigger,
  TraceCollapsibleContent,
  CodeBlock,
  CodeBlockHeader,
  CodeBlockTitle,
  CodeBlockActions,
  CodeBlockCopyButton,
  CodeBlockContent,
  ScriptCard,
  STARTING_COPY,
  SkeletonRows,
  MessageBubble,
  ExpressMessage,
  type ExpressProsePart,
  userMessageTime,
  SenderAvatar,
  SessionCard,
  TranscriptRow,
  transcriptSenderName,
  DecisionCard,
  RelayName,
  UserAvatar,
  type UserAvatarUser,
  type WorkCardLaneTarget,
  type MenuEntry,
  useIsMobile,
  AppHighlightText,
} from "@exp/ui"
import {
  TRANSCRIPT_LAYOUT,
  askInput,
  askOrigin,
  checkInLabel,
  crossSessionInput,
  feedInput,
  isBlankText,
  traceNotice,
  transcriptLayout,
  type TranscriptItem,
  type TranscriptRowLayout,
} from "@exp/domain-contract/transcript-grouping"
import { useXrefAgent } from "@/hooks/use-session-nav"
import {
  callCard,
  callRunning,
  chatAskRow,
  feedCallSession,
  type SessionCard as SessionCardModel,
  type SessionXref as SessionXrefModel,
  type TreeIssue,
} from "@exp/domain-contract/session-tree"
import { codeText } from "@exponential_app/eui"
import { Empty } from "@/components/empty"
import { useFollowScroll } from "@/hooks/use-follow-scroll"
import { cardElement, DeepLinkContext, measureCard, useDeepLinkDriver, useReaderScrollDrops } from "@/hooks/use-deep-link"
import { useSessionDevice } from "@/hooks/use-session-device"
import { SessionDeviceMoveButton } from "@/components/session-device-move"
import { useTeamsUsers } from "@/hooks/use-team-data"
import { useSessionChatTeams } from "@/hooks/use-chat-teams"
import { useNow } from "@/hooks/use-now"
import { blockedBadgeLabel, blockedBannerHead } from "@/lib/agent-usage"
import {
  activeQuestionIds,
  answerKey,
  askStepperView,
  collectSubagents,
  expToolCaption,
  expToolDisplay,
  freeAnswerFor,
  BACK_TO_CURRENT_STEP,
  groupFeedRows,
  shownFeedRows,
  groupLaneRows,
  FEED_WINDOW,
  FEED_WINDOW_STEP,
  mountedWindowStart,
  nextMountFloor,
  isAnswerLocked,
  liveToolRowId,
  nestedWorkflowId,
  orphanWorkflowIds,
  pendingAnswerable,
  rateLimitBanner,
  rateLimitDetail,
  rowClass,
  sessionIsWorking,
  subagentLabel,
  subagentIdOf,
  SUBAGENT_FALLBACK_TYPE,
  summarizeSubagentRow,
  toolGroupCaption,
  transcriptGapToken,
  visibleSubagentTabs,
  workflowSubagentIds,
  workflowWorkCard,
  workflowFoldedPhases,
  workflowLaneAgent,
  sessionTaskQueue,
  subagentDurationMs,
  isScriptCall,
  scriptCardInput,
  type AnswerState,
  type AnswerStates,
  type ExpToolDisplay,
  type ExpToolPreview,
  type RowClass,
  type BackgroundTask,
  type TaskListEntry,
  type SubagentSummary,
  type TranscriptGapToken,
  type WorkflowState,
} from "@/lib/agent-feed"
import { anchorSessionCards, sessionCards } from "@exp/domain-contract/ask-dock"
import { elicitationFeedCard } from "@exp/domain-contract/elicitation-card"
import { loadEarlierMessages, useMirrorOrigins, useSessionCard, useSessionMessagePage, useSessionRow } from "@/hooks/use-session-tree"
import { unqueueMessage, useAnswerMessage, useUnqueueMessage } from "@/hooks/use-answer-message"
import {
  deleteOutboxEntry,
  retryOutboxEntry,
  useSessionOutbox,
  type WebOutboxEntry,
} from "@/hooks/use-session-outbox"
import { pendingChatRows, sessionEchoedPending, sessionOwnHandoff } from "@/lib/own-handoff"
import {
  MESSAGE_DELIVERY_COPY,
  bubbleActions,
  deliveryState,
  type DeliveryState,
  type OutboxRow,
} from "@exp/domain-contract/message-delivery"
import { useSession } from "@/hooks/use-session"
import { useOpenPlan } from "@/hooks/use-open-plan"
import { renderChatText } from "@/components/chat/chat-markdown"
import { FeedText } from "@/components/feed-text"
import { workingCaption, type WorkingWriting } from "@/lib/working-caption"
import {
  COMMENT_CALL_TOOL,
  CommentCallRow,
  RunCardsContext,
} from "@/components/agent-comment-card"
import { scriptCard } from "@exp/domain-contract/script-card"
import taskQueueSpec from "@exp/domain-contract/fixtures-runtime/task-queue.json"
import {
  parseSteerCommand,
  runAgentId,
  steerCommandsFor,
  COMPACTED_LABEL,
  COMPACTING_LABEL,
} from "@/lib/steer-commands"
import {
  acquireSteerSession,
  type FeedItem,
  type QuestionItem,
  type SteerDockSlots,
  type SteerSessionSnapshot,
  type ViewerPhase,
  type ToolItem,
} from "@/lib/steer-session-store"
import { ReadMarkdown } from "@/components/read-markdown"
import { useIssueRefs } from "@/components/issue-ref-provider"
import { IssueChip } from "@/components/issue-chip"
import { SessionAccountSwitchButton } from "@/components/session-account-switch"
import { sendAgentLine } from "@/components/chat/chat-menu"
import { useAgentRow } from "@/hooks/use-agent-row"
import { EntityRefChips } from "@/components/entity-preview/entity-ref-chips"
import { parseSteerMessage } from "@/lib/steer-image-message"
import {
  buildSessionChat,
  keyMessageRows,
  sessionBanner,
  messageTimes,
  toTreeMessage,
  toTreeSession,
  type SessionRow,
  type SessionChatRow,
} from "@/lib/session-tree"
import { cn } from "@/lib/utils"
import {
  STEER_ENET_NO_FEED_IDLE,
  STEER_NO_FEED_INPUTS_MAX,
  STEER_SYNCED_TAIL_MAX,
  steerNoFeedAway,
  steerNoFeedInputs,
  steerNoFeedState,
  steerOfflineLine,
  steerTailLive,
  steerTailUnreachable,
} from "@exp/domain-contract/steer-enet"
import { syncedTailMessages } from "@/lib/steer-synced-tail"
import { withEchoBody } from "@/lib/sealed-echo"
import { showsFiles } from "@exp/domain-contract/session-tree"

const Check = conceptIcon(`ui-check`)
const X = conceptIcon(`ui-close`)

// EXP-317: the session glyphs the native clients also draw resolve through
// the shared registry (packages/icons/icons.json).
const DeviceOfflineIcon = conceptIcon(`ui-device-offline`)
const CodingCommandIcon = conceptIcon(`coding-command`)
const CodingSubagentIcon = conceptIcon(`coding-subagent`)
const EditorImageIcon = conceptIcon(`editor-image`)
const UiEditIcon = conceptIcon(`ui-edit`)
const UiLoadingIcon = conceptIcon(`ui-loading`)
const UiPermissionIcon = conceptIcon(`ui-permission`)
const UiRefreshIcon = conceptIcon(`ui-refresh`)
const UiWarningIcon = conceptIcon(`ui-warning`)
const TraceChevronIcon = conceptIcon(`trace-chevron`)
const TraceToolIcon = conceptIcon(`trace-tool`)
/** EXP-1321: the Queue's test ids, the fixture's (×4). */
const TASK_QUEUE_TEST_IDS = taskQueueSpec.testIds
// EXP-529: multi-select options carry an explicit checkbox state (Android
// parity) — the amber tint alone read as "nothing selected".

// The custom-rendered agent-session viewer (EXP-63). NO terminal rendering:
// the viewer joins the steer relay's scrubbed ACTIVITY channel
// ({"t":"join","channel":"activity"}, apps/steer-relay/src/protocol.ts) and
// renders structured events — narration, compact tool rows, edit cards, the
// Work / Script / Tasks cards — never raw PTY bytes. Question and plan
// answers ride the semantic `answer` frame (steer protocol v2, EXP-249).
//
// EXP-1293: this is the RAW WORK of one session, opened from its
// session card (`/t/$teamSlug/sessions/$sessionId`). It ALWAYS shows the work
// (no Show work, no faces, no Guide, no merge, no issue header, no run
// switching): the route owns the header (back to the chat, the title,
// Stop) and the reply box (`SessionComposer`), handed in as slots.

// ── Transcript rhythm (EXP-787) ──────────────────────────────────────────────
// The measure and the gap ladder are shared tokens (packages/design-tokens
// tokens.json `transcript`, mirrored as --transcript-* in styles.css and
// derived ONCE in lib/agent-feed.ts). The renderer only maps a ladder token
// onto its custom property, so no number is restated here.

/** The centred reading column every transcript row sits in. EXP-1191: on
 *  md+ its gutter is the work column's, a phone keeps its 12. */
const TRANSCRIPT_COLUMN = `${CHAT_COLUMN_CLASS} px-3 md:px-5`
/** NEW-6: how long an idle session's connect may show placeholders. */
const TRANSCRIPT_STALL_MS = 8_000
/** N-12: the transcript's last row clears THE Dock's band by this much. */
const DOCK_GAP = 16
/** N-12: the jump circle sits this far above the band (EXP-1191: 12px). */

/** Prose scale — agent narration and the sender's own bubbles. Markdown
 *  bodies get the same size/leading from the `.agent-feed .tiptap-content`
 *  rule in styles.css. */
const TRANSCRIPT_BODY_TEXT = `text-[length:var(--transcript-body-size)] leading-[var(--transcript-body-line-height)]`

/** Tool scale — tool rows, group captions, permission and subagent rows, the
 *  compaction hairline and the "Working…" indicator. */
const TRANSCRIPT_TOOL_TEXT = `text-[length:var(--transcript-tool-size)] leading-[var(--transcript-tool-line-height)]`

/** EXP-1256: the top edge fade is a MASK on the scroller's own content,
 *  only once the body scrolled. #EXP-1782: no bottom fade: the scroller
 *  ends at the Dock band's top edge and clips there. */
function edgeFadeStyle(top: boolean): React.CSSProperties | undefined {
  if (!top) return undefined
  const mask = `linear-gradient(to bottom, transparent, black 24px, black)`
  return { maskImage: mask, WebkitMaskImage: mask }
}

const TRANSCRIPT_GAP_CLASS = {
  gapTurn: `pt-[var(--transcript-gap-turn)]`,
  gapBlock: `pt-[var(--transcript-gap-block)]`,
  gapTool: `pt-[var(--transcript-gap-tool)]`,
  gapDefault: `pt-[var(--transcript-gap-default)]`,
} as const satisfies Record<TranscriptGapToken, string>

/** The space above a row, as a class — `transcriptGapToken` picks it, the
 *  first rendered row gets none. */
function transcriptGapClass(prev: RowClass | null, cur: RowClass): string {
  const token = transcriptGapToken(prev, cur)
  return token === null ? `` : TRANSCRIPT_GAP_CLASS[token]
}

// ── Wire protocol ────────────────────────────────────────────────────────────
// EXP-621: the relay protocol handling, the connection lifecycle and the feed
// reducer all live in lib/steer-session-store.ts — a module-level per-session
// store that OUTLIVES this view. This file only renders.

// ── The raw session view: structured activity feed over the relay ──────────


/** waiting-cards.json DEEP LINKS: how long a link waits for a placeholder
 *  to give way to the transcript before it settles on the placeholder's copy. */
const DEEP_LINK_PLACEHOLDER_GRACE_MS = 4_000

/** A message as the server holds it: its text or its card is sealed. */
function isSealedMessage(row: { body: string | null; card: unknown }): boolean {
  return parseBodyEnvelope(row.body ?? ``).kind === `sealed` || typeof (row.card as { sealed?: unknown } | null)?.sealed === `string`
}

/** The chat's root row, the only one that carries its seal key and epoch (a
 *  session under it has neither). */
function useChatRootRow(session: SessionRow): SessionRow {
  const { row } = useSessionRow(session.rootId === session.id ? null : session.rootId)
  return row ?? session
}

export function AgentSessionView({
  session,
  header,
  composer,
  composerFloats = false,
  onOpenSession,
  origin = null,
  tree,
  issues,
  dockChildren,
  suggestions,
  renderIssueRef,
  bandAsks,
  frontRequest = null,
  askTimes,
}: {
  /** #EXP-2293 (decision-card.json): the waiting plans/questions THE band
   *  holds (the chat: the tree's); absent = this session's own. */
  bandAsks?: readonly Extract<SessionChatRow, { type: `plan` | `question` }>[]
  /** #EXP-2293: bring this card to the band's front, unfolded. */
  frontRequest?: { id: string; nonce: number } | null
  /** #EXP-2974: the band asks' creation times (absent = this session's own). */
  askTimes?: ReadonlyMap<string, number>
  /** #EXP-1732 (the Chat tab = the ROOT's session view): every session of
   *  the tree (the suggested-tasks card's started children). */
  tree?: readonly SessionRow[]
  /** The tree's issues (a filed suggestion's identifier). */
  issues?: readonly TreeIssue[]
  /** #EXP-1545: the root's children (a Live child's Queue in THE Dock). */
  dockChildren?: readonly DockChild[]
  /** EXP-1323: the suggested-tasks card's actions (absent = read-only). */
  suggestions?: ChatSuggestionActions
  /** A filed suggestion's issue (THE issue chip). */
  renderIssueRef?: (issueId: string, identifier: string | null) => ReactNode
  /** The synced `sessions` row (any node of a tree). */
  session: SessionRow
  /** #EXP-1736: a cross-session bubble was pressed (the host's back stack). */
  onOpenSession?: (sessionId: string) => void
  /** S-3 / #EXP-1736: who started the session (from the synced rows): the
   *  feed's first prompt reads as that session's bubble. */
  origin?: SessionXrefModel | null
  /** The route's header (back to the chat, the title, Stop). */
  header?: ReactNode
  /** The reply box under the feed (`SessionComposer`). */
  composer?: ReactNode
  /** EXP-1316: the phones' `FloatingComposer` — it floats over the feed
   *  (no in-flow slot), the feed reserves the capsule's clearance. */
  composerFloats?: boolean
}) {
  // EXP-621: the connection lives in a module-level per-session store that
  // outlives this view — mounting subscribes to the retained state and dials
  // only when nothing is connected yet.
  const store = useMemo(() => acquireSteerSession(session.id), [session.id])
  // #EXP-2079 (agent-settings.json `assistant.chatTeams` (2)): the people of
  // the chat teams (the Assistant's conversation: its turn's teams).
  const chatTeams = useSessionChatTeams(session)
  const { users: teamUsers } = useTeamsUsers(chatTeams.teamIds)
  const {
    phase,
    feed,
    compacting,
    turnState,
    turnStartedAt,
    turnTokens,
    turnWriting,
    workflows,
    runningWorkflow,
    answerStates,
    canLoadEarlier: snapshotCanLoadEarlier,
    deviceOffline,
    replayed,
    tailReading,
  } = useSyncExternalStore(store.subscribe, store.getSnapshot)
  /** EXP-724: the agent is folding its context. */
  const compactingNow = compacting !== null
  useEffect(() => store.connect(), [store])
  // The synced row is the truth for "still running" inside the redial loops.
  // steer-enet.json ROW WAKE: `busy` + `deviceId` cut a starting backoff short.
  useEffect(
    () => store.noteSessionStatus(session.status, { busy: session.busy, deviceId: session.deviceId }),
    [store, session.status, session.busy, session.deviceId]
  )

  /** EXP-356: the selected conversation tab — `null` is the main agent; a
   *  subagent id focuses that agent's stream. */
  const [agentTab, setAgentTab] = useState<string | null>(null)

  // #PERF-9: stable, so a memoized transcript row keeps its element.
  const answerQuestion = useCallback(
    (item: QuestionItem, keys: string[], labels: string[], text?: string) =>
      store.answerQuestion(item, keys, labels, text),
    [store]
  )
  const openSessionRef = useRef(onOpenSession)
  openSessionRef.current = onOpenSession

  // ── Follow-scroll: pinned to the newest event until the user scrolls up ───
  // (`useFollowScroll`, shared with the chat Conversation, EXP-1316).
  const follow = useFollowScroll([feed, phase.kind, session.needsInput, compactingNow])
  const { scrollRef, atBottom, jumpToBottom } = follow
  // #EXP-2520 FOLLOW: the reader's own send follows from anywhere.
  const sendMessage = useCallback(
    (text: string): boolean => {
      const sent = store.sendMessage(text)
      if (sent) jumpToBottom()
      return sent
    },
    [store, jumpToBottom]
  )

  // Switching conversation tabs re-pins to the newest event (EXP-356).
  useEffect(() => {
    jumpToBottom()
  }, [agentTab, jumpToBottom])

  const live = phase.kind === `live`
  const sessionEnded = session.status === `ended`
  /** #EXP-2067 (chat-express.json): a feed row is FINAL once its turn ended. */
  const turnLive = live && !sessionEnded && turnState === `started`
  /** #EXP-2067: every genUI action (a block's, a show card's) posts ONE
   *  person message into this session; an ended session's surfaces are inert. */
  const surfaceActionTarget = useMemo(() => ({ teamId: session.teamId, sessionId: session.id }), [session.teamId, session.id])
  const onSurfaceAction = useCallback(
    (event: ActionEvent, origin: ActionOrigin) => postSurfaceAction(surfaceActionTarget, event, origin),
    [surfaceActionTarget]
  )
  const surfaceAction = sessionEnded ? undefined : onSurfaceAction

  /** Identity-scoped questions stay answerable until they resolve. */
  const questionIds = useSameSet(useMemo(() => activeQuestionIds(feed), [feed]))
  const canAnswer = live && !sessionEnded
  // EXP-783: the transcript keeps the WHOLE session, this view paints a
  // WINDOW over it (`windowFrom` = the oldest rendered row's id).
  const [windowFrom, setWindowFrom] = useState<number | null>(null)
  const windowStart = useMemo(() => {
    const tail = Math.max(0, feed.length - FEED_WINDOW)
    if (windowFrom === null) return tail
    const at = feed.findIndex((item) => item.id >= windowFrom)
    return Math.min(at === -1 ? tail : at, tail)
  }, [feed, windowFrom])
  // #EXP-1999: a Load earlier page mounts `FEED_MOUNT_SLICE` items per task
  // (`mountFloor` = the oldest item mounted so far, per session).
  const [slicing, setSlicing] = useState<{ sessionId: string; floor: number } | null>(null)
  const mountFloor = slicing?.sessionId === session.id ? slicing.floor : null
  const mountStart = mountedWindowStart(feed, windowStart, mountFloor)
  /** Render rows: tool runs collapse, one ask's questions become a stepper,
   *  a subagent's work its own group — a projection only. */
  // #EXP-1772: a system input only above the reply it got, no blank turns.
  const rows = useMemo(
    () => shownFeedRows(groupFeedRows(feed, mountStart)),
    [feed, mountStart]
  )
  /** EXP-1280: the cards a TOOL posted (`plan_propose` / `sessions_ask`)
   *  off the synced `messages` (`isToolPostedCard`): the relay holds no
   *  open ask for them, so they render as THE chat card and answer via
   *  `sessions.answer` only. A waiting one takes the ask dock when no relay
   *  card does; the rest sit after the call that posted them. */
  const messagePage = useSessionMessagePage(session.id)
  const sessionMessages = messagePage.rows
  // #EXP-1998 (find-in-chat.json): landing on an older synced message
  // widens the drawn synced messages (the tail, the sent inputs) to start
  // at it, until the chat closes.
  const [findWiden, setFindWiden] = useState<{ sessionId: string; id: string } | null>(null)
  const widenFrom = findWiden?.sessionId === session.id ? findWiden.id : null
  const toolCards = useMemo(() => toolCardRows(session, sessionMessages), [session, sessionMessages])
  // #EXP-2741 (transcript-grouping.json ASK INPUTS): a child's forwarded ask
  // draws THE origin card (loaded by id like an escalated one), answered
  // through `sessions.answer` on the origin.
  const askOriginRows = useMirrorOrigins(sessionMessages)
  const askMirrors = useMemo(
    () =>
      sessionMessages
        .filter((message) => (message.card as { kind?: unknown } | null)?.kind === `ask`)
        .map(toTreeMessage),
    [sessionMessages]
  )
  const askOrigins = useMemo(() => new Map(keyMessageRows(askOriginRows).map((row) => [row.id, toTreeMessage(row)])), [askOriginRows])
  const askCardRow = (relay: { sessionId: string; body: string }) => {
    const id = askOrigin(relay, askMirrors)
    const origin = id === null ? undefined : askOrigins.get(id)
    return origin && origin.sessionId === relay.sessionId ? chatAskRow(origin) : null
  }
  // #EXP-2293: a WAITING card is THE band's (the decision card), never the
  // transcript's; answered, it comes back in place.
  const askRows = useMemo(
    () =>
      bandAsks ??
      toolCards.filter(
        (row): row is Extract<SessionChatRow, { type: `plan` | `question` }> =>
          (row.type === `plan` && row.decision === null) || (row.type === `question` && !row.answered && !row.dismissed)
      ),
    [bandAsks, toolCards]
  )
  const ownAskTimes = useMemo(() => messageTimes(sessionMessages), [sessionMessages])
  const bandIds = useMemo(() => new Set(askRows.map((row) => row.id)), [askRows])
  // #NEW-146: the posted elicitation cards, drawn for their live frames.
  // Keyed by the cards themselves: another message never re-renders the rows.
  const elicitationMessages = useMemo(() => elicitationCardMessages(sessionMessages), [sessionMessages])
  const elicitationKey = elicitationCardsKey(elicitationMessages)
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const elicitationCards = useMemo(() => elicitationCardRows(session, elicitationMessages), [session.id, elicitationKey])
  const canAnswerCards = !sessionEnded
  // S-3 (dock.json): a waiting plan or question (the relay's
  // own ask or a tool-posted card) is never a Dock source; it stays inline,
  // answerable.
  /** N-12: THE Dock's band height = the transcript's bottom padding. */
  const [dockHeight, setDockHeight] = useState(0)
  const sessionDock = useSessionDock(session, dockChildren)
  const { answer: answerCard, pending: cardsPending } = useAnswerMessage()
  // #EXP-1732: what the retired Conversation body drew off the synced
  // messages, ported here: the suggested-tasks card (open = THE Dock's card,
  // settled = inline, EXP-1323) and the viewer's queued messages with their
  // X (EXP-1317).
  const unqueue = useUnqueueMessage()
  const { data: auth } = useSession()
  const viewerId = auth?.user?.id ?? null
  // #EXP-1736 / #EXP-1990: a teammate's bubble wears their name + picture
  // (a shared chat, a team agent's group chat), never "Former member".
  const memberAvatar = useCallback(
    (userId: string) => {
      const user = teamUsers.find((row) => row.id === userId)
      return user ? { id: user.id, name: user.name ?? null, email: user.email ?? null, image: user.image ?? null } : null
    },
    [teamUsers]
  )
  // #FEED-239: the viewer's own avatar right of their own bubbles.
  const viewerUser = auth?.user ?? null
  const viewerAvatar = useMemo(
    () =>
      viewerUser
        ? { id: viewerUser.id, name: viewerUser.name ?? null, email: viewerUser.email ?? null, image: viewerUser.image ?? null }
        : null,
    [viewerUser?.id, viewerUser?.name, viewerUser?.email, viewerUser?.image]
  )
  // #EXP-2969: its transcript may name files only by their ids.
  const rootRow = useChatRootRow(session)
  const encrypted = Boolean(rootRow.sealPublicKey)
  // steer-enet.json SENT INPUTS: the session's consumed person inputs (the
  // newest few, oldest first), drawn above a no-feed placeholder.
  const sentInputsAll = useMemo(() => [...noFeedSentIds(sessionMessages, Number.POSITIVE_INFINITY)], [sessionMessages])
  const sentInputIds = useMemo(() => widenedIds(sentInputsAll, STEER_NO_FEED_INPUTS_MAX, widenFrom), [sentInputsAll, widenFrom])
  // #FEED-237 (message-delivery.json HANDOFF): a consumed own row keeps its
  // bubble (reading `read`) until the live transcript's echo of it arrives,
  // so it never vanishes in between; re-evaluated when the rows or the feed
  // change, and once `handoffMaxMs` after the newest held row's consumedAt.
  const [handoffTick, setHandoffTick] = useState(0)
  const handoffMessages = useMemo(
    () =>
      sessionMessages.map((message) => {
        const row = toTreeMessage(message)
        return {
          id: row.id,
          authorKind: row.authorKind,
          authorId: row.authorId ?? null,
          body: row.body,
          files: row.files,
          filesRefused: row.filesRefused,
          createdAt: row.createdAt,
          consumedAt: row.consumedAt ?? null,
          card: row.card,
        }
      }),
    [sessionMessages]
  )
  // #EXP-2969: a row with files is matched by the echo that names them.
  const handoffInput = useMemo(
    () => (handoffMessages.some(showsFiles) ? handoffMessages.map((row) => withEchoBody(row, feed)) : handoffMessages),
    [handoffMessages, feed]
  )
  const handoff = useMemo(
    () => sessionOwnHandoff({ viewerId, now: Date.now(), feedEmpty: feed.length === 0, rows: handoffInput, feed }),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the tick re-reads the clock
    [viewerId, feed, handoffInput, handoffTick]
  )
  useEffect(() => {
    if (handoff.expiresAt === null) return
    const timer = window.setTimeout(() => setHandoffTick((tick) => tick + 1), Math.max(0, handoff.expiresAt - Date.now()) + 1)
    return () => window.clearTimeout(timer)
  }, [handoff.expiresAt])
  const extraIds = useMemo(
    () => (handoff.ids.size === 0 ? sentInputIds : new Set([...sentInputIds, ...handoff.ids])),
    [sentInputIds, handoff.ids]
  )
  // #EXP-1943 (session-card.json `call`, THE LIVE CHAT): the tree's call
  // sessions; a call's report relay in the feed is its ONE card (at its
  // first report, the newest report its caption), a running call not in
  // the feed yet sits after the feed's last row.
  const callRows = useMemo(() => (tree ?? NO_TREE).filter((row) => row.voiceCall), [tree])
  const callIds = useMemo(() => new Set(callRows.map((row) => row.id)), [callRows])
  const callFeed = useMemo(() => {
    const first = new Map<string, number>()
    const caption = new Map<string, string>()
    if (callIds.size === 0) return { first, caption }
    for (const item of feed) {
      if (item.kind !== `user_message`) continue
      const id = feedCallSession(item.text, callIds)
      if (!id) continue
      if (!first.has(id)) first.set(id, item.id)
      // #EXP-2076: the caption only READS the call agent's text: its prose.
      caption.set(id, plainProse(crossSessionInput(item.text)?.body ?? ``))
    }
    return { first, caption }
  }, [feed, callIds])
  const callTreeRows = useMemo(() => callRows.map(toTreeSession), [callRows])
  const callTicking = callTreeRows.some((row) => callRunning(row))
  const callNow = useNow(callTicking ? 1_000 : 60_000)
  const callCards = useMemo(() => {
    const cards = new Map<string, SessionCardModel>()
    for (const row of callTreeRows) cards.set(row.id, callCard(row, callFeed.caption.get(row.id) ?? null, callNow.toISOString()))
    return cards
  }, [callTreeRows, callFeed, callNow])
  const tailCalls = callTreeRows.filter((row) => callRunning(row) && !callFeed.first.has(row.id))
  const chatRows = useMemo(
    () => chatExtraRows(session, sessionMessages, tree ?? NO_TREE, issues ?? NO_ISSUES, extraIds),
    [session, sessionMessages, tree, issues, extraIds]
  )
  const suggestionRows = useMemo(() => chatRows.filter((row) => row.type === `suggestions`), [chatRows])
  // HANDOFF: the held rows sit after the transcript, before the not-consumed
  // ones, oldest first; a message id draws once (never also as SENT INPUTS:
  // nothing is held while the feed is empty).
  const handoffRows = useMemo(
    () =>
      handoff.order.flatMap((id) => {
        const row = chatRows.find((candidate) => candidate.id === id && (candidate.type === `message` || candidate.type === `locked`))
        return row ? [row] : []
      }),
    [chatRows, handoff.order]
  )
  // #EXP-2129 (ECHOED PENDING): what a restarted run echoed already.
  const echoedIds = useMemo(() => sessionEchoedPending({ rows: handoffInput, feed }), [handoffInput, feed])
  const queuedRows = useMemo(
    () => pendingChatRows(chatRows, { sent: sentInputIds, held: handoff.ids, echoed: echoedIds }),
    [chatRows, sentInputIds, handoff.ids, echoedIds]
  )
  const sentRows = useMemo(() => chatRows.filter((row) => sentInputIds.has(row.id)), [chatRows, sentInputIds])
  // #EXP-1756: a queued bubble's `HH:mm`, off its synced row.
  const messageTime = useCallback(
    (row: { id: string }) => {
      const at = sessionMessages.find((message) => message.id === row.id)?.createdAt
      return at ? userMessageTime(new Date(at)) : null
    },
    [sessionMessages]
  )
  // #FEED-237 (message-delivery.json): the viewer's own row's mark off its
  // synced lifecycle (the device's `delivered_at`, `consumed_at`).
  const deliveryOf = useCallback(
    (row: { id: string }): DeliveryState | null => {
      const message = sessionMessages.find((candidate) => candidate.id === row.id)
      if (!message) return null
      return deliveryState({
        local: null,
        stored: true,
        deliveredAt: message.deliveredAt ? String(message.deliveredAt) : null,
        consumedAt: message.consumedAt ? String(message.consumedAt) : null,
        echoed: false,
      })
    },
    [sessionMessages]
  )
  // #FEED-237: the composer's outbox, minus what a synced row replaced.
  const outboxRows = useMemo<OutboxRow[]>(
    () =>
      sessionMessages
        .filter((message) => message.authorKind === `user` && message.authorId === viewerId && !message.card)
        .map((message) => ({
          id: message.id,
          authorKind: message.authorKind,
          authorId: message.authorId ?? null,
          body: toTreeMessage(message).body,
          createdAt: new Date(message.createdAt).toISOString(),
        })),
    [sessionMessages, viewerId]
  )
  const outbox = useSessionOutbox(session.id, viewerId, outboxRows)
  const dockedIds = useMemo(
    () => (suggestions ? chatDockedIds(suggestionRows, noSessionName) : NO_DOCKED),
    [suggestions, suggestionRows]
  )
  // Chat 58cb32df (chats.json SURFACE CARD): an agent's inline preview
  // (`session_self_show`) sits right after the call that posted it, like a
  // tool-posted card; a `reply` press sends its text as the next message.
  const surfaceCards = useMemo(() => surfaceCardRows(session, sessionMessages), [session, sessionMessages])
  // EXP-1398 (ask-dock.json `anchorCases`): every card after the call that
  // posted it (#FEED-231: the card a show call names, its `preview.id`),
  // the rest paired per kind; the rest at the head, a waiting one at the
  // tail (#EXP-2087). #FEED-327 (HELD CARDS): while older transcript can
  // still load (the Load earlier condition), a card with no call on screen is
  // `held` — its call is above, it draws when that page lands — never piled
  // at the head.
  const olderLoadable = windowStart > 0 || snapshotCanLoadEarlier
  const cardAnchors = useMemo(
    () =>
      anchorSessionCards(
        feed.map((item) => (item.kind === `tool` ? { ...item, cardId: item.preview?.id ?? null } : item)),
        sessionCards(sessionMessages.map(toTreeMessage)),
        { older: olderLoadable }
      ),
    [feed, sessionMessages, olderLoadable]
  )
  const surfaceArrived = useLiveArrivals(surfaceCards.map((row) => row.id))
  const openPlan = useOpenPlan()
  // #EXP-2293: a waiting tool-posted card is the band's only (decision-card.json); it draws inline once closed.
  const renderToolCards = (ids: readonly string[], keyPrefix: string): ReactNode =>
    ids
      .map((id) => {
        if (bandIds.has(id)) return null
        const row = toolCards.find((r) => r.id === id) ?? surfaceCards.find((r) => r.id === id)
        if (!row) return null
        return (
          <div
            key={`${keyPrefix}-${id}`}
            className={TRANSCRIPT_GAP_CLASS.gapBlock}
            data-testid="session-tool-card"
            data-card-id={id}
          >
            <ChatConversation
              rows={[row]}
              renderText={renderChatText}
              attachmentSrc={attachmentUrl}
              onAnswer={canAnswerCards ? (rowId, input) => void answerCard(rowId, input) : undefined}
              onDecide={canAnswerCards ? (rowId, input) => void answerCard(rowId, input) : undefined}
              onDismiss={canAnswerCards ? (rowId) => void answerCard(rowId, { dismissed: true }) : undefined}
              onOpenPlan={(plan) => openPlan(plan.sessionId, plan.id)}
              pending={cardsPending}
              onSurfaceAction={surfaceAction}
              arrived={surfaceArrived}
            />
          </div>
        )
      })
  /** EXP-895/1206: the ONE row still RUNNING (`liveToolRowId` ×4). */
  const liveRowId = useMemo(
    () => (live ? liveToolRowId(feed) : undefined),
    [live, feed]
  )
  const canLoadEarlier = windowStart > 0 || snapshotCanLoadEarlier
  /** Pull the next page in, anchored to the distance from the bottom. */
  const anchorRef = useRef<number | null>(null)
  const loadingSinceRef = useRef(0)
  const loadEarlier = useCallback(() => {
    // One page at a time: every scroll event near the top fired another
    // widen before the last one committed (a 300 ms task per extra page).
    // A page that never lands (no reply) frees the next press after 2 s.
    if (anchorRef.current !== null && performance.now() - loadingSinceRef.current < 2_000) return
    loadingSinceRef.current = performance.now()
    const el = scrollRef.current
    anchorRef.current = el ? el.scrollHeight - el.scrollTop : null
    // #EXP-1380: the chat's loaded messages widen with it (its cards, ×4).
    loadEarlierMessages(session.id)
    // #EXP-1999: the page mounts in slices from the rows mounted now (a
    // transition still committed it as ONE 90–250 ms task).
    const floor = feed[mountStart]?.id
    if (floor !== undefined && mountFloor === null) setSlicing({ sessionId: session.id, floor })
    if (windowStart > 0) {
      setWindowFrom(feed[Math.max(0, windowStart - FEED_WINDOW_STEP)].id)
      return
    }
    setWindowFrom(WINDOW_FROM_START)
    store.loadEarlier()
  }, [feed, windowStart, mountStart, mountFloor, store, session.id])
  // #EXP-1999: one slice per task, each holding the reader's place.
  useEffect(() => {
    if (mountFloor === null) return
    const next = nextMountFloor(feed, windowStart, mountFloor)
    // A page the device still sends slices in when it lands.
    if (next === null && mountStart === windowStart && windowFrom === WINDOW_FROM_START && snapshotCanLoadEarlier) return
    const timer = setTimeout(() => {
      if (mountedWindowStart(feed, windowStart, next) !== mountStart) {
        const el = scrollRef.current
        anchorRef.current = el ? el.scrollHeight - el.scrollTop : null
      }
      setSlicing(next === null ? null : { sessionId: session.id, floor: next })
    })
    return () => clearTimeout(timer)
  }, [feed, windowStart, windowFrom, mountStart, mountFloor, snapshotCanLoadEarlier, session.id])
  // REPLAY TAIL (steer-enet.json): within one viewport of the top, the
  // next page loads, the Load earlier press without the press.
  const followScroll = follow.onScroll
  const onFeedScroll = useCallback(() => {
    followScroll()
    const el = scrollRef.current
    if (el && canLoadEarlier && el.scrollTop < el.clientHeight) loadEarlier()
  }, [followScroll, scrollRef, canLoadEarlier, loadEarlier])
  useLayoutEffect(() => {
    const anchor = anchorRef.current
    if (anchor === null) return
    anchorRef.current = null
    const el = scrollRef.current
    if (el) el.scrollTop = el.scrollHeight - anchor
  }, [rows])
  // At the newest rows the window SLIDES with the stream; scrolled up, it
  // is PINNED.
  useEffect(() => {
    if (atBottom) setWindowFrom(null)
  }, [atBottom])
  /** EXP-356/387: one conversation tab per still-running subagent. */
  const agents = useMemo(() => collectSubagents(feed), [feed])
  const visibleTabs = useMemo(
    () => visibleSubagentTabs(agents, agentTab),
    [agents, agentTab]
  )
  const activeAgent =
    agentTab !== null && visibleTabs.some((a) => a.subagentId === agentTab)
      ? agentTab
      : null
  const agentItems = useMemo(
    () =>
      activeAgent === null
        ? []
        : feed.filter((item) => subagentIdOf(item) === activeAgent),
    [feed, activeAgent]
  )
  /** A trailing question/plan means the session waits on a person. */
  const awaitingInput = live && questionIds.size > 0
  /** EXP-788/820: the card the keyboard answers. */
  const pendingCard = useMemo(
    () =>
      live && canAnswer
        ? pendingAnswerable(feed, questionIds, answerStates)
        : null,
    [live, canAnswer, feed, questionIds, answerStates]
  )
  /** EXP-724/746: the slash commands this session's agent can run, so a
   *  steered `/<command>` renders as a command row, not prose. NEW-2: the
   *  contract builtins only; the CLI's injected commands never count. */
  const catalogAgent = runAgentId(session.cli)
  const agentCommands = useMemo(
    () => steerCommandsFor(catalogAgent),
    [catalogAgent]
  )
  // #EXP-1736 (transcript-grouping.json): ONE transcript: the agent's prose
  // and the session inputs are bubbles under their sender's avatar + name
  // (the session itself, its agent, a parent or child), the work rows sit
  // in the agent's column, the cards across.
  const sessionCardModel = useSessionCard(session)
  const xrefAgent = useXrefAgent()
  const feedLayouts = useMemo(
    () =>
      feedTranscriptLayout(
        rows,
        {
          sessionId: session.id,
          title: sessionCardModel?.name ?? session.title ?? ``,
          agentId: session.agentId ?? null,
        },
        // ONE origin rule (data first): the feed's first prompt is the
        // origin's while the window holds the feed's start.
        {
          origin,
          fromStart: mountStart === 0 && !snapshotCanLoadEarlier,
          isCommand: (text) => parseSteerCommand(text, agentCommands) !== null,
          callIds,
          viewerId,
          memberName: (userId) => memberAvatar(userId)?.name ?? null,
        }
      ),
    [rows, session.id, sessionCardModel?.name, session.title, session.agentId, origin, mountStart, snapshotCanLoadEarlier, agentCommands, callIds, viewerId, memberAvatar]
  )
  /** EXP-389/848: the agent is EXECUTING a turn. */
  const working = sessionIsWorking({
    live,
    sessionEnded,
    turnState,
    awaitingInput,
    needsInput: session.needsInput,
    blocked: session.blocked != null,
    compacting: compactingNow,
  })
  /** EXP-549/550: the host machine per the synced devices row. */
  const device = useSessionDevice({
    deviceId: session.deviceId,
    userId: session.userId,
  })
  // #FEED-260 (steer-enet.json SYNCED TAIL): while the feed is not live, the
  // session's synced messages after it (bodies opened) draw after its last
  // row; a held own row (HANDOFF) draws once, as the handoff.
  // #EXP-1998: every message the tail would draw with no cap (find in chat
  // counts them); it shows the newest `syncedTailMax`, or from `widenFrom`.
  const syncedTailAll = useMemo(
    () =>
      syncedTailMessages({
        // #FEED-327 (TAIL LIVE): live only once a replay was committed — the
        // painted tail keeps its synced tail while the join replay stages.
        live: steerTailLive({ live, replayed }),
        feed,
        messages: sessionMessages.map((message) => withEchoBody(toTreeMessage(message), feed)),
        max: Number.POSITIVE_INFINITY,
        // An EMPTY feed takes it only while the live transcript cannot be
        // loaded (#EXP-2138: the last dial said NO FEED, whatever the row).
        unreachable: steerTailUnreachable({
          ended: sessionEnded,
          noFeed: phase.kind === `starting` || (deviceOffline && phase.kind === `ended`),
          deviceOffline: device.online === false,
        }),
      })
        .map((message) => message.id)
        .filter((id) => !handoff.ids.has(id)),
    [live, replayed, feed, sessionMessages, handoff.ids, sessionEnded, deviceOffline, phase.kind, device.online]
  )
  const syncedTailIds = useMemo(() => widenedIds(syncedTailAll, STEER_SYNCED_TAIL_MAX, widenFrom), [syncedTailAll, widenFrom])
  const syncedTailRows = useMemo(
    () =>
      syncedTailIds.size === 0
        ? NO_ROWS
        : chatExtraRows(
            session,
            sessionMessages.filter((message) => syncedTailIds.has(message.id)),
            tree ?? NO_TREE,
            issues ?? NO_ISSUES,
            syncedTailIds
          ),
    [session, sessionMessages, tree, issues, syncedTailIds]
  )
  // #EXP-2520 FOLLOW: rows landing off the tail light THE new-messages hint.
  const countRows = follow.countRows
  useEffect(() => countRows(feed.length + syncedTailRows.length), [countRows, feed.length, syncedTailRows.length])
  const deviceName = device.label || `Desktop`
  // EXP-773: the device-offline copy names the machine the transcript lives on.
  useEffect(
    () => store.noteDeviceLabel(device.label),
    [store, device.label]
  )
  // #EXP-1703: an away host's live row redials on the device-offline cadence.
  useEffect(
    () => store.noteHostOffline(device.online === false && session.status !== `ended`),
    [store, device.online, session.status]
  )
  // A `closed` phase does not redial on its own: nudge the store once the
  // device flips back online (EXP-625 `kick`).
  const deviceOnline = device.online
  const wasOfflineRef = useRef(false)
  useEffect(() => {
    if (deviceOnline === false) {
      wasOfflineRef.current = true
      return
    }
    if (deviceOnline === true && wasOfflineRef.current) {
      wasOfflineRef.current = false
      store.kick(`device-online`)
    }
  }, [deviceOnline, store])

  /** EXP-850 §3: the subagents that belong to a workflow card. */
  const workflowAgents = useSameSet(useMemo(() => workflowSubagentIds(feed), [feed]))
  /** EXP-1321/1324: the Queue's two folds; the reader's toggles stick for
  /** §4: the duplicate warnings a workflow card carries, by workflow id. */
  const workflowDuplicates = useMemo(() => {
    const byWorkflow = new Map<string, string[]>()
    for (const item of feed) {
      if (item.kind !== `subagent` || item.status !== `duplicate`) continue
      if (!item.workflowId || !item.detail) continue
      const held = byWorkflow.get(item.workflowId) ?? []
      if (!held.includes(item.detail)) held.push(item.detail)
      byWorkflow.set(item.workflowId, held)
    }
    return byWorkflow
  }, [feed])
  const stableWorkflowDuplicates = useSameValue(workflowDuplicates, sameDuplicates)
  /** EXP-850 §3: cards whose `Workflow` tool row this window does not hold
   *  land at the TAIL of the transcript. */
  const orphanWorkflows = useMemo(
    () =>
      orphanWorkflowIds(rows, workflows)
        .map((id) => workflows.get(id))
        .filter((workflow): workflow is WorkflowState => workflow !== undefined),
    [rows, workflows]
  )

  /** N-11: before the run's first turn (queued) the empty column reads
   *  "Starting on <device>"; there is no status row over the feed, the live
   *  row at its bottom is the working signal (needs-you = the Dock's card).
   *  S-3: an offline host looks like any idle session (no Paused state). */
  //  steer-enet.json SENT INPUTS: a QUEUED row with NO FEED reads this,
  //  never the idle "No live transcript" state.
  const starting =
    session.status === `queued` && (phase.kind !== `live` || (!awaitingInput && !working))
  const startingCaption = STARTING_COPY.label.replace(`{device}`, deviceName)

  const ownerName =
    teamUsers.find((user) => user.id === session.userId)?.name ?? null
  const runCards = useMemo(
    () => ({ agent: session.cli ?? null, owner: ownerName, users: teamUsers }),
    [session.cli, ownerName, teamUsers]
  )

  /** One transcript row; `list` is the sequence it sits in (its gap reads
   *  the row before it). */
  // #NEW-146: a third-party MCP server's elicitation draws THE posted card
  // (its form or URL review, answered via `sessions.answer`), never the
  // frame's bare options (`elicitationFeedCard`).
  const elicitationCard = (item: QuestionItem): ReactNode | null => {
    const id = elicitationFeedCard(elicitationCards.messages, item.questionId, item.resolved === true)
    const row = id === null ? undefined : elicitationCards.rows.get(id)
    if (!row) return null
    return (
      <ChatConversation
        rows={[row]}
        renderText={renderChatText}
        attachmentSrc={attachmentUrl}
        onAnswer={canAnswerCards ? (rowId, input) => void answerCard(rowId, input) : undefined}
        onDismiss={canAnswerCards ? (rowId) => void answerCard(rowId, { dismissed: true }) : undefined}
        pending={cardsPending}
      />
    )
  }
  const renderTranscriptRow = (
    row: (typeof rows)[number],
    index: number,
    list: readonly (typeof rows)[number][]
  ): ReactNode => {
    // EXP-787: each row carries the space ABOVE it, from the row before it.
    const gap = transcriptGapClass(
      index === 0 ? null : rowClass(list[index - 1]),
      rowClass(row)
    )
    // #EXP-1736: the sender's column; two bubbles in a row take the
    // grouping's gap, everything else keeps the ladder (EXP-787).
    const layout = feedLayouts.get(feedRowKey(row))
    const isBubble = (r: (typeof list)[number]) =>
      isBubbleRow(r) && feedLayouts.get(feedRowKey(r))?.side !== `full`
    const bubbles = index > 0 && isBubble(row) && isBubble(list[index - 1]!)
    const sender = layout?.sender ?? null
    const wrap = (content: ReactNode, findKey: string | null = null) => (
      <TranscriptRow
        key={row.kind === `single` ? row.item.id : row.id}
        layout={layout ? { ...layout, gap: bubbles ? layout.gap : 0 } : null}
        avatar={
          sender ? (
            <SenderAvatar sender={sender} user={sender.kind === `member` ? memberAvatar(sender.id) : null} agent={sender.kind === `agent` ? xrefAgent(sender.id) : null} />
          ) : layout?.side === `own` && viewerAvatar ? (
            // #FEED-239: the viewer's own group wears THEIR avatar, right.
            <UserAvatar user={viewerAvatar} size={32} />
          ) : null
        }
        className={bubbles ? undefined : gap}
      >
        <FindRow findKey={findKey}>{content}</FindRow>
      </TranscriptRow>
    )
    const bubbleName = layout?.name ? transcriptSenderName(sender) : null
    // EXP-916: a run of consecutive edits IS the edited-files card.
    if (row.kind === `edits`) {
      return wrap(
        <EditsCardRow
          items={row.items as Extract<FeedItem, { kind: `tool` }>[]}
          liveRowId={liveRowId ?? null}
        />
      )
    }
    // EXP-948: a run of the SAME Exponential tool is its own captioned row.
    if (row.kind === `expRun`) {
      return wrap(
        <ExpToolGroupRow
          items={row.items as Extract<FeedItem, { kind: `tool` }>[]}
        />
      )
    }
    if (row.kind === `toolRun`) {
      return wrap(
        <ToolGroupRow
          items={row.items as Extract<FeedItem, { kind: `tool` }>[]}
          liveTail={
            liveRowId !== undefined &&
            row.items[row.items.length - 1]?.id === liveRowId
          }
        />
      )
    }
    if (row.kind === `subagent`) {
      // EXP-850 §3/EXP-856: a workflow's agents live INSIDE its card, but
      // only when this client HOLDS that card.
      if (
        nestedWorkflowId(
          { subagentId: row.subagentId },
          workflowAgents,
          workflows
        )
      ) {
        return null
      }
      return wrap(
        <SubagentLineRow
          items={row.items}
          live={live && !sessionEnded}
          onOpen={() => setAgentTab(row.subagentId)}
        />
      )
    }
    if (row.kind === `ask`) {
      const items = row.items as QuestionItem[]
      const elicitation = items.length === 1 ? elicitationCard(items[0]) : null
      if (elicitation) return wrap(elicitation)
      return wrap(
        <AskStepperCard
          items={row.items as QuestionItem[]}
          activeIds={questionIds}
          canAnswer={canAnswer}
          answerStates={answerStates}
          onAnswer={answerQuestion}
          pendingId={pendingCard?.id ?? null}
          onSend={sendMessage}
        />
      )
    }
    const item = row.item
    switch (item.kind) {
      case `narration`:
        // EXP-1676: the run view's row on every form factor.
        // #EXP-2067: its Express blocks drawn in place; FINAL once a row of
        // its lane follows or the turn ended.
        return wrap(
          <NarrationBubble
            text={item.text}
            author={bubbleName}
            tail={layout?.tail ?? false}
            time={item.at ? userMessageTime(item.at) : null}
            express={{
              rowKey: expressFeedRowKey(session.id, item.messageId, item.seq),
              final: index < list.length - 1 || !turnLive,
              onAction: surfaceAction,
            }}
          />,
          findKeys.get(item.id) ?? null
        )
      case `thought`:
        // EXP-1324: the reasoning line; still open only while the run lives.
        return wrap(
          <ThoughtRow
            item={item}
            running={!item.settled && live && !sessionEnded}
          />
        )
      case `tool`: {
        // EXP-850 §3: the `Workflow` call renders as its CARD.
        const workflow = item.workflowId
          ? workflows.get(item.workflowId)
          : undefined
        if (workflow) {
          return wrap(
            <WorkflowCardRow
              workflow={workflow}
              duplicates={stableWorkflowDuplicates.get(workflow.id)}
              onOpenAgent={setAgentTab}
            />
          )
        }
        // #EXP-1864: `Ended turn quietly` gets its own line.
        const notice = traceNotice(item.name)
        if (notice) return wrap(<TranscriptMarker label={notice} />)
        // EXP-916: a call that CARRIES a patch draws a one-member card.
        // #EXP-2297: a script's patch stays on its Script card.
        if (item.diff && !isScriptCall(item)) {
          return wrap(
            <EditsCardRow items={[item]} liveRowId={liveRowId ?? null} />
          )
        }
        return wrap(<ToolRow item={item} flush live={item.id === liveRowId} />)
      }
      case `user_message`: {
        // Chat 58cb32df (chats.json TRANSCRIPT): `/new` and `/compact`
        // are THE divider pill, never a bubble.
        const divider = commandDivider(item.text)
        if (divider) {
          return wrap(
            <TranscriptDivider
              kind={divider}
              at={item.at ? new Date(item.at).toISOString() : null}
            />
          )
        }
        // EXP-724: a steered slash command renders as a compact pill.
        const command = parseSteerCommand(item.text, agentCommands)
        if (command) return wrap(<CommandRow name={command.command.name} args={command.args} />)
        // #EXP-1772: a system input (a firing, a PR or session line) is
        // THE inline marker (`shownFeedRows` kept it: a reply follows).
        // #EXP-1873 + #FEED-317: a quiet schedule tick (or a run of them)
        // = ONE tool-group line, opening to each tick.
        if (item.checkIns) {
          const times = (item.checkInTimes ?? [item.at ?? null]).map((at) => (at ? userMessageTime(at) : null))
          const first = times[0] ?? null
          const last = times[times.length - 1] ?? null
          return wrap(
            <ScheduleRunRow
              title={checkInLabel(item.checkIns, first, last)}
              ticks={item.checkIns > 1 ? times.map((time) => checkInLabel(1, time, time)) : []}
            />
          )
        }
        // #EXP-1943: a call's report = its ONE card, at its first report.
        const callId = callIds.size > 0 ? feedCallSession(item.text, callIds) : null
        if (callId) {
          const card = callFeed.first.get(callId) === item.id ? callCards.get(callId) : undefined
          if (!card) return null
          return wrap(
            <SessionCard
              card={card}
              onOpen={openSessionRef.current ? () => openSessionRef.current?.(callId) : undefined}
            />
          )
        }
        const input = feedInput(item.text)
        if (input?.kind === `marker`) return wrap(<TranscriptMarker label={input.label} />)
        // #EXP-2067 (chat-express.json TO THE AGENT): an action input draws
        // like its synced row: the bubble with its body, else THE marker.
        const action = parseActionInput(item.text)
        if (action && !action.body) {
          return wrap(<TranscriptMarker label={actionMarker(action.card.name, layout?.side === `other` ? (sender?.name ?? null) : null)} />)
        }
        // #EXP-1736: another session's input = that session's bubble.
        // (ONE origin rule: the first prompt may be the origin's.)
        // #EXP-1772: a relay's name sits above it, the one link; #FEED-238:
        // it folds like every bubble.
        const link = layout?.side === `other` ? (sender?.link ?? null) : null
        // #EXP-2741: a child's forwarded ask = THE origin card under the
        // relay's name, else its bubble without the agent-only lines.
        const ask = input?.kind === `relay` && !input.report ? askInput(input.body) : null
        const askCard = ask && input?.kind === `relay` ? askCardRow(input) : null
        if (askCard) {
          return wrap(
            <div className="flex min-w-0 flex-col gap-1" data-testid="session-ask-relay" data-card-id={askCard.id}>
              {link && layout?.name && sender ? (
                <RelayName name={sender.name} onPress={openSessionRef.current ? () => openSessionRef.current?.(link) : undefined} />
              ) : null}
              {!bandIds.has(askCard.id) &&
              ((askCard.type === `plan` && askCard.decision === null) ||
                (askCard.type === `question` && !askCard.answered && !askCard.dismissed)) ? (
                // Waiting: THE decision card (pages, pictures, questions,
                // Approve / Changes needed), answered on the origin; one the
                // band already holds (an escalated card) = the compact row.
                <DecisionCard
                  row={askCard}
                  renderText={renderChatText}
                  attachmentSrc={attachmentUrl}
                  busy={cardsPending.has(askCard.id)}
                  onDecide={(answer) => void answerCard(askCard.id, answer)}
                  onAnswer={(answer) => void answerCard(askCard.id, answer)}
                  onDismiss={() => void answerCard(askCard.id, { dismissed: true })}
                  onOpenFull={() => openPlan(askCard.sessionId, askCard.id)}
                />
              ) : (
                <ChatConversation
                  rows={[askCard]}
                  renderText={renderChatText}
                  attachmentSrc={attachmentUrl}
                  onOpenPlan={(plan) => openPlan(plan.sessionId, plan.id)}
                  pending={cardsPending}
                />
              )}
            </div>,
            findKeys.get(item.id) ?? null
          )
        }
        return wrap(
          <UserMessageBubble
            text={action ? action.body : ask ? ask.text : input?.kind === `relay` || input?.kind === `member` ? input.body : item.text}
            side={layout?.side === `other` ? `in` : `out`}
            author={link ? null : bubbleName}
            tail={layout?.tail ?? false}
            relay={
              link && layout?.name && sender
                ? { name: sender.name, onPress: openSessionRef.current ? () => openSessionRef.current?.(link) : undefined }
                : null
            }
            time={item.at ? userMessageTime(item.at) : null}
            // #FEED-237: the transcript's echo = processed into the session.
            status={layout?.side === `other` ? null : `read`}
          />,
          findKeys.get(item.id) ?? null
        )
      }
      case `compaction`:
        return wrap(<TranscriptMarker label={COMPACTED_LABEL} />)
      case `api_error`:
        return wrap(
          <ApiErrorRow message={item.message} errorType={item.errorType} />
        )
      case `permission`:
        return wrap(
          <PermissionRow
            tool={item.tool}
            detail={item.detail}
            active={live && index === list.length - 1 && list === rows && item.id === feed[feed.length - 1]?.id}
          />
        )
      case `subagent`:
        if (nestedWorkflowId(item, workflowAgents, workflows)) return null
        return wrap(
          <SubagentLineRow
            items={[item]}
            live={live && !sessionEnded}
            onOpen={() => setAgentTab(item.subagentId)}
          />
        )
      case `question`: {
        const elicitation = elicitationCard(item)
        if (elicitation) return wrap(elicitation)
        return wrap(
          <QuestionCard
            item={item}
            active={questionIds.has(item.id)}
            canAnswer={canAnswer}
            answerState={answerStates[answerKey(item)]}
            onAnswer={answerQuestion}
            hotkeys={pendingCard?.id === item.id}
            onSend={sendMessage}
          />
        )
      }
    }
    return null
  }


  // #EDE-129: the feed items' find keys (the same rule `transcriptFindRows` keys by).
  const findKeys = useMemo(() => transcriptFindKeys(feed, session.id), [feed, session.id])

  // #PERF-9: a row's element is reused while nothing it reads moved, so a
  // streamed event or a `Load earlier` page re-renders only the rows it
  // touched (every row re-rendered: the page's long tasks).
  const rowCache = useRef(new Map<string, { deps: readonly unknown[]; node: ReactNode }>())
  const rowGlobals = [
    live, sessionEnded, workflows, stableWorkflowDuplicates, workflowAgents, questionIds, canAnswer,
    answerStates, pendingCard?.id ?? null, agentCommands, xrefAgent, sendMessage, answerQuestion, onOpenSession !== undefined,
    viewerAvatar, turnLive, surfaceAction, elicitationCards, cardsPending, canAnswerCards,
  ]
  const nextRowCache = new Map<string, { deps: readonly unknown[]; node: ReactNode }>()
  const memoTranscriptRow = (row: (typeof rows)[number], index: number, list: readonly (typeof rows)[number][]): ReactNode => {
    const key = feedRowKey(row)
    const prev = index === 0 ? undefined : list[index - 1]
    const deps = [
      ...rowGlobals,
      ...(row.kind === `single` ? [row.item] : [row.kind, ...row.items]),
      // #EXP-1943: a call card row re-renders with its card (the timer).
      row.kind === `single` && row.item.kind === `user_message` && callIds.size > 0
        ? callCards.get(feedCallSession(row.item.text, callIds) ?? ``) ?? null
        : null,
      // #EDE-129: the row's own find key (never the whole map: one streamed
      // event would re-render every row).
      row.kind === `single` ? (findKeys.get(row.item.id) ?? null) : null,
      prev === undefined ? null : rowClass(prev),
      prev === undefined ? null : isBubbleRow(prev),
      prev === undefined ? null : layoutSignature(feedLayouts.get(feedRowKey(prev))),
      layoutSignature(feedLayouts.get(key)),
      index === list.length - 1,
      // The running call's id, only on the row that holds it.
      liveRowId !== undefined && rowItemIds(row).includes(liveRowId) ? liveRowId : null,
      // A permission row is `active` while it is the feed's newest event.
      row.kind === `single` && row.item.kind === `permission` ? feed[feed.length - 1]?.id : null,
    ]
    const held = rowCache.current.get(key)
    const node = held && sameDeps(held.deps, deps) ? held.node : renderTranscriptRow(row, index, list)
    nextRowCache.set(key, { deps, node })
    return node
  }
  useLayoutEffect(() => {
    rowCache.current = nextRowCache
  })

  // #FEED-260: an empty feed with a synced tail is a transcript, no placeholder.
  const feedPlaceholder = feed.length === 0 && syncedTailRows.length === 0
  // NEW-6 (N-1): a session waiting on input with no live room shows no
  // endless placeholders: once the connect has waited long enough while the
  // row is not busy, the column says the transcript is not reachable.
  const waitingForRoom =
    feedPlaceholder &&
    !session.busy &&
    session.status !== `ended` &&
    (phase.kind === `connecting` || phase.kind === `starting`)
  // EXP-1487 (steer-enet.json NO FEED, EMPTY TRANSCRIPT): NO FEED on a row
  // that is not busy (idle, or on an open question) is never "starting": it
  // is the idle empty state at once, while the store keeps redialing.
  const noFeedIdle =
    feedPlaceholder &&
    phase.kind === `starting` &&
    session.status !== `queued` &&
    steerNoFeedState({ ended: sessionEnded, busy: Boolean(session.busy) }) === `idle`
  // #EXP-1703 (steer-enet.json A DEVICE THAT IS AWAY): a live row whose host
  // is offline says so at once, never "starting"; a cached feed shows instead.
  const noFeedAway =
    feedPlaceholder &&
    phase.kind !== `live` &&
    steerNoFeedState({
      ended: sessionEnded,
      busy: Boolean(session.busy),
      deviceOffline: device.online === false,
    }) === `away`
  // #EXP-2000 (steer-enet.json NEVER HELD): a row no device picked up yet
  // says nothing: only its sent inputs and own tail, never "No live transcript".
  const noFeedWaiting =
    feedPlaceholder &&
    phase.kind !== `live` &&
    steerNoFeedState({
      ended: sessionEnded,
      busy: Boolean(session.busy),
      deviceOffline: device.online === false,
      started: session.startedAt != null,
    }) === `waiting`
  // An ended row no device fed: the device-offline copy, or (#EXP-2119) the
  // idle state while that device is online.
  const noFeedEnded =
    feedPlaceholder && deviceOffline && phase.kind === `ended`
      ? steerNoFeedState({ ended: true, busy: false, deviceOnline: device.online === true })
      : null
  const [stalled, setStalled] = useState(false)
  useEffect(() => {
    if (!waitingForRoom) {
      setStalled(false)
      return
    }
    const timer = window.setTimeout(() => setStalled(true), TRANSCRIPT_STALL_MS)
    return () => window.clearTimeout(timer)
  }, [waitingForRoom])
  // #EXP-1732: the settled suggested-tasks cards (an open one is THE
  // Dock's) and the viewer's queued messages (a person's FIRST message
  // included) show under any empty-feed placeholder too, same column.
  const extraRows = useMemo(() => [...suggestionRows, ...handoffRows, ...queuedRows], [suggestionRows, handoffRows, queuedRows])
  const lastExtra = extraRows[extraRows.length - 1]
  const extrasEndOwn = lastExtra?.type === `message` && lastExtra.author === `user` && lastExtra.authorId === viewerId
  const chatExtras =
    suggestionRows.length + handoffRows.length + queuedRows.length + outbox.length > 0 ? (
      <div className={TRANSCRIPT_GAP_CLASS.gapBlock} data-testid="session-chat-extras">
        <ChatConversation
          rows={extraRows}
          renderText={renderChatText}
          wrapRow={wrapFindRow}
          attachmentSrc={attachmentUrl}
          chat={{ sessionId: session.id, title: sessionCardModel?.name ?? session.title ?? ``, agentId: session.agentId ?? null }}
          viewerId={viewerId}
          member={memberAvatar}
          viewer={viewerAvatar}
          messageTime={messageTime}
          onUnqueue={(rowId) => void unqueue(rowId)}
          deliveryOf={deliveryOf}
          onOpenSession={onOpenSession}
          suggestions={suggestions}
          docked={dockedIds}
          renderIssueRef={renderIssueRef}
          pending={cardsPending}
        />
        {outbox.map((entry, index) => (
          // #FEED-239: an outbox entry is an own row (the own avatar on the
          // group's first one).
          <TranscriptRow
            key={entry.clientId}
            layout={{
              side: `own`,
              avatar: index === 0 && !extrasEndOwn,
              gap: index === 0 && !extrasEndOwn ? 0 : TRANSCRIPT_LAYOUT.gapInGroup,
            }}
            avatar={viewerAvatar ? <UserAvatar user={viewerAvatar} size={32} /> : null}
          >
            <FindRow findKey={outboxFindKey(entry.clientId)}>
              <OutboxBubble sessionId={session.id} entry={entry} tail={index === 0 && !extrasEndOwn} />
            </FindRow>
          </TranscriptRow>
        ))}
      </div>
    ) : null
  // #EXP-1785 (waiting-cards.json NO FEED): a placeholder has no transcript
  // to hold the cards; the session's WAITING ones draw under it, so a header
  // chip or a Needs-you row always reaches an answerable card.
  // #EXP-2293: the band holds them whatever the transcript shows.
  const waitingCardIds: string[] = []
  const placeholderShown =
    noFeedAway ||
    noFeedWaiting ||
    (feedPlaceholder && starting) ||
    noFeedIdle ||
    (waitingForRoom && stalled) ||
    (feedPlaceholder && (phase.kind === `connecting` || phase.kind === `starting`)) ||
    (feedPlaceholder && live) ||
    noFeedEnded !== null
  // #FEED-327 (steer-enet.json OPEN WAIT): while the stored tail is read
  // (the store caps it at `storedTailWaitMs`), an empty feed draws nothing:
  // no placeholder, no SENT INPUTS, no own tail.
  const openWait = tailReading && feed.length === 0
  // install-trust.json `chat`: nothing else speaks where the waiting state stands.
  const waitingCode = useChatWaits({
    rootId: session.rootId ?? session.id,
    // The root's row can load after the messages: a sealed one says it too.
    sealed: rootRow.sealEpoch != null || sessionMessages.some(isSealedMessage),
    empty: messagePage.ready && sessionMessages.length === 0 && feed.length === 0 && !tailReading,
  })
  const sentShown = !openWait && !waitingCode && placeholderShown && !sessionEnded && sentRows.length > 0
  // #FEED-260 (steer-enet.json OFFLINE LINE): a not-live transcript showing
  // rows ends with THE inline marker when the live one cannot be loaded.
  const offlineLine = steerOfflineLine({
    live,
    rows: feed.length + syncedTailRows.length,
    ended: sessionEnded,
    noFeed: deviceOffline && phase.kind === `ended`,
    deviceOffline: device.online === false,
    deviceOnline: device.online === true,
  })
  // #EDE-129 (find-in-chat.json): find in chat over the WHOLE loaded feed
  // (not just the painted window) plus the store's and the device's older
  // hits; the rows read the paint through `FindPaintContext`.
  // (After the placeholder's state: the rows depend on what it draws.)
  const findInChat = useContext(FindInChatContext)
  const isCommandText = useCallback((text: string) => parseSteerCommand(text, agentCommands) !== null, [agentCommands])
  // #EXP-1975: EVERY bubble the screen shows, in drawn order: the feed's
  // rows, the synced tail, the own tail; under the no-transcript placeholder
  // the sent inputs above it, then the own tail.
  const findRowsFor = useCallback(
    (query: string) =>
      chatScreenFindRows({
        query,
        feed,
        sessionId: session.id,
        isCommand: isCommandText,
        placeholder: placeholderShown,
        sent: sentShown ? sentRows : NO_ROWS,
        syncedTail: syncedTailRows,
        ownTail: activeAgent !== null && !placeholderShown ? NO_ROWS : extraRows,
        outbox: activeAgent !== null && !placeholderShown ? NO_OUTBOX : outbox,
      }),
    [feed, session.id, isCommandText, placeholderShown, sentShown, sentRows, syncedTailRows, activeAgent, extraRows, outbox]
  )
  const revealFindItem = useCallback(
    (itemId: number) => {
      const at = feed.findIndex((item) => item.id === itemId)
      if (at >= 0 && at < windowStart) startTransition(() => setWindowFrom(itemId))
      // A found row mounts at once, never a slice later.
      if (at >= 0 && at < mountStart) setSlicing(null)
    },
    [feed, windowStart, mountStart]
  )
  // #EXP-1998: the synced messages the screen draws as bubbles (a live
  // transcript holds them as its own rows; an ended placeholder draws none).
  const findSynced = useMemo<FindSynced | null>(() => {
    if (live) return null
    const drawable = placeholderShown ? (sessionEnded ? null : sentInputsAll) : syncedTailAll
    if (!drawable) return null
    return { loaded: sessionMessages.map((message) => message.id), drawable, more: messagePage.more }
  }, [live, placeholderShown, sessionEnded, sentInputsAll, syncedTailAll, sessionMessages, messagePage.more])
  // #EXP-2062 (find-in-chat.json WHAT IS LOADED): a loaded drawable synced
  // message holding the query counts without the store's answer (a browser
  // with no store, a store not fed yet): the host finds it itself.
  const findOwnOlder = useCallback(
    (query: string): TimedFindHit[] =>
      findSynced ? findOwnMessageHits({ sessionId: session.id, messages: sessionMessages, drawable: findSynced.drawable, query }) : [],
    [findSynced, sessionMessages, session.id]
  )
  // #EXP-2062: an on-demand host pages the older synced messages in while
  // the bar holds a query (each page is stored and asked again), so an
  // unloaded drawable one is found from the store.
  const findQuery = findInChat?.query ?? ``
  const findPagesMessages = findQuery !== `` && findSynced !== null && messagePage.more
  useEffect(() => {
    if (findPagesMessages) loadEarlierMessages(session.id)
  }, [findPagesMessages, sessionMessages.length, session.id])
  const pageFindOlder = useCallback(
    (stop: FindStop) => {
      if (stop.key.startsWith(`m:`)) {
        const id = stop.key.slice(2)
        if (findSynced?.drawable.includes(id)) setFindWiden({ sessionId: session.id, id })
        else loadEarlierMessages(session.id)
        return
      }
      startTransition(() => setWindowFrom(WINDOW_FROM_START))
      store.loadEarlier()
    },
    [store, findSynced, session.id]
  )
  const canPageFindOlder = useCallback(
    (stop: FindStop) =>
      stop.key.startsWith(`m:`) ? Boolean(findSynced && (findSynced.drawable.includes(stop.key.slice(2)) || findSynced.more)) : snapshotCanLoadEarlier,
    [findSynced, snapshotCanLoadEarlier]
  )
  const isMobileFind = useIsMobile()
  const transcriptFind = useTranscriptFind({
    find: findInChat,
    compact: isMobileFind,
    sessionId: session.id,
    rootId: session.rootId ?? session.id,
    rowsFor: findRowsFor,
    lowestSeq: feed[0]?.seq,
    fromStart: !snapshotCanLoadEarlier,
    deviceOnline: device.online ?? null,
    deviceName,
    search: store.search,
    reveal: revealFindItem,
    synced: findSynced,
    pageOlder: pageFindOlder,
    canPageOlder: canPageFindOlder,
    ownOlder: findOwnOlder,
    scrollRef,
  })
  const findPaint = transcriptFind.paint
  const findHolding = transcriptFind.holding
  /** The transcript STREAMS: a live publisher mid-turn (`TranscriptStreamingContext`). */
  const streaming = live && !sessionEnded && turnState === `started`

  // waiting-cards.json DEEP LINKS: THE pending link into one of this
  // session's cards (a Needs you row, a waiting chip, `?card=`). It pages
  // the window / the messages in until the card mounts, waits for the feed
  // and the card's real layout, scrolls it to the centre, then rings it.
  // While it is pending the feed never follows its newest row; the reader's
  // own scroll drops it.
  const deepLinks = useContext(DeepLinkContext)
  const deepLink = deepLinks?.link && deepLinks.link.sessionId === session.id ? deepLinks.link : null
  const settleDeepLink = deepLinks?.settle
  const holdFollow = follow.hold
  useEffect(() => {
    holdFollow(deepLink !== null || findHolding)
  }, [deepLink, findHolding, holdFollow])
  useEffect(() => () => holdFollow(false), [holdFollow])
  // The feed still dialing in (its replay lands next): a card drawn under
  // the placeholder now moves once it does, so the link waits for it.
  const feedSettling =
    feedPlaceholder &&
    (phase.kind === `connecting` || phase.kind === `starting`) &&
    !noFeedAway &&
    !noFeedWaiting &&
    !noFeedIdle &&
    !(waitingForRoom && stalled)
  useDeepLinkDriver(
    deepLink ? { key: deepLink.nonce, takenAt: deepLink.takenAt } : null,
    () => {
      const scroller = scrollRef.current
      const el = deepLink ? cardElement(scroller, deepLink.id) : null
      const loaded = deepLink ? sessionMessages.some((message) => message.id === deepLink.id) : false
      // Any placeholder may still give way to the transcript (a live room
      // whose replay lands next shows `Waiting for activity` first): the
      // card under it moves then, so a young link waits for the feed and
      // only settles on the placeholder's copy past the grace.
      const placeholderFinal = noFeedAway || noFeedWaiting || noFeedIdle || (deviceOffline && phase.kind === `ended`)
      const placeholderYoung = placeholderShown && !placeholderFinal && deepLink !== null && Date.now() - deepLink.takenAt < DEEP_LINK_PLACEHOLDER_GRACE_MS
      const base = {
        paging:
          feedSettling ||
          placeholderYoung ||
          (anchorRef.current !== null && performance.now() - loadingSinceRef.current < 2_000),
        more: canLoadEarlier || !loaded,
        mark: `${feed.length}:${windowStart}:${sessionMessages.length}`,
      }
      if (!scroller || !el || placeholderYoung) return { ...base, found: false, laidOut: false, centred: false }
      // Older rows just mounted: the reader's place is being restored, the
      // card's measurement is stale until it is.
      if (anchorRef.current !== null) return { ...base, found: true, laidOut: false, centred: false }
      const measured = measureCard(scroller, el)
      // A card drawn above a window that can still grow (its anchor rows
      // are older than the window) sits pinned at the top, never centred:
      // the window pages in first.
      if (measured.delta < -2 && canLoadEarlier && scroller.scrollTop <= 1) {
        return { ...base, found: false, laidOut: false, centred: false, more: true }
      }
      return {
        ...base,
        found: true,
        laidOut: measured.laidOut && !feedSettling,
        centred: measured.centred,
      }
    },
    {
      page: loadEarlier,
      scroll: () => {
        const scroller = scrollRef.current
        const el = deepLink ? cardElement(scroller, deepLink.id) : null
        if (scroller && el) scroller.scrollTop += measureCard(scroller, el).delta
      },
      ring: () => {
        if (deepLink) settleDeepLink?.(deepLink, `ring`)
      },
      missing: () => {
        if (deepLink) settleDeepLink?.(deepLink, `missing`)
      },
      // #FEED-298: a card far above pages in while pages keep landing.
      progress: (at) => {
        if (deepLink) deepLinks?.touch?.(deepLink, at)
      },
    }
  )
  const dropDeepLink = () => {
    if (deepLink) settleDeepLink?.(deepLink, `dropped`)
  }
  useReaderScrollDrops(scrollRef, deepLink !== null, dropDeepLink)

  return (
    <FindPaintContext.Provider value={findPaint}>
    <SessionResultsRawContext.Provider value={session.guide}>
    <RunCardsContext.Provider value={runCards}>
    <EncryptedChatProvider value={encrypted}>
    <TranscriptStreamingContext.Provider value={streaming}>
    <div className="flex h-full min-h-0 flex-col" data-testid="agent-session-view">
      {header}
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden bg-card/40">
        {/* EXP-356: conversation tabs — Main plus one per RUNNING subagent. */}
        {visibleTabs.length > 0 && (
          <div className="shrink-0 py-1" data-testid="session-agent-tabs">
            <div
              className={cn(
                TRANSCRIPT_COLUMN,
                `flex items-center gap-1 overflow-x-auto`
              )}
            >
              <AgentTab
                label="Main"
                active={activeAgent === null}
                onClick={() => setAgentTab(null)}
              />
              {visibleTabs.map((agent) => (
                <AgentTab
                  key={agent.subagentId}
                  label={subagentLabel(agent)}
                  running={!agent.done}
                  active={activeAgent === agent.subagentId}
                  onClick={() => setAgentTab(agent.subagentId)}
                />
              ))}
            </div>
          </div>
        )}
        {/* The activity feed (bottom-anchored, follow-scroll) */}
        <div className="relative min-h-0 flex-1">
          <div
            ref={scrollRef}
            onScroll={onFeedScroll}
            // `agent-feed`: the hook the inline-code tint keys on (EXP-698).
            className={cn(
              // #EXP-1732: a column, so a placeholder takes the room the
              // extras under it leave. #EXP-1782: the scroller ENDS at the
              // Dock band's top edge (the composer's when no card waits):
              // the transcript is clipped there, nothing scrolls under or
              // behind the composer, no bottom fade.
              `agent-feed absolute inset-x-0 top-0 flex flex-col overflow-y-auto overscroll-contain`
            )}
            style={{ bottom: dockHeight, ...edgeFadeStyle(follow.scrolled) }}
          >
            {/* #EXP-1950: an install waiting for approval, where this
                chat's text would stand. */}
            {waitingCode && <InstallWaiting code={waitingCode} />}
            {/* steer-enet.json SENT INPUTS: what was sent (the brief the
                claim consumed included) above the placeholder's copy. */}
            {sentShown && (
              <div className={cn(`shrink-0 pt-2`, TRANSCRIPT_COLUMN)} data-testid="transcript-sent-inputs">
                <ChatConversation
                  rows={sentRows}
                  renderText={renderChatText}
                  wrapRow={wrapFindRow}
                  attachmentSrc={attachmentUrl}
                  chat={{ sessionId: session.id, title: sessionCardModel?.name ?? session.title ?? ``, agentId: session.agentId ?? null }}
                  viewerId={viewerId}
                  member={memberAvatar}
                  viewer={viewerAvatar}
                  messageTime={messageTime}
                  onOpenSession={onOpenSession}
                  renderIssueRef={renderIssueRef}
                />
              </div>
            )}
            {openWait || waitingCode ? (
              <div className="flex-1" data-testid="transcript-open-wait" />
            ) : noFeedAway ? (
              <CenteredState>
                <div data-testid="transcript-device-away">
                  <EmptyState
                    icon={DeviceOfflineIcon}
                    title={steerNoFeedAway(device.label).title}
                    description={steerNoFeedAway(device.label).text}
                  />
                </div>
              </CenteredState>
            ) : noFeedWaiting ? (
              /* #EXP-2000: nothing to say yet; the own bubbles sit at the bottom. */
              <div className="flex-1" data-testid="transcript-waiting" />
            ) : feedPlaceholder && starting ? (
              /* N-11: no status row over the feed; before the first turn the
                 column holds the placeholder rows over "Starting on …". */
              <div
                className={cn(TRANSCRIPT_COLUMN, `flex shrink-0 flex-col gap-2 py-4`)}
                data-testid="transcript-placeholder"
              >
                <SkeletonRows rowHeight={36} className="-mx-3" />
                <span className="text-xs text-muted-foreground">{startingCaption}</span>
              </div>
            ) : noFeedIdle || noFeedEnded === `idle` || (waitingForRoom && stalled) ? (
              <CenteredState>
                <EmptyState
                  title={STEER_ENET_NO_FEED_IDLE.title}
                  description={STEER_ENET_NO_FEED_IDLE.text}
                />
              </CenteredState>
            ) : feedPlaceholder &&
              (phase.kind === `connecting` || phase.kind === `starting`) ? (
              /* EXP-1259 D8.3: placeholder rows in the column, the phase as
                 a muted caption. */
              <div
                className={cn(TRANSCRIPT_COLUMN, `flex shrink-0 flex-col gap-2 py-4`)}
                data-testid="transcript-placeholder"
              >
                <SkeletonRows rowHeight={36} className="-mx-3" />
                <span className="text-xs text-muted-foreground">
                  {phase.kind === `starting`
                    ? `The agent is starting. Waiting for the live stream…`
                    : `Connecting…`}
                </span>
              </div>
            ) : feedPlaceholder && live ? (
              <CenteredState>
                <EmptyState
                  title="Waiting for activity"
                  description="This session isn't publishing an activity feed yet."
                />
              </CenteredState>
            ) : noFeedEnded === `offline` && phase.kind === `ended` ? (
              /* VAPP-171: an ended row no device fed — the machine that holds
                 its transcript, named (×4). */
              <CenteredState>
                <span className="text-xs text-muted-foreground" data-testid="transcript-device-offline">
                  {phase.detail}
                </span>
              </CenteredState>
            ) : activeAgent !== null ? (
              <div
                ref={follow.contentRef}
                className={cn(`flex min-h-full shrink-0 flex-col justify-end py-2`, TRANSCRIPT_COLUMN)}
                style={{ paddingBottom: DOCK_GAP }}
              >
                <AgentConversation
                  summary={agents.find((a) => a.subagentId === activeAgent)}
                  items={agentItems}
                  live={live && !sessionEnded}
                  viewer={viewerAvatar}
                  express={{ sessionId: session.id, turnLive, onAction: surfaceAction }}
                />
              </div>
            ) : (
              <div
                ref={follow.contentRef}
                className={cn(`flex min-h-full shrink-0 flex-col justify-end py-2`, TRANSCRIPT_COLUMN)}
                style={{ paddingBottom: DOCK_GAP }}
                // #EXP-1891: the web capture's feed gate (a transcript row drawn).
                data-testid="transcript-feed"
                data-feed={rows.length > 0 ? `rows` : `empty`}
              >
                {canLoadEarlier ? <LoadEarlierButton onClick={loadEarlier} /> : null}
                {renderToolCards(cardAnchors.unanchored, `head`)}
                {rows.map((row, index) => (
                  <Fragment key={row.kind === `single` ? `row-${row.item.id}` : `row-${row.id}`}>
                    {memoTranscriptRow(row, index, rows)}
                    {renderToolCards(
                      rowItemIds(row).flatMap((id) => cardAnchors.anchors.get(id) ?? []),
                      `after`
                    )}
                  </Fragment>
                ))}
                {/* EXP-850 §3: a card whose `Workflow` row is outside the
                    window lands at the tail (×4). */}
                {orphanWorkflows.map((workflow, index) => (
                  <div
                    key={`workflow-${workflow.id}`}
                    className={transcriptGapClass(
                      index > 0
                        ? `tool`
                        : rows.length === 0
                          ? null
                          : rowClass(rows[rows.length - 1]),
                      `tool`
                    )}
                  >
                    <WorkflowCardRow
                      workflow={workflow}
                      duplicates={workflowDuplicates.get(workflow.id)}
                      onOpenAgent={setAgentTab}
                    />
                  </div>
                ))}
                {/* #FEED-260: the synced messages after a not-live feed. */}
                {syncedTailRows.length > 0 && (
                  <div className={TRANSCRIPT_GAP_CLASS.gapBlock} data-testid="transcript-synced-tail">
                    <ChatConversation
                      rows={syncedTailRows}
                      renderText={renderChatText}
                      wrapRow={wrapFindRow}
                      onSurfaceAction={surfaceAction}
                      attachmentSrc={attachmentUrl}
                      chat={{ sessionId: session.id, title: sessionCardModel?.name ?? session.title ?? ``, agentId: session.agentId ?? null }}
                      viewerId={viewerId}
                      member={memberAvatar}
                      viewer={viewerAvatar}
                      messageTime={messageTime}
                      deliveryOf={deliveryOf}
                      onOpenSession={onOpenSession}
                      renderIssueRef={renderIssueRef}
                    />
                  </div>
                )}
                {tailCalls.map((call) => {
                  const card = callCards.get(call.id)
                  return card ? (
                    <div key={call.id} className={TRANSCRIPT_GAP_CLASS.gapBlock} data-testid="transcript-call">
                      <SessionCard card={card} onOpen={onOpenSession ? () => onOpenSession(call.id) : undefined} />
                    </div>
                  ) : null
                })}
                {/* #EXP-2087 (ask-dock.json `tail`): an open card with no
                    call in the feed draws after the last row. */}
                {renderToolCards(cardAnchors.tail, `tail`)}
                {chatExtras}
                {offlineLine && (
                  <div className={TRANSCRIPT_GAP_CLASS.gapBlock} data-testid="transcript-offline-line">
                    <TranscriptMarker label={steerNoFeedAway(device.label).title} />
                  </div>
                )}
                {/* EXP-389: the agent-is-busy footer under the newest event. */}
                {working && (
                  <div
                    className={transcriptGapClass(
                      orphanWorkflows.length > 0
                        ? `tool`
                        : rows.length === 0
                          ? null
                          : rowClass(rows[rows.length - 1]),
                      `tool`
                    )}
                  >
                    <WorkingIndicatorRow
                      agent={session.cli}
                      startedAt={turnStartedAt}
                      tokens={turnTokens}
                      writing={turnWriting}
                      workflow={runningWorkflow}
                    />
                  </div>
                )}
              </div>
            )}
            {!openWait && placeholderShown && (chatExtras || waitingCardIds.length > 0) && (
              <div
                className={cn(`shrink-0 py-2`, TRANSCRIPT_COLUMN)}
                style={{ paddingBottom: DOCK_GAP }}
                data-testid="session-placeholder-extras"
              >
                {renderToolCards(waitingCardIds, `placeholder`)}
                {chatExtras}
              </div>
            )}
          </div>
          {/* EXP-1191: the arrow-only circle ×4, 12px above the composer. */}
          <JumpToBottomButton
            visible={!atBottom && (feed.length > 0 || syncedTailRows.length > 0)}
            unseen={follow.unseen}
            className="absolute left-1/2 z-30 -translate-x-1/2"
            style={{ bottom: dockHeight + JUMP_TO_BOTTOM_GAP }}
            onClick={() => {
              dropDeepLink()
              jumpToBottom()
            }}
          />
          {/* N-12: THE Dock over the transcript's bottom edge: the waiting
              cards (the relay's, the tool-posted ones), THE Queue, the
              queued messages and the status banners, then the composer (a
              phone's floats in the work bar instead). */}
          <ChatDock
            rows={suggestions ? [...suggestionRows, ...askRows] : askRows}
            asks
            frontRequest={frontRequest}
            following={atBottom}
            askTimes={askTimes ?? ownAskTimes}
            onDismiss={canAnswerCards ? (rowId) => void answerCard(rowId, { dismissed: true }) : undefined}
            onOpenPlan={(plan) => openPlan(plan.sessionId, plan.id)}
            suggestions={suggestions}
            onOpenSession={onOpenSession}
            renderIssueRef={renderIssueRef}
            sessionName={noSessionName}
            renderText={renderChatText}
            attachmentSrc={attachmentUrl}
            pending={cardsPending}
            onAnswer={(rowId, input) => (canAnswerCards ? void answerCard(rowId, input) : undefined)}
            onDecide={(rowId, input) => (canAnswerCards ? void answerCard(rowId, input) : undefined)}
            sources={sessionDock.sources}
            renderSheet={sessionDock.renderSheet}
            renderAction={sessionDock.renderAction}
            composer={composerFloats ? undefined : composer}
            onHeight={setDockHeight}
            phoneClearance={composerFloats}
          />
        </div>

        {composer && composerFloats ? composer : null}
      </div>
    </div>
    </TranscriptStreamingContext.Provider>
    </EncryptedChatProvider>
    </RunCardsContext.Provider>
    </SessionResultsRawContext.Provider>
    </FindPaintContext.Provider>
  )
}

/** EXP-1280: a tool-posted card's pictures resolve against the app. */
const attachmentUrl = (attachmentId: string) => `/api/attachments/${attachmentId}`
const noSessionName = () => null
const NO_ROWS: SessionChatRow[] = []
const NO_TREE: readonly SessionRow[] = []
const NO_ISSUES: readonly TreeIssue[] = []
const NO_DOCKED: ReadonlySet<string> = new Set()
const NO_OUTBOX: readonly { clientId: string; text: string }[] = []

/** #EXP-1998: the drawn ids of `all` (oldest first): the newest `max`, or
 *  every one from `from` on when that reaches further back. */
export function widenedIds(all: readonly string[], max: number, from: string | null): ReadonlySet<string> {
  const at = from === null ? -1 : all.indexOf(from)
  const ids = at >= 0 && all.length - at > max ? all.slice(at) : all.slice(Math.max(0, all.length - max))
  return ids.length === 0 ? NO_SENT_IDS : new Set(ids)
}

/** #EXP-1975 (find-in-chat.json): a drawn chat row's find key: a bubble
 *  (a person's or the agent's message, a child's report) = `m:<messageId>`;
 *  the rest (markers, cards) count nothing. */
export function chatRowFindKey(row: SessionChatRow): string | null {
  if (row.type === `report` || (row.type === `message` && row.author !== `system`)) return findMessageKey(row.id)
  return null
}

/** #EXP-1975: an outbox entry with no row yet = `o:<clientId>`. */
export function outboxFindKey(clientId: string): string {
  return `o:${clientId}`
}

/** #EXP-1975: `ChatConversation`'s `wrapRow`: each bubble paints its marks. */
export function wrapFindRow(row: SessionChatRow, body: ReactNode): ReactNode {
  return <FindRow findKey={chatRowFindKey(row)}>{body}</FindRow>
}

/** #EXP-1975: what a person's bubble shows (`UserMessageBubble`): the text,
 *  or its prose beside the attachments (none when markers chip it). */
function userBubbleText(text: string): string {
  const { text: body, attachmentIds, files, markers } = parseSteerMessage(text)
  const attached = attachmentIds.length > 0 || files.length > 0
  return attached ? (markers.length > 0 ? `` : body) : text
}

/** #EXP-1975: drawn chat rows' bubbles as find rows (what `MessageBubble`
 *  paints: a message's body, a report's summary). */
export function chatFindRows(rows: readonly SessionChatRow[], query: string): TranscriptFindRow[] {
  const out: TranscriptFindRow[] = []
  for (const row of rows) {
    const key = chatRowFindKey(row)
    if (!key) continue
    // #EXP-2067: an agent's text (a report included) counts its pure prose.
    const text =
      row.type === `report` ? plainProse(row.summary || row.text) : row.type === `message` ? (row.author === `agent` ? plainProse(row.body) : row.body) : ``
    out.push({ key, count: text ? markdownHighlightCount(text, query) : 0, itemId: null, outputCount: 0 })
  }
  return out
}

/** #EXP-2062 (find-in-chat.json WHAT IS LOADED): the loaded synced
 *  messages the host would draw (`drawable`) holding `query`, as message
 *  hits with their time: what an on-demand host finds without the store. */
export function findOwnMessageHits(input: {
  sessionId: string
  messages: readonly { id: string; authorKind?: string | null; body?: unknown; createdAt: string | number | Date }[]
  drawable: readonly string[]
  query: string
}): TimedFindHit[] {
  const drawable = new Set(input.drawable)
  const out: TimedFindHit[] = []
  for (const message of input.messages) {
    if (!drawable.has(message.id)) continue
    const body = typeof message.body === `string` ? message.body : ``
    // As the bubble shows it (chatFindRows): an agent's pure prose.
    const text = message.authorKind === `agent` ? plainProse(body) : body
    if (!text || markdownHighlightCount(text, input.query) === 0) continue
    out.push({ sessionId: input.sessionId, messageId: message.id, kind: `message`, at: new Date(message.createdAt).getTime() })
  }
  return out
}

/** #EXP-1975 (find-in-chat.json): the chat screen's loaded find rows =
 *  EVERY bubble it shows, in drawn order: the transcript's rows, the synced
 *  tail, the own tail (own rows, then outbox entries with no row yet);
 *  while the no-transcript placeholder shows, the sent inputs above it,
 *  then the own tail. */
export function chatScreenFindRows(input: {
  query: string
  feed: readonly FeedItem[]
  sessionId: string
  isCommand: (text: string) => boolean
  /** The no-transcript placeholder shows (no feed rows, no synced tail). */
  placeholder: boolean
  /** The sent inputs drawn above the placeholder (empty = none drawn). */
  sent: readonly SessionChatRow[]
  syncedTail: readonly SessionChatRow[]
  /** The own tail's rows (handoff, queued; suggestions count nothing). */
  ownTail: readonly SessionChatRow[]
  outbox: readonly { clientId: string; text: string }[]
}): TranscriptFindRow[] {
  const { query } = input
  const head = input.placeholder
    ? chatFindRows(input.sent, query)
    : [...transcriptFindRows(input.feed, input.sessionId, query, input.isCommand), ...chatFindRows(input.syncedTail, query)]
  const outbox = input.outbox.map((entry): TranscriptFindRow => {
    const shown = userBubbleText(entry.text)
    return { key: outboxFindKey(entry.clientId), count: shown ? markdownHighlightCount(shown, query) : 0, itemId: null, outputCount: 0 }
  })
  return [...head, ...chatFindRows(input.ownTail, query), ...outbox]
}

/** #FEED-237 (message-delivery.json): an outbox entry = the viewer's own
 *  bubble with the clock, or the red mark whose menu retries or deletes. */
function OutboxBubble({ sessionId, entry, tail }: { sessionId: string; entry: WebOutboxEntry; tail: boolean }) {
  const state = deliveryState({
    local: entry.state,
    stored: entry.messageId !== null,
    deliveredAt: null,
    consumedAt: null,
    echoed: false,
  })
  const actions = bubbleActions({ state, stored: entry.messageId !== null })
  return (
    <UserMessageBubble
      text={entry.text}
      tail={tail}
      time={userMessageTime(new Date(entry.createdAt))}
      status={state}
      menu={actions.map((action) => ({
        kind: `item` as const,
        id: action,
        label: MESSAGE_DELIVERY_COPY.menu[action],
        destructive: action !== `retry`,
        onSelect: () => {
          if (action === `retry`) retryOutboxEntry(sessionId, entry.clientId)
          else if (action === `delete`) deleteOutboxEntry(sessionId, entry.clientId)
          else if (entry.messageId) {
            const messageId = entry.messageId
            void unqueueMessage(messageId).then((removed) => {
              if (removed) deleteOutboxEntry(sessionId, entry.clientId)
            })
          }
        },
      }))}
    />
  )
}

/** #EXP-1732: the session's suggested-tasks cards and the person's queued
 *  messages (`consumedAt` null) in THE chat row form, oldest first. */
export function chatExtraRows(
  session: SessionRow,
  messages: readonly MessageRowLike[],
  tree: readonly SessionRow[],
  issues: readonly TreeIssue[],
  sentIds: ReadonlySet<string> = NO_SENT_IDS
): SessionChatRow[] {
  const picks = messages.filter(
    (message) =>
      (message.card as { kind?: unknown } | null)?.kind === `suggestions` ||
      (message.authorKind === `user` && message.consumedAt === null) ||
      sentIds.has(message.id)
  )
  if (picks.length === 0) return []
  return buildSessionChat({
    root: toTreeSession(session),
    sessions: tree.map(toTreeSession),
    sessionIssues: [],
    issues,
    messages: picks.map(toTreeMessage),
    pullRequests: [],
    now: new Date().toISOString(),
  }).rows.filter(
    (row) =>
      row.type === `suggestions` ||
      (row.type === `message` && row.queued) ||
      ((row.type === `message` || row.type === `locked`) && sentIds.has(row.id))
  )
}

const NO_SENT_IDS: ReadonlySet<string> = new Set()

/** steer-enet.json SENT INPUTS: the ids of the session's card-less person
 *  inputs the device consumed, the newest `noFeedInputsMax` (the messages
 *  are this session's own, `useSessionMessages`). */
export function noFeedSentIds(
  messages: readonly MessageRowLike[],
  max: number = STEER_NO_FEED_INPUTS_MAX
): ReadonlySet<string> {
  const ids = steerNoFeedInputs(
    messages.map((message) => ({
      id: message.id,
      authorKind: message.authorKind,
      card: message.card,
      consumedAt: message.consumedAt == null ? null : String(message.consumedAt),
      createdAt: new Date(message.createdAt).toISOString(),
    })),
    max
  ).map((message) => message.id)
  return ids.length === 0 ? NO_SENT_IDS : new Set(ids)
}
const NO_DOCK_SLOTS: SteerDockSlots = { taskList: [], backgroundTasks: [], queue: [], compacting: null, rateLimit: null }

/** EXP-1280: this session's TOOL-posted cards (ask-dock.json
 *  `sessionCards`) in THE chat row form, oldest first. */
function toolCardRows(session: SessionRow, messages: readonly MessageRowLike[]): SessionChatRow[] {
  const ids = new Set(
    sessionCards(messages.map(toTreeMessage))
      .filter((card) => card.kind !== `surface`)
      .map((card) => card.id)
  )
  const cards = messages.filter((message) => ids.has(message.id))
  if (cards.length === 0) return []
  return buildSessionChat({
    root: toTreeSession(session),
    sessions: [],
    sessionIssues: [],
    issues: [],
    messages: cards.map(toTreeMessage),
    pullRequests: [],
    now: new Date().toISOString(),
  }).rows.filter((row) => row.type === `plan` || row.type === `question`)
}

type MessageRowLike = Parameters<typeof toTreeMessage>[0]

type TreeMessageLike = ReturnType<typeof toTreeMessage>

/** #NEW-146: this session's ENGINE-posted elicitation cards (excluded from
 *  `sessionCards`: their live frame draws them), OPENED (a sealed card's
 *  sidecar reads only after `toTreeMessage`). */
function elicitationCardMessages(messages: readonly MessageRowLike[]): TreeMessageLike[] {
  const cards: TreeMessageLike[] = []
  for (const row of messages) {
    if (!row.card) continue
    const message = toTreeMessage(row)
    const card = message.card as { kind?: unknown; elicitation?: unknown } | null
    if (card?.kind === `question` && card.elicitation != null) cards.push(message)
  }
  return cards
}

/** What the drawn elicitation cards depend on (their ids, answers, cards). */
function elicitationCardsKey(cards: readonly TreeMessageLike[]): string {
  return cards.map((message) => `${message.id}|${String(message.answeredAt)}|${JSON.stringify(message.card)}`).join(`\n`)
}

/** The cards as THE chat rows by message id, beside the messages
 *  `elicitationFeedCard` matches a frame against. */
function elicitationCardRows(
  session: SessionRow,
  cards: TreeMessageLike[]
): { messages: TreeMessageLike[]; rows: ReadonlyMap<string, SessionChatRow> } {
  if (cards.length === 0) return NO_ELICITATION_CARDS
  const rows = buildSessionChat({
    root: toTreeSession(session),
    sessions: [],
    sessionIssues: [],
    issues: [],
    messages: cards,
    pullRequests: [],
    now: new Date().toISOString(),
  }).rows.filter((row) => row.type === `question`)
  return { messages: cards, rows: new Map(rows.map((row) => [row.id, row])) }
}
const NO_ELICITATION_CARDS = { messages: [] as TreeMessageLike[], rows: new Map<string, SessionChatRow>() }

/** Chat 58cb32df: this session's `surface` cards as THE chat rows. */
function surfaceCardRows(session: SessionRow, messages: readonly MessageRowLike[]): SessionChatRow[] {
  const cards = messages.filter((message) => (message.card as { kind?: unknown } | null)?.kind === `surface`)
  if (cards.length === 0) return []
  return buildSessionChat({
    root: toTreeSession(session),
    sessions: [],
    sessionIssues: [],
    issues: [],
    messages: cards.map(toTreeMessage),
    pullRequests: [],
    now: new Date().toISOString(),
  }).rows.filter((row) => row.type === `surface`)
}

/** The feed item ids a transcript row draws. */
/** A raw feed row as the transcript sees it (#EXP-1736). */
type FeedRowLike = { kind: string; id?: string | number; item?: { id: number; kind: string; text?: string; name?: string; workflowId?: string | null; checkIns?: number } }

/** The key a feed row's layout is stored under. */
function feedRowKey(row: FeedRowLike): string {
  return row.kind === `single` ? `i${row.item!.id}` : `r${String(row.id)}`
}

/** The feed rows that paint as a bubble: the agent's prose, a session input. */
function isBubbleRow(row: FeedRowLike): boolean {
  if (row.kind !== `single`) return false
  const item = row.item!
  if (item.kind === `narration`) return true
  return item.kind === `user_message` && !commandDivider(item.text ?? ``)
}

/** The viewer stands in for whoever typed into the raw feed (it carries no
 *  author): a typed turn is the viewer's own. */
const FEED_VIEWER = `viewer`

/** #EDE-129: every feed item's find key (`e:<session>:<seq>`); a made-up
 *  echo that inherited a seq already keyed gets its own (`#<id>`). */
export function transcriptFindKeys(feed: readonly { id: number; seq: number }[], sessionId: string): Map<number, string> {
  const keys = new Map<number, string>()
  const seen = new Set<string>()
  for (const item of feed) {
    const base = findEventKey(sessionId, item.seq)
    const key = seen.has(base) ? `${base}#${item.id}` : base
    seen.add(base)
    keys.set(item.id, key)
  }
  return keys
}

/** #EDE-129: a plain tool line's title (what `ToolRow` paints) or null for
 *  a call drawn another way (a script card, one of our tools). */
function findToolTitle(item: ToolItem): string | null {
  if (isScriptCall(item) || expToolDisplay(item.name)) return null
  return toolLineModel(item, false, false).title
}

function findToolRow(item: ToolItem, key: string, query: string, group: string | null, itemId: number): TranscriptFindRow {
  const title = findToolTitle(item)
  const outputCount = title !== null && item.output ? highlightCount(item.output, query) : 0
  return { key, count: title === null ? 0 : highlightCount(title, query), group, outputHit: outputCount > 0, itemId, outputCount }
}

/** #EDE-129 (find-in-chat.json): the loaded transcript's countable rows for
 *  `query`, top to bottom, over the WHOLE feed: a narration's and a person's
 *  bubble text (as `NarrationBubble` / `UserMessageBubble` draw it), a
 *  plain tool line's title (+ its output's stop), a folded run's members
 *  (`group`); never thoughts, cards or markers. */
export function transcriptFindRows(
  feed: readonly FeedItem[],
  sessionId: string,
  query: string,
  isCommand: (text: string) => boolean
): TranscriptFindRow[] {
  const keys = transcriptFindKeys(feed, sessionId)
  const out: TranscriptFindRow[] = []
  for (const row of shownFeedRows(groupFeedRows(feed, 0))) {
    if (row.kind === `toolRun`) {
      const group = `g:${row.items[0]?.id}`
      for (const item of row.items) if (item.kind === `tool`) out.push(findToolRow(item, keys.get(item.id)!, query, group, item.id))
      continue
    }
    if (row.kind !== `single`) continue
    const item = row.item
    const key = keys.get(item.id)!
    if (item.kind === `narration`) {
      // #EXP-2067: find reads the pure prose (a block's raw is never a hit).
      out.push({ key, count: markdownHighlightCount(plainProse(item.text), query), itemId: item.id, outputCount: 0 })
    } else if (item.kind === `user_message`) {
      if (commandDivider(item.text) || isCommand(item.text) || item.checkIns) continue
      const input = feedInput(item.text)
      if (input?.kind === `marker`) continue
      const action = parseActionInput(item.text)
      const ask = input?.kind === `relay` && !input.report ? askInput(input.body) : null
      const shown = action ? action.body : userBubbleText(ask ? ask.text : input?.kind === `relay` || input?.kind === `member` ? input.body : item.text)
      out.push({ key, count: shown ? markdownHighlightCount(shown, query) : 0, itemId: item.id, outputCount: 0 })
    } else if (item.kind === `tool` && !item.workflowId && !traceNotice(item.name) && (!item.diff || isScriptCall(item))) {
      out.push(findToolRow(item, key, query, null, item.id))
    }
  }
  return out
}

/** #EXP-1736 (transcript-grouping.json): the raw feed's rows as transcript
 *  items: prose and session inputs are messages, the work rows the agent's
 *  trace, the rest full rows. */
export function feedTranscriptLayout(
  rows: readonly FeedRowLike[],
  chat: { sessionId: string; title: string; agentId: string | null },
  options: {
    origin?: SessionXrefModel | null
    fromStart?: boolean
    isCommand?: (text: string) => boolean
    /** #EXP-1943: the tree's call sessions (their reports = cards). */
    callIds?: ReadonlySet<string>
    /** #EXP-1990: the viewer and the members' names (a group chat's inputs). */
    viewerId?: string | null
    memberName?: (userId: string) => string | null
  } = {}
): Map<string, TranscriptRowLayout> {
  const sessions = new Map<string, { id: string; title: string; agentId: string | null }>()
  const members = new Map<string, string>()
  const origin = options.origin ?? null
  if (origin) sessions.set(origin.sessionId, { id: origin.sessionId, title: origin.name, agentId: origin.agentId })
  const items: TranscriptItem[] = rows.map((row) => {
    const id = feedRowKey(row)
    if (row.kind === `toolRun` || row.kind === `expRun` || row.kind === `edits` || row.kind === `subagent`) {
      return { id, kind: `trace` }
    }
    if (row.kind !== `single`) return { id, kind: `full` }
    const item = row.item!
    switch (item.kind) {
      case `narration`:
        return { id, kind: `message`, authorKind: `agent` }
      case `user_message`: {
        if (commandDivider(item.text ?? ``) || options.isCommand?.(item.text ?? ``)) return { id, kind: `full` }
        if (options.callIds?.size && feedCallSession(item.text ?? ``, options.callIds)) return { id, kind: `full` }
        // #FEED-317: the schedule line is the agent's own trace line.
        if (item.checkIns) return { id, kind: `trace` }
        const cross = feedInput(item.text ?? ``)
        if (cross?.kind === `marker`) return { id, kind: `full` }
        // #EXP-1990: a member's line in a team agent's group chat: theirs
        // (the viewer's own = their own bubble).
        if (cross?.kind === `member`) {
          if (cross.userId === options.viewerId) return { id, kind: `message`, authorKind: `user`, authorId: FEED_VIEWER }
          if (!members.has(cross.userId)) members.set(cross.userId, options.memberName?.(cross.userId) ?? cross.name)
          return { id, kind: `message`, authorKind: `user`, authorId: cross.userId }
        }
        if (cross) {
          if (!sessions.has(cross.sessionId)) {
            sessions.set(cross.sessionId, { id: cross.sessionId, title: cross.name, agentId: null })
          }
          return { id, kind: `message`, authorKind: `agent`, authorSessionId: cross.sessionId }
        }
        return { id, kind: `message`, authorKind: `user`, authorId: FEED_VIEWER }
      }
      case `thought`:
      case `subagent`:
        return { id, kind: `trace` }
      case `tool`:
        // #EXP-1864: a notice is THE inline marker, never a trace line.
        return { id, kind: item.workflowId || traceNotice(item.name) ? `full` : `trace` }
      default:
        return { id, kind: `full` }
    }
  })
  const layouts = transcriptLayout({
    viewerId: FEED_VIEWER,
    chat: { ...chat, originSessionId: origin?.sessionId ?? null, fromStart: options.fromStart ?? true },
    members: [...members].map(([id, name]) => ({ id, name })),
    agents: [],
    sessions: [...sessions.values()],
    items,
  })
  return new Map(layouts.map((layout) => [layout.id, layout]))
}

function rowItemIds(row: { kind: string; item?: { id: number }; items?: readonly { id: number }[] }): number[] {
  if (row.item) return [row.item.id]
  return row.items ? row.items.map((item) => item.id) : []
}

/** EXP-1323 (#EXP-1333): a CHAT's live tail ×4 — while the root's session
 *  works the Conversation ends on ONE status line (the "Working…" row).
 *  N-12: THE Queue left the transcript for the Dock (`useSessionDock`).
 *  Same relay store as the raw view (one connection per session, shared). */
export function SessionLiveTail({ session }: { session: SessionRow }) {
  const store = useMemo(() => acquireSteerSession(session.id), [session.id])
  const {
    phase,
    feed,
    compacting,
    turnState,
    turnStartedAt,
    turnTokens,
    turnWriting,
    runningWorkflow,
  } = useSyncExternalStore(store.subscribe, store.getSnapshot)
  useEffect(() => store.connect(), [store])
  useEffect(
    () => store.noteSessionStatus(session.status, { busy: session.busy, deviceId: session.deviceId }),
    [store, session.status, session.busy, session.deviceId]
  )
  const live = phase.kind === `live`
  const questionIds = useMemo(() => activeQuestionIds(feed), [feed])
  const working = sessionIsWorking({
    live,
    sessionEnded: session.status === `ended`,
    turnState,
    awaitingInput: live && questionIds.size > 0,
    needsInput: session.needsInput,
    blocked: session.blocked != null,
    compacting: compacting !== null,
  })
  if (!working) return null
  return (
    <div data-testid="chat-live-tail" className="flex flex-col gap-2">
      {working && (
        <WorkingIndicatorRow
          agent={session.cli}
          startedAt={turnStartedAt}
          tokens={turnTokens}
          writing={turnWriting}
          workflow={runningWorkflow}
        />
      )}
    </div>
  )
}

// ── Pieces ───────────────────────────────────────────────────────────────────

// Vertically centres the feed's placeholder (an `EmptyState`, or the
// connecting spinner, which is not an empty state) in the scroller.
function CenteredState({ children }: { children: React.ReactNode }) {
  return (
    <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2 p-6 text-center">
      {children}
    </div>
  )
}

/** The trailing "agent is busy" row (EXP-389, rewritten by EXP-850 §5): the
 *  turn's verb, its clock and the tokens it has produced —
 *  `Pondering… (2m 04s · ↓ 12.4k tokens)` — beside the RUNNING AGENT's
 *  working mark (EXP-1191: Claude's spark, the sidebar's; others pulse). While a workflow runs the text is that workflow's caption
 *  (§7) with the same suffix. A publisher that sends no turn start (codex,
 *  and every pre-EXP-850 desktop) degrades to the old bare "Working…", which
 *  is why the group is optional.
 *
 *  The clock ticks HERE, once a second, so a running turn re-renders one row
 *  rather than the whole transcript. Static under reduced motion. */
function WorkingIndicatorRow({
  agent,
  startedAt,
  tokens,
  workflow,
  writing,
}: {
  agent: string | null
  startedAt: number | null
  tokens: number | null
  workflow: WorkflowState | null
  /** EXP-1501: a streaming tool call — `Writing {tool}…` on its own clock. */
  writing?: WorkingWriting | null
}) {
  const [now, setNow] = useState(() => Date.now())
  const ticking = startedAt !== null || Boolean(writing)
  useEffect(() => {
    if (!ticking) return
    const timer = setInterval(() => setNow(Date.now()), 1_000)
    return () => clearInterval(timer)
  }, [ticking])
  const caption = workingCaption({
    startedAt,
    now,
    tokens,
    workflow: workflow ?? undefined,
    writing,
  })
  return (
    <div className={cn(`flex items-center gap-2`, TRANSCRIPT_TOOL_TEXT)}>
      <AgentWorkingMark agent={agent} />
      <span className="min-w-0 truncate text-muted-foreground">{caption}</span>
    </div>
  )
}

/** One Trace line off a pure model (`@exp/domain-contract/trace`): the
 *  concept icon, the title (shimmering while running), the muted
 *  description. `trailing` rides after it (a chevron, a badge). */
function TraceModelLine({
  model,
  description,
  trailing,
  tooltip,
  highlight,
}: {
  /** #EDE-129: find in chat's marks on the title. */
  highlight?: { query: string; current?: number }
  model: TraceLineModel
  /** Overrides the model's description slot (the subagent's badge). */
  description?: ReactNode
  trailing?: ReactNode
  tooltip?: string
}) {
  const Icon = conceptIcon(model.icon as Parameters<typeof conceptIcon>[0])
  return (
    <TraceLine status={model.status}>
      <TraceIcon>
        {/* The slot's own size, whatever button wraps the line. */}
        <Icon className="size-full" />
      </TraceIcon>
      <TraceTitle title={tooltip ?? model.title}>{highlight ? <AppHighlightText text={model.title} highlight={highlight} /> : model.title}</TraceTitle>
      {description ??
        (model.description ? (
          <TraceDescription>{model.description}</TraceDescription>
        ) : null)}
      {trailing}
    </TraceLine>
  )
}

/** EXP-1321/1324: THE Queue (`taskQueue`, fixture `task-queue.json` ×4),
 *  the `tasks` DockCard's sheet body: the running work — shimmering — then
 *  the pending tasks, muted, with no title line of their own (the sheet's
 *  header IS the todo title); "n completed" stays folded. A running
 *  background task's elapsed time ticks once a second. Absent when nothing
 *  is left to do. */
function TaskQueueStrip({
  taskList,
  backgroundTasks,
  feed,
  completedOpen,
  onCompletedOpenChange,
}: {
  taskList: TaskListEntry[]
  backgroundTasks: BackgroundTask[]
  feed: readonly FeedItem[]
  completedOpen: boolean
  onCompletedOpenChange: (open: boolean) => void
}) {
  const ticking = backgroundTasks.some((task) => task.kind !== `agent`)
  const now = useNow(ticking ? 1_000 : 60_000)
  const model = useMemo(
    () =>
      sessionTaskQueue({ taskList, backgroundTasks, feed, now: now.getTime() }),
    [taskList, backgroundTasks, feed, now]
  )
  if (model === null) return null
  const CompletedIcon = model.completed
    ? conceptIcon(model.completed.icon as Parameters<typeof conceptIcon>[0])
    : null
  return (
    <div data-testid={TASK_QUEUE_TEST_IDS.queue}>
      <Trace size="sm">
        <div className="flex flex-col gap-1.5" data-testid={TASK_QUEUE_TEST_IDS.todo}>
          <TaskQueueLines items={model.todo.items} />
        </div>
        {model.completed && CompletedIcon && (
          <TraceCollapsible
            open={completedOpen}
            onOpenChange={onCompletedOpenChange}
            data-testid={TASK_QUEUE_TEST_IDS.completed}
          >
            <TraceCollapsibleTrigger>
              <TraceLine>
                <TraceIcon>
                  <CompletedIcon />
                </TraceIcon>
                <TraceTitle>{model.completed.title}</TraceTitle>
              </TraceLine>
            </TraceCollapsibleTrigger>
            <TraceCollapsibleContent>
              <div className="flex flex-col gap-1.5">
                <TaskQueueLines items={model.completed.items} />
              </div>
            </TraceCollapsibleContent>
          </TraceCollapsible>
        )}
      </Trace>
    </div>
  )
}

/** THE Queue's item lines (icon + label + description; running shimmers,
 *  pending and done sit muted). */
function TaskQueueLines({
  items,
}: {
  items: NonNullable<ReturnType<typeof sessionTaskQueue>>[`todo`][`items`]
}) {
  return items.map((item) => {
    const ItemIcon = conceptIcon(item.icon as Parameters<typeof conceptIcon>[0])
    return (
      <TraceLine
        key={item.key}
        status={
          item.state === `running`
            ? `running`
            : item.state === `pending` || item.state === `done`
              ? `pending`
              : null
        }
      >
        <TraceIcon>
          <ItemIcon />
        </TraceIcon>
        <TraceTitle title={item.label}>{item.label}</TraceTitle>
        {item.description && <TraceDescription>{item.description}</TraceDescription>}
      </TraceLine>
    )
  })
}


/** EXP-916: ONE lane's items — a subagent's fold or a subagent's own
 *  conversation TAB (EXP-1225: a workflow agent's too) — through the same
 *  projection the main transcript runs (`groupLaneRows`), so an edit run
 *  reads as the card it is everywhere else. The ONE row switch a lane has: a
 *  tab used to carry a copy of it.
 *
 *  `gaps` is the only difference between the two readings. A conversation tab
 *  IS a transcript, so its rows take the gap ladder (EXP-787); folded inside a
 *  group row the lane keeps the tighter uniform rhythm, with its tool rows
 *  flush against each other. */
// #PERF-9: memo: the lane re-rendered with every parent render (a scroll
// state flip, an unrelated card), not only when its own items moved.
export const LaneRows = memo(function LaneRows({
  items,
  gaps = false,
  live = false,
  lane = null,
  viewer = null,
  express,
}: {
  items: FeedItem[]
  gaps?: boolean
  /** The lane's agent is still running: its newest unsettled call is live. */
  live?: boolean
  /** #EXP-1876: a conversation TAB groups like a transcript
   *  (transcript-grouping.json): the subagent = its own sender. */
  lane?: { id: string; name: string } | null
  viewer?: UserAvatarUser | null
  /** #EXP-2067: the lane's narration draws its Express blocks (the
   *  session's id for the row keys, the action poster, `turnLive` = the
   *  session's turn still streaming: the main lane's FINAL rule). */
  express?: LaneExpress
}) {
  // #FEED-256: a blank narration (a lone U+200B) draws no bubble.
  const rows = useMemo(
    () => groupLaneRows(items.filter((item) => item.kind !== `narration` || !isBlankText(item.text))),
    [items]
  )
  const liveRowId = live ? liveToolRowId(items) : undefined
  const layouts = useMemo(() => (lane ? laneTranscriptLayout(rows, lane) : null), [rows, lane?.id, lane?.name])
  return (
    <>
      {rows.map((row, index) => {
        const ladder = gaps
          ? transcriptGapClass(
              index === 0 ? null : rowClass(rows[index - 1]),
              rowClass(row)
            )
          : `py-0.5`
        const layout = layouts?.get(feedRowKey(row)) ?? null
        const grouped = Boolean(layout && layout.side !== `full`)
        const content = laneRowContent(row, grouped ? `` : ladder, liveRowId, live, layout, express ? laneRowExpress(express, index, rows.length, live) : null)
        if (!grouped || !layout || !layouts || content === null) return content
        // Two bubbles in a row take the grouping's gap, everything else keeps
        // the ladder (the main transcript's rule).
        const prev = index > 0 ? layouts.get(feedRowKey(rows[index - 1]!)) : undefined
        const isBubble = (r: (typeof rows)[number]) => r.kind === `single` && (r.item.kind === `narration` || r.item.kind === `user_message`)
        const bubbles = index > 0 && isBubble(row) && isBubble(rows[index - 1]!) && prev?.side !== `full`
        return (
          <TranscriptRow
            key={feedRowKey(row)}
            layout={{ ...layout, gap: bubbles ? layout.gap : 0 }}
            avatar={
              layout.sender ? (
                <SenderAvatar sender={layout.sender} agent={null} />
              ) : layout.side === `own` && viewer ? (
                <UserAvatar user={viewer} size={32} />
              ) : null
            }
            className={bubbles ? undefined : ladder}
          >
            {content}
          </TranscriptRow>
        )
      })}
    </>
  )
})

/** #EXP-2067 (chat-express.json): what one lane's narration needs to draw
 *  its blocks. */
export interface LaneExpress {
  sessionId: string
  /** The session's turn still streams (`turnLive`); absent = `live` alone. */
  turnLive?: boolean
  onAction?: (event: ActionEvent, origin: ActionOrigin) => void
}

/** #EXP-2074 (chat-express.json STREAMING): a lane row's FINAL by the main
 *  lane's rule, per lane: a row of its own lane follows it, or its turn ended
 *  (the lane's agent done, or the session's turn idle). */
export function laneRowExpress(express: LaneExpress, index: number, count: number, live: boolean) {
  return { sessionId: express.sessionId, onAction: express.onAction, final: index < count - 1 || !live || express.turnLive === false }
}

/** #EXP-1876: a lane's rows through THE grouping (iOS `laneGrouping`, Android's
 *  lane layouts): prose = the subagent's message, a turn to it = the viewer's,
 *  its work = trace, a notice / ask / error = full. */
export function laneTranscriptLayout(rows: ReturnType<typeof groupLaneRows<FeedItem>>, lane: { id: string; name: string }) {
  const viewer = `viewer`
  const items = rows.map((row) => {
    const id = feedRowKey(row)
    if (row.kind !== `single`) return row.kind === `ask` ? { id, kind: `full` as const } : { id, kind: `trace` as const }
    const item = row.item
    switch (item.kind) {
      case `narration`:
        return { id, kind: `message` as const, authorKind: `agent`, authorId: null, authorSessionId: null }
      case `user_message`:
        return { id, kind: `message` as const, authorKind: `user`, authorId: viewer, authorSessionId: null }
      case `tool`:
        return { id, kind: traceNotice(item.name) ? (`full` as const) : (`trace` as const) }
      case `thought`:
        return { id, kind: `trace` as const }
      default:
        return { id, kind: `full` as const }
    }
  })
  const layouts = transcriptLayout({
    viewerId: viewer,
    chat: { sessionId: lane.id, title: lane.name, agentId: null, originSessionId: null, fromStart: false },
    members: [],
    agents: [],
    sessions: [],
    items,
  })
  return new Map(layouts.map((layout) => [layout.id, layout]))
}

/** One lane row's body (the ladder class on its own wrapper; inside a
 *  TranscriptRow the bubble's group gap replaces it). */
function laneRowContent(
  row: ReturnType<typeof groupLaneRows<FeedItem>>[number],
  gap: string,
  liveRowId: number | undefined,
  live: boolean,
  layout: TranscriptRowLayout | null,
  express: { sessionId: string; final: boolean; onAction?: (event: ActionEvent, origin: ActionOrigin) => void } | null = null
): ReactNode {
        const author = layout?.name ? transcriptSenderName(layout.sender) : null
        const tail = layout?.tail ?? false
        if (row.kind === `edits`) {
          return (
            <div key={row.id} className={gap}>
              <EditsCardRow items={row.items as ToolItem[]} liveRowId={liveRowId ?? null} />
            </div>
          )
        }
        // EXP-948: a lane folds a run of OUR tools into the same captioned
        // row the transcript draws.
        if (row.kind === `expRun`) {
          return (
            <div key={row.id} className={gap}>
              <ExpToolGroupRow items={row.items as ToolItem[]} />
            </div>
          )
        }
        // EXP-1324: a tab is a transcript — its runs are lines `lineGap`
        // apart, never folded (the tab IS the agent's own detail).
        if (row.kind === `toolRun`) {
          return (
            <div key={row.id} className={cn(gap, `flex flex-col gap-1.5`)}>
              {(row.items as ToolItem[]).map((tool) => (
                <ToolRow key={tool.id} item={tool} live={tool.id === liveRowId} />
              ))}
            </div>
          )
        }
        if (row.kind === `subagent` || row.kind === `ask`) return null
        const item = row.item
        if (item.kind === `tool`) {
          return (
            <div key={item.id} className={gap}>
              <ToolRow item={item} live={item.id === liveRowId} />
            </div>
          )
        }
        if (item.kind === `thought`) {
          return (
            <div key={item.id} className={gap}>
              <ThoughtRow item={item} running={live && !item.settled} />
            </div>
          )
        }
        if (item.kind === `narration`) {
          return (
            <div key={item.id} className={gap}>
              <NarrationBubble
                text={item.text}
                author={author}
                tail={tail}
                time={item.at ? userMessageTime(item.at) : null}
                express={
                  express
                    ? { rowKey: expressFeedRowKey(express.sessionId, item.messageId, item.seq), final: express.final, onAction: express.onAction }
                    : undefined
                }
              />
            </div>
          )
        }
        if (item.kind === `user_message`) {
          return (
            <div key={item.id} className={gap}>
              <UserMessageBubble text={item.text} tail={tail} />
            </div>
          )
        }
        if (item.kind === `api_error`) {
          return (
            <div key={item.id} className={gap}>
              <ApiErrorRow message={item.message} errorType={item.errorType} />
            </div>
          )
        }
        return null
}

// memo: a live feed re-renders on every incoming frame; re-painting the
// markdown of unchanged text is the one cost worth avoiding here.
export const NarrationBubble = memo(function NarrationBubble({
  text,
  author = null,
  time = null,
  tail = false,
  express,
}: {
  text: string
  /** #EXP-1736: the sender's name (the group's first bubble). */
  author?: string | null
  /** #EXP-1876: the group's first bubble wears THE tail. */
  tail?: boolean
  /** #EXP-1864: every bubble's `HH:mm` (its first fragment's). */
  time?: string | null
  /** #EXP-2067 (chat-express.json): the row's Express blocks, drawn in place
   *  (`feedRowKey`; FINAL = a row of its lane follows or the turn ended). */
  express?: { rowKey: string; final: boolean; onAction?: (event: ActionEvent, origin: ActionOrigin) => void }
}) {
  // #VAPP-258: a live turn's prose paints as a growing prefix.
  const streaming = useContext(TranscriptStreamingContext)
  const bubble = (body: string, part: ExpressProsePart) => (
    // #EXP-1736: THE message bubble on every client (was a bare paragraph
    // here, a bubble on iOS).
    // #EXP-1888: the whole message, never folded.
    <MessageBubble key={part.key} side="in" author={part.first ? author : null} time={part.last ? time : null} tail={part.first && tail}>
      <div className={cn(`min-w-0 text-foreground/90`, TRANSCRIPT_BODY_TEXT)}>
        <FeedText text={body} ariaLabel="Agent message" hardBreaks streaming={streaming} />
      </div>
    </MessageBubble>
  )
  const whole = bubble(text, { first: true, last: true })
  if (!express) return whole
  return (
    <ExpressMessage
      rowKey={express.rowKey}
      text={text}
      final={express.final}
      messageId={null}
      renderProse={bubble}
      fallback={whole}
      onAction={express.onAction}
    />
  )
})

/** EXP-783 — the window anchor that means "the feed's first row, whatever it
 *  is": set when the reader asks for a page the feed does not hold yet, so a
 *  prepended page is inside the window the moment it lands. Every real id is
 *  above it (ids only ever count down at the front by a finite amount). */
const WINDOW_FROM_START = Number.NEGATIVE_INFINITY

/** How much user/question text shows before the "Show more" fold (the initial
 *  prompt can be 16 KiB). Line-based clamp via CSS; the toggle appears on any
 *  plausibly-clamped text. */
const CLAMP_LINES = 6
const CLAMP_CHARS = 600

function useClampToggle(text: string) {
  const [expanded, setExpanded] = useState(false)
  const clampable =
    text.length > CLAMP_CHARS || text.split(`\n`).length > CLAMP_LINES
  return { expanded, setExpanded, clampable }
}

function ShowMoreButton({
  expanded,
  onToggle,
}: {
  expanded: boolean
  onToggle: () => void
}) {
  return (
    <Button
      variant="text"
      size="inline"
      className="mt-1 font-medium"
      onClick={onToggle}
    >
      {expanded ? `Show less` : `Show more`}
    </Button>
  )
}

/** Splits the prose around its `[Image #N]` markers (EXP-698) and draws each
 *  one as a chip that opens that image. A message carrying markers came from
 *  the composer as chat prose, so the inline linkified rendering is the right
 *  one — markdown blocks could not flow around an inline chip anyway. */
function MarkerText({
  text,
  count,
  onOpen,
}: {
  text: string
  /** How many images the message actually carries. A marker outside
   *  `1..count` — hand-typed, or left behind by an edit — is prose, not a
   *  chip: chipping it would promise a preview there is no image for. */
  count: number
  onOpen: (index: number) => void
}) {
  // A capture group keeps the delimiters, and a literal keeps `lastIndex`
  // out of it (the exported pattern is global).
  const parts = text.split(/(\[Image #\d+\])/)
  return (
    <div className="whitespace-pre-wrap break-words">
      {parts.map((part, i) => {
        const marker = /^\[Image #(\d+)\]$/.exec(part)
        if (marker && Number(marker[1]) >= 1 && Number(marker[1]) <= count) {
          const index = Number(marker[1])
          return (
            <button
              key={i}
              type="button"
              className="align-middle"
              onClick={() => onOpen(index)}
            >
              <Pill size="sm" mode="readonly" leading={<EditorImageIcon />}>
                {`Image ${index}`}
              </Pill>
            </button>
          )
        }
        return linkSegments(part).map((segment, j) =>
          segment.href ? (
            <a
              key={`${i}-${j}`}
              href={segment.href}
              target="_blank"
              rel="noreferrer"
              className="break-all text-primary underline underline-offset-2 hover:opacity-80"
            >
              {segment.text}
            </a>
          ) : (
            <Fragment key={`${i}-${j}`}>{segment.text}</Fragment>
          ),
        )
      })}
    </div>
  )
}

/** A human turn (EXP-78): the initial prompt or a steered message — rendered
 *  right-aligned like the sender's own chat bubble, long text folded. A
 *  steered message with images (EXP-511) splits into its prose — whose
 *  `[Image #N]` markers become chips — and the embeds themselves, which stay
 *  below it. */
const UserMessageBubble = memo(function UserMessageBubble({
  text,
  side = `out`,
  author = null,
  onPress,
  relay = null,
  time = null,
  status = null,
  menu,
  tail = false,
}: {
  /** #EXP-1876: the group's first bubble wears THE tail. */
  tail?: boolean
  /** #EXP-1772: a relay's session name above the bubble (its one link). */
  relay?: { name: string; onPress?: () => void } | null
  text: string
  /** #EXP-1736: `in` = another session's input (its bubble, its name). */
  side?: `in` | `out`
  author?: string | null
  onPress?: () => void
  /** #EXP-1756: the bubble's `HH:mm` (transcript-grouping.json). */
  time?: string | null
  /** #FEED-237: the viewer's own bubble's delivery mark. */
  status?: DeliveryState | null
  /** #FEED-237: the bubble's menu (an outbox entry's Retry / Delete). */
  menu?: readonly MenuEntry[]
}) {
  const { text: body, attachmentIds, files, markers } = parseSteerMessage(text)
  const hasImages = attachmentIds.length > 0
  // Wave D: file lines are peeled off like the embeds and drawn as the
  // comment chat's file chips, never as broken images or raw links.
  const hasAttachments = hasImages || files.length > 0
  const [preview, setPreview] = useState<number | null>(null)
  const openMarker = (index: number) => {
    if (index >= 1 && index <= attachmentIds.length) setPreview(index - 1)
  }
  return (
    <>
      {/* #EXP-1736: THE message bubble (EXP-696's neutral glass for the
          viewer's own turn). */}
      <MessageBubble side={side} author={author} onPress={onPress} relay={relay} time={time} status={status} menu={menu} tail={tail}>
      <div className={TRANSCRIPT_BODY_TEXT}>
          {!hasAttachments ? (
            <FeedText text={text} ariaLabel="Your message" hardBreaks />
          ) : (
            body &&
            (markers.length > 0 ? (
              <MarkerText
                text={body}
                count={attachmentIds.length}
                onOpen={openMarker}
              />
            ) : (
              <FeedText text={body} ariaLabel="Your message" hardBreaks />
            ))
          )}
        {hasImages && (
          <div className={cn(`flex flex-col gap-2`, body && `mt-2`)}>
            {attachmentIds.map((id, i) => (
              <AttachmentThumb
                key={id}
                size="inline"
                src={`/api/attachments/${id}`}
                alt={`Image ${i + 1}`}
                openLabel={`Open image ${i + 1}`}
                onOpen={() => setPreview(i)}
              />
            ))}
          </div>
        )}
        {files.length > 0 && (
          <div
            className={cn(
              `flex flex-wrap gap-2`,
              (body || hasImages) && `mt-2`
            )}
          >
            {files.map((file) => (
              <AttachmentFileLink
                key={file.id}
                href={`/api/attachments/${file.id}`}
                name={file.name}
              />
            ))}
          </div>
        )}
      </div>
      </MessageBubble>
      {preview !== null && attachmentIds[preview] && (
        <ImagePreviewDialog
          open
          onOpenChange={(open) => {
            if (!open) setPreview(null)
          }}
          src={`/api/attachments/${attachmentIds[preview]}`}
          label={`Image ${preview + 1}`}
        />
      )}
    </>
  )
})

/** EXP-724: a steered slash command. Right-aligned like the sender's own
 *  bubble (it IS their turn), but a compact pill — `/compact` is an
 *  instruction to the tool, not prose worth a chat bubble. */
function CommandRow({ name, args }: { name: string; args: string }) {
  return (
    <div className="flex justify-end pl-8">
      <div
        className={cn(
          `flex min-w-0 items-center gap-1.5 rounded-xl border border-glass-stroke-strong bg-glass-active px-3 py-1.5`,
          TRANSCRIPT_TOOL_TEXT
        )}
      >
        <CodingCommandIcon className="size-3.5 shrink-0 text-muted-foreground" />
        <span className="shrink-0 font-mono">/{name}</span>
        {args && (
          <span className="truncate text-muted-foreground">{args}</span>
        )}
      </div>
    </div>
  )
}

/** EXP-724: the hairline a finished compaction leaves in the transcript —
 *  everything above it is no longer in the agent's context. */
type AnswerHandler = (
  item: QuestionItem,
  keys: string[],
  labels: string[],
  /** EXP-513: the typed reply for a `freeText` option. */
  text?: string
) => void

type SendHandler = (text: string) => boolean

/** The interactive half of a question card: the options, the immediate lock
 *  once an answer goes out, and the resolved answer. ONE answer path (EXP-672):
 *  the card's wire id rides the semantic `answer` frame and the desktop
 *  confirms with `answer_ack`. A card WITHOUT an id comes from a desktop too
 *  old to publish one — it renders read-only with an update hint rather than a
 *  dead control (the raw-keystroke fallback is gone).
 *
 *  EXP-788: ONE panel on all four clients — a vertical list of full-width
 *  option buttons wearing number chips, `1`-`9` and Enter selecting while no
 *  field has focus. EXP-820: the free answer is typed IN the card — a
 *  question's "Type something." row and a plan's reject row open an inline
 *  field under themselves (the composer is hidden while a card is pending).
 *  `editing` re-opens an answered step of a still-open ask so its answer can
 *  be changed (the engine re-records and re-resolves it in place). */
function QuestionPrompt({
  item,
  active,
  canAnswer,
  answerState,
  onAnswer,
  onSend,
  variant = `default`,
  hotkeys = false,
  editing = false,
  onAnswered,
}: {
  item: QuestionItem
  /** Still answerable per the feed — the session is blocked on this card. */
  active: boolean
  /** Live (and not ended) — whether this client may answer at all. */
  canAnswer: boolean
  answerState?: AnswerState
  onAnswer: AnswerHandler
  /** A plan's typed feedback follows its reject as the next message. */
  onSend?: SendHandler
  /** `plan`/`submit` promote the first option to the primary action. */
  variant?: `default` | `plan` | `submit`
  /** This is THE pending card: the number keys and Enter act on it. */
  hotkeys?: boolean
  /** EXP-820: an answered step being revisited — answerable although
   *  resolved, starting from what was chosen. */
  editing?: boolean
  /** Fires once an answer went out (the stepper closes its edit on it). */
  onAnswered?: () => void
}) {
  const locked = isAnswerLocked(answerState)
  /** A card an old desktop published without a wire id — unanswerable here. */
  const unanswerable = item.questionId === undefined
  const answerable =
    active &&
    canAnswer &&
    !locked &&
    !unanswerable &&
    (editing || item.resolved !== true)

  // EXP-1316: THE card's prompt (`@exp/ui` AskPrompt, shared with the
  // chat conversation); a plan reject's typed feedback follows as the next
  // message (`freeAnswerFor`).
  const answer = (keys: string[], labels: string[], text?: string) => {
    if (item.planMode && text !== undefined) {
      const free = freeAnswerFor(item, text)
      if (!free) return
      onAnswer(item, free.keys, free.labels, free.text)
      if (free.followUp !== undefined) onSend?.(free.followUp)
    } else {
      onAnswer(item, keys, labels, text)
    }
    onAnswered?.()
  }

  return (
    <AskPrompt
      options={item.options}
      multiSelect={item.multiSelect}
      planMode={item.planMode}
      variant={variant}
      answerable={answerable}
      locked={locked ? { labels: answerState?.labels ?? [] } : null}
      resolved={
        item.resolved === true && !editing
          ? { answer: item.answer, dismissed: item.dismissed === true }
          : null
      }
      initialPicked={editing ? recordedKeys(item) : undefined}
      hotkeys={hotkeys}
      onAnswer={answer}
    >
      {answerState?.status === `error` && (
        <div className="mt-1.5 text-caption text-yellow-400">
          No confirmation from the desktop. Pick again to retry.
        </div>
      )}
      {unanswerable && active && canAnswer && (
        <div className="mt-2 text-xs text-muted-foreground">
          Update the desktop app to answer this here.
        </div>
      )}
      {active && !canAnswer && !unanswerable && (
        <div className="mt-2 text-xs text-muted-foreground">
          {item.planMode
            ? `Waiting for approval. You're viewing read-only.`
            : `Waiting for an answer. You're viewing read-only.`}
        </div>
      )}
    </AskPrompt>
  )
}

/** EXP-820: the keys behind a resolved step's answer — the options whose
 *  labels the resolution lists — so revisiting the step starts from them. */
function recordedKeys(item: QuestionItem): string[] {
  if (!item.answer) return []
  const labels = new Set(item.answer.split(`, `))
  return item.options.filter((o) => labels.has(o.label)).map((o) => o.key)
}

/** A synced timestamp as the ISO string `agentInstructionsChanged` reads. */
function stampOf(value: Date | string | null | undefined): string | null {
  if (!value) return null
  return typeof value === `string` ? value : value.toISOString()
}

/** #EXP-1383 (chats.json `agentHint`): the "Instructions changed" banner
 *  of an agent chat's ROOT that still runs on instructions older than the
 *  agent's current ones (`agentInstructionsChanged`), as a Dock source, and
 *  its action: the agent menu's New conversation (`sendAgentLine` with
 *  `AGENT_MENU_SENDS.newConversation`). null source = no hint. */
export function useAgentHintDock(session: SessionRow | null): {
  source: DockSource | null
  renderAction: (row: DockRow) => ReactNode
} {
  const agentChatId = session && session.parentId === null ? session.agentId : null
  const { agent } = useAgentRow(agentChatId)
  const changed =
    session !== null &&
    agent !== null &&
    agentInstructionsChanged({
      sessionStamp: stampOf(session.agentInstructionsAt),
      agentStamp: stampOf(agent.instructionsUpdatedAt),
    })
  const source = useMemo<DockSource | null>(
    () =>
      changed
        ? {
            kind: `banner`,
            id: AGENT_HINT_BANNER.id,
            icon: AGENT_HINT_BANNER.icon,
            label: AGENT_HINT_BANNER.label,
            text: AGENT_HINT_BANNER.text,
            tone: AGENT_HINT_BANNER.tone as `muted`,
            action: AGENT_HINT_BANNER.action,
          }
        : null,
    [changed]
  )
  const renderAction = (row: DockRow): ReactNode => {
    const text = AGENT_MENU_SENDS.newConversation
    if (row.id !== `banner:${AGENT_HINT_BANNER.id}` || !session || !agent || !text) return null
    return (
      <Button
        variant="outline"
        size="xs"
        data-testid="dock-instructions-new"
        onClick={() =>
          void sendAgentLine({ teamId: session.teamId, agentId: agent.id, conversationId: session.id, text })
        }
      >
        {row.action}
      </Button>
    )
  }
  return { source, renderAction }
}

/** N-12: the session's Dock beyond the asks: THE Queue (task-queue.json),
 *  the queued messages (EXP-861, the X revokes a held one) and the status
 *  banners (EXP-877 a dropped stream
 *  with its Reconnect, EXP-804 the persisted usage wall with EXP-849's
 *  account switch, EXP-724 the compaction strip, EXP-784 the rate-limit
 *  window, the starting line), as `DockSource`s with their sheets and
 *  actions (dock.json `banner`: the host's words). The session view and
 *  the chat's Conversation share it (one relay store per session). */
/** #EXP-1545: a chat's children (each with the name its tabs show). */
export interface DockChild {
  session: SessionRow
  name: string
}

const NO_CHILDREN: readonly DockChild[] = []

/** #EXP-1678 (dock.json ONE CHILD STREAM): children read closed, by session
 *  id, keyed by their activeAt then; kept across chat mounts. */
const closedQueueReads = new Map<string, { activeAt: number | null; at: number }>()
const NO_SUBSCRIBE = () => () => {}
const NO_SNAPSHOT = () => null

function streamPhase(phase: ViewerPhase): `connecting` | `live` | `starting` | `closed` | `ended` {
  switch (phase.kind) {
    case `idle`:
    case `connecting`:
      return `connecting`
    default:
      return phase.kind
  }
}

function snapshotQueueOpen(snapshot: SteerSessionSnapshot): boolean {
  const { taskList, backgroundTasks, feed } = snapshot
  return Boolean(sessionTaskQueue({ taskList, backgroundTasks, feed, now: Date.now() })?.todo.items.length)
}

/** #EXP-1545 (dock.json CHAT QUEUE) + #EXP-1678 (ONE CHILD STREAM): the
 *  relay snapshot of the ONE Live child `chatQueueProbe` names (LOCAL
 *  FIRST: the per-session store's last-known slots while it dials); the
 *  chat never opens a stream per Live child (a burst of joins to one
 *  device). An ended child is not read at all. */
function useChildSnapshots(
  children: readonly DockChild[],
  rootOpen: boolean
): { child: DockChild; snapshot: SteerSessionSnapshot }[] {
  const live = useMemo(() => children.filter((child) => child.session.status !== `ended`), [children])
  const [held, setHeld] = useState<{ id: string; at: number } | null>(null)
  const [, setTick] = useState(0)
  const heldId = held?.id ?? null
  const store = useMemo(() => (heldId ? acquireSteerSession(heldId) : null), [heldId])
  useEffect(() => {
    store?.connect()
  }, [store])
  const snapshot = useSyncExternalStore(store?.subscribe ?? NO_SUBSCRIBE, store?.getSnapshot ?? NO_SNAPSHOT)
  const heldOpen = useMemo(() => (snapshot ? snapshotQueueOpen(snapshot) : false), [snapshot])
  const now = Date.now()
  const probes: ChatQueueProbe[] = live.map((child) => {
    const id = child.session.id
    const at = activeAt(child.session)
    const seen = closedQueueReads.get(id)
    const remembered = !!seen && seen.activeAt === at && now - seen.at < CHAT_QUEUE_CLOSED_TTL_MS
    const mine = held && held.id === id && snapshot ? snapshot : null
    const stream = mine && held ? { phase: streamPhase(mine.phase), replayed: mine.replayed, attachedMs: now - held.at } : null
    return { sessionId: id, activeAt: at, state: chatQueueChildState({ open: !!mine && heldOpen, remembered, stream }) }
  })
  const wanted = chatQueueProbe(rootOpen, probes)
  const closedKey = probes
    .filter((probe) => probe.state === `closed`)
    .map((probe) => `${probe.sessionId}:${probe.activeAt}`)
    .join(`,`)
  useEffect(() => {
    const at = Date.now()
    for (const probe of probes) {
      if (probe.state !== `closed`) continue
      const seen = closedQueueReads.get(probe.sessionId)
      if (!seen || seen.activeAt !== probe.activeAt || at - seen.at >= CHAT_QUEUE_CLOSED_TTL_MS) {
        closedQueueReads.set(probe.sessionId, { activeAt: probe.activeAt, at })
      }
    }
    if (wanted !== heldId) setHeld(wanted ? { id: wanted, at } : null)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wanted, heldId, closedKey])
  // Re-read once the probe deadline passes, and (every child read closed)
  // once the closed memory runs out.
  const rearmMs = held ? CHAT_QUEUE_PROBE_DEADLINE_MS : wanted === null && live.length > 0 && !rootOpen ? CHAT_QUEUE_CLOSED_TTL_MS : null
  useEffect(() => {
    if (rearmMs === null) return
    const timer = setTimeout(() => setTick((n) => n + 1), rearmMs)
    return () => clearTimeout(timer)
  }, [rearmMs, held])
  return useMemo(() => {
    const child = heldId ? live.find((entry) => entry.session.id === heldId) : undefined
    return child && snapshot ? [{ child, snapshot }] : []
  }, [live, heldId, snapshot])
}

function activeAt(session: SessionRow): number | null {
  const at = session.lastTurnAt ?? session.startedAt
  return at ? new Date(at).getTime() : null
}

export function useSessionDock(
  session: SessionRow,
  children: readonly DockChild[] = NO_CHILDREN
): {
  sources: DockSource[]
  renderSheet: (row: DockRow, close: () => void) => ReactNode
  renderAction: (row: DockRow) => ReactNode
} {
  const store = useMemo(() => acquireSteerSession(session.id), [session.id])
  // #EXP-1538: the open-chat → Dock-visible benchmark starts here.
  useLayoutEffect(() => markDockOpen(), [session.id])
  const snapshot = useSyncExternalStore(store.subscribe, store.getSnapshot)
  const sessionEnded = session.status === `ended`
  // #EXP-1538 (dock.json LOCAL FIRST): the stream's slots are the store's
  // (last-known while it connects); a session that is over shows none.
  const { phase, feed } = snapshot
  const { compacting, rateLimit, taskList, backgroundTasks, queue } = sessionEnded ? NO_DOCK_SLOTS : snapshot
  const device = useSessionDevice({ deviceId: session.deviceId, userId: session.userId })
  const now = useNow(30_000)
  // S-3: an offline host looks like any idle session: no Paused banner, and
  // its dropped stream / pending start draw nothing either.
  const hostOffline = device.online === false && !sessionEnded
  // EXP-1374 (session-card.json `sessionBanner`): a queued or background run
  // says so (S-3: an interruption draws nothing).
  // #EXP-1703: a device that stayed away names itself, with Move.
  const stateBanner = useMemo(() => sessionBanner(toTreeSession(session), device.label), [session, device.label])
  const blockedLabel = blockedBadgeLabel(session.blocked, now)
  // #EXP-1678: the root's own open Queue wins (no child stream at all).
  const rootOpen = useMemo(
    () => Boolean(sessionTaskQueue({ taskList, backgroundTasks, feed, now: Date.now() })?.todo.items.length),
    [taskList, backgroundTasks, feed]
  )
  const childSnapshots = useChildSnapshots(children, rootOpen && !sessionEnded)
  const ticking = [backgroundTasks, ...childSnapshots.map((entry) => entry.snapshot.backgroundTasks)].some((tasks) =>
    tasks.some((task) => task.kind !== `agent`)
  )
  const tick = useNow(ticking ? 1_000 : 60_000)
  const rootQueueModel = useMemo(
    () => sessionTaskQueue({ taskList, backgroundTasks, feed, now: tick.getTime() }),
    [taskList, backgroundTasks, feed, tick]
  )
  // #EXP-1545 (dock.json CHAT QUEUE): ONE tasks card, the root's while it
  // is open, else the most recently active Live child's, named.
  const queueOwner = useMemo(() => {
    const models = new Map(
      childSnapshots.map(({ child, snapshot: snap }) => [
        child.session.id,
        { child, snap, model: sessionTaskQueue({ taskList: snap.taskList, backgroundTasks: snap.backgroundTasks, feed: snap.feed, now: tick.getTime() }) },
      ])
    )
    const chosen = chatDockQueue([
      { sessionId: session.id, name: ``, root: true, ended: sessionEnded, activeAt: null, open: Boolean(rootQueueModel?.todo.items.length) },
      ...[...models.values()].map(({ child, model }) => ({
        sessionId: child.session.id,
        name: child.name,
        root: false,
        ended: child.session.status === `ended`,
        activeAt: activeAt(child.session),
        open: Boolean(model?.todo.items.length),
      })),
    ])
    const entry = chosen ? models.get(chosen.sessionId) : undefined
    if (!chosen || !entry) return { sessionName: null, model: rootQueueModel, taskList, backgroundTasks, feed }
    return {
      sessionName: chosen.sessionName,
      model: entry.model,
      taskList: entry.snap.taskList,
      backgroundTasks: entry.snap.backgroundTasks,
      feed: entry.snap.feed,
    }
  }, [childSnapshots, session.id, sessionEnded, rootQueueModel, taskList, backgroundTasks, feed, tick])
  const [completedOpen, setCompletedOpen] = useState(false)
  const watching = useMemo(
    () => (!sessionEnded && Array.isArray(session.watching) ? session.watching : []),
    [sessionEnded, session.watching]
  )
  const waits = useWaits(session, watching, now.getTime())
  const limit = rateLimit ? rateLimitBanner(rateLimit, now) : null
  const agentHint = useAgentHintDock(session)
  const hintSource = agentHint.source
  const sources = useMemo<DockSource[]>(() => {
    const out: DockSource[] = [
      // #FEED-237: no `queued` card: a sent message is its own bubble at
      // the transcript's bottom (message-delivery.json).
      { kind: `tasks`, sessionName: queueOwner.sessionName, queue: queueOwner.model },
    ]
    if (stateBanner) out.push({ kind: `banner`, ...stateBanner })
    if (phase.kind === `closed` && !hostOffline) {
      out.push({
        kind: `banner`,
        id: `closed`,
        icon: `ui-refresh`,
        label: `Connection lost`,
        text: phase.detail ?? `Connection lost.`,
        tone: `muted`,
        action: `Reconnect`,
      })
    }
    if (blockedLabel && session.blocked) {
      // #FEED-350: a watchdog flag is no usage limit.
      const head = blockedBannerHead(session.blocked)
      out.push({
        kind: `banner`,
        id: `blocked`,
        icon: head.icon,
        label: head.label,
        text: blockedLabel,
        tone: `warning`,
        action: !sessionEnded && (session.blocked?.kind ?? `rate_limit`) === `rate_limit` ? `Switch account` : null,
      })
    }
    if (compacting !== null) {
      out.push({
        kind: `banner`,
        id: `compacting`,
        icon: `coding-compact`,
        label: `Compacting`,
        text: compacting.trigger === `manual` ? `${COMPACTING_LABEL} · requested` : COMPACTING_LABEL,
        tone: `muted`,
        action: null,
      })
    }
    if (limit) {
      out.push({
        kind: `banner`,
        id: `rate-limit`,
        icon: `ui-usage`,
        label: `Rate limit`,
        text: `${limit.text} · ${rateLimitDetail(limit.resets)}`,
        tone: `warning`,
        action: null,
      })
    }
    // #EXP-1405: an idle row's replayed transcript waits for its next turn,
    // not for a start: only a busy run is "starting".
    if (
      phase.kind === `starting` &&
      !hostOffline &&
      feed.length > 0 &&
      steerNoFeedState({ ended: sessionEnded, busy: Boolean(session.busy) }) === `starting`
    ) {
      out.push({
        kind: `banner`,
        id: `starting`,
        icon: `ui-loading`,
        label: `Starting`,
        text: `The agent is starting. Waiting for the live stream…`,
        tone: `muted`,
        action: null,
      })
    }
    if (hintSource) out.push(hintSource)
    // #EXP-2443 (waits.json): what the session waits on, the strip resolved live.
    if (waits.view) {
      out.push({ kind: `watches`, watches: watching.map((watch) => ({ id: watch.id, label: watch.label })), strip: waits.view.strip })
    }
    return out
  }, [queue, queueOwner, stateBanner, hostOffline, feed.length, phase, blockedLabel, sessionEnded, session.blocked, session.busy, compacting, limit, hintSource, watching, waits.view])
  const renderSheet = (row: DockRow): ReactNode => {
    if (row.kind === `tasks`) {
      return (
        <DockSheetBody>
          <TaskQueueStrip
            taskList={queueOwner.taskList}
            backgroundTasks={queueOwner.backgroundTasks}
            feed={queueOwner.feed}
            completedOpen={completedOpen}
            onCompletedOpenChange={setCompletedOpen}
          />
        </DockSheetBody>
      )
    }
    // #EXP-2443: THE waits surface (waits.json), body + pinned footer.
    if (row.kind === `watches`) return waits.renderSheet(() => undefined)
    return null
  }
  const renderAction = (row: DockRow): ReactNode => {
    if (row.id === `banner:closed`) {
      return (
        <Button variant="outline" size="xs" onClick={() => store.reconnect()}>
          <UiRefreshIcon />
          Reconnect
        </Button>
      )
    }
    if (row.id === `banner:blocked` && row.action) return <SessionAccountSwitchButton session={session} />
    if (row.id === `banner:offline` && row.action) return <SessionDeviceMoveButton session={session} label={row.action} />
    return agentHint.renderAction(row)
  }
  return { sources, renderSheet, renderAction }
}

/** A standalone question (EXP-78): a plan approval, or an AskUserQuestion from
 *  a desktop that publishes no ask grouping. `planMode` cards (EXP-97) get a
 *  "Plan ready" presentation with the first option as the primary approve
 *  action and the plan ALWAYS rendered as markdown in full — a plan never
 *  folds behind "Show more" (EXP-738, iOS/Android parity) — labels/keys
 *  always come from the wire `options`, the desktop owns the TUI key
 *  mapping. */
function QuestionCard({
  item,
  active,
  canAnswer,
  answerState,
  onAnswer,
  onSend,
  hotkeys,
  chromeless = false,
}: {
  item: QuestionItem
  active: boolean
  canAnswer: boolean
  answerState?: AnswerState
  onAnswer: AnswerHandler
  onSend: SendHandler
  /** EXP-788: this is the card the number keys answer. */
  hotkeys: boolean
  /** N-12: inside THE Dock's sheet (its header is the card's chrome): the
   *  body never folds, no AskCard around it. */
  chromeless?: boolean
}) {
  const plan = item.planMode
  const clamp = useClampToggle(item.text)
  // The plan is the thing the reader must approve — it is never folded; a
  // sheet's body scrolls instead.
  const clampable = !plan && !chromeless && clamp.clampable
  const { expanded, setExpanded } = clamp
  const Shell = chromeless ? BareShell : AskCard
  return (
    <Shell plan={plan} label={plan ? ASK_DOCK_COPY.planReady : item.header}>
      <>
        <>
          {plan ? (
            // The plan is GFM markdown — always rendered as markdown, always
            // in full (EXP-738).
            <div className="text-sm">
              <ReadMarkdown text={item.text} ariaLabel="Plan" agentProse />
            </div>
          ) : (
            <div
              className={cn(
                `text-sm text-foreground/90`,
                clampable && !expanded && `max-h-40 overflow-hidden`
              )}
            >
              <FeedText text={item.text} ariaLabel="Question" />
            </div>
          )}
        </>
          {clampable && (
            <ShowMoreButton
              expanded={expanded}
              onToggle={() => setExpanded((v) => !v)}
            />
          )}
          <QuestionPrompt
            item={item}
            active={active}
            canAnswer={canAnswer}
            answerState={answerState}
            onAnswer={onAnswer}
            onSend={onSend}
            variant={plan ? `plan` : `default`}
            hotkeys={hotkeys}
          />
      </>
    </Shell>
  )
}

/** N-12: the card's content with no chrome (THE Dock's sheet draws it). */
function BareShell({ children }: { plan?: boolean; label?: ReactNode; meta?: ReactNode; children: ReactNode }) {
  return <>{children}</>
}

/** One multi-question ask (protocol v2 `askId`), claude-style: one question at
 *  a time with "k of n" progression, answered steps collapsed behind their
 *  chosen answer, and the ask's final review step rendered with an explicit
 *  "Submit answers" button once the desktop publishes it. The stepper advances
 *  the moment a step locks — `answer_ack` then confirms it.
 *
 *  EXP-820: back and forth — while the ask is still open (`view.complete` is
 *  false) an answered step is a button that re-opens it: the step expands
 *  with its options (the recorded answer pre-picked) and the step the ask is
 *  actually on folds into a row that leads back. A new pick sends an `answer`
 *  for THAT step's id; the engine re-records it and re-resolves the card in
 *  place, the stepper stays where it was. */
function AskStepperCard({
  items,
  activeIds,
  canAnswer,
  answerStates,
  onAnswer,
  onSend,
  pendingId,
  chromeless = false,
}: {
  items: QuestionItem[]
  activeIds: Set<number>
  canAnswer: boolean
  answerStates: AnswerStates
  onAnswer: AnswerHandler
  onSend: SendHandler
  /** EXP-788: the id of the card the number keys answer, if it is one of ours. */
  pendingId: number | null
  /** N-12: inside THE Dock's sheet: no AskCard around it. */
  chromeless?: boolean
}) {
  const view = askStepperView(items, answerStates)
  const current =
    view.steps.find((s) => s.phase === `current`) ??
    (view.submit?.phase === `current` ? view.submit : null)
  const answered = view.steps.filter((s) => s.phase === `answered`)
  const header = current?.item.header ?? items[0]?.header
  const submitStep = current !== null && current.item.index === undefined

  // EXP-820: the answered step being revisited, while it still can be.
  const [editingId, setEditingId] = useState<number | null>(null)
  const editable = canAnswer && !view.complete
  const editing =
    editable && editingId !== null
      ? (answered.find((s) => s.item.id === editingId) ?? null)
      : null
  useEffect(() => {
    if (editingId !== null && editing === null) setEditingId(null)
  }, [editingId, editing])

  const Shell = chromeless ? BareShell : AskCard
  return (
    <Shell
      label={header ?? (submitStep ? `Review answers` : `Question`)}
      meta={
        view.total > 1 ? (
          <span className="shrink-0 text-caption text-muted-foreground">
            {current && !submitStep
              ? `${view.position} of ${view.total}`
              : `${view.total} questions`}
          </span>
        ) : undefined
      }
    >
      <>
          {answered.map((step) =>
            editing?.item.id === step.item.id ? (
              <div key={step.item.id} className="mt-1.5">
                <div className="text-sm text-foreground/90">
                  <FeedText text={step.item.text} ariaLabel="Question" />
                </div>
                <QuestionPrompt
                  key={`edit-${step.item.id}`}
                  item={step.item}
                  active
                  canAnswer={canAnswer}
                  answerState={answerStates[answerKey(step.item)]}
                  onAnswer={onAnswer}
                  onSend={onSend}
                  hotkeys
                  editing
                  onAnswered={() => setEditingId(null)}
                />
                {current && (
                  <Button
                    variant="text"
                    size="inline"
                    className="mt-1.5"
                    onClick={() => setEditingId(null)}
                  >
                    {BACK_TO_CURRENT_STEP}
                  </Button>
                )}
              </div>
            ) : (
              <AnsweredStepRow
                key={step.item.id}
                text={step.item.text}
                answer={step.answer}
                dismissed={step.item.dismissed === true}
                onEdit={
                  editable && !isAnswerLocked(answerStates[answerKey(step.item)])
                    ? () => setEditingId(step.item.id)
                    : undefined
                }
              />
            )
          )}
          {current ? (
            editing ? (
              // EXP-820: the step the ask is on, folded while another is
              // being revisited — the way forward again.
              <DisclosureHeader
                open={false}
                onToggle={() => setEditingId(null)}
                className="mt-1 gap-1.5 py-1 text-xs"
              >
                <span className="min-w-0 flex-1 truncate">
                  {submitStep ? `Review answers` : current.item.text}
                </span>
              </DisclosureHeader>
            ) : (
              <div className="mt-1.5">
                <div className="text-sm text-foreground/90">
                  <FeedText text={current.item.text} ariaLabel="Question" />
                </div>
                <QuestionPrompt
                  // Per-step multi-select state must not survive the step
                  // advancing — the prompt sits at a fixed tree position.
                  key={current.item.id}
                  item={current.item}
                  active={activeIds.has(current.item.id)}
                  canAnswer={canAnswer}
                  answerState={answerStates[answerKey(current.item)]}
                  onAnswer={onAnswer}
                  onSend={onSend}
                  variant={submitStep ? `submit` : `default`}
                  hotkeys={pendingId === current.item.id}
                />
              </div>
            )
          ) : (
            view.waiting && (
              <div className="mt-2 flex items-center gap-1.5 text-xs text-muted-foreground">
                <UiLoadingIcon className="size-3 animate-spin" />
                Waiting for the next question…
              </div>
            )
          )}
      </>
    </Shell>
  )
}

/** An answered step inside the stepper — the question, folded to one line,
 *  next to what was chosen. EXP-820: with `onEdit` the row is a button that
 *  re-opens the step (a trailing edit glyph says so). */
function AnsweredStepRow({
  text,
  answer,
  dismissed,
  onEdit,
}: {
  text: string
  answer?: string
  dismissed: boolean
  onEdit?: () => void
}) {
  const body = (
    <>
      {dismissed ? (
        <X className="size-3 shrink-0 text-muted-foreground" />
      ) : (
        <Check className="size-3 shrink-0 text-emerald-500" />
      )}
      <span className="min-w-0 flex-1 truncate text-muted-foreground" title={text}>
        {text}
      </span>
      <span className="max-w-[50%] shrink-0 truncate font-medium text-foreground/90">
        {dismissed ? ASK_CARD_COPY.dismissed : (answer ?? PLAN_CARD_COPY.answered)}
      </span>
    </>
  )
  if (onEdit) {
    return (
      <button
        type="button"
        className="-mx-1 flex w-[calc(100%+0.5rem)] items-center gap-1.5 rounded-md border-b border-border/40 px-1 py-1 text-left text-xs last:border-b-0 hover:bg-glass-row"
        title="Change this answer"
        onClick={onEdit}
      >
        {body}
        <UiEditIcon className="size-3 shrink-0 text-muted-foreground/70" />
      </button>
    )
  }
  return (
    <div className="flex items-center gap-1.5 border-b border-border/40 py-1 text-xs last:border-b-0">
      {body}
    </div>
  )
}

/** A permission prompt the agent raised (protocol v2) — informational: the
 *  decision lives in the desktop TUI (a grid-confirmed dialog publishes an
 *  answerable question card instead, EXP-455/529). While it is the live
 *  trailing event, point at the working escape hatch — a composer message
 *  reaches the paused TUI — instead of dead-ending the viewer. */
/** A transient API failure (timeout, dropped connection, rejected request)
 *  where it happened in the transcript: a quiet warning line, never the amber
 *  RateLimitBanner, which stays for real walls. Mirrored ×4. */
function ApiErrorRow({
  message,
  errorType,
}: {
  message: string
  errorType?: string
}) {
  return (
    <div
      className={cn(`flex min-w-0 items-start gap-1.5 pl-0.5`, TRANSCRIPT_TOOL_TEXT)}
      title={errorType}
      data-testid="api-error-row"
    >
      <UiWarningIcon className="mt-0.5 size-3 shrink-0 text-destructive/70" />
      <span className="min-w-0 whitespace-pre-wrap break-words text-muted-foreground">
        {message}
      </span>
      {errorType && (
        <span className="shrink-0 text-muted-foreground">
          {errorType.replaceAll(`_`, ` `)}
        </span>
      )}
    </div>
  )
}

function PermissionRow({
  tool,
  detail,
  active = false,
}: {
  tool: string
  detail?: string
  active?: boolean
}) {
  return (
    <div className={cn(`min-w-0 pl-0.5`, TRANSCRIPT_TOOL_TEXT)}>
      <div className="flex min-w-0 items-center gap-2">
        <UiPermissionIcon className="size-3 shrink-0 text-yellow-400/70" />
        <span className="shrink-0 font-medium text-yellow-400/90">
          Permission · {tool}
        </span>
        {detail && (
          <span
            className="truncate font-mono text-caption text-muted-foreground"
            title={detail}
          >
            {detail}
          </span>
        )}
      </div>
      {active && (
        <div className="pl-5 text-caption text-muted-foreground">
          Approve on the desktop, or reply below to continue.
        </div>
      )}
    </div>
  )
}

/** EXP-856 §4: a second copy of a live agent. Amber, verbatim off the wire —
 *  the sentence is the engine's (`duplicate_agent_detail`), never rebuilt per
 *  client — and never hidden behind a fold. */
function DuplicateWarningRow({ detail }: { detail: string }) {
  return (
    <div
      className="flex min-w-0 items-start gap-2 text-yellow-400"
      data-testid="subagent-duplicate-warning"
    >
      <UiWarningIcon className="mt-0.5 size-3 shrink-0" />
      <span className="min-w-0">{detail}</span>
    </div>
  )
}

/** EXP-856 §4: the duplicate warnings under a card's own rows. */
function DuplicateWarnings({ details }: { details: readonly string[] }) {
  if (details.length === 0) return null
  return (
    <div className="space-y-1 border-t border-glass-stroke px-3 py-2">
      {details.map((detail) => (
        <DuplicateWarningRow key={detail} detail={detail} />
      ))}
    </div>
  )
}

/** EXP-850 §3 / EXP-1240: a claude `Workflow` call as THE Work card — the
 *  phases as a segment bar, the finished ones folded into one row, the
 *  running phase's lanes one line each. A lane opens that agent's own tab
 *  (EXP-1225: a workflow agent is a conversation tab like any subagent). */
/** #EXP-2630 HOLD: the tallest rows height each running workflow's card drew
 *  (`workCardHold`), by workflow id, so its card never shrinks mid-run (two
 *  phases running side by side, one folding) — not even across a remount;
 *  dropped once the workflow settles. */
const workflowCardHolds = new Map<string, number>()

function WorkflowCardRow({
  workflow,
  duplicates = [],
  onOpenAgent,
}: {
  workflow: WorkflowState
  /** §4: the duplicate warnings that named THIS workflow. */
  duplicates?: readonly string[]
  onOpenAgent: (subagentId: string) => void
}) {
  const card = useMemo(() => workflowWorkCard(workflow), [workflow])
  const hold = useMemo(() => {
    const held = workCardHold(workflowCardHolds.get(workflow.id) ?? 0, card)
    if (held > 0) workflowCardHolds.set(workflow.id, held)
    else workflowCardHolds.delete(workflow.id)
    return held
  }, [workflow.id, card])
  const folded = useMemo(
    () => workflowFoldedPhases(workflow, card),
    [workflow, card]
  )
  const openLane = (target: WorkCardLaneTarget) => {
    const agentId = workflowLaneAgent(workflow, target)?.agentId
    if (agentId) onOpenAgent(agentId)
  }
  return (
    <WorkCard
      card={card}
      foldedPhases={folded.length > 0 ? folded : undefined}
      onOpenLane={openLane}
      hold={hold}
      className={TRANSCRIPT_TOOL_TEXT}
    >
      <DuplicateWarnings details={duplicates} />
    </WorkCard>
  )
}

/** EXP-1324: a subagent as its Trace line — "Running the Explore agent"
 *  (shimmering) → "Ran the Explore agent" with the duration as an outline
 *  badge (`traceSubagent`); the line opens the subagent's own tab, where its
 *  rows live. The label is the agent's TYPE; the spawning call's description
 *  rides the tooltip. */
function SubagentLineRow({
  items,
  live,
  onOpen,
}: {
  items: FeedItem[]
  /** The run is live: an unfinished subagent is still running. */
  live: boolean
  onOpen: () => void
}) {
  const summary = useMemo(() => summarizeSubagentRow(items), [items])
  const running = live && !summary.done
  const now = useNow(running ? 1_000 : 3_600_000)
  const durationMs = subagentDurationMs(
    items as { kind: string; status?: string; at?: number }[],
    now.getTime()
  )
  const type = summary.agentType.trim()
  const model = traceSubagent({
    label: type === SUBAGENT_FALLBACK_TYPE ? `` : type,
    running,
    failed: false,
    // A finished agent whose completed edge carried no stamp has no span.
    durationMs: summary.done || running ? durationMs : null,
  })
  // EXP-856 §4: a second copy of this agent started while the first was still
  // running. Amber, verbatim off the wire, and never folded away.
  const duplicate = summary.duplicateDetail
  return (
    <>
      <Trace size="sm">
        {/* The words-only Button in the Trace child's geometry (what the
            group row's TraceCollapsibleTrigger wears): the line IS the
            control, its own text styles over the button's. */}
        <Button
          type="button"
          variant="text"
          size="inline"
          className="w-fit max-w-full min-w-0 justify-start gap-0 rounded-md text-left font-normal"
          onClick={onOpen}
          data-testid="session-subagent-line"
        >
          <TraceModelLine
            model={model}
            tooltip={subagentLabel(summary)}
            description={
              model.description ? (
                <TraceDescription className="rounded-full border border-border px-1.5 text-caption leading-4">
                  {model.description}
                </TraceDescription>
              ) : null
            }
            trailing={
              <TraceIcon>
                <TraceChevronIcon className="size-full" />
              </TraceIcon>
            }
          />
        </Button>
      </Trace>
      <DuplicateWarnings details={duplicate ? [duplicate] : []} />
    </>
  )
}

/** EXP-1324: the agent's reasoning as its Trace line — "Thinking" while it
 *  streams, "Thought for 5s" once its `ended` edge landed (`traceReasoning`).
 *  Never collapsible: no text rides the wire. */
function ThoughtRow({
  item,
  running,
}: {
  item: Extract<FeedItem, { kind: `thought` }>
  running: boolean
}) {
  const model = traceReasoning({ running, durationMs: item.durationMs ?? null })
  return (
    <Trace size="sm" data-testid="session-thought-line">
      <TraceModelLine model={model} />
    </Trace>
  )
}

/** One conversation tab chip (EXP-356) — Main or a subagent. */
function AgentTab({
  label,
  active,
  running,
  onClick,
}: {
  label: string
  active: boolean
  running?: boolean
  onClick: () => void
}) {
  return (
    <Pill
      size="sm"
      mode="select"
      selected={active}
      leading={
        running ? (
          <UiLoadingIcon className="size-3 shrink-0 animate-spin" />
        ) : undefined
      }
      onClick={onClick}
    >
      {label}
    </Pill>
  )
}

/** A focused subagent conversation (EXP-356): its delegation summary on top,
 *  then its stream in feed order — the flat feed stays the state, this is a
 *  per-agent projection like the grouped main view. EXP-773: the subagent's
 *  own narration and user turns render here (interleaved with its tool rows),
 *  because they are hidden from Main. */
function AgentConversation({
  summary,
  items,
  live,
  viewer = null,
  express,
}: {
  summary?: SubagentSummary
  items: FeedItem[]
  live: boolean
  /** #EXP-2067: the subagent's narration draws its Express blocks. */
  express?: LaneExpress
  /** #FEED-239: the viewer's own avatar beside the turns to the subagent. */
  viewer?: UserAvatarUser | null
}) {
  // A tab shows the agent's STREAM: its tool calls and the prose and user
  // turns the mapper stamped with its id. Its lifecycle edges and everything
  // else are the summary's business, and dropping them here keeps two calls
  // either side of one from reading as two runs.
  const stream = useMemo(
    () =>
      items.filter(
        (item) =>
          item.kind === `tool` ||
          item.kind === `thought` ||
          item.kind === `narration` ||
          item.kind === `user_message` ||
          item.kind === `api_error`
      ),
    [items]
  )
  return (
    <>
      {summary && (
        <div
          className={cn(
            `flex min-w-0 items-center gap-2 py-0.5 pl-0.5 text-muted-foreground`,
            TRANSCRIPT_TOOL_TEXT
          )}
        >
          <CodingSubagentIcon className="size-3 shrink-0 text-muted-foreground/60" />
          <span className="shrink-0 font-medium">
            {subagentLabel(summary)}
          </span>
          {summary.title && (
            <span className="shrink-0 text-caption">{summary.agentType}</span>
          )}
          {!summary.done && (
            <UiLoadingIcon className="size-3 shrink-0 animate-spin" />
          )}
          <span className="shrink-0 text-caption">
            {summary.done ? `done` : `running`}
          </span>
          {summary.detail && (
            <span className="truncate text-caption" title={summary.detail}>
              {summary.detail}
            </span>
          )}
        </div>
      )}
      {stream.length === 0 ? (
        <Empty id="transcript" />
      ) : (
        /* EXP-787: a subagent's conversation is a transcript too — same rows,
           same gap ladder. */
        <LaneRows
          items={stream}
          gaps
          live={live && summary?.done !== true}
          // #EXP-1876: the tab is a transcript like iOS's and Android's: the
          // subagent's prose under its avatar, the turns to it the viewer's,
          // each group's first bubble wearing THE tail.
          lane={{ id: `subagent:${summary?.subagentId ?? ``}`, name: summary ? subagentLabel(summary) : `` }}
          viewer={viewer}
          express={express}
        />
      )}
    </>
  )
}

/** EXP-1206: the transcript STREAMS — a live publisher mid-turn
 *  (`turnState === 'started'`). While it does, every unsettled call is a
 *  RUNNING one (claude runs tool calls in parallel: only the last of them is
 *  the `liveToolRowId` row); once the stream is gone, an unsettled call reads
 *  settled. Provided once by the raw view; a lane or tab inherits it. */
const TranscriptStreamingContext = createContext(false)

/** EXP-1324: one tool call as its Trace line (`traceTool`): the kind's
 *  icon, "Running ./gradlew …" (shimmering) → "Ran ./gradlew …", rose when
 *  it failed. A settled call that printed is COLLAPSIBLE and opens onto its
 *  output in the CodeBlock (`execute` = the `ansi` Terminal pattern, a failed
 *  call the destructive block). A settled `execute` whose output parses as a
 *  test run with failures IS the failed-tests line instead ("Failed: 1 of 12
 *  tests in StartupBenchmark", `traceFailedTests`), its content the output.
 *
 *  EXP-1206: `live` — set for the ONE row `liveToolRowId` names, the call
 *  still RUNNING — is the line ALONE: nothing streams under it, so the
 *  transcript never jumps while a command prints; a settled row's output
 *  stays folded until the reader's own tap opens it. The TENSE is the row's
 *  own: an unsettled call reads "Running …" while it is live OR the
 *  transcript still streams (parallel calls run beside the live one); one
 *  that never settled once the stream is gone (a publisher that died
 *  mid-call) reads settled. */
function ToolRow({
  item,
  flush = true,
  live = false,
}: {
  item: ToolItem
  flush?: boolean
  /** EXP-895: this call is the one still RUNNING (`liveToolRowId`). */
  live?: boolean
}) {
  const failed = item.failed === true
  const streaming = useContext(TranscriptStreamingContext)
  const [pinned, setPinned] = useState(false)
  const open = !live && pinned
  const model = useMemo(() => toolLineModel(item, live, streaming), [item, live, streaming])
  // #EDE-129: find in chat paints the title and names the output's matches.
  const findPaint = useContext(FindPaintContext)
  const findKey = findPaint && findToolTitle(item) !== null ? findEventKey(findPaint.sessionId, item.seq) : null
  const findMark = findKey ? findHighlightOf(findPaint!, findKey) : undefined
  const outputMatches = findKey ? (findPaint!.outputHits.get(findKey) ?? 0) : 0
  const findHint = outputMatches > 0 ? <TraceDescription data-testid={FIND_IN_CHAT_TEST_IDS.outputHint}>{findInChatOutputHint(outputMatches)}</TraceDescription> : undefined
  // EXP-846: one of OUR MCP tools reads as a sentence with our mark on it.
  // EXP-1279: a code-mode call is its Script card.
  if (isScriptCall(item)) return <ScriptCallRow item={item} flush={flush} />
  const exp = expToolDisplay(item.name)
  // EXP-1241: a SETTLED comment call is the comment itself, in the comment
  // look; running or failed it keeps its ordinary row (the desktop's rule).
  if (
    exp?.name === COMMENT_CALL_TOOL &&
    item.settled === true &&
    item.failed !== true
  ) {
    return <CommentCallRow item={item} />
  }
  if (exp) return <ExpToolRow item={item} display={exp} live={live} />
  const tooltip =
    item.detail && model.description === null ? item.detail : undefined
  if (item.output === undefined || live) {
    return (
      <FindRow findKey={findKey}>
        <Trace size="sm" data-testid="session-tool-line">
          <TraceModelLine model={model} tooltip={tooltip} highlight={findMark} description={findHint} />
        </Trace>
      </FindRow>
    )
  }
  return (
    <FindRow findKey={findKey}>
    <Trace size="sm" data-testid="session-tool-line">
      <TraceCollapsible open={open} onOpenChange={setPinned}>
        <TraceCollapsibleTrigger
          aria-label={open ? `Hide the output` : `Show the output`}
        >
          <TraceModelLine model={model} tooltip={tooltip} highlight={findMark} description={findHint} />
        </TraceCollapsibleTrigger>
        <TraceCollapsibleContent>
          <ToolOutput
            output={item.output}
            language={item.toolKind === `execute` ? `ansi` : `plain`}
            failed={failed || model.icon === `trace-failed`}
          />
        </TraceCollapsibleContent>
      </TraceCollapsible>
    </Trace>
    </FindRow>
  )
}

/** A tool call's Trace line model (`ToolRow`'s, and find in chat's title). */
function toolLineModel(item: ToolItem, live: boolean, streaming: boolean): TraceLineModel {
  const settled = item.settled === true || (!live && !streaming)
  if (item.toolKind === `execute` && item.settled === true && item.output) {
    const tests = traceFailedTests(parseTestResults(item.output))
    if (tests) return tests
  }
  return traceTool({
    toolKind: item.toolKind ?? `other`,
    name: item.name,
    detail: item.detail ?? null,
    settled,
    failed: item.failed === true,
  })
}

/** #EDE-129: a row's `highlight` under the paint (current = its local). */
function findHighlightOf(paint: FindPaint, key: string): { query: string; current?: number } {
  return paint.current && paint.current.key === key ? { query: paint.query, current: paint.current.local } : { query: paint.query }
}

/** EXP-1279: a code-mode `exec` call as its Script card ("Ran a script · 59
 *  calls · 3.0 s", the calls grouped by tool, the script behind "Script").
 *  The model is the contract's (`scriptCard`); an older codemode that logs
 *  nothing is the bare "Ran a script". */
function ScriptCallRow({ item, flush }: { item: ToolItem; flush: boolean }) {
  const card = useMemo(() => scriptCard(scriptCardInput(item)), [item])
  return (
    <div className={cn(`min-w-0`, !flush && `py-0.5`)}>
      <ScriptCard
        card={card}
        running={item.settled !== true}
        failed={item.failed === true}
        source={item.script?.source}
        diff={item.diff}
        className={TRANSCRIPT_TOOL_TEXT}
      />
    </div>
  )
}

/** EXP-895 — what one `execute` call printed, as its settle put it on the
 *  wire (already redacted and tail-cut by the publisher; a cut output OPENS
 *  with the `\ N more lines truncated` marker). EXP-1324: THE CodeBlock at
 *  size sm, titled `Output` with the copy action; `ansi` colours command
 *  output (the escapes never reach the text: the copy value is the SDK's
 *  `codeText`, what the block itself copies), a failed call is destructive.
 *  Scrolled to the BOTTOM on mount: the verdict is the last line. */
const ToolOutput = memo(function ToolOutput({
  output,
  language,
  failed,
}: {
  output: string
  language: string
  failed: boolean
}) {
  const box = useRef<HTMLPreElement | null>(null)
  useEffect(() => {
    const node = box.current
    if (node) node.scrollTop = node.scrollHeight
  }, [output])
  const text = useMemo(() => codeText(output, language), [output, language])
  return (
    <CodeBlock
      size="sm"
      variant={failed ? `destructive` : `default`}
      data-testid="session-tool-output"
    >
      <CodeBlockHeader>
        <CodeBlockTitle>{TRACE_COPY.output}</CodeBlockTitle>
        <CodeBlockActions>
          <CodeBlockCopyButton
            value={text}
            labels={{ copy: TRACE_COPY.copy, copied: TRACE_COPY.copied }}
          />
        </CodeBlockActions>
      </CodeBlockHeader>
      <CodeBlockContent ref={box} language={language}>
        {output}
      </CodeBlockContent>
    </CodeBlock>
  )
})

/** EXP-1172: the session's synced Guide (`sessions.guide`), so a settled
 *  `sessions_show` row can draw the picture its answer named. */
const SessionResultsRawContext = createContext<unknown>(null)

/** EXP-1172: the picture a settled `sessions_show` call filed (contract result
 *  kind `picture`), found by the attachment id its answer carried
 *  (`preview.id`) in the synced results — nothing while the upload is still
 *  in flight. It sits under the call, so pictures read in publish order. */
function ShownPicture({ item }: { item: ToolItem }) {
  const raw = useContext(SessionResultsRawContext)
  const entry = useMemo(
    () => sessionResultPicture(raw, item.preview?.id),
    [raw, item.preview?.id]
  )
  if (!entry) return null
  return (
    <SessionInlineResultTile
      entry={entry}
      attachmentSrc={(id) => `/api/attachments/${id}`}
      className="ml-5 pt-1.5"
    />
  )
}

/** EXP-846: an Exponential MCP call. The brand mark leads (the same asset the
 *  auth shell and the About card draw), then the contract caption —
 *  progressive while the call runs ("Creating issue"), done once it settled
 *  ("Created issue") — then the call's subject, then the preview the engine
 *  distilled from the answer. A FAILED call keeps the generic failed styling
 *  and shows no preview: there is no result to preview. Nothing is forced —
 *  mark plus caption is a complete row when the answer named nothing. */
function ExpToolRow({
  item,
  display,
  live = false,
}: {
  item: ToolItem
  display: ExpToolDisplay
  live?: boolean
}) {
  const failed = item.failed === true
  const caption = expToolCaption(display, item.settled === true)
  // The subject is the input field the contract names (`subjectKey`), which
  // the publisher sends as the call's `detail`. Once the call SETTLED the
  // answer's own title/identifier is the better word for the same thing (and
  // the honest one while a publisher derives `detail` generically), so it
  // wins there. EXP-1127: a single ref (`preview.refs`) is read first; the
  // legacy `title`/`identifier` stay as the permanent pre-EXP-920 branch.
  const ref =
    item.preview?.refs?.length === 1 ? item.preview.refs[0] : undefined
  const subject =
    (item.settled
      ? (ref?.title ??
        ref?.identifier ??
        item.preview?.title ??
        item.preview?.identifier ??
        item.detail)
      : item.detail) ?? null
  // EXP-1324: our call is a Trace line too — the mark, the sentence, the
  // subject muted after it; rose when it failed, shimmering while it runs.
  const status = failed
    ? (`error` as const)
    : live && item.settled !== true
      ? (`running` as const)
      : null
  return (
    <div className="min-w-0">
      <Trace size="sm" data-testid="session-exp-tool-line">
        <TraceLine status={status}>
          <TraceIcon>
            <ExponentialLogo variant="light" size={14} className="size-full" />
          </TraceIcon>
          <TraceTitle title={subject ? `${caption} ${subject}` : caption}>
            {caption}
            {subject && (
              <span className="text-muted-foreground">{` ${subject}`}</span>
            )}
          </TraceTitle>
        </TraceLine>
      </Trace>
      {!failed && display.result === `picture` && item.settled === true ? (
        <ShownPicture item={item} />
      ) : (
        !failed &&
        item.preview && (
          <ExpToolResult kind={display.result} preview={item.preview} />
        )
      )}
    </div>
  )
}

/** EXP-846: the settled call's result, by contract `result` kind. An issue
 *  gets the very chip an `#IDENT` reference renders (preview on hover, tap
 *  opens the issue) when the row is synced here, and the same chip inert with
 *  a muted glyph when it is not (EXP-887); a PR gets its link; a list its row count; the
 *  named things a small chip. `none` renders nothing at all.
 *
 *  EXP-920: a publisher that distilled `refs` gets the entity chip ROW instead
 *  — one chip per ref group, each with its hover card and target
 *  (`components/entity-preview/`), the same rendering ×4. The legacy branches
 *  below stay for previews that carry no refs. */
function ExpToolResult({
  kind,
  preview,
}: {
  kind: string
  preview: ExpToolPreview
}) {
  const issueRefs = useIssueRefs()
  const label = preview.title ?? preview.identifier ?? preview.id ?? null
  if (preview.refs && preview.refs.length > 0) {
    return (
      <div className="ml-5 pt-0.5">
        <EntityRefChips refs={preview.refs} />
      </div>
    )
  }
  if (kind === `issue`) {
    const resolved = preview.id
      ? (issueRefs?.resolveById(preview.id) ??
        (preview.identifier
          ? issueRefs?.resolve(preview.identifier)
          : null) ??
        null)
      : preview.identifier
        ? (issueRefs?.resolve(preview.identifier) ?? null)
        : null
    if (resolved) {
      return (
        <div className="ml-5 pt-0.5">
          <IssueChip
            issue={resolved}
            onClick={() => issueRefs?.open(resolved.identifier)}
          />
        </div>
      )
    }
    if (!preview.identifier && !preview.title) return null
    // EXP-887: an unsynced row is still an ISSUE — it draws the same chip,
    // just inert: no target, no hover preview, and a muted backlog glyph
    // standing in for the status this client cannot resolve yet.
    return (
      <div className="ml-5 pt-0.5">
        <IssueChipView
          identifier={preview.identifier ?? ``}
          title={preview.title ?? ``}
          status={{ icon: `circle-dashed`, colorClass: `text-muted-foreground` }}
        />
      </div>
    )
  }
  if (kind === `pr`) {
    if (!preview.url) return null
    return (
      <div className="ml-5 min-w-0 pt-0.5 text-caption">
        <a
          href={preview.url}
          target="_blank"
          rel="noreferrer"
          className="block truncate text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
          title={preview.url}
        >
          {preview.url}
        </a>
      </div>
    )
  }
  if (kind === `list`) {
    if (preview.count === undefined) return null
    return (
      <div className="ml-5 pt-0.5 text-caption text-muted-foreground">
        {`${preview.count} result${preview.count === 1 ? `` : `s`}`}
      </div>
    )
  }
  if (
    kind === `session` ||
    kind === `board` ||
    kind === `action` ||
    kind === `comment`
  ) {
    if (!label) return null
    return (
      <div className="ml-5 pt-0.5">
        <Pill size="sm" className="max-w-[18rem]" title={label}>
          <span className="min-w-0 truncate">{label}</span>
        </Pill>
      </div>
    )
  }
  return null
}

/** The open set of a card nobody has touched and that has no live row — one
 *  shared empty set, so `openPaths` keeps a stable identity. */
const NO_OPEN_PATHS: ReadonlySet<string> = new Set<string>()

/** EXP-916 — the transcript's edited-files CARD: one row per path, the same
 *  `FileDiffCard` every Changes surface draws, folded until the reader opens
 *  one. The projection is the contract's (`editCard`), memoised per CARD —
 *  never once over the whole feed — on `items`, the row's own slice out of the
 *  memoised feed projection: a new array exactly when the projection changed,
 *  which is every way a patch can land or grow (a same-LENGTH rewrite
 *  included).
 *
 *  Open state is ONE nullable set. `null` = follow the live row: while the
 *  card's last member is the LIVE tool row that row is open by itself, so the
 *  reader watches the edit land, and the card folds itself the moment it
 *  settles. A tap replaces it with the reader's own set — seeded from what is
 *  effectively open, so the live row can be collapsed like any other — and
 *  that set survives the settle, because their opens are theirs. */
function EditsCardRow({
  items,
  liveRowId,
}: {
  items: ToolItem[]
  liveRowId: number | null
}) {
  const view = useMemo(() => editCard(items, liveRowId), [items, liveRowId])
  const livePath =
    view.liveIndex === null ? null : (view.rows[view.liveIndex]?.path ?? null)
  const [open, setOpen] = useState<Set<string> | null>(null)
  const openPaths = useMemo(
    () => open ?? (livePath === null ? NO_OPEN_PATHS : new Set([livePath])),
    [open, livePath]
  )
  const toggle = useCallback(
    (path: string) => {
      setOpen((prev) => {
        const next = new Set(prev ?? (livePath === null ? [] : [livePath]))
        if (next.has(path)) next.delete(path)
        else next.add(path)
        return next
      })
    },
    [livePath]
  )
  return <EditedFilesCard view={view} openPaths={openPaths} onToggle={toggle} />
}

/** A run of ≥2 consecutive tool calls collapsed into one row (EXP-97),
 *  expandable to the individual rows. EXP-785: the caption is the contract's
 *  `toolGroupSummary` over the rows' kinds ("Ran 4 commands · edited 2 files
 *  · 1 failed"), byte-identical on every client. EXP-1324: the fold is a
 *  TraceCollapsible over the members' own Trace lines. While the run is the
 *  trailing row of a live session, the caption shimmers and the latest
 *  call's LINE stays visible under it while folded, so the viewer still sees
 *  live progress (EXP-1206: never its output). */
function ToolGroupRow({
  items,
  liveTail,
}: {
  items: ToolItem[]
  liveTail: boolean
}) {
  const [expanded, setExpanded] = useState(false)
  // #EDE-129: a find stop inside the run opens it (it stays open).
  const findOpens = useContext(FindPaintContext)?.openGroups.has(`g:${items[0]?.id}`) ?? false
  useEffect(() => {
    if (findOpens) setExpanded(true)
  }, [findOpens])
  const latest = items[items.length - 1]
  const caption = useMemo(() => toolGroupCaption(items), [items])
  return (
    <Trace size="sm" data-testid="session-tool-group">
      <TraceCollapsible open={expanded} onOpenChange={setExpanded}>
        <TraceCollapsibleTrigger>
          <TraceLine status={liveTail ? `running` : null}>
            <TraceIcon>
              <TraceToolIcon />
            </TraceIcon>
            <TraceTitle title={caption}>{caption}</TraceTitle>
          </TraceLine>
        </TraceCollapsibleTrigger>
        <TraceCollapsibleContent>
          <div className="flex flex-col gap-1.5">
            {items.map((item) => (
              // EXP-1206: the RUNNING call is its line alone — the same rule
              // the top-level rows follow.
              <ToolRow
                key={item.id}
                item={item}
                live={liveTail && item.id === latest.id}
              />
            ))}
          </div>
        </TraceCollapsibleContent>
      </TraceCollapsible>
      {!expanded && liveTail && (
        <div className="pl-5">
          <ToolRow item={latest} live />
        </div>
      )}
    </Trace>
  )
}

/** EXP-948: a run of ≥2 consecutive calls to the SAME Exponential MCP tool.
 *  Our own work never hides inside a generic "N other tools" fold: the run
 *  wears the contract's own plural caption ("Reading 3 issues" while any call
 *  is in flight, "Read 3 issues" once they all settled, plus "· N failed"),
 *  the brand mark every single call of ours already carries, and it opens to
 *  the individual rows ("Read issue EXP-901") like any tool group. */
function ExpToolGroupRow({ items }: { items: ToolItem[] }) {
  const [expanded, setExpanded] = useState(false)
  const caption = useMemo(() => expToolGroupCaption(items), [items])
  return (
    <Trace size="sm" data-testid="session-exp-tool-group">
      <TraceCollapsible open={expanded} onOpenChange={setExpanded}>
        <TraceCollapsibleTrigger>
          <TraceLine>
            <TraceIcon>
              <ExponentialLogo variant="light" size={14} className="size-full" />
            </TraceIcon>
            <TraceTitle title={caption}>{caption}</TraceTitle>
          </TraceLine>
        </TraceCollapsibleTrigger>
        <TraceCollapsibleContent>
          <div className="flex flex-col gap-1.5">
            {items.map((item) => (
              <ToolRow key={item.id} item={item} />
            ))}
          </div>
        </TraceCollapsibleContent>
      </TraceCollapsible>
      {/* EXP-1172: a run of show calls keeps its pictures in view while
          folded — a picture never hides in a fold (open, each row has its
          own). */}
      {!expanded &&
        items.map((item) =>
          item.settled === true &&
          item.failed !== true &&
          expToolDisplay(item.name)?.result === `picture` ? (
            <ShownPicture key={item.id} item={item} />
          ) : null
        )}
    </Trace>
  )
}

/** #PERF-9: `value` while it equals the last one held (`equal`), so a
 *  memoized row reading it keeps its element across recomputes. */
function useSameValue<T>(value: T, equal: (a: T, b: T) => boolean): T {
  const held = useRef(value)
  if (held.current !== value && !equal(held.current, value)) held.current = value
  return held.current
}

function useSameSet<S extends ReadonlySet<unknown>>(value: S): S {
  return useSameValue(value, (a, b) => a.size === b.size && [...a].every((entry) => b.has(entry)))
}

function sameDuplicates(a: Map<string, string[]>, b: Map<string, string[]>): boolean {
  if (a.size !== b.size) return false
  for (const [id, list] of a) {
    const other = b.get(id)
    if (!other || other.length !== list.length || list.some((entry, at) => other[at] !== entry)) return false
  }
  return true
}

function sameDeps(a: readonly unknown[], b: readonly unknown[]): boolean {
  return a.length === b.length && a.every((entry, at) => Object.is(entry, b[at]))
}

/** A transcript layout by value (it is rebuilt per feed change). */
function layoutSignature(layout: unknown): string {
  return layout === undefined ? `` : JSON.stringify(layout)
}
