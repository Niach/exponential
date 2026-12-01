import { createCollection } from "@tanstack/react-db"
import { electricCollectionOptions } from "@tanstack/electric-db-collection"
import { snakeCamelMapper } from "@electric-sql/client"
import { shapeParser } from "@/lib/shape-parser"
import {
  reportTransportFailure,
  reportTransportResponse,
} from "@/lib/connectivity"
import {
  selectSyncedAgentSchema,
  selectEventSchema,
  selectSyncedPromptSchema,
  selectSyncedSkillSchema,
  selectAppSchema,
  selectSyncedAppVersionSchema,
  selectSyncedAppRecordSchema,
  selectSyncedSessionSchema,
  selectSyncedSessionIssueSchema,
  selectSyncedMessageSchema,
  selectSessionReadSchema,
  selectPullRequestSchema,
  selectPullRequestCheckSchema,
  selectCiRunSchema,
  selectCiJobSchema,
  selectMergeTrainSchema,
  selectMergeTrainEventSchema,
  selectSyncedPullRequestIssueSchema,
  selectAttachmentSchema,
  selectCommentSchema,
  selectDeviceSchema,
  selectSyncedDeviceWorktreeSchema,
  selectIssueEventSchema,
  selectIssueLabelSchema,
  selectIssueRelationSchema,
  selectIssueDraftSchema,
  selectComposerDraftSchema,
  selectIssueSchema,
  selectIssueSubscriberSchema,
  selectIssueStatusRowSchema,
  selectLabelSchema,
  selectNotificationSchema,
  selectSidebarLayoutSchema,
  selectBoardSchema,
  selectSyncedRepositorySchema,
  selectUserSchema,
  selectTeamInviteSchema,
  selectTeamMemberSchema,
  selectTeamSchema,
} from "@/db/schema"

const baseUrl =
  typeof window !== `undefined`
    ? window.location.origin
    : `http://localhost:5173`

const columnMapper = snakeCamelMapper()

function getShapeUrl(path: string) {
  return new URL(path, baseUrl).toString()
}

// EXP-533: the continuous connectivity signal. `fetchClient` is forwarded
// verbatim into `ShapeStream` and sits UNDERNEATH its infinite backoff
// wrapper, so this sees EVERY attempt including the live long-polls — which
// is what makes it a heartbeat rather than a one-shot. (`onError` is no use
// here: the stream swallows network errors into its retry loop and never
// calls it.) A thrown error counts against reachability (an aborted request
// is not an outage), and so does a 5xx: a reverse proxy answering 502/503 for
// minutes while the app or Electric is down is an outage the banner owns, not
// a healthy round trip. Every other status still proves the server answered.
// (Typed structurally and asserted at the use site: `typeof fetch` here
// resolves to Bun's, which carries a `preconnect` a plain wrapper has no
// business implementing.)
const shapeFetch = async (
  input: RequestInfo | URL,
  init?: RequestInit
): Promise<Response> => {
  try {
    const response = await fetch(input, init)
    reportTransportResponse(response.status, `shape request`)
    return response
  } catch (error) {
    if (!(error instanceof Error) || error.name !== `AbortError`) {
      reportTransportFailure(error)
    }
    throw error
  }
}

// #EXP-2241: a synced collection stays synced for the page life once a page
// read it. TanStack DB's default drops a collection 5 minutes after its last
// reader, so the page-only ones (CI runs and jobs, merge trains, PR checks,
// comments, attachments, issue events, prompts, skills…) synced from scratch
// behind a skeleton on the next visit, while the natives hold every shape.
// 0 = never dropped (its live long-poll stays open). The on-demand
// collections (messages, app records) keep the default: their rows are
// subsets a reader asked for. A sign-out drops them all
// (`dropSyncedCollections`).
const KEEP_SYNCED = 0

// The per-collection shape wiring, identical for all 26 of them: the proxy URL,
// the timestamp parser and the snake→camel mapper `useLiveQuery` where clauses
// depend on.
function shapeOptions(path: string) {
  return {
    url: getShapeUrl(path),
    parser: shapeParser,
    columnMapper,
    fetchClient: shapeFetch as typeof fetch,
  }
}

export const teamCollection = createCollection(
  electricCollectionOptions({
    id: `teams`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/teams`),
    schema: selectTeamSchema,
    getKey: (item) => item.id,
  })
)

export const teamMemberCollection = createCollection(
  electricCollectionOptions({
    id: `team_members`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/team-members`),
    schema: selectTeamMemberSchema,
    getKey: (item) => item.id,
  })
)

export const boardCollection = createCollection(
  electricCollectionOptions({
    id: `boards`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/boards`),
    schema: selectBoardSchema,
    getKey: (item) => item.id,
  })
)

export const issueCollection = createCollection(
  electricCollectionOptions({
    id: `issues`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/issues`),
    schema: selectIssueSchema,
    getKey: (item) => item.id,
  })
)

export const labelCollection = createCollection(
  electricCollectionOptions({
    id: `labels`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/labels`),
    schema: selectLabelSchema,
    getKey: (item) => item.id,
  })
)

// EXP-314 — per-team issue statuses (the 16th shape); team-scoped like
// labels. Builtin rows carry builtin_key; customs are member-managed.
export const issueStatusCollection = createCollection(
  electricCollectionOptions({
    id: `issue_statuses`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/issue-statuses`),
    schema: selectIssueStatusRowSchema,
    getKey: (item) => item.id,
  })
)

// NEW-2: the team's agent DEFINITIONS (Settings → Agents, the rail's Agents
// section); `instructions` stay server-side (tRPC `agents.get`).
export const agentCollection = createCollection(
  electricCollectionOptions({
    id: `agents`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/agents`),
    schema: selectSyncedAgentSchema,
    getKey: (item) => item.id,
  })
)

// NEW-2: the team's event stream (the Agents page lists it).
export const eventCollection = createCollection(
  electricCollectionOptions({
    id: `events`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/events`),
    schema: selectEventSchema,
    getKey: (item) => item.id,
  })
)

// NEW-2: the team's saved prompts (the composer's `/` menu, Settings →
// Prompts); the body stays server-side (tRPC `prompts.get`).
export const promptCollection = createCollection(
  electricCollectionOptions({
    id: `prompts`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/prompts`),
    schema: selectSyncedPromptSchema,
    getKey: (item) => item.id,
  })
)

// #EXP-1656: the team's skills (Settings › Skills, the + menu pick); the
// body stays server-side (tRPC `skills.get`).
export const skillCollection = createCollection(
  electricCollectionOptions({
    id: `skills`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/skills`),
    schema: selectSyncedSkillSchema,
    getKey: (item) => item.id,
  })
)

// VAPP-110: the team's apps (the head package rides along: the editor's live
// preview) and their versions (metadata; a package loads via tRPC
// `apps.get {version}`).
export const appCollection = createCollection(
  electricCollectionOptions({
    id: `apps`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/apps`),
    schema: selectAppSchema,
    getKey: (item) => item.id,
  })
)
export const appVersionCollection = createCollection(
  electricCollectionOptions({
    id: `app_versions`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/app-versions`),
    schema: selectSyncedAppVersionSchema,
    getKey: (item) => item.id,
  })
)
// VAPP-122: the apps' records (their own data; `records:<kind>` resolves over
// it, the app settings page counts it). VAPP-159: ON DEMAND like
// `messages` (#EXP-1380): a browser loads the records of the apps it opens
// as Electric subsets, never the team's whole shape. Every query on this
// collection MUST narrow by `appId`.
export const appRecordCollection = createCollection(
  electricCollectionOptions({
    id: `app_records`,
    syncMode: `on-demand`,
    shapeOptions: shapeOptions(`/api/shapes/app-records`),
    schema: selectSyncedAppRecordSchema,
    getKey: (item) => item.id,
  })
)

export const issueLabelCollection = createCollection(
  electricCollectionOptions({
    id: `issue_labels`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/issue-labels`),
    schema: selectIssueLabelSchema,
    getKey: (item) => `${item.issueId}:${item.labelId}`,
  })
)

// EXP-736: both sides of the relation graph arrive here; the card queries
// `issueId = me OR relatedIssueId = me` and drops rows whose far issue is not
// synced.
export const issueRelationCollection = createCollection(
  electricCollectionOptions({
    id: `issue_relations`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/issue-relations`),
    schema: selectIssueRelationSchema,
    getKey: (item) => item.id,
  })
)

export const teamInviteCollection = createCollection(
  electricCollectionOptions({
    id: `team_invites`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/team-invites`),
    schema: selectTeamInviteSchema,
    getKey: (item) => item.id,
  })
)

export const userCollection = createCollection(
  electricCollectionOptions({
    id: `users`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/users`),
    schema: selectUserSchema,
    getKey: (item) => item.id,
  })
)

export const commentCollection = createCollection(
  electricCollectionOptions({
    id: `comments`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/comments`),
    schema: selectCommentSchema,
    getKey: (item) => item.id,
  })
)

// Synced so embedded images can reserve their intrinsic aspect-ratio (width/
// height) before the bytes load — eliminating layout shift on reload. Mirrors
// the attachments shape the mobile/native clients already sync.
export const attachmentCollection = createCollection(
  electricCollectionOptions({
    id: `attachments`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/attachments`),
    schema: selectAttachmentSchema,
    getKey: (item) => item.id,
  })
)

// Per-user inbox feed (notifications scoped to the signed-in user).
export const notificationCollection = createCollection(
  electricCollectionOptions({
    id: `notifications`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/notifications`),
    schema: selectNotificationSchema,
    getKey: (item) => item.id,
  })
)

// Activity-log timeline events, team-scoped.
export const issueEventCollection = createCollection(
  electricCollectionOptions({
    id: `issue_events`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/issue-events`),
    schema: selectIssueEventSchema,
    getKey: (item) => item.id,
  })
)

// Subscription rows, for the per-issue subscribe toggle's live state.
// #EXP-1832: the caller's sidebar layout (folders + the order of their
// boards, agents and apps; sidebar-folders.json). Static per user; the
// sidebar narrows to the active team and section.
export const sidebarLayoutCollection = createCollection(
  electricCollectionOptions({
    id: `sidebar-layout`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/sidebar-layout`),
    schema: selectSidebarLayoutSchema,
    getKey: (item) => item.id,
  })
)

// EXP-878: the caller's issue drafts — what the New issue page (EXP-1170)
// autosaves while it holds content. Per-USER shape (static
// `user_id = me`), so this collection only ever holds the caller's rows; the
// surfaces narrow to the active team and drop a row whose board they cannot
// resolve.
export const issueDraftCollection = createCollection(
  electricCollectionOptions({
    id: `issue-drafts`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/issue-drafts`),
    schema: selectIssueDraftSchema,
    getKey: (item) => item.id,
  })
)

// #FEED-219: the caller's composer drafts (composer-draft.json), keyed by
// row id; a composer reads the one row whose `key` is its target. Per-USER
// shape (static `user_id = me`).
export const composerDraftCollection = createCollection(
  electricCollectionOptions({
    id: `composer-drafts`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/composer-drafts`),
    schema: selectComposerDraftSchema,
    getKey: (item) => item.id,
  })
)

export const issueSubscriberCollection = createCollection(
  electricCollectionOptions({
    id: `issue_subscribers`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/issue-subscribers`),
    schema: selectIssueSubscriberSchema,
    getKey: (item) => item.id,
  })
)

// EXP-481: the per-user device registry (own rows + team-shared server rows).
// Online-ness derives client-side from last_seen_at freshness — no relay
// presence in the sync path.
export const deviceCollection = createCollection(
  electricCollectionOptions({
    id: `devices`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/devices`),
    schema: selectDeviceSchema,
    getKey: (item) => item.id,
  })
)

// EXP-481: per-device worktree inventory — resume offers + the
// device-settings worktree list, from persisted data even while the device
// is offline.
export const deviceWorktreeCollection = createCollection(
  electricCollectionOptions({
    id: `device_worktrees`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/device-worktrees`),
    schema: selectSyncedDeviceWorktreeSchema,
    getKey: (item) => item.id,
  })
)

// ── EXP-1291: the session tree ──────────────────────────────────
// Visibility = `shared OR mine` inside member teams (the shapes filter; the
// server-only columns never stream).
export const sessionCollection = createCollection(
  electricCollectionOptions({
    id: `sessions`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/sessions`),
    schema: selectSyncedSessionSchema,
    getKey: (item) => item.id,
  })
)

export const sessionIssueCollection = createCollection(
  electricCollectionOptions({
    id: `session_issues`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/session-issues`),
    schema: selectSyncedSessionIssueSchema,
    getKey: (item) => item.id,
  })
)

// #EXP-1730: the web no longer syncs `conversations`: a message names its
// session (`messages.session_id`) and a session carries its list digest
// (`sessions.digest`). The shape stays for the shipped native clients.

// #EXP-1380: ON DEMAND — the web never syncs every visible transcript: a
// live query loads the rows its `where` names (a chat's root / its
// sessions) as an Electric subset snapshot (the proxy validates the
// predicate, `prepareSubsetParams`), and only changes stream after that.
// The lists read each session's digest instead (`useDigestMessages`).
// Every query on this collection MUST narrow by `rootId` or `sessionId`
// (or message ids): an unscoped one would snapshot the whole shape.
export const messageCollection = createCollection(
  electricCollectionOptions({
    id: `messages`,
    syncMode: `on-demand`,
    shapeOptions: shapeOptions(`/api/shapes/messages`),
    // #EXP-1730: a message is keyed by its own `sessionId`.
    schema: selectSyncedMessageSchema,
    getKey: (item) => item.id,
  })
)

// EXP-1323: the caller's read marks (`sessions.markRead`), the Chats
// list's bold rows. Static per user like the drafts; a row renders only beside a
// synced session.
export const sessionReadsCollection = createCollection(
  electricCollectionOptions({
    id: `session_reads`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/session-reads`),
    schema: selectSessionReadSchema,
    getKey: (item) => item.id,
  })
)

export const pullRequestCollection = createCollection(
  electricCollectionOptions({
    id: `pull_requests`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/pull-requests`),
    schema: selectPullRequestSchema,
    getKey: (item) => item.id,
  })
)

// EXP-1610 / #EXP-1611: CI per PR, one row per check at its head (the
// Merge pill's state rides `pull_requests.checks_state`; the `…` menu's
// Checks submenu reads these rows).
export const pullRequestCheckCollection = createCollection(
  electricCollectionOptions({
    id: `pull_request_checks`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/pull-request-checks`),
    schema: selectPullRequestCheckSchema,
    getKey: (item) => item.id,
  })
)

// #EXP-1617: our own CI's runs and jobs (the run page, the runner section).
// Logs are never synced: `ci.log` reads them on demand.
export const ciRunCollection = createCollection(
  electricCollectionOptions({
    id: `ci_runs`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/ci-runs`),
    schema: selectCiRunSchema,
    getKey: (item) => item.id,
  })
)

// #EXP-2171: the team's repositories (the 34th shape: the sidebar's item
// kind, the repo page by slug); the server's columns stay behind its
// allowlist.
export const repositoryCollection = createCollection(
  electricCollectionOptions({
    id: `repositories`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/repositories`),
    schema: selectSyncedRepositorySchema,
    getKey: (item) => item.id,
  })
)

// #EXP-2214: the merge queue's runs (what is being tested, on which base
// commit) and its history (Landed, Sent back): the CI page's Merge queue tab.
export const mergeTrainCollection = createCollection(
  electricCollectionOptions({
    id: `merge_trains`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/merge-trains`),
    schema: selectMergeTrainSchema,
    getKey: (item) => item.id,
  })
)

export const mergeTrainEventCollection = createCollection(
  electricCollectionOptions({
    id: `merge_train_events`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/merge-train-events`),
    schema: selectMergeTrainEventSchema,
    getKey: (item) => item.id,
  })
)

export const ciJobCollection = createCollection(
  electricCollectionOptions({
    id: `ci_jobs`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/ci-jobs`),
    schema: selectCiJobSchema,
    getKey: (item) => item.id,
  })
)

export const pullRequestIssueCollection = createCollection(
  electricCollectionOptions({
    id: `pull_request_issues`,
    gcTime: KEEP_SYNCED,
    shapeOptions: shapeOptions(`/api/shapes/pull-request-issues`),
    schema: selectSyncedPullRequestIssueSchema,
    getKey: (item) => item.id,
  })
)

const SYNCED_COLLECTIONS = [
  teamCollection,
  teamMemberCollection,
  boardCollection,
  issueCollection,
  labelCollection,
  issueStatusCollection,
  agentCollection,
  eventCollection,
  promptCollection,
  skillCollection,
  appCollection,
  appVersionCollection,
  appRecordCollection,
  issueLabelCollection,
  issueRelationCollection,
  teamInviteCollection,
  userCollection,
  commentCollection,
  attachmentCollection,
  notificationCollection,
  issueEventCollection,
  sidebarLayoutCollection,
  issueDraftCollection,
  composerDraftCollection,
  issueSubscriberCollection,
  deviceCollection,
  deviceWorktreeCollection,
  sessionCollection,
  sessionIssueCollection,
  messageCollection,
  sessionReadsCollection,
  pullRequestCollection,
  pullRequestCheckCollection,
  ciRunCollection,
  repositoryCollection,
  mergeTrainCollection,
  mergeTrainEventCollection,
  ciJobCollection,
  pullRequestIssueCollection,
]

// #EXP-2241: the collections only a page reads (the chrome holds the rest):
// a board's labels and relations, an issue's comments, attachments and
// events, a chat's prompts and composer drafts, skills, the CI page's and a
// PR's rows. Synced once the chrome is up and idle, so the FIRST visit of
// such a page finds its rows too (like the natives, which start every shape
// at sign-in).
const PAGE_COLLECTIONS = [
  labelCollection,
  issueLabelCollection,
  issueRelationCollection,
  commentCollection,
  attachmentCollection,
  issueEventCollection,
  issueSubscriberCollection,
  promptCollection,
  skillCollection,
  composerDraftCollection,
  pullRequestCheckCollection,
  pullRequestIssueCollection,
  ciRunCollection,
  ciJobCollection,
  mergeTrainCollection,
  mergeTrainEventCollection,
]

let pageCollectionsWarm = false

/** Start syncing the page-only collections (once per sign-in; a failed
 *  start is the page's own to retry when it reads the collection). */
export function warmPageCollections(): void {
  if (pageCollectionsWarm) return
  pageCollectionsWarm = true
  for (const collection of PAGE_COLLECTIONS) void collection.preload().catch(() => undefined)
}

/**
 * #EXP-2241: stop every collection and forget its rows (a sign-out: the SPA
 * keeps this module alive, and nothing else drops a `KEEP_SYNCED` one). A
 * later reader starts it again from scratch.
 */
export async function dropSyncedCollections(): Promise<void> {
  pageCollectionsWarm = false
  await Promise.allSettled(SYNCED_COLLECTIONS.map((collection) => collection.cleanup()))
}
