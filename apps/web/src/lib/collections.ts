import { and, createCollection, createLiveQueryCollection, isNull, not } from "@tanstack/react-db"
import { electricCollectionOptions } from "@tanstack/electric-db-collection"
import { snakeCamelMapper } from "@electric-sql/client"
import { shapeParser } from "@/lib/shape-parser"
import {
  reportTransportFailure,
  reportTransportResponse,
} from "@/lib/connectivity"
import { createBrowserWASQLitePersistence } from "@tanstack/browser-db-sqlite-persistence"
import { onDiskOptions } from "@/lib/sync-store/on-disk"
import { withSubsetCoverage } from "@/lib/message-subsets"
import { unionSync } from "@/lib/session-union"
import { holdQuietLongPolls } from "@/lib/quiet-long-poll"
import {
  mark,
  whenSyncStoreAccount,
  recoverSyncStore,
  schemaVersionOf,
  sealSyncStore,
  syncStoreDatabase,
  syncStorePlanned,
  syncStoreVouchedFor,
  watchPageRestore,
} from "@/lib/sync-store/account"
import { isBoardPath, isChatPath, startFirstFill } from "@/lib/sync-store/first-fill"
import {
  selectSyncedAgentSchema,
  selectSyncedEventSchema,
  selectSyncedPromptSchema,
  selectSyncedSkillSchema,
  selectDesignSystemSchema,
  selectSyncedDesignSystemVersionSchema,
  selectDesignSystemDefaultSchema,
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
  selectSyncedCloudDeviceSchema,
  selectUserSchema,
  selectTeamInviteSchema,
  selectTeamMemberSchema,
  selectTeamSchema,
} from "@exp/db-schema/rows"

/** Bump to drop every stored collection (a change of what a row holds that
 *  its column names do not show: the parser, a key). */
const SYNC_STORE_FORMAT = 1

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

const heldShapeFetch = holdQuietLongPolls(shapeFetch)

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
// `stored` (every collection kept on disk): its long-poll is held while
// nothing changes (`lib/quiet-long-poll.ts`), so an idle page writes nothing
// to the store. The on-demand ones keep the stream's own rounds.
function shapeOptions(path: string, stored = true) {
  return {
    url: getShapeUrl(path),
    parser: shapeParser,
    columnMapper,
    fetchClient: (stored && persistence ? heldShapeFetch : shapeFetch) as typeof fetch,
  }
}

// #EXP-2245: an eager collection's rows live on disk per signed-in account
// (`lib/sync-store/account.ts`), through TanStack DB's persisted collections
// on SQLite in OPFS:
// * a cold load restores the rows and the collection is READY from them at
//   once (`initialRender`, no network wait: also with the server
//   unreachable); the Electric adapter resumes the shape from the cursor
//   saved with the rows;
// * a must-refetch (HTTP 409: the shape rotated, its `where` or column
//   allowlist changed, e.g. a lost team) replaces the rows atomically, in
//   memory and on disk;
// * `schemaVersion` = the columns this build reads: a build that reads other
//   columns drops that collection's stored rows and syncs it afresh.
// A collection that never synced is not ready from disk: it waits for the
// server. One that synced to zero rows is (`electricOnDisk`: its stored
// cursor vouches for it).
// The on-demand collections (messages, app records) stay in memory: their
// rows are subsets a reader asked for, never a whole shape (the library's
// on-demand cache is "not yet a certified offline snapshot"), and a chat's
// transcript already opens from the chat store.
// Where the browser keeps no store (`syncStorePlanned`), `onDisk` changes
// nothing: plain in-memory collections, as before.
const persistence = syncStorePlanned()
  ? // No multi-tab coordinator: a database is one tab's own (account.ts).
    createBrowserWASQLitePersistence({ database: syncStoreDatabase })
  : null
if (persistence && typeof window !== `undefined`) watchPageRestore(window)

function onDisk<TOptions>(options: TOptions): TOptions {
  if (!persistence) return options
  const shape = (options as { schema?: { shape?: Record<string, unknown> } }).schema?.shape
  const columns = shape ? Object.keys(shape).sort().join(`,`) : ``
  return onDiskOptions(options, persistence, schemaVersionOf(`${SYNC_STORE_FORMAT}:${columns}`))
}

export const teamCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `teams`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/teams`),
      schema: selectTeamSchema,
      getKey: (item) => item.id,
    })
  )
)

export const teamMemberCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `team_members`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/team-members`),
      schema: selectTeamMemberSchema,
      getKey: (item) => item.id,
    })
  )
)

export const boardCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `boards`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/boards`),
      schema: selectBoardSchema,
      getKey: (item) => item.id,
    })
  )
)

export const issueCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `issues`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/issues`),
      schema: selectIssueSchema,
      getKey: (item) => item.id,
    })
  )
)

export const labelCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `labels`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/labels`),
      schema: selectLabelSchema,
      getKey: (item) => item.id,
    })
  )
)

// EXP-314 — per-team issue statuses (the 16th shape); team-scoped like
// labels. Builtin rows carry builtin_key; customs are member-managed.
export const issueStatusCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `issue_statuses`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/issue-statuses`),
      schema: selectIssueStatusRowSchema,
      getKey: (item) => item.id,
    })
  )
)

// NEW-2: the team's agent DEFINITIONS (Settings → Agents, the rail's Agents
// section); `instructions` stay server-side (tRPC `agents.get`).
export const agentCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `agents`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/agents`),
      schema: selectSyncedAgentSchema,
      getKey: (item) => item.id,
    })
  )
)

// NEW-2: the team's event stream (the Agents page lists it).
export const eventCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `events`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/events`),
      schema: selectSyncedEventSchema,
      getKey: (item) => item.id,
    })
  )
)

// NEW-2: the team's saved prompts (the composer's `/` menu, Settings →
// Prompts); the body stays server-side (tRPC `prompts.get`).
export const promptCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `prompts`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/prompts`),
      schema: selectSyncedPromptSchema,
      getKey: (item) => item.id,
    })
  )
)

// #EXP-1656: the team's skills (Settings › Skills, the + menu pick); the
// body stays server-side (tRPC `skills.get`).
export const skillCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `skills`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/skills`),
      schema: selectSyncedSkillSchema,
      getKey: (item) => item.id,
    })
  )
)

// #EXP-2328 (fixtures/design-systems.json): the team's design systems (the
// draft rides along), their published versions (no document: tRPC
// `designSystems.get`) and the team/repository defaults. Synced on demand:
// nothing in the chrome reads them yet (the phase-2 pages will).
export const designSystemCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `design_systems`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/design-systems`),
      schema: selectDesignSystemSchema,
      getKey: (item) => item.id,
    })
  )
)

export const designSystemVersionCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `design_system_versions`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/design-system-versions`),
      schema: selectSyncedDesignSystemVersionSchema,
      getKey: (item) => item.id,
    })
  )
)

export const designSystemDefaultCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `design_system_defaults`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/design-system-defaults`),
      schema: selectDesignSystemDefaultSchema,
      getKey: (item) => item.id,
    })
  )
)

// VAPP-110: the team's apps (the head package rides along: the editor's live
// preview) and their versions (metadata; a package loads via tRPC
// `apps.get {version}`).
export const appCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `apps`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/apps`),
      schema: selectAppSchema,
      getKey: (item) => item.id,
    })
  )
)
export const appVersionCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `app_versions`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/app-versions`),
      schema: selectSyncedAppVersionSchema,
      getKey: (item) => item.id,
    })
  )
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
    shapeOptions: shapeOptions(`/api/shapes/app-records`, false),
    schema: selectSyncedAppRecordSchema,
    getKey: (item) => item.id,
  })
)

export const issueLabelCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `issue_labels`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/issue-labels`),
      schema: selectIssueLabelSchema,
      getKey: (item) => `${item.issueId}:${item.labelId}`,
    })
  )
)

// EXP-736: both sides of the relation graph arrive here; the card queries
// `issueId = me OR relatedIssueId = me` and drops rows whose far issue is not
// synced.
export const issueRelationCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `issue_relations`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/issue-relations`),
      schema: selectIssueRelationSchema,
      getKey: (item) => item.id,
    })
  )
)

export const teamInviteCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `team_invites`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/team-invites`),
      schema: selectTeamInviteSchema,
      getKey: (item) => item.id,
    })
  )
)

export const userCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `users`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/users`),
      schema: selectUserSchema,
      getKey: (item) => item.id,
    })
  )
)

export const commentCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `comments`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/comments`),
      schema: selectCommentSchema,
      getKey: (item) => item.id,
    })
  )
)

// Synced so embedded images can reserve their intrinsic aspect-ratio (width/
// height) before the bytes load — eliminating layout shift on reload. Mirrors
// the attachments shape the mobile/native clients already sync.
export const attachmentCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `attachments`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/attachments`),
      schema: selectAttachmentSchema,
      getKey: (item) => item.id,
    })
  )
)

// Per-user inbox feed (notifications scoped to the signed-in user).
export const notificationCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `notifications`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/notifications`),
      schema: selectNotificationSchema,
      getKey: (item) => item.id,
    })
  )
)

// Activity-log timeline events, team-scoped.
export const issueEventCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `issue_events`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/issue-events`),
      schema: selectIssueEventSchema,
      getKey: (item) => item.id,
    })
  )
)

// Subscription rows, for the per-issue subscribe toggle's live state.
// #EXP-1832: the caller's sidebar layout (folders + the order of their
// boards, agents and apps; sidebar-folders.json). Static per user; the
// sidebar narrows to the active team and section.
export const sidebarLayoutCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `sidebar-layout`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/sidebar-layout`),
      schema: selectSidebarLayoutSchema,
      getKey: (item) => item.id,
    })
  )
)

// EXP-878: the caller's issue drafts — what the New issue page (EXP-1170)
// autosaves while it holds content. Per-USER shape (static
// `user_id = me`), so this collection only ever holds the caller's rows; the
// surfaces narrow to the active team and drop a row whose board they cannot
// resolve.
export const issueDraftCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `issue-drafts`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/issue-drafts`),
      schema: selectIssueDraftSchema,
      getKey: (item) => item.id,
    })
  )
)

// #FEED-219: the caller's composer drafts (composer-draft.json), keyed by
// row id; a composer reads the one row whose `key` is its target. Per-USER
// shape (static `user_id = me`).
export const composerDraftCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `composer-drafts`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/composer-drafts`),
      schema: selectComposerDraftSchema,
      getKey: (item) => item.id,
    })
  )
)

export const issueSubscriberCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `issue_subscribers`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/issue-subscribers`),
      schema: selectIssueSubscriberSchema,
      getKey: (item) => item.id,
    })
  )
)

// EXP-481: the per-user device registry (own rows + team-shared server rows).
// Online-ness derives client-side from last_seen_at freshness — no relay
// presence in the sync path.
export const deviceCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `devices`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/devices`),
      schema: selectDeviceSchema,
      getKey: (item) => item.id,
    })
  )
)

// EXP-481: per-device worktree inventory — resume offers + the
// device-settings worktree list, from persisted data even while the device
// is offline.
export const deviceWorktreeCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `device_worktrees`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/device-worktrees`),
      schema: selectSyncedDeviceWorktreeSchema,
      getKey: (item) => item.id,
    })
  )
)

// ── EXP-1291: the session tree ──────────────────────────────────
// Visibility = `shared OR mine` inside member teams (the shapes filter; the
// server-only columns never stream).
// #EXP-2744: the ROOTS are synced whole and kept on disk; the CHILDREN (most
// rows: ~4,850 of ~5,750 on prod) load on demand: the live ones at start, a
// tree when its chat opens, a row a link names (`lib/session-children.ts`).
// The app reads one view over both, `sessionCollection` (`lib/session-union.ts`).
export const sessionRootCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `session_roots`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/session-roots`),
      schema: selectSyncedSessionSchema,
      getKey: (item) => item.id,
    })
  )
)

// Every query on it narrows (the live children, a `rootId`, `id`s): an
// unscoped one would snapshot every visible session.
export const sessionChildCollection = createCollection(
  electricCollectionOptions({
    id: `session_children`,
    syncMode: `on-demand`,
    shapeOptions: shapeOptions(`/api/shapes/sessions`, false),
    schema: selectSyncedSessionSchema,
    getKey: (item) => item.id,
  })
)

type SyncedSessionRow = NonNullable<ReturnType<typeof sessionRootCollection.get>>

/** A write's rows have arrived (whichever source carries them). */
function awaitSessionTxId(txid: number, timeout?: number): Promise<boolean> {
  return Promise.any([
    sessionRootCollection.utils.awaitTxId(txid, timeout),
    sessionChildCollection.utils.awaitTxId(txid, timeout),
  ])
}

// The live children (`ended_at IS NULL`: the sidebar's running rows, waits,
// steering), loaded when the view starts and kept: a child that ends stays
// here as an update (the stream carries every change of a row it holds).
const liveSessionChildren = createLiveQueryCollection({
  query: (query) =>
    query
      .from({ children: sessionChildCollection })
      .where(({ children }) => and(not(isNull(children.parentId)), isNull(children.endedAt))),
  gcTime: KEEP_SYNCED,
  startSync: false,
})

export const sessionCollection = createCollection<SyncedSessionRow, string, { awaitTxId: typeof awaitSessionTxId }>({
  id: `sessions`,
  gcTime: KEEP_SYNCED,
  getKey: (item) => item.id,
  utils: { awaitTxId: awaitSessionTxId },
  sync: {
    sync: unionSync<SyncedSessionRow>(
      sessionRootCollection as never,
      sessionChildCollection as never,
      (row) => row.id,
      () => {
        void liveSessionChildren.preload().catch(() => undefined)
        return sessionRootCollection.toArrayWhenReady()
      }
    ) as never,
  },
})

export const sessionIssueCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `session_issues`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/session-issues`),
      schema: selectSyncedSessionIssueSchema,
      getKey: (item) => item.id,
    })
  )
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
// #EXP-2245: a request for rows that are already here is answered locally
// (`lib/message-subsets.ts`): the adapter sends its subset requests one
// after the other, and a chat open is several readers of the same tree.
export const messageCollection = createCollection(
  withSubsetCoverage(
    electricCollectionOptions({
      id: `messages`,
      syncMode: `on-demand`,
      shapeOptions: shapeOptions(`/api/shapes/messages`, false),
      // #EXP-1730: a message is keyed by its own `sessionId`.
      schema: selectSyncedMessageSchema,
      getKey: (item) => item.id,
    }),
    (collection) => {
      const messages = collection as { values: () => Iterable<{ rootId?: string | null; sessionId?: string | null; createdAt?: unknown }>; has: (id: string) => boolean }
      return {
        rows: () => messages.values(),
        has: (id) => messages.has(id),
        rootOf: (id) => (sessionCollection.get(id) as { rootId?: string | null } | undefined)?.rootId,
      }
    }
  )
)

// EXP-1323: the caller's read marks (`sessions.markRead`), the Chats
// list's bold rows. Static per user like the drafts; a row renders only beside a
// synced session.
export const sessionReadsCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `session_reads`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/session-reads`),
      schema: selectSessionReadSchema,
      getKey: (item) => item.id,
    })
  )
)

export const pullRequestCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `pull_requests`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/pull-requests`),
      schema: selectPullRequestSchema,
      getKey: (item) => item.id,
    })
  )
)

// EXP-1610 / #EXP-1611: CI per PR, one row per check at its head (the
// Merge pill's state rides `pull_requests.checks_state`; the `…` menu's
// Checks submenu reads these rows).
export const pullRequestCheckCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `pull_request_checks`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/pull-request-checks`),
      schema: selectPullRequestCheckSchema,
      getKey: (item) => item.id,
    })
  )
)

// #EXP-1617: our own CI's runs and jobs (the run page, the runner section).
// Logs are never synced: `ci.log` reads them on demand.
export const ciRunCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `ci_runs`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/ci-runs`),
      schema: selectCiRunSchema,
      getKey: (item) => item.id,
    })
  )
)

// #EXP-2171: the team's repositories (the 34th shape: the sidebar's item
// kind, the repo page by slug); the server's columns stay behind its
// allowlist.
export const repositoryCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `repositories`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/repositories`),
      schema: selectSyncedRepositorySchema,
      getKey: (item) => item.id,
    })
  )
)

// #EXP-2363 (fixtures/cloud-device.json): the member's cloud device (the
// 36th shape: theirs, and one shared with a team of theirs); the host, the
// flags and the share mirror stay behind its allowlist.
export const cloudDeviceCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `cloud_devices`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/cloud-devices`),
      schema: selectSyncedCloudDeviceSchema,
      getKey: (item) => item.id,
    })
  )
)

// #EXP-2214: the merge queue's runs (what is being tested, on which base
// commit) and its history (Landed, Sent back): the CI page's Merge queue tab.
export const mergeTrainCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `merge_trains`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/merge-trains`),
      schema: selectMergeTrainSchema,
      getKey: (item) => item.id,
    })
  )
)

export const mergeTrainEventCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `merge_train_events`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/merge-train-events`),
      schema: selectMergeTrainEventSchema,
      getKey: (item) => item.id,
    })
  )
)

export const ciJobCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `ci_jobs`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/ci-jobs`),
      schema: selectCiJobSchema,
      getKey: (item) => item.id,
    })
  )
)

export const pullRequestIssueCollection = createCollection(
  onDisk(
    electricCollectionOptions({
      id: `pull_request_issues`,
      gcTime: KEEP_SYNCED,
      shapeOptions: shapeOptions(`/api/shapes/pull-request-issues`),
      schema: selectSyncedPullRequestIssueSchema,
      getKey: (item) => item.id,
    })
  )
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
  designSystemCollection,
  designSystemVersionCollection,
  designSystemDefaultCollection,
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
  sessionRootCollection,
  sessionChildCollection,
  sessionCollection,
  sessionIssueCollection,
  messageCollection,
  sessionReadsCollection,
  pullRequestCollection,
  pullRequestCheckCollection,
  ciRunCollection,
  repositoryCollection,
  cloudDeviceCollection,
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

/** The first fill is sealed this long after sign-in at the latest. */
const SEAL_AFTER_MS = 20_000
const sealStore = () => void sealSyncStore().catch(() => undefined)
/** Everything a page load starts (the chrome's collections, then the
 *  page-only ones) has synced. */
function sealWhenFilled(): void {
  if ([...CHROME_COLLECTIONS, ...PAGE_COLLECTIONS].every((collection) => collection.status === `ready`)) sealStore()
}

// #EXP-2245: a collection that CRASHED (the library's word for local storage
// that cannot serve reads: a damaged file, a full disk) takes the page's
// store with it: the files go and the page starts over once, syncing from
// the server (`recoverSyncStore` does nothing during a sign-out).
if (persistence) {
  for (const collection of SYNCED_COLLECTIONS) {
    collection.on(`status:change`, (event) => {
      // On the page's timeline for the cold-load probe.
      mark(`exp-sync:${collection.id}:${event.status}`)
      if ((event.status as string) === `crashed`) void recoverSyncStore(collection.id, (collection.health as { error?: unknown }).error)
      // THE FIRST FILL is over once everything has synced (account.ts).
      if (event.status === `ready`) sealWhenFilled()
    })
  }
  // A collection that never gets there (its shape refused, the server gone)
  // must not keep the file unflushed for the whole page life.
  whenSyncStoreAccount(() => setTimeout(sealStore, SEAL_AFTER_MS))
}

// #EXP-2245: what the chrome and the first pages read (the sidebar, Home,
// Chats, a board, a chat), most needed first. With a store they start the
// moment the page knows who is signed in (a cold load: at module load, from
// the last known session), so their rows come off the disk WHILE the app
// boots: the store restores one collection after the other, in this order.
const CHROME_COLLECTIONS = [
  teamCollection,
  teamMemberCollection,
  userCollection,
  boardCollection,
  sidebarLayoutCollection,
  sessionRootCollection,
  // A chat's transcript waits for its session's device (few rows).
  deviceCollection,
  // #EXP-2363: a cloud device's state badge rides the device rows.
  cloudDeviceCollection,
  sessionReadsCollection,
  sessionIssueCollection,
  pullRequestCollection,
  issueCollection,
  issueStatusCollection,
  agentCollection,
  appCollection,
  repositoryCollection,
  notificationCollection,
  issueDraftCollection,
  teamInviteCollection,
]
/** How long a first fill on a board holds the bulky collections at most. */
const FIRST_FILL_HOLD_MS = 10_000
if (persistence) {
  whenSyncStoreAccount((userId) => {
    // #EXP-2422: a first fill on a board syncs its issues ahead of the
    // sessions and pull requests, on a chat its session ahead of the issues
    // and pull requests (first-fill.ts).
    const path = !syncStoreVouchedFor(userId) && typeof window !== `undefined` ? window.location.pathname : ``
    if (isBoardPath(path)) {
      startFirstFill(
        CHROME_COLLECTIONS,
        [sessionRootCollection, sessionIssueCollection, pullRequestCollection, notificationCollection],
        [boardCollection, issueCollection, issueStatusCollection],
        FIRST_FILL_HOLD_MS
      )
    } else if (isChatPath(path)) {
      startFirstFill(
        CHROME_COLLECTIONS,
        [issueCollection, pullRequestCollection, notificationCollection],
        [sessionRootCollection, deviceCollection],
        FIRST_FILL_HOLD_MS
      )
    } else startFirstFill(CHROME_COLLECTIONS, [], [], FIRST_FILL_HOLD_MS)
  })
}

let pageCollectionsWarm = false

function startPageCollections(): void {
  for (const collection of PAGE_COLLECTIONS) void collection.preload().catch(() => undefined)
}

/** How long the page-only collections wait for the chrome's at most. */
const WARM_AFTER_CHROME_MS = 8_000

/** Start syncing the page-only collections (once per sign-in; a failed
 *  start is the page's own to retry when it reads the collection). */
export function warmPageCollections(): void {
  if (pageCollectionsWarm) return
  pageCollectionsWarm = true
  if (!persistence) return startPageCollections()
  // #EXP-2245: the store serves one collection at a time: the page-only
  // ones queue up behind the chrome's, never in front of them.
  const waiting = CHROME_COLLECTIONS.filter((collection) => collection.status === `idle` || collection.status === `loading`)
  if (waiting.length === 0) return startPageCollections()
  let started = false
  const start = () => {
    if (started) return
    started = true
    startPageCollections()
  }
  let left = waiting.length
  for (const collection of waiting) {
    const off = collection.on(`status:change`, (event) => {
      if (event.status === `idle` || event.status === `loading`) return
      off()
      left -= 1
      if (left === 0) start()
    })
  }
  setTimeout(start, WARM_AFTER_CHROME_MS)
}

/**
 * #EXP-2241: stop every collection and forget its rows (a sign-out: the SPA
 * keeps this module alive, and nothing else drops a `KEEP_SYNCED` one). A
 * later reader starts it again from scratch.
 */
export async function dropSyncedCollections(): Promise<void> {
  pageCollectionsWarm = false
  // `dependents`: a reader still mounted ends with its collection (the RC
  // refuses a cleanup under subscribers otherwise).
  await Promise.allSettled(SYNCED_COLLECTIONS.map((collection) => collection.cleanup({ dependents: true })))
}
