import { z } from "zod"

// `todo` (the builtin "Todo" status) was retired by EXP-685: migration 0091
// moved every issue to Backlog and only the PG type keeps the orphan label
// (see schema.ts issueStatusEnum). Every input schema rejects the token;
// clients treat it as an unknown wire value.
export const issueStatusValues = [
  `backlog`,
  `in_progress`,
  // PR opened, awaiting review/merge — the coding flow parks issues here
  // between "PR opened" and "PR merged" (which lands them in `done`).
  `in_review`,
  `done`,
  `cancelled`,
  // Terminal resolution: this issue is a duplicate of `issues.duplicateOfId`.
  // Hidden from active lists like done/cancelled.
  `duplicate`,
] as const

// Fixed status categories (EXP-314) — every issue_statuses row belongs to
// one. Hand-mirrors contract.json's issueStatusCategory (parity-locked by
// apps/web's domain-contract test), the same convention as boardIconValues.
export const issueStatusCategoryValues = [
  `backlog`,
  `unstarted`,
  `started`,
  `completed`,
  `cancelled`,
  `duplicate`,
] as const

export type IssueStatusCategory = (typeof issueStatusCategoryValues)[number]

// The categories a CUSTOM status may be created in — everything but
// `duplicate`, which is a fixed single-status category (no + button
// anywhere). Derived, never hand-copied (EXP-707): both the statuses router
// and MCP statuses_create validate against this list.
export const customizableStatusCategoryValues = issueStatusCategoryValues.filter(
  (v): v is Exclude<IssueStatusCategory, `duplicate`> => v !== `duplicate`
) as [
  Exclude<IssueStatusCategory, `duplicate`>,
  ...Exclude<IssueStatusCategory, `duplicate`>[],
]

// The ONE category order every surface speaks (EXP-448): the settings page
// sections, the set-status pickers and the issue-list groups. Lifecycle order
// — it matches the legacy issueStatusOrder for a default team.
export const issueStatusCategoryDisplayOrder: IssueStatusCategory[] = [
  `backlog`,
  `unstarted`,
  `started`,
  `completed`,
  `cancelled`,
  `duplicate`,
]

// Max `started` statuses per team — the pie-clock fill tables are defined
// only up to 4 (2 → [2/4, 3/4], 3 → [1/4..3/4], 4 → [1/5..4/5]).
export const ISSUE_STATUS_STARTED_MAX = 4

// A custom status's dual-written `issues.status` anchor: the builtin enum
// value its category degrades to. Every enum-keyed subsystem (completedAt
// derivations, pr-sync eligibility, MCP tools, old clients) keeps working off
// the anchor while status_id carries the precise row. Builtin rows anchor to
// their own builtin_key (the in_review builtin is why `started` can't simply
// be "the category's only enum value"). `unstarted` has no builtin since
// EXP-685 — its customs anchor to `backlog` ("not started" for every
// enum-only reader). Mirrored by iOS/desktop `anchor()`.
export const CATEGORY_ANCHOR: Record<IssueStatusCategory, IssueStatus> = {
  backlog: `backlog`,
  unstarted: `backlog`,
  started: `in_progress`,
  completed: `done`,
  cancelled: `cancelled`,
  duplicate: `duplicate`,
}

// The 6 locked builtin statuses every team is seeded with — the local
// fallback set clients construct when the issue_statuses shape hasn't synced
// (builtin-actions pattern). Hand-mirrors contract.json issueStatusDefaults
// AND the SQL seed in apps/web/src/db/out/custom/0001_triggers.sql; both
// parity-locked by the web domain-contract test. Colors are seed DATA only —
// builtin rows render via each client's legacy token colors.
export interface BuiltinStatusDefault {
  key: IssueStatus
  category: IssueStatusCategory
  name: string
  color: string
  sortOrder: number
}

export const BUILTIN_STATUS_DEFAULTS: BuiltinStatusDefault[] = [
  {
    key: `backlog`,
    category: `backlog`,
    name: `Backlog`,
    color: `#A1A1AA`,
    sortOrder: 1,
  },
  {
    key: `in_progress`,
    category: `started`,
    name: `In Progress`,
    color: `#EAB308`,
    sortOrder: 1,
  },
  {
    key: `in_review`,
    category: `started`,
    name: `In Review`,
    color: `#22C55E`,
    sortOrder: 2,
  },
  {
    key: `done`,
    category: `completed`,
    name: `Done`,
    color: `#3B82F6`,
    sortOrder: 1,
  },
  {
    key: `cancelled`,
    category: `cancelled`,
    name: `Cancelled`,
    color: `#A1A1AA`,
    sortOrder: 1,
  },
  {
    key: `duplicate`,
    category: `duplicate`,
    name: `Duplicate`,
    color: `#A1A1AA`,
    sortOrder: 1,
  },
]

export const issuePriorityValues = [
  `none`,
  `urgent`,
  `high`,
  `medium`,
  `low`,
] as const

export const teamRoleValues = [`owner`, `member`] as const

// Where an issue came from (issues.source). `user` = filed by a signed-in
// member (the default, and the value the trigger/insert paths leave in place).
// `widget` = filed anonymously through the embeddable feedback widget — those
// rows carry a NULL creator_id (no synthetic user), so clients key the
// "Feedback widget" author label off this value.
// `agent` = filed through the MCP `exponential_report_bug` tool (EXP-496) —
// same NULL creator_id shape as `widget`, but clients label it "Agent".
export const issueSourceValues = [`user`, `widget`, `agent`] as const

// Curated board icon set (boards.icon) — Lucide names. EXP-273: every client
// now renders the SAME Lucide art for these, generated from
// packages/icons/icons.json (`pickable`), so there is no per-platform glyph
// mapping any more. This list must stay byte-equal to that file's `pickable`
// and to contract.json's boardIcon.values (locked by the @exp/icons drift
// test); it is APPEND-ONLY — reordering or removing a name orphans stored
// boards.icon values. NULL icon = clients derive a fallback from repo
// presence. The same set backs the action icon picker.
export const boardIconValues = [
  `code`,
  `square-kanban`,
  `megaphone`,
  `bug`,
  `rocket`,
  `book-open`,
  `globe`,
  `heart`,
  `star`,
  `zap`,
  `wrench`,
  `shield`,
  `package`,
  `terminal`,
  `lightbulb`,
  `message-circle`,
  `palette`,
  `pen-tool`,
  `database`,
  `server`,
  `cloud`,
  `cpu`,
  `layers`,
  `boxes`,
  `folder`,
  `file-text`,
  `calendar`,
  `clock`,
  `users`,
  `user`,
  `flag`,
  `target`,
  `trophy`,
  `lock`,
  `key`,
  `mail`,
  `phone`,
  `bell`,
  `git-branch`,
  `bot`,
  `sparkles`,
  `flask-conical`,
  `shopping-cart`,
  `credit-card`,
  `map-pin`,
  `compass`,
  `briefcase`,
  `graduation-cap`,
  `puzzle`,
  `gamepad-2`,
  `coffee`,
  `plane`,
  `house`,
  `building`,
  `leaf`,
  `sun`,
  `activity`,
  `chart-line`,
  `scale`,
  `car`,
  `music`,
  `camera`,
  `video`,
  `image`,
  `headphones`,
  `mic`,
  `gift`,
  `shopping-bag`,
  `store`,
  `truck`,
  `map`,
  `mountain`,
  `tree-pine`,
  `flame`,
  `droplet`,
  `moon`,
  `anchor`,
  `crown`,
  `gem`,
  `award`,
  `dumbbell`,
  `stethoscope`,
  `microscope`,
  `atom`,
  `brain`,
  `eye`,
  `fingerprint`,
  `hammer`,
  `paintbrush`,
  `calculator`,
  `landmark`,
  `wallet`,
  `tag`,
  `bookmark`,
  `newspaper`,
  `smartphone`,
  `brush-cleaning`,
] as const

// EXP-924: the device icon set (devices.icon), a SECOND curated set next to
// the board one: device types plus OS marks. Byte-equal to icons.json
// `devicePickable` and contract.json's deviceIcon.values, APPEND-ONLY. NULL
// icon = the kind default (`monitor` for a desktop, `server` for a daemon).
export const deviceIconValues = [
  `monitor`,
  `server`,
  `laptop`,
  `os-apple`,
  `os-windows`,
  `os-linux`,
] as const

// #EXP-2362: devices.kind (contract.json deviceKind): the desktop app, the
// headless daemon, and the daemon inside a cloud device's VM.
export const deviceKindValues = [`desktop`, `server`, `cloud`, `phone`] as const

// #EXP-2363: where a cloud_entitlements row comes from (an admin grant, a
// trial, a Creem subscription) and the cloud device tiers (cloud-device.json
// `tiers`).
export const cloudEntitlementSourceValues = [`comp`, `trial`, `creem`] as const
export type CloudEntitlementSource = (typeof cloudEntitlementSourceValues)[number]
export const cloudTierValues = [`s`, `m`] as const

// How long a soft-deleted (trashed) board is retained before the purge sweep
// hard-deletes it (with all its issues) and reclaims its attachment storage.
// The single source every client mirrors for the restore-window countdown; the
// purge time is computed as deletedAt + this, never stored.
export const BOARD_TRASH_RETENTION_HOURS = 48
export const BOARD_TRASH_RETENTION_MS =
  BOARD_TRASH_RETENTION_HOURS * 60 * 60 * 1000

// How long a `running` coding_sessions row may go without a liveness signal
// (updated_at — the desktop heartbeats it while the claude child is alive)
// before the server-side staleness sweep DELETES it. The desktop's exit hook
// is the normal end path, but it is in-process only — a SIGKILL/panic/power
// loss never fires it, and nothing reconciles on relaunch. The sweep deletes
// rather than flipping to `ended` because the desktop's own-row kill-switch
// treats that flip as a remote kill of the live claude child, while a
// vanished row deliberately never fires it — so even a live session whose
// heartbeats all fail (or a pre-heartbeat desktop build) only loses its
// badge, never its process. Four missed 30-minute heartbeats — tight enough
// that a crashed IDE's phantom badge clears within ~2.5h (EXP-105; the
// desktop also ends its rows on app quit and window close, so the sweep is
// the crash/SIGKILL backstop only), loose enough that flaky pings can't
// strand a live session's badge.
export const CODING_SESSION_STALE_HOURS = 2
export const CODING_SESSION_STALE_MS =
  CODING_SESSION_STALE_HOURS * 60 * 60 * 1000

// Pure staleness predicate shared by the server sweep AND the client render
// guard (EXP-153): a running session is stale once its last liveness signal
// (updated_at — advanced by every desktop heartbeat, equal to the insert time
// when no heartbeat ever landed) plus the staleness window has passed. Clients
// render a stale `running` row as ABSENT — mirroring the sweep's DELETE, never
// as `ended` (that flip is the desktop kill-switch signal) — so a phantom
// badge clears even when the sweep isn't running. Same threshold everywhere,
// no client-side slack: updated_at is server-clock and a live session's is
// ≤30min old, so only >90min of client clock skew could falsely hide one.
export function isCodingSessionStale(
  lastSeenAt: Date,
  now: Date = new Date()
): boolean {
  return lastSeenAt.getTime() + CODING_SESSION_STALE_MS <= now.getTime()
}

// Only `regular` (human) comments exist.
export const commentKindValues = [`regular`] as const

// EXP-741: who posted the comment — a person in a client, an agent over
// MCP (`comments.create` stamps it from the MCP context; the card header
// carries a "via MCP" caption), or (SLOP-4) the widget REPORTER through
// their magic-link page (`author_id` NULL; the card names the submission's
// reporter and carries a "reporter" caption). Nesting is
// `comments.parent_id`: ONE level deep, a reply to a reply flattens to the
// root.
export const commentSourceValues = [`user`, `mcp`, `reporter`] as const

// SLOP-4: who may read a comment. `team` never leaves the team; `reporter`
// shows on the widget reporter's magic-link page and, written by a member,
// is emailed to the submission's reporter address. A reporter-written
// comment is always `reporter`.
export const commentAudienceValues = [`team`, `reporter`] as const

// Notification kinds. Mirrors the `notification_type` pg enum in schema.ts;
// promoted into the contract so the native inbox can label rows.
export const notificationTypeValues = [
  `issue_assigned`,
  `issue_comment`,
  `issue_status_changed`,
  `issue_mention`,
  // New-issue broadcast to team members — currently fired only for
  // feedback-widget submissions (external reporters have no other signal path).
  `issue_created`,
  // PR lifecycle notifications — fan out to assignee + subscribers so the
  // away/phone flow gets "PR opened" and "it's merged" on every channel.
  `pr_opened`,
  `pr_merged`,
  // SLOP-4: the widget reporter answered on their issue (issue-scoped, to
  // subscribers + assignee like a comment; replaced the issue-less
  // `support_reply` of the standalone helpdesk).
  `reporter_reply`,
  // EXP-801: a message an agent sent a team member over MCP
  // (`exponential_notifications_send`). Issue-less; the row carries the
  // sending team's `team_id`. Blocked per recipient by
  // `user_notification_prefs.allow_agent_messages` (own agents always pass).
  `agent_message`,
  // EXP-980: a coding run hit a wall (`coding_sessions.blocked` went null →
  // set: a rate limit today). Sent to the run's OWNER for every run; the row
  // carries `session_id` (+ `team_id`) so the inbox row and the push route to
  // the run. Issue-less even for an issue run: the run is the subject.
  `session_blocked`,
  // #EXP-1534: one of the owner's devices reports a login it held healthy as
  // signed_out / needs_relogin. Issue-less AND team-less: the row carries
  // `device_id` (the inbox row and the push open that device's settings ×4);
  // once per login until it reads `ok` again (`devices.agent_sign_out_notified`).
  `agent_signed_out`,
] as const

// Pull-request state surfaced on issues.pr_state. Mirrors the GitHub PR state
// machine (written by the MCP open_pr tool + the merge webhook/cron).
export const prStateValues = [`open`, `closed`, `merged`, `draft`] as const

// EXP-1610: CI on a PR, provider-neutral (contract prChecksState /
// prCheckStatus / prCheckConclusion). GitHub's webhooks write it today,
// eCode's own CI later.
export const prChecksStateValues = [`none`, `pending`, `success`, `failure`] as const
export const prCheckStatusValues = [`queued`, `in_progress`, `completed`] as const
export const prCheckConclusionValues = [
  `success`,
  `failure`,
  `neutral`,
  `cancelled`,
  `skipped`,
  `timed_out`,
  `action_required`,
  `startup_failure`,
  `stale`,
] as const
// EXP-1709 (merge-train.json, contract prMergeState / teamMergeMode): the
// merge train's per-PR state and the team's merge mode.
export const prMergeStateValues = [
  `draft`,
  `checks`,
  `queued`,
  `testing`,
  `merged`,
  `conflict`,
  `failing`,
  `held`,
] as const
export const teamMergeModeValues = [`auto`, `approval`] as const
export type PrMergeStateValue = (typeof prMergeStateValues)[number]
export type TeamMergeModeValue = (typeof teamMergeModeValues)[number]
export type PrChecksState = (typeof prChecksStateValues)[number]
export type PrCheckStatus = (typeof prCheckStatusValues)[number]
export type PrCheckConclusion = (typeof prCheckConclusionValues)[number]


// EXP-804: the agent's usage wall as coding_sessions row state. NULL = not
// blocked. A blocked run STAYS `running` — it is still live, steerable and
// killable — so this composes with status the way `needs_input` does rather
// than being a status of its own. Written by the device the moment its agent
// reports the wall (claude's `<synthetic>` credit frame, EXP-784) and cleared
// on the next assistant token (FEED-129: or by the server watchdog once
// `resetsAt` passed, for a walled run whose engine went away). `kind` is the discriminator (contract
// codingSessionBlocked.kinds), `window` names WHICH usage window ran out
// (contract codingSessionBlocked.windows, the same vocabulary
// DeviceUsageWindow.key uses). `resetsAt` is an ISO string or null when the
// agent gave no reset time; `since` is when the device first saw the wall.
// NEW-1: `rate_limit` = the usage wall (device-written); `device_offline`,
// `unclaimed`, `stuck` = the server watchdog (`lib/sessions/watchdog.ts`).
// #EXP-2583: why a session ended (`sessions.end_reason`, server-only); the
// values = packages/eagent fixtures/end-reasons.json (a web test locks them).
export const sessionEndReasonValues = [`done`, `usage`, `login`, `offline`, `watchdog`, `stopped`, `gone`, `handed_over`] as const
export type SessionEndReason = (typeof sessionEndReasonValues)[number]

export const codingSessionBlockedKindValues = [
  `rate_limit`,
  `device_offline`,
  `unclaimed`,
  `stuck`,
  // EXP-1374: the busy run vanished from its live device's heartbeat.
  `restarted`,
  // EXP-1536: a start that failed after the claim (device-written,
  // handled): shown as failed under Needs you, never idle; the device's
  // next report without `blocked` (the relaunch) clears it.
  `start_failed`,
] as const
export const codingSessionBlockedWindowValues = [
  `session`,
  `weekly`,
  `model`,
] as const

/** #EXP-1961 (etalk voice-call.json `callSession`): a call session's call.
 *  ISO stamps; `durationMs` sums the ended segments (a resume adds one). */
export interface SessionVoiceCall {
  /** The host's call id of the latest segment. */
  callId: string | null
  startedAt: string
  segmentStartedAt: string
  /** null = the call is running. */
  endedAt: string | null
  durationMs: number
  /** It ended: its next reply is the summary (bus.json). */
  summaryPending: boolean
  /** The chat's messages up to here are in the call session already. */
  readUpTo: string
}

export interface CodingSessionBlocked {
  kind: string
  /** The agent and usage window of a wall; null on a watchdog flag. */
  agent: string | null
  window: string | null
  resetsAt: string | null
  since: string
  /** EXP-1374: an interruption (`device_offline`, `restarted`) of a run
   *  that was mid-turn: its device continues it by itself when back. */
  resume?: boolean | null
  /** EXP-1374: since when its device could continue it (back online, or
   *  the restart itself): the watchdog's `resumeMinutes` clock. */
  resumeSince?: string | null
}

// Every field is `.nullish()` for the same reason deviceAgentUsageSchema's
// are: a newer client sending a field this server does not know, or an
// explicit `null` where this server expects a string, must degrade that field
// rather than 400 the write and leave a rate-limited run reading healthy.
// Vocabulary is NOT enforced here (`kind`/`window` are free strings) so a
// future window name from a newer device still lands; presentation falls back.
export const codingSessionBlockedSchema = z.object({
  kind: z.string().max(64).nullish(),
  agent: z.string().max(64).nullish(),
  window: z.string().max(64).nullish(),
  resetsAt: z.string().max(64).nullish(),
  since: z.string().max(64).nullish(),
})

// EXP-879: the pictures a run published of its own work (coding_sessions
// .results). A flat, ORDERED array; NULL or [] = none. Each entry names a
// `topic` (one screen or flow, e.g. `chatui`) and a `label` (one picture in
// it, e.g. `ios`/`android`/`web`); (topic, label) is the upsert key. The
// bytes live in `session_attachments` (server-only), clients derive
// `/api/attachments/{attachmentId}` — no stored URL. `width`/`height` are the
// server-probed pixel dimensions (null when probing failed) so tiles size
// before the image loads. The caps are LOAD-BEARING: the row re-ships WHOLE
// through the coding-sessions shape on every heartbeat, so a big array
// multiplies sync traffic by every live client. Escape hatch if they ever
// pinch: a `session_results` table + its own shape.
//
// EXP-933: an entry may instead carry `text` (GFM, the run's REPORT for that
// topic: what it did, headings/bullets/code/issue refs) with `label` and
// `attachmentId` null — one text entry per topic, rendered ABOVE the topic's
// pictures, so topics in first-seen order read as a report. Old readers drop
// label-less entries (every parser requires label + attachmentId), so the
// shape change is backward safe. Text caps are load-bearing for the same
// heartbeat reason as the count cap.
export const SESSION_RESULT_TEXT_MAX = 80
export const SESSION_RESULTS_MAX = 60
// EXP-1154: the report IS the PR body, so a topic's text is a SECTION (2-3
// sentences), not a document: 600 per topic, 4000 per run. A text entry may
// also carry `files` (repo-relative paths the topic touched; the Guide lists
// them with their diff counts and the PR body bullets them).
export const SESSION_RESULT_REPORT_MAX = 600
export const SESSION_RESULTS_REPORT_TOTAL_MAX = 4000
export const SESSION_RESULT_FILES_MAX = 40
export const SESSION_RESULT_FILE_PATH_MAX = 300
export const SESSION_RESULTS_FILES_TOTAL_MAX = 120
// EXP-1172: a picture may carry `inline: true` (filed by
// `exponential_sessions_show` while the run worked: it renders in the run's
// transcript at the call and folds under "Earlier" on the Results face) and a
// short `caption` (the call's `text`). Old readers ignore both fields.
export const SESSION_RESULT_CAPTION_MAX = 200
export const SESSION_SHOW_DEFAULT_TOPIC = `Progress`
// EXP-1251: a text entry's `prUrl` (the PR its topic belongs to) and every
// entry's server write stamp `at` (epoch ms, EXP-1245: the chat's turns).
export const SESSION_RESULT_PR_URL_MAX = 300

export interface GuideEntry {
  topic: string
  /** null on a text entry. */
  label: string | null
  /** null on a text entry. */
  attachmentId: string | null
  width: number | null
  height: number | null
  /** EXP-933: the topic's GFM report text; absent/null on a picture. */
  text?: string | null
  /** EXP-1154: the paths a TEXT entry's topic touched; absent without any. */
  files?: string[] | null
  /** EXP-1172: a `sessions_show` picture; absent on every other entry. */
  inline?: boolean
  /** EXP-1172: the show call's caption; absent without one. */
  caption?: string | null
  /** EXP-1245: the server's write stamp (epoch ms), set on every write so a
   *  client slots the entry into the turn it was filed in; absent on entries
   *  filed before it. */
  at?: number | null
  /** EXP-1251: on a TEXT entry, the PR its topic belongs to (a run that
   *  stacks a second PR scopes its topics); absent = every PR of the run. */
  prUrl?: string | null
  /** #EXP-1402: a deliberate untag (`prUrl: null`), so a PR open or merge
   *  never stamps the topic; absent = never tagged. */
  untagged?: boolean
  /** EXP-1284: the session that wrote the entry (stamped server-side on
   *  every write): a chat's ONE Guide holds every session's entries, so
   *  a session block shows its own (`sessionGuideEntries`), a moved session
   *  takes its own along, and a later session never overwrites another's
   *  topic. Absent on entries filed before chats. */
  sessionId?: string | null
}

// Tolerant for the same reason codingSessionBlockedSchema is: a malformed
// entry degrades (readers drop it) rather than 400 the whole write.
export const guideEntrySchema = z.object({
  topic: z.string().max(SESSION_RESULT_TEXT_MAX).nullish(),
  label: z.string().max(SESSION_RESULT_TEXT_MAX).nullish(),
  attachmentId: z.string().max(64).nullish(),
  width: z.number().int().nullish(),
  height: z.number().int().nullish(),
  text: z.string().max(SESSION_RESULT_REPORT_MAX).nullish(),
  files: z
    .array(z.string().max(SESSION_RESULT_FILE_PATH_MAX))
    .max(SESSION_RESULT_FILES_MAX)
    .nullish(),
  inline: z.boolean().nullish(),
  caption: z.string().max(SESSION_RESULT_CAPTION_MAX).nullish(),
  at: z.number().int().nonnegative().nullish(),
  prUrl: z.string().max(SESSION_RESULT_PR_URL_MAX).nullish(),
  untagged: z.boolean().nullish(),
})

// Why a user is subscribed to an issue (issue_subscribers.source, pg enum).
// `manual` records an explicit (un)subscribe and suppresses auto-resubscribe.
// `widget_reporter` rows model an external feedback-widget reporter: null
// userId, `email` set — they receive the one-way resolution email on close.
export const subscriberSourceValues = [
  `creator`,
  `assignee`,
  `commenter`,
  `manual`,
  `mention`,
  `widget_reporter`,
] as const

// Activity-log event kinds (issue_events.type, pg enum). Drives the
// Linear-style timeline on every client.
export const issueEventTypeValues = [
  `status_changed`,
  `assignee_changed`,
  `label_added`,
  `label_removed`,
  `pr_opened`,
  `pr_merged`,
  `board_moved`,
  // EXP-530 automation substrate. `created` rows are SUPPRESSED in every
  // client timeline (the issue header already shows creation) — they exist so
  // event triggers can watch inserts; payload carries priority/status/source
  // so filters never need a join. `priority_changed` renders normally.
  `created`,
  `priority_changed`,
  // EXP-736 relation edges; one row per SIDE (both issues get a line).
  // Payload: { type, relatedIssueId, relatedIdentifier, direction, source }.
  `relation_added`,
  `relation_removed`,
  // EXP-630 estimates: { from, to } point values (null = unset). Folds like
  // priority (lib/activity/fold.ts).
  `estimate_changed`,
  // FEED-87 renames: { from, to } title strings. Folds like priority; no
  // notification.
  `title_changed`,
] as const

// EXP-736 issue relations (issue_relations.type, pg enum). ONE row per pair,
// stored in the CANONICAL direction: `blocks` = issue blocks related,
// `parent` = issue is parent of related, `duplicate` = issue is the duplicate
// and related the canonical (mirrors issues.duplicateOfId, dual-written),
// `related` = symmetric, normalized so issue_id < related_issue_id. Clients
// render the inverse label when they sit on the related side.
export const issueRelationTypeValues = [
  `blocks`,
  `parent`,
  `duplicate`,
  `related`,
] as const

// Who created the row: `user` = an explicit pick (never auto-removed),
// `reference` = derived from a `#IDENT` token in the description or a
// comment (delta-removed once the token is gone from every text).
export const issueRelationSourceValues = [`user`, `reference`] as const


// Per-side display labels; byte-locked against contract.json
// forwardLabels/inverseLabels on every client.
export const ISSUE_RELATION_LABELS: Record<
  (typeof issueRelationTypeValues)[number],
  { forward: string; inverse: string }
> = {
  blocks: { forward: `blocks`, inverse: `blocked by` },
  parent: { forward: `parent of`, inverse: `sub-issue of` },
  duplicate: { forward: `duplicate of`, inverse: `duplicated by` },
  related: { forward: `related to`, inverse: `related to` },
}

export type IssueStatus = (typeof issueStatusValues)[number]
export type IssuePriority = (typeof issuePriorityValues)[number]
export type IssueSource = (typeof issueSourceValues)[number]
export type TeamRole = (typeof teamRoleValues)[number]
export type BoardIcon = (typeof boardIconValues)[number]
export type DeviceIcon = (typeof deviceIconValues)[number]
export type DeviceKind = (typeof deviceKindValues)[number]
export type CommentKind = (typeof commentKindValues)[number]
export type CommentSource = (typeof commentSourceValues)[number]
export type CommentAudience = (typeof commentAudienceValues)[number]
export type NotificationType = (typeof notificationTypeValues)[number]
export type PrState = (typeof prStateValues)[number]
export type SubscriberSource = (typeof subscriberSourceValues)[number]
export type IssueEventType = (typeof issueEventTypeValues)[number]
export type CodingSessionBlockedKind =
  (typeof codingSessionBlockedKindValues)[number]
export type CodingSessionBlockedWindow =
  (typeof codingSessionBlockedWindowValues)[number]

export const issueStatusSchema = z.enum(issueStatusValues)
export const issueStatusCategorySchema = z.enum(issueStatusCategoryValues)
export const issuePrioritySchema = z.enum(issuePriorityValues)
export const issueSourceSchema = z.enum(issueSourceValues)
export const teamRoleSchema = z.enum(teamRoleValues)
export const boardIconSchema = z.enum(boardIconValues)
// EXP-273: actions.icon draws from the SAME curated registry set as
// boards.icon — one picker component, one contract enum, one generated art set
// on every client. Aliased rather than duplicated so the two can never drift.
export const actionIconSchema = boardIconSchema
export const deviceIconSchema = z.enum(deviceIconValues)
export const commentKindSchema = z.enum(commentKindValues)
export const commentSourceSchema = z.enum(commentSourceValues)
export const commentAudienceSchema = z.enum(commentAudienceValues)
export const notificationTypeSchema = z.enum(notificationTypeValues)
export const prStateSchema = z.enum(prStateValues)
export const subscriberSourceSchema = z.enum(subscriberSourceValues)
export const issueEventTypeSchema = z.enum(issueEventTypeValues)
export const issueRelationTypeSchema = z.enum(issueRelationTypeValues)
export const issueRelationSourceSchema = z.enum(issueRelationSourceValues)
export type IssueRelationType = (typeof issueRelationTypeValues)[number]
export type IssueRelationSource = (typeof issueRelationSourceValues)[number]

// EXP-792: team MCP servers (server-only `mcp_servers` rows, never synced).
// `transport` = how the agent reaches the server; `auth` = how a MEMBER
// authenticates to it: `none`, an OAuth sign-in the server runs (hosted
// callback), or a typed `secret` (a header value for http, an env value for
// stdio). Either credential is held by the server per member, encrypted
// (`mcp_credentials`). Documented varchars mirrored in contract.json
// (`mcpTransport`, `mcpAuth`).
export const mcpTransportValues = [`http`, `stdio`] as const
export type McpTransport = (typeof mcpTransportValues)[number]
export const mcpAuthValues = [`none`, `oauth`, `secret`] as const
export type McpAuth = (typeof mcpAuthValues)[number]
export const mcpTransportSchema = z.enum(mcpTransportValues)
export const mcpAuthSchema = z.enum(mcpAuthValues)
/** Team MCP server names: ≤64 chars, unique per team. */
export const MAX_MCP_SERVER_NAME = 64
/** Header/env NAMES (never values) an MCP server row may declare. */
export const MAX_MCP_SERVER_NAMES = 16
/** A header or env-var NAME — the only shape a server ROW accepts (values live in `mcp_credentials`). */
export const mcpVariableNameSchema = z
  .string()
  .min(1)
  .max(64)
  .regex(/^[A-Za-z_][A-Za-z0-9_-]*$/, `must be a header or variable name`)

/** Env names a stdio MCP server row may NOT declare: the launcher's own
 * process environment (a member's secret must never become `PATH`,
 * `NODE_OPTIONS`, the agent's config dir or base URL, Exponential's own
 * token vars, git's). Exact names + prefixes, case-insensitive. */
export const RESERVED_MCP_ENV_NAMES = [`PATH`, `HOME`, `SHELL`, `USER`, `TMPDIR`, `PWD`] as const
export const RESERVED_MCP_ENV_PREFIXES = [
  `LD_`,
  `DYLD_`,
  `NODE_`,
  `ANTHROPIC_`,
  `CLAUDE_`,
  `CODEX_`,
  `OPENAI_`,
  `EXP_`,
  `GIT_`,
  `BUN_`,
] as const
export function isReservedMcpEnvName(name: string): boolean {
  const upper = name.toUpperCase()
  return (
    (RESERVED_MCP_ENV_NAMES as readonly string[]).includes(upper) ||
    RESERVED_MCP_ENV_PREFIXES.some((prefix) => upper.startsWith(prefix))
  )
}
/** A stdio server's env-var NAME: a variable name that is not reserved. */
export const mcpEnvNameSchema = mcpVariableNameSchema.refine(
  (name) => !isReservedMcpEnvName(name),
  { error: (issue) => `${String(issue.input)} is reserved and cannot be set by an MCP server` }
)

/**
 * EXP-825: the free text a start carries beside its subject — the chat
 * prompt, or additional instructions for an issue/batch/action run — in the
 * steer-image-message shape (prose, then up to SESSIONS_SEND_MAX_ATTACHMENTS
 * trailing `![image](/api/attachments/<id>)` embed lines). The cap covers
 * the WHOLE string. Parity-locked with contract.json `startPrompt`.
 */
export const MAX_START_PROMPT = 16384
export const startPromptSchema = z
  .string()
  .max(MAX_START_PROMPT)
  .refine((value) => !value.includes(`\u0000`), `contains NUL bytes`)

// ── Agent triggers (NEW-2: on the `agents` definition rows) ───────────────
// A trigger is only its WHEN plus `id` + `enabled`: the agent itself is the
// runner (its device, account, model). The SERVER evaluates them
// (`lib/agents/triggers.ts`, every watchdog tick) and posts the firing into
// the agent OWNER's conversation session; a missed tick is caught up on the
// next one (never lost with a turn, #FEED-124). Two kinds:
//   schedule: a 5-field cron with minutes (`m h dom mon dow`, #N-2) in an
//             IANA `tz` (default UTC);
//   event:    the NAME of an `events` row (free text; the server builtins
//             are `builtinEventNames`).
// #EXP-1829 (ONE trigger system): an APP's agent also takes
//   record:   a write of the app's own records (`record` = its kind, `op`);
//   webhook:  a signed delivery to `/api/apps/hooks/<appId>/<name>`;
// (`agentAppTriggerKindValues`, only on an agent an app owns). What a firing
// DOES: by default it WAKES the agent (the `trigger_fired` card; `prompt`,
// when set, is the card's text with the trigger's `${record.…}`,
// `${event.…}`, `${firedAt}` filled); with `run` (an app's agent only: an
// @exp/emcp `exposes` run) it runs that ONE binding on the server instead,
// no session, as the agent's owner (@exp/emcp automations.json). An update
// that leaves `prompt`/`run` out of a kept trigger (same id) keeps the
// stored value; `null` clears it, and a stored trigger of a kind the writer
// does not show (`agents.update` `triggerKinds`, absent = schedule + event)
// is kept when the list leaves it out (an older client never erases them).
// Writes are STRICT (agentTriggerSchema); readers stay tolerant (an unknown
// trigger never fires).

export const agentTriggerKindValues = [`schedule`, `event`, `record`, `webhook`] as const
/** #EXP-1829: the kinds only an app's agent may hold. */
export const agentAppTriggerKindValues = [`record`, `webhook`] as const
export type AgentTriggerKind = (typeof agentTriggerKindValues)[number]

/** The server-emitted event names (contract `events.builtinNames`). */
export const builtinEventNames = [
  `issue.created`,
  `issue.updated`,
  `issue.status_changed`,
  `issue.assigned`,
  `issue.deleted`,
  `issue.restored`,
  `issue.purged`,
  `comment.created`,
  `comment.updated`,
  `comment.deleted`,
  `label.added`,
  `label.removed`,
  `pr.opened`,
  `pr.merged`,
  `session.ended`,
] as const
export type BuiltinEventName = (typeof builtinEventNames)[number]

/** Who emitted an `events` row (contract `events.emitterValues`). */
export const eventEmitterValues = [`session`, `user`, `server`] as const
export type EventEmitter = (typeof eventEmitterValues)[number]

export const EVENT_NAME_MAX = 128
export const EVENT_PAYLOAD_MAX_BYTES = 16384
/** A free-text event name: `issue.created`, `ui-changed`, `deploy:prod`. */
export const eventNameSchema = z
  .string()
  .trim()
  .min(1)
  .max(EVENT_NAME_MAX)
  .regex(/^[A-Za-z0-9][A-Za-z0-9._:/-]*$/, `letters, digits, . _ : / -`)
export const eventPayloadSchema = z
  .record(z.string(), z.unknown())
  .refine((value) => JSON.stringify(value).length <= EVENT_PAYLOAD_MAX_BYTES, {
    message: `payload over ${EVENT_PAYLOAD_MAX_BYTES} bytes`,
  })

export const CRON_MAX = 64
/** One 5-field cron expression (minute hour day-of-month month day-of-week):
 *  `*`, lists, ranges and steps per field; parsed by `cron.ts`. */
export const cronSchema = z
  .string()
  .trim()
  .min(9)
  .max(CRON_MAX)
  .regex(/^(\S+\s+){4}\S+$/, `five fields: minute hour day month weekday`)

export const TZ_MAX = 64
export const timeZoneSchema = z
  .string()
  .trim()
  .min(1)
  .max(TZ_MAX)
  .refine(
    (value) => {
      try {
        new Intl.DateTimeFormat(`en-US`, { timeZone: value })
        return true
      } catch {
        return false
      }
    },
    { message: `not an IANA time zone` }
  )

export interface ScheduleTriggerWhen {
  kind: `schedule`
  cron: string
  /** IANA zone the cron reads in; absent = UTC. */
  tz?: string
  /** #EXP-1846: this schedule is the agent's Check in (agent-settings.json
   *  `checkIn`; the cron is that preset's). */
  preset?: AgentCheckInPreset
}

/** agent-settings.json `assistant.schedules` ids minus `off`. */
export const AGENT_CHECK_IN_PRESETS = [`15m`, `30m`, `1h`, `daily`] as const
export type AgentCheckInPreset = (typeof AGENT_CHECK_IN_PRESETS)[number]

export interface EventTriggerWhen {
  kind: `event`
  /** The events row name this listens to (a builtin or a custom one). */
  name: string
}

/** #EXP-1829: a write of the app's own records (an app's agent only). */
export interface RecordTriggerWhen {
  kind: `record`
  /** The record kind the app's manifest declares. */
  record: string
  op: `create` | `update` | `delete`
}

/** #EXP-1829: a signed delivery to the app's hook `name` (an app's agent only). */
export interface WebhookTriggerWhen {
  kind: `webhook`
  name: string
}

export type TriggerWhen = ScheduleTriggerWhen | EventTriggerWhen | RecordTriggerWhen | WebhookTriggerWhen

export const MAX_AGENT_TRIGGERS = 16
export const AGENT_TRIGGER_PROMPT_MAX = 4000

/** #EXP-1829: what a firing does beside its when-part: `prompt` = the wake
 *  card's text; `run` = one app binding instead of a wake. */
export interface AgentTriggerDo {
  prompt?: string
  run?: Record<string, unknown>
}

export type AgentTrigger = { id: string; enabled: boolean } & AgentTriggerDo & TriggerWhen

const triggerDoShape = {
  id: z.string().uuid().optional(),
  enabled: z.boolean().default(true),
  // #EXP-1829: absent on a kept trigger = keep the stored value, null = clear.
  prompt: z.string().trim().min(1).max(AGENT_TRIGGER_PROMPT_MAX).nullable().optional(),
  run: z.record(z.string(), z.unknown()).nullable().optional(),
}
const hookNameSchema = z.string().regex(/^[a-z][a-z0-9_]*$/, `lowercase letters, digits, _`).max(40)

export const agentTriggerSchema = z.discriminatedUnion(`kind`, [
  z.strictObject({
    ...triggerDoShape,
    kind: z.literal(`schedule`),
    cron: cronSchema,
    tz: timeZoneSchema.optional(),
    preset: z.enum(AGENT_CHECK_IN_PRESETS).optional(),
  }),
  z.strictObject({
    ...triggerDoShape,
    kind: z.literal(`event`),
    name: eventNameSchema,
  }),
  z.strictObject({
    ...triggerDoShape,
    kind: z.literal(`record`),
    record: z.string().min(1).max(64),
    op: z.enum([`create`, `update`, `delete`]),
  }),
  z.strictObject({
    ...triggerDoShape,
    kind: z.literal(`webhook`),
    name: hookNameSchema,
  }),
])
export const agentTriggersSchema = z.array(agentTriggerSchema).max(MAX_AGENT_TRIGGERS)

/** The when-part of a stored trigger (no id, no enabled, no prompt/run). */
export function triggerWhenPart(trigger: AgentTrigger): TriggerWhen {
  if (trigger.kind === `schedule`) {
    return {
      kind: `schedule`,
      cron: trigger.cron,
      ...(trigger.tz ? { tz: trigger.tz } : {}),
      ...(trigger.preset ? { preset: trigger.preset } : {}),
    }
  }
  if (trigger.kind === `record`) return { kind: `record`, record: trigger.record, op: trigger.op }
  if (trigger.kind === `webhook`) return { kind: `webhook`, name: trigger.name }
  return { kind: `event`, name: trigger.name }
}

/** #EXP-1847 (agent-settings.json `voice`): an agent's own voice. Every key
 *  optional: absent = the member's voice settings (`agentVoiceOf`). */
export interface AgentVoice {
  /** etalk voice.json `languages` value. */
  language?: `en` | `de`
  /** The reference clip's `attachments` row and its file name. */
  clipId?: string
  clipName?: string
  /** What the clip says. */
  transcript?: string
  /** Empty = `Hey {agent}`. */
  wakePhrase?: string
}

/** NEW-2: the server's per-trigger bookkeeping on `agents.trigger_state`
 *  (SERVER-ONLY): `checkedAt` = the last tick that evaluated the schedule,
 *  `firedAt` = its last firing, `paused` (#EXP-1829) = why a run trigger
 *  does not run. */
export type AgentTriggerState = Record<
  string,
  {
    checkedAt?: string
    firedAt?: string
    /** #EXP-1829: a `run` trigger whose owner cannot run it (automations.json
     *  `sponsorStates`), since `pausedAt`; the app's owners are told once. */
    paused?: string | null
    pausedAt?: string | null
    /** #FEED-365 (agent-settings.json `triggerFailures`): the last failure's
     *  reason, how many identical ones in a row, and when. */
    failReason?: string | null
    failCount?: number | null
    failedAt?: string | null
  }
>

/** #EXP-1730 (one-tree model): an agent's runner defaults, the picks every
 *  run of it starts with. #EXP-2715 (phase B): the only copy; the legacy
 *  `agents.device_id`/`cli`/`account`/`model` columns are gone (the API
 *  still accepts and answers them, `lib/agents/runner.ts`). */
export interface AgentDefaults {
  deviceId: string | null
  cli: string | null
  account: string | null
  model: string | null
}

export const dateOnlySchema = z.string().regex(/^\d{4}-\d{2}-\d{2}$/)

// EXP-630: story points — a non-negative integer (issues.estimate). The
// TEAM picks the scale (`teams.estimation_type`, contract `issueEstimation`,
// default `none` = estimates off): the value stays a point number whatever
// the scale, so switching scales never rewrites issues; t-shirt sizes are
// the fibonacci points worn as XS…XL (Linear's mapping).
export const ISSUE_ESTIMATE_MAX = 1000
export const issueEstimateSchema = z.number().int().min(0).max(ISSUE_ESTIMATE_MAX)

export const issueEstimationValues = [`none`, `exponential`, `fibonacci`, `linear`, `tshirt`] as const
export type IssueEstimation = (typeof issueEstimationValues)[number]
export const issueEstimationSchema = z.enum(issueEstimationValues)

export const ISSUE_ESTIMATION_SCALES: Record<Exclude<IssueEstimation, `none`>, readonly number[]> = {
  exponential: [1, 2, 4, 8, 16],
  fibonacci: [1, 2, 3, 5, 8],
  linear: [1, 2, 3, 4, 5],
  tshirt: [1, 2, 3, 5, 8],
}
export const ISSUE_ESTIMATE_TSHIRT_LABELS = [`XS`, `S`, `M`, `L`, `XL`] as const

// EXP-707: the ONE #rrggbb write schema (labels, statuses, boards, widget
// theme) and the accent every color column defaults to (schema.ts varchar
// defaults hand-mirror it — migrations, not imports).
export const hexColorSchema = z
  .string()
  .regex(/^#[0-9a-fA-F]{6}$/, `Expected #rrggbb`)

export const DEFAULT_ACCENT_COLOR = `#6366f1`

// EXP-707: the ONE uuid shape test (7 copies unified). Zod schemas stay
// per-surface (z.string().uuid() vs the MCP budget refine) but the regex is
// shared.
export const UUID_RE =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

// Issue descriptions and comment bodies are plain GFM markdown strings (stored
// in `text` columns). The legacy jsonb `{ text }` envelope was unwrapped; the
// helpers below stay tolerant of any old `{ text }` rows still in flight.

// REV-30: descriptions ride the issues Electric shape to every member's
// clients and feed the idx_issues_fts tsvector expression, which Postgres
// hard-caps at ~1MB — an uncapped multi-MB paste bricks writes and bloats
// every fresh snapshot. 64KB matches a prompt body, far below either limit.
export const MAX_ISSUE_DESCRIPTION = 64 * 1024

export const issueDescriptionSchema = z.string().max(MAX_ISSUE_DESCRIPTION)

export type IssueDescription = z.infer<typeof issueDescriptionSchema>

// EXP-554: comments may be attachment-only, so the body alone can be empty —
// the "body or attachments" rule lives in the comments router where both are
// visible. Attachments link via attachments.comment_id, never inline markdown.
export const commentBodyWithAttachmentsSchema = z.string().max(10_000)

export const MAX_COMMENT_ATTACHMENTS = 10

export function getCommentBodyText(body: unknown): string {
  if (typeof body === `string`) return body
  if (body && typeof body === `object` && `text` in body) {
    const t = (body as { text?: unknown }).text
    return typeof t === `string` ? t : ``
  }
  return ``
}

export const issueStatusOrder: IssueStatus[] = [
  `backlog`,
  `in_progress`,
  `in_review`,
  `done`,
  `cancelled`,
  `duplicate`,
]

export function getIssueDescriptionText(description: unknown): string {
  if (typeof description === `string`) return description
  if (description && typeof description === `object` && `text` in description) {
    const t = (description as { text?: unknown }).text
    return typeof t === `string` ? t : ``
  }
  return ``
}

export function normalizeIssueDescriptionText(text: string) {
  return text.trim()
}

export function toIssueDescription(text: string): string | null {
  const trimmed = normalizeIssueDescriptionText(text)
  return trimmed ? trimmed : null
}

export { formatDateForMutation } from "./date"

/** EXP-1029: a device's agent defaults as ONE flattened view — the shape the
 *  settings UI edits (EXP-1020). `model` is the last used agent's launch
 *  default, stored in `DeviceLaunchDefaults.agents[agent]`. */
export interface DeviceAgentDefaults {
  model: string
}

/** Contract `deviceAgentDefaults`, hand-mirrored (drift-tested): what a
 *  device that never set anything is read as — the desktop's own fresh-
 *  install defaults (`coding::settings`, wired to the SAME contract
 *  constants). Every model is explicit: no blank = "CLI default". */
export const DEVICE_AGENT_DEFAULTS: DeviceAgentDefaults = {
  model: `opus`,
}

// ── EXP-1291: ONE session tree ──────────────────────────────────────────
// A chat IS a root session (`sessions.kind = thread`, `parent_id` NULL); a
// team agent is a root of kind `agent` (never ends: it idles and wakes on a
// message or a trigger). Children are sub-sessions on any device (kind
// `thread`). Every start, message, follow-up, action run, trigger firing and
// agent spawn is ONE call: `sessions.send` (sessionsSendInputSchema below).
// The database is the bus: a new session is a `queued` row naming its device,
// a message a `messages` row; the device picks both up off its shapes.

export const sessionKindValues = [`thread`, `agent`] as const
export type SessionKind = (typeof sessionKindValues)[number]
export const sessionKindSchema = z.enum(sessionKindValues)

/** queued → running ⇄ idle → ended. A message to an idle session resumes the
 *  SAME row; agents never reach `ended`. */
export const sessionStatusValues = [`queued`, `running`, `idle`, `ended`] as const
export type SessionStatus = (typeof sessionStatusValues)[number]
export const sessionStatusSchema = z.enum(sessionStatusValues)

/** Who linked an issue to a chat (session_issues.source). */
export const sessionIssueSourceValues = [`user`, `agent`] as const
export type SessionIssueSource = (typeof sessionIssueSourceValues)[number]
export const sessionIssueSourceSchema = z.enum(sessionIssueSourceValues)

/** messages.author_kind: a person, the session's agent (its turn's final
 *  reply or a card), or the server (event cards). */
export const messageAuthorKindValues = [`user`, `agent`, `system`] as const
export type MessageAuthorKind = (typeof messageAuthorKindValues)[number]
export const messageAuthorKindSchema = z.enum(messageAuthorKindValues)

/** NEW-3: conversations.kind — a person's DM (step 2), a channel (step 2),
 *  or a session's own conversation (every session has exactly one; an
 *  agent DM IS that agent's conversation session for the member). */
export const conversationKindValues = [`dm`, `channel`, `session`] as const
export type ConversationKind = (typeof conversationKindValues)[number]
export const conversationKindSchema = z.enum(conversationKindValues)

/** S-3: agents.role (contract `agentRole`): a member's ONE Assistant
 *  (#EXP-1989: one per owner), or a team agent. */
// #EXP-1717: `coordinator` = the team agent its owners made the team's coordinator.
export const agentRoleValues = [`assistant`, `agent`, `coordinator`] as const
export type AgentRole = (typeof agentRoleValues)[number]
export const agentRoleSchema = z.enum(agentRoleValues)

/** Team-shared agent memory (part of #EXP-2584; contract `agentMemoryType`,
 *  fixtures/agent-memory.json): Claude's memory kinds. `user` = always the
 *  member's private row; the rest are shared with the team. */
export const agentMemoryTypeValues = [`user`, `feedback`, `project`, `reference`] as const
export type AgentMemoryType = (typeof agentMemoryTypeValues)[number]
export const agentMemoryTypeSchema = z.enum(agentMemoryTypeValues)

export const messageCardKindValues = [
  `question`,
  `plan`,
  `subagent`,
  `session`,
  `picture`,
  `event`,
  `thread_started`,
  `report`,
  `suggestions`,
  `replies`,
  `ask`,
  // Chat 58cb32df (chats.json): an agent's inline Exponential UI preview.
  `surface`,
  // #EXP-2067 (chat-express.json): a person's press on a genUI surface.
  `action`,
] as const
export type MessageCardKind = (typeof messageCardKindValues)[number]

export const messageEventKindValues = [
  `issue_linked`,
  `issue_filed`,
  `issue_unlinked`,
  `pr_opened`,
  `pr_merged`,
  `pr_closed`,
  `session_ended`,
  // NEW-1: the bus's lines in a parent (and watchers) about a child.
  `session_claimed`,
  `session_blocked`,
  `session_unclaimed`,
  `session_stuck`,
  `device_offline`,
  // NEW-2: a trigger of the agent fired into its conversation (a schedule's
  // tick or an `events` row); the body is the firing text the agent reads.
  `trigger_fired`,
  // EXP-1374: a child's run stopped mid-turn (runner restart); it resumes.
  `session_interrupted`,
  // EXP-1391: a merge GitHub refused, posted into the
  // PR's root session as pending input (it wakes the root).
  `pr_merge_refused`,
  // EXP-1610: a PR's CI left pending (or a check sat queued too long),
  // posted into the PR's session as pending input (it wakes it).
  `pr_checks`,
  // EXP-1709 (merge-train.json `texts`/`routing`): the merge train's ONE
  // waking line about a PR (card `mergeOutcome` = merged | conflict |
  // failing | held), posted to its opener while live, else the root, and
  // the batch line into the starter's Assistant.
  `pr_merge`,
  // #NEW-49 (eagent wakeups.json WATCH EVENTS): an event a session watched
  // fired (a PR's CI or close, an issue's move, a time): pending input into
  // the watcher, the body says what fired.
  `watch_fired`,
] as const
export type MessageEventKind = (typeof messageEventKindValues)[number]

/** EXP-1322: one option of a question card = its label (`options` is
 *  always `string[]`). An answer names the option by its label. The
 *  description of option i rides the parallel `optionDescriptions` sidecar
 *  (`questionCardOptionDescriptionsSchema`). */
export type QuestionCardOption = string

export const questionCardOptionSchema = z.string().max(500)

/** Cap on a question card's options (and so on its sidecar). */
export const QUESTION_CARD_OPTIONS_MAX = 50

/** EXP-1322 sidecar: `messages.card.optionDescriptions`, parallel to
 *  `options` (same length); null or "" = that option has no description.
 *  Omitted entirely when no option has a description. Readers resolve option
 *  i as `{label: options[i], description: optionDescriptions?.[i] || null}`. */
export type QuestionCardOptionDescriptions = (string | null)[]

export const questionCardOptionDescriptionsSchema = z
  .array(z.string().max(2000).nullable())
  .max(QUESTION_CARD_OPTIONS_MAX)

/** The question card as a device posts it (`sessions.reply`) and as it is
 *  read back: `options` = labels, `optionDescriptions` = the sidecar (must be
 *  parallel to `options` when present). Passthrough like `messageCardSchema`
 *  (`questionId` rides along). */
// ── EXP-1280 custom plan mode: the rich plan / question card ─────────────────
// Hand-mirrors contract.json `planCard` (parity-locked by the web
// domain-contract test); the behaviour = fixtures/plan-card.json.
export const PLAN_CARD_QUESTIONS_MAX = 10
/** #EXP-2294: a paged plan's pages (plan-card.json `pages`). */
export const PLAN_CARD_PAGES_MAX = 20
export const PLAN_CARD_OPTIONS_MAX = 12
export const PLAN_CARD_PICTURES_MAX = 10
export const PLAN_CARD_PROMPT_MAX = 500
export const PLAN_CARD_LABEL_MAX = 500
export const PLAN_CARD_DESCRIPTION_MAX = 2000
export const PLAN_CARD_LABEL_KEY_MAX = 64
export const PLAN_CARD_SURFACE_MAX_BYTES = 65536
export const PLAN_CARD_SURFACE_MAX_COMPONENTS = 200
export const PLAN_CARD_UPLOAD_SCHEME = `upload:`

/** A picture label: the key of the upload namespace (`pictures[].label`,
 *  an option's `picture`, `optionPictures[i]`, `![alt](upload:<label>)`). */
export const pictureLabelSchema = z
  .string()
  .min(1)
  .max(PLAN_CARD_LABEL_KEY_MAX)
  .regex(/^[A-Za-z0-9][A-Za-z0-9._-]*$/, `a picture label is letters, digits, '.', '_' or '-', no spaces (web-chats, not 'web chats')`)

/** `pictures[]`: the upload namespace; null = not uploaded yet. */
export const planCardPictureSchema = z.object({
  label: pictureLabelSchema,
  attachmentId: z.string().nullable(),
  width: z.number().int().nullable(),
  height: z.number().int().nullable(),
  caption: z.string().max(PLAN_CARD_DESCRIPTION_MAX).nullish(),
})
export type PlanCardPicture = z.infer<typeof planCardPictureSchema>

export const planCardOptionSchema = z.object({
  label: z.string().trim().min(1).max(PLAN_CARD_LABEL_MAX),
  description: z.string().max(PLAN_CARD_DESCRIPTION_MAX).nullish(),
  /** The picture's LABEL in `pictures`. */
  picture: pictureLabelSchema.nullish(),
})
export type PlanCardOption = z.infer<typeof planCardOptionSchema>

export const planCardQuestionSchema = z.object({
  id: z.string().trim().min(1).max(PLAN_CARD_LABEL_KEY_MAX),
  prompt: z.string().trim().min(1).max(PLAN_CARD_PROMPT_MAX),
  multi: z.boolean().nullish(),
  /** Free text allowed (default true). */
  custom: z.boolean().nullish(),
  options: z.array(planCardOptionSchema).max(PLAN_CARD_OPTIONS_MAX),
})
export type PlanCardQuestion = z.infer<typeof planCardQuestionSchema>

/** An Exponential UI core surface the agent authored (validated against
 *  the catalog server-side; `root` = a NestedNode). */
export const cardSurfaceSchema = z.object({
  /** Round 9 §13: `"1.0"`; absent = a stored 0.9 card (sealed: display only). */
  version: z.string().optional(),
  root: z.record(z.string(), z.unknown()),
  data: z.record(z.string(), z.unknown()).nullish(),
})
export type CardSurface = z.infer<typeof cardSurfaceSchema>

/** #EXP-2294 (plan-card.json `pages`): one page of a paged plan as stored
 *  (every field spelled out; `pictures` = labels in the card's `pictures`). */
export const planPageSchema = z.object({
  title: z.string().nullable(),
  text: z.string().nullable(),
  pictures: z.array(pictureLabelSchema).max(PLAN_CARD_PICTURES_MAX),
  /** #EXP-2374: the page's own genUI view, only when set. */
  surface: cardSurfaceSchema.optional(),
  question: planCardQuestionSchema.nullable(),
})
export type PlanPage = z.infer<typeof planPageSchema>

/** The answers of a plan card: question id → the picked labels (or the
 *  free text) in pick order. */
export const planCardAnswersSchema = z.record(
  z.string().max(PLAN_CARD_LABEL_KEY_MAX),
  z.array(z.string().max(PLAN_CARD_LABEL_MAX)).max(PLAN_CARD_OPTIONS_MAX)
)

/** The `plan` card as the tool posts it and as it is read back. Passthrough
 *  like `messageCardSchema`. #EXP-2296: pages only (plan-card.json `pages`). */
export const planCardSchema = z
  .object({
    kind: z.literal(`plan`),
    title: z.string().nullish(),
    pages: z.array(planPageSchema).max(PLAN_CARD_PAGES_MAX),
    pictures: z.array(planCardPictureSchema).max(PLAN_CARD_PICTURES_MAX).nullish(),
    surface: cardSurfaceSchema.nullish(),
    // FEED-140: `superseded` = the agent replaced the waiting plan with a
    // newer `plan` call (server-written, never a person's pick).
    decision: z.enum([`approved`, `rejected`, `superseded`, `dismissed`]).nullish(),
    fresh: z.boolean().nullish(),
    feedback: z.string().nullish(),
    answers: planCardAnswersSchema.nullish(),
    surfaceData: z.record(z.string(), z.unknown()).nullish(),
  })
  .passthrough()
  .refine(
    (card) => {
      const ids = card.pages.flatMap((page) => (page.question ? [page.question.id] : []))
      return new Set(ids).size === ids.length
    },
    { message: `question ids must be unique`, path: [`pages`] }
  )
  .refine((card) => new Set((card.pictures ?? []).map((p) => p.label)).size === (card.pictures ?? []).length, {
    message: `picture labels must be unique`,
    path: [`pictures`],
  })

/** EXP-1280 sidecar: picture LABELS parallel to `options` (null = none). */
export const questionCardOptionPicturesSchema = z
  .array(pictureLabelSchema.nullable())
  .max(QUESTION_CARD_OPTIONS_MAX)

/** #NEW-146 (fixtures/elicitation-card.json): the question card of a
 *  THIRD-PARTY MCP server's elicitation: who asks (the configured server
 *  name), form or url, the required field names, the url to open. */
export const elicitationCardSidecarSchema = z.object({
  server: z.string().min(1).max(200),
  mode: z.enum([`form`, `url`]),
  required: z.array(z.string().max(200)).max(100),
  url: z.string().max(8192).nullable(),
})
export type ElicitationCardSidecar = z.infer<typeof elicitationCardSidecarSchema>

export const questionCardSchema = z
  .object({
    kind: z.literal(`question`),
    question: z.string(),
    // #EXP-2294: GFM above the question + its picture labels.
    text: z.string().nullish(),
    textPictures: z.array(pictureLabelSchema).max(PLAN_CARD_PICTURES_MAX).nullish(),
    options: z.array(questionCardOptionSchema).max(QUESTION_CARD_OPTIONS_MAX).optional(),
    optionDescriptions: questionCardOptionDescriptionsSchema.nullish(),
    // EXP-1280: the rich question (exponential_sessions_ask).
    optionPictures: questionCardOptionPicturesSchema.nullish(),
    pictures: z.array(planCardPictureSchema).max(PLAN_CARD_PICTURES_MAX).nullish(),
    multi: z.boolean().nullish(),
    custom: z.boolean().nullish(),
    surface: cardSurfaceSchema.nullish(),
    answer: z.string().nullish(),
    answers: z.array(z.string().max(PLAN_CARD_LABEL_MAX)).max(QUESTION_CARD_OPTIONS_MAX).nullish(),
    surfaceData: z.record(z.string(), z.unknown()).nullish(),
    // #NEW-146: a third-party MCP server's elicitation (elicitation-card.json).
    elicitation: elicitationCardSidecarSchema.nullish(),
  })
  .passthrough()
  .refine(
    (card) =>
      card.optionDescriptions == null ||
      card.options === undefined ||
      card.optionDescriptions.length === card.options.length,
    { message: `optionDescriptions must be parallel to options`, path: [`optionDescriptions`] },
  )
  .refine(
    (card) =>
      card.optionPictures == null || card.options === undefined || card.optionPictures.length === card.options.length,
    { message: `optionPictures must be parallel to options`, path: [`optionPictures`] },
  )

/** #EXP-2324: one file an answer carries (plan-card.json ANSWER
 *  ATTACHMENTS): `image` = an inline image type. */
export const answerAttachmentRefSchema = z.object({ id: z.string(), name: z.string(), image: z.boolean() })
export type AnswerAttachmentRef = z.infer<typeof answerAttachmentRefSchema>

/** #EXP-2740 (annotation.json): an answer's annotated picture: the
 *  flattened PNG (`attachmentId`, one of the answer's `attachmentIds`), its
 *  source picture and the normalised marks. The behaviour checks
 *  (`annotationIssue`) run server-side on top of this shape. */
const annotationPoint = z.tuple([z.number(), z.number()])
const annotationColor = z.string().max(16)
export const ANNOTATION_MAX = 4
export const answerAnnotationSchema = z.object({
  attachmentId: z.string().uuid(),
  source: z.object({ attachmentId: z.string().max(64), label: z.string().max(PLAN_CARD_LABEL_MAX).nullable() }),
  width: z.number().int().positive().max(100000),
  height: z.number().int().positive().max(100000),
  marks: z
    .array(
      z.discriminatedUnion(`kind`, [
        z.object({ kind: z.literal(`pen`), color: annotationColor, points: z.array(annotationPoint).min(1).max(256) }),
        z.object({ kind: z.literal(`arrow`), color: annotationColor, from: annotationPoint, to: annotationPoint }),
        z.object({ kind: z.literal(`box`), color: annotationColor, from: annotationPoint, to: annotationPoint }),
        z.object({
          kind: z.literal(`note`),
          color: annotationColor,
          n: z.number().int().positive().max(1000),
          at: annotationPoint,
          text: z.string().max(500),
        }),
      ])
    )
    .min(1)
    .max(64),
})
export type AnswerAnnotation = z.infer<typeof answerAnnotationSchema>

/** messages.card: what a non-text conversation row shows. `session` = ONE
 *  child session's card (the Work card header row, EXP-1240; opens that
 *  session), `thread_started` = an agent channel's "started ▸ Chat" card,
 *  `question`/`plan` answer IN the card (`answer` + messages.answered_at),
 *  `picture` = a Guide picture the session showed while it worked. */
export type MessageCard =
  | {
      kind: `question`
      /** #EXP-2119: the person who answered (server-written, clear). */
      answeredBy?: string | null
      question: string
      /** #EXP-2294: GFM above the question + its picture labels (in `pictures`). */
      text?: string | null
      textPictures?: string[] | null
      options?: QuestionCardOption[]
      /** EXP-1322 sidecar, parallel to `options`; absent when no option has a description. */
      optionDescriptions?: QuestionCardOptionDescriptions | null
      /** EXP-1280 sidecar: picture LABELS (in `pictures`) parallel to `options`. */
      optionPictures?: (string | null)[] | null
      pictures?: PlanCardPicture[] | null
      /** EXP-1280: several picks allowed; free text allowed (default true). */
      multi?: boolean | null
      custom?: boolean | null
      surface?: CardSurface | null
      /** results-tab.json: false keeps the card out of the PR pictures. */
      result?: boolean | null
      /** The flag on a card written before `result`. */
      story?: boolean | null
      /** The picks joined by ", " (compat), or the free text. */
      answer?: string | null
      answers?: string[] | null
      surfaceData?: Record<string, unknown> | null
      /** #EXP-2331 (plan-card.json `designSystem`): the design system
       *  version its surfaces paint with, stamped when posted. */
      designSystem?: { id: string; name: string | null; version: number } | null
      /** #EXP-1561: a person dismissed it (fixtures/waiting-cards.json). */
      dismissed?: boolean | null
      /** #NEW-146: a third-party MCP server's elicitation (elicitation-card.json). */
      elicitation?: ElicitationCardSidecar | null
      /** #EXP-2324: the answer's pictures and files (server-stamped). */
      answerAttachments?: AnswerAttachmentRef[] | null
      /** #EXP-2740: the answer's annotated pictures (server-stamped). */
      answerAnnotations?: AnswerAnnotation[] | null
    }
  | {
      kind: `plan`
      /** #EXP-2119: the person who answered (server-written, clear). */
      answeredBy?: string | null
      /** #EXP-2294: the plan's title and pages (plan-card.json `pages`);
       *  #EXP-2296: pages only, the markdown `plan` + `questions` are gone
       *  (a sealed card from before keeps them INSIDE its ciphertext). */
      title?: string | null
      pages: PlanPage[]
      /** EXP-1280: the upload namespace, the inline surface. */
      pictures?: PlanCardPicture[] | null
      surface?: CardSurface | null
      /** results-tab.json: false keeps the card out of the PR pictures. */
      result?: boolean | null
      /** The flag on a card written before `result`. */
      story?: boolean | null
      /** FEED-140: `superseded` = replaced by a newer plan (server-written). */
      decision?: `approved` | `rejected` | `superseded` | `dismissed` | null
      /** An approval that starts the work in a fresh context (ask-dock.json `planOptions`). */
      fresh?: boolean | null
      feedback?: string | null
      /** EXP-1280: question id → picked labels; the surface's data model at answer time. */
      answers?: Record<string, string[]> | null
      surfaceData?: Record<string, unknown> | null
      /** #EXP-2331 (plan-card.json `designSystem`): the design system
       *  version its surfaces paint with, stamped when posted. */
      designSystem?: { id: string; name: string | null; version: number } | null
      /** #EXP-1561: a person dismissed it (decision `dismissed` too). */
      dismissed?: boolean | null
      /** #EXP-2324: the answer's pictures and files (server-stamped). */
      answerAttachments?: AnswerAttachmentRef[] | null
      /** #EXP-2740: the answer's annotated pictures (server-stamped). */
      answerAnnotations?: AnswerAnnotation[] | null
    }
  | { kind: `subagent`; title: string; status: string; summary?: string | null }
  | { kind: `session`; sessionId: string }
  | { kind: `picture`; attachmentId: string; width: number | null; height: number | null; caption?: string | null }
  | {
      kind: `event`
      event: MessageEventKind
      issueId?: string | null
      pullRequestId?: string | null
      /** EXP-1413 `pr_merge_refused` by the automerge: the refused head.
       *  EXP-1610 `pr_checks`: the head CI ran on. */
      headSha?: string | null
      /** EXP-1610 `pr_checks`: success | failure (CI left pending) or
       *  queued (a check sat queued too long). */
      checksState?: string | null
      /** EXP-1709 `pr_merge`: merged | conflict | failing | held;
       *  #EXP-2631: pictures (the train waits for a picture per platform). */
      mergeOutcome?: string | null
      /** #EXP-2631 `pr_merge` pictures: the UI platforms without one. */
      missingPictures?: string[] | null
      /** #NEW-49 `watch_fired`: the (first) watch that fired. */
      watchId?: string | null
      sessionId?: string | null
      /** NEW-2 `trigger_fired`: the agent, its trigger, the event row (an
       *  event trigger) and the event's name. */
      agentId?: string | null
      triggerId?: string | null
      eventId?: string | null
      name?: string | null
    }
  | { kind: `thread_started`; sessionId: string }
  /** A child's end (or a turn's relay when `final` is false) in its parent. */
  | {
      kind: `report`
      sessionId: string
      summary: string
      final?: boolean | null
      /** #EXP-1961: a call's summary (not final): the call's times. */
      call?: { startedAt: string; endedAt: string | null; durationMs: number } | null
    }
  /** NEW-1: a child's open question/plan card mirrored into its parent and
   *  watchers: `messageId` = THE card row on `sessionId` (one row, two
   *  views); answering either answers the child. */
  | {
      kind: `ask`
      sessionId: string
      messageId: string
      // EXP-1458: an escalated SEALED card, re-sealed by the device to
      // this conversation's tree (`{kind, sealed, ...clear}`); open it
      // with `openCard`. Absent = read the origin (or the neutral body).
      sealedCard?: Record<string, unknown>
    }
  | { kind: `suggestions`; items: SuggestionItem[] }
  | { kind: `replies`; items: ReplyItem[] }
  /** Chats (fixtures/chats.json `surfaceCard`): an agent's inline Exponential
   *  UI preview (`exponential_session_self {op: "show"}`); answers nothing. */
  | {
      kind: `surface`
      surface: CardSurface
      title?: string | null
      /** A result's screenshots (labels resolved by upload). */
      pictures?: PlanCardPicture[] | null
      /** results-tab.json: a result (absent = pictures make it one). */
      result?: boolean | null
      /** The flag on a card written before `result`. */
      story?: boolean | null
      /** #EXP-1432: a result's one line under its title. */
      description?: string | null
    }
  /** #EXP-2067 (chat-express.json ACTIONS): a person's press on an Express
   *  block's surface or an exponential_show surface; the body carries the
   *  press's text (a reply's), the device hands it to the agent as one
   *  `[action]` input. */
  | ActionMessageCard

/** #EXP-2067: THE `action` card (chat-express.json `actionCases`). */
export interface ActionMessageCard {
  kind: `action`
  name: string
  context: Record<string, unknown> | null
  surfaceId: string
  block: string | null
  messageId: string | null
}

export const ACTION_CARD_NAME_MAX = 64
export const ACTION_CARD_CONTEXT_MAX_BYTES = 4096

/** #EXP-2067: what `sessions.send` takes as a press (tRPC only): the card
 *  in clear, or (a keyed tree) its envelope `{kind: "action", sealed}`. */
export const actionCardInputSchema = z.union([
  z
    .object({
      kind: z.literal(`action`),
      name: z.string().min(1).refine((v) => [...v].length <= ACTION_CARD_NAME_MAX, `name is too long`),
      context: z
        .record(z.string(), z.unknown())
        .nullable()
        .refine((v) => v === null || new TextEncoder().encode(JSON.stringify(v)).length <= ACTION_CARD_CONTEXT_MAX_BYTES, `context is too large`),
      surfaceId: z.string().min(1).max(256),
      block: z.string().min(1).max(256).nullable(),
      messageId: z.string().uuid().nullable(),
    })
    .strict(),
  // The envelope keeps the contract's clear fields beside `sealed`
  // (`CARD_CLEAR_FIELDS`): of an action card's, that is `messageId` (a
  // synced row's or a show card's press; a live feed row has none).
  z
    .object({
      kind: z.literal(`action`),
      sealed: z.string().min(1).max(16384),
      messageId: z.string().uuid().nullable().optional(),
    })
    .strict(),
])
export type ActionCardInput = z.infer<typeof actionCardInputSchema>

/** EXP-1323: one item of a `suggestions` card (`sessions_suggest`). Start =
 *  a child (`sessionId` stamped), Do it here = a message to the posting
 *  session (`here` stamped), File as issue = `issueId` stamped. */
export interface SuggestionItem {
  id: string
  title: string
  text: string
  issueIds?: string[] | null
  sessionId?: string | null
  issueId?: string | null
  here?: boolean | null
  dismissed?: boolean | null
}

export const SUGGESTIONS_MAX = 10

export const suggestionInputSchema = z.object({
  title: z.string().trim().min(1).max(120),
  text: z.string().trim().min(1).max(4000),
  issueIds: z.array(z.string()).max(10).optional(),
})

/** EXP-1211: one quick reply of a `replies` card (`sessions_suggest`
 *  `replies`): a chip above the posting session's composer; a tap sends
 *  `text` as the next message and stamps `sent` (dismiss stamps them all). */
export interface ReplyItem {
  id: string
  text: string
  sent?: boolean | null
}

export const REPLIES_MAX = 6

export const replyInputSchema = z.string().trim().min(1).max(80)

// Tolerant read schema (a future card kind must not brick a collection):
// clients render unknown kinds as nothing. Stays passthrough: the EXP-1322
// `optionDescriptions` sidecar and `questionId` ride through unvalidated here
// (`questionCardSchema` validates a posted question card).
export const messageCardSchema = z
  .object({ kind: z.string().max(32) })
  .passthrough()

/** The Guide (ONE per chat, on the root): the PR body of every PR of the
 *  chat. Same entry shape and caps as the EXP-879/1154 results. */

// ── sessions.send (THE entrypoint) ──────────────────────────────────────────
export const SESSIONS_SEND_TEXT_MAX = 16384
/** #EXP-2900: THE one cap on a message's attachments (images and files
 *  together), the composers' ×4 too (contract `sessionsSend.maxAttachments`). */
export const SESSIONS_SEND_MAX_ATTACHMENTS = 25
/** #EXP-2324: an answer's files (plan-card.json `answerAttachmentsCaps`:
 *  four pictures + four files). */
export const ANSWER_ATTACHMENTS_MAX = 8
export const SESSIONS_SEND_MAX_ISSUES = 30
export const SESSION_BRIEF_MAX_BYTES = 65536
export const MESSAGE_BODY_MAX = 65536
/** EXP-1458: a sealed body (`exp-sealed:v1:<epoch>:<b64url>`) of a
 *  plaintext of at most `chars` UTF-16 units (≤ 3 UTF-8 bytes each, plus
 *  the 49-byte seal overhead, base64url, plus the prefix and epoch). */
export const sealedBodyMax = (chars: number) => 25 + Math.ceil(((chars * 3 + 49) * 4) / 3)
export const SEALED_BODY_PREFIX = `exp-sealed:`
/** A body's cap: `max` for plaintext, its sealed size for an envelope. */
export const bodyWithin = (max: number) => (value: string) =>
  value.length <= (value.startsWith(SEALED_BODY_PREFIX) ? sealedBodyMax(max) : max)
/** #EXP-2969 (sealed-file.json `message`): the envelope of a message or card
 *  WITH files, and what its file list may add to the length. */
export const SEALED_FILES_VERSION = `v2:`
export const SEALED_FILES_LIST_MAX = 131072
/** Its attachments: 25 files and a poster for each. */
export const SEALED_FILES_MAX_ATTACHMENTS = 50
export const isFilesBody = (value: string | null | undefined): boolean =>
  !!value?.startsWith(`${SEALED_BODY_PREFIX}${SEALED_FILES_VERSION}`)
/** `bodyWithin`, for the writers whose messages can carry files. */
const sendTextWithin = (max: number) => (value: string) =>
  isFilesBody(value) ? value.length <= sealedBodyMax(max) + SEALED_FILES_LIST_MAX : bodyWithin(max)(value)

/** `ANSWER_ATTACHMENTS_MAX`, but for an answer that is such an envelope. */
export function answerAttachmentCap(
  input: { attachmentIds?: string[]; sealedCard?: { sealed: string } },
  ctx: z.RefinementCtx
): void {
  const sealedFiles = !!input.sealedCard?.sealed.startsWith(SEALED_FILES_VERSION)
  const tooMany = attachmentCapIssue(input.attachmentIds, ANSWER_ATTACHMENTS_MAX, sealedFiles)
  if (tooMany) ctx.addIssue(tooMany)
}

/** The cap of a list of attachments: `max`, more for an envelope with files. */
export function attachmentCapIssue(ids: readonly string[] | undefined, max: number, sealedFiles: boolean) {
  if (!ids || sealedFiles || ids.length <= max) return null
  return {
    code: `too_big` as const,
    origin: `array`,
    maximum: max,
    inclusive: true,
    path: [`attachmentIds`],
    input: ids,
    message: `Too big: expected array to have <=${max} items`,
  }
}
/** EXP-1458: the people a (sealed) message mentions; the issues it names. */
export const SESSIONS_SEND_MAX_MENTIONS = 50
export const AGENT_NAME_MAX = 64
export const AGENT_INSTRUCTIONS_MAX_BYTES = 16384
/** Follow-up trees: depth below a root, sessions per tree. */
export const SESSION_TREE_MAX_DEPTH = 3
export const SESSION_TREE_MAX_SESSIONS = 10

/** NEW-2: an `agents` definition row's writable facets (`agents.create` /
 *  `agents.update`, owner-only). The runner = its device + login + CLI +
 *  model: the agent's conversation sessions run there. */
export const agentFacetsSchema = z.object({
  name: z.string().trim().min(1).max(AGENT_NAME_MAX),
  icon: boardIconSchema.nullable().optional(),
  color: hexColorSchema.nullable().optional(),
  instructions: z.string().max(AGENT_INSTRUCTIONS_MAX_BYTES).default(``),
  triggers: agentTriggersSchema.default([]),
  deviceId: z.string().min(1).max(128),
  cli: z.string().min(1).max(16).optional(),
  account: z.string().min(1).max(64).nullable().optional(),
  model: z.string().min(1).max(64).nullable().optional(),
  // #FEED-365 (agent-settings.json `repository`): a team agent's repository.
  repositoryId: z.string().uuid().nullable().optional(),
})
export type AgentFacetsInput = z.infer<typeof agentFacetsSchema>

const sendUuid = z.string().uuid()

/** NEW-1: the sessions one session may watch at once. */
export const SESSIONS_SEND_MAX_WAKE_ON = 20

/** #NEW-49 (eagent wakeups.json WATCH EVENTS): one parsed `wakeOn` entry. */
export type SessionWatchSpec =
  | { kind: `session`; id: string }
  | { kind: `pr`; ref: string; on: `checks` | `closed` }
  | { kind: `issue`; ref: string; status: string | null }
  | { kind: `at`; at: string }
  | { kind: `lane`; lane: `ios` | `android` | `heavy` | `light` }
  | { kind: `cancel`; id: string }

const WATCH_AT_OFFSET = /(?:[zZ]|[+-]\d{2}:?\d{2})$/

/** One `wakeOn` string: a session id (its every transition until it ends);
 *  `pr:<N | #N | owner/repo#N | id>` = the PR's CI settling, `…:closed` =
 *  its merge or close; `issue:<EXP-12 | id>[:<status>]` = the issue moving
 *  (to that status, anchor or name); `at:<ISO with offset>` = a time; each
 *  event fires ONCE. `-<id>` cancels a watch (its `watching` id or a watched
 *  session's id). null = not one of these. */
export function parseSessionWatchSpec(raw: string): SessionWatchSpec | null {
  const text = raw.trim()
  if (UUID_RE.test(text)) return { kind: `session`, id: text.toLowerCase() }
  if (text.startsWith(`-`)) {
    const id = text.slice(1).trim()
    return UUID_RE.test(id) ? { kind: `cancel`, id: id.toLowerCase() } : null
  }
  const colon = text.indexOf(`:`)
  if (colon < 0) return null
  const kind = text.slice(0, colon).trim().toLowerCase()
  const rest = text.slice(colon + 1).trim()
  if (!rest) return null
  if (kind === `pr`) {
    const m = /^(.+?)(?::(checks|closed))?$/i.exec(rest)!
    const ref = m[1]!.trim()
    if (!UUID_RE.test(ref) && !/^(?:[\w.-]+\/[\w.-]+)?#?\d+$/.test(ref)) return null
    return { kind: `pr`, ref, on: m[2]?.toLowerCase() === `closed` ? `closed` : `checks` }
  }
  if (kind === `issue`) {
    const split = rest.indexOf(`:`)
    const ref = (split < 0 ? rest : rest.slice(0, split)).trim()
    const status = split < 0 ? `` : rest.slice(split + 1).trim()
    if (!ref || ref.length > 64 || status.length > 32) return null
    return { kind: `issue`, ref, status: status || null }
  }
  if (kind === `at`) {
    if (!WATCH_AT_OFFSET.test(rest) || Number.isNaN(Date.parse(rest))) return null
    return { kind: `at`, at: new Date(rest).toISOString() }
  }
  // #EXP-2582 (eagent lanes.json): `lane:<class>` = this session's own job
  // was granted that device lane.
  if (kind === `lane`) {
    const lane = rest.toLowerCase()
    return lane === `ios` || lane === `android` || lane === `heavy` || lane === `light` ? { kind: `lane`, lane } : null
  }
  return null
}

export const sessionWatchSpecSchema = z
  .string()
  .trim()
  .min(1)
  .max(200)
  .refine((value) => parseSessionWatchSpec(value) !== null, {
    message: `wakeOn takes session ids, pr:<N>[:closed], issue:<EXP-12>[:<status>], at:<ISO time with offset>, lane:<ios|android|heavy|light> or -<id>`,
  })

/** NEW-1: `sessions.send({sessionId, answer})`: the answer to the target's
 *  OPEN question/plan card (its newest unanswered one, or `messageId`).
 *  Same shape as `sessions.answer`'s card answer. */
export const sessionAnswerSchema = z.object({
  messageId: sendUuid.optional(),
  // #EXP-1561 (fixtures/waiting-cards.json): dismiss the card instead of
  // answering it (nothing else rides along); the agent hears it dismissed.
  dismissed: z.literal(true).optional(),
  answer: z.string().max(MESSAGE_BODY_MAX).optional(),
  answers: z
    .union([planCardAnswersSchema, z.array(z.string().max(PLAN_CARD_LABEL_MAX)).max(QUESTION_CARD_OPTIONS_MAX)])
    .optional(),
  decision: z.enum([`approved`, `rejected`]).optional(),
  fresh: z.boolean().optional(),
  feedback: z.string().max(MESSAGE_BODY_MAX).optional(),
  surfaceData: z.record(z.string(), z.unknown()).optional(),
  // EXP-1458: answering a SEALED card = the card envelope
  // `{...clear, sealed}` with the FULL card re-sealed, the answers inside;
  // its clear `decision` / `fresh` are the answer's. The server validates
  // the clear part only, stamps `answered_at`, sets clear `answered`, and
  // keeps first-answer-wins.
  sealedCard: z
    .object({ kind: z.string().max(32), sealed: z.string().min(1).max(sealedBodyMax(MESSAGE_BODY_MAX) + SEALED_FILES_LIST_MAX) })
    .passthrough()
    .optional(),
  // #EXP-2324 (plan-card.json ANSWER ATTACHMENTS): the answer's pictures
  // and files (uploaded ids, or files of messages the caller can read);
  // the agent reads them like a message's attachments.
  attachmentIds: z.array(sendUuid).max(SEALED_FILES_MAX_ATTACHMENTS).optional(),
  // #EXP-2740 (annotation.json): the annotated pictures among them.
  annotations: z.array(answerAnnotationSchema).max(ANNOTATION_MAX).optional(),
}).superRefine(answerAttachmentCap)
export type SessionAnswerInput = z.infer<typeof sessionAnswerSchema>

/**
 * `sessions.send`: message an existing session (`sessionId`; resumes it when
 * idle, an ended CHAT continues in a new child), message an AGENT
 * (`agentId`: the caller's own conversation session with it, NEW-2), start
 * a CHILD (`parentId`), or start a new ROOT (neither): a chat, optionally
 * with `issueIds` / `promptId` / `repositoryId`. EXP-1341: `name` names a
 * NEW root or child (omitted = it names itself, session-title.json);
 * `issueIds` on a start are rows on it, on a message FORWARD to that
 * session. A new root needs `deviceId` (the composer's device picker; an
 * agent's spawn defaults to the agent's own device). `teamId` = the ACTIVE
 * team; omitted, it resolves from `sessionId`/`parentId`/`agentId`, else
 * the CALLING session's team (MCP), else it is required. NEW-1: `answer`
 * answers the target's open card; `wakeOn` watches sessions; a new root
 * started from inside a session is watched by the caller.
 */
// #EXP-1656: team skills (fixtures/skills.json `limits`): Claude's
// skill-name rule, the description that triggers it, the SKILL.md body.
export const SKILL_NAME_MAX = 64
export const SKILL_NAME_PATTERN = /^[a-z0-9-]+$/
export const SKILL_DESCRIPTION_MAX = 1024
export const SKILL_BODY_MAX = 64 * 1024
export const SKILLS_PER_SESSION_MAX = 20

/** #EXP-1720: at most this many teams in one Assistant turn's pick. */
export const SESSIONS_SEND_MAX_SCOPE_TEAMS = 100

/** #ARC-66: the surfaces a person's message can be spoken on (`messages.via`). */
export const MESSAGE_VIA = [`arc`] as const
export type MessageVia = (typeof MESSAGE_VIA)[number]

export const sessionsSendInputSchema = z
  .object({
    teamId: sendUuid.optional(),
    sessionId: sendUuid.optional(),
    parentId: sendUuid.optional(),
    // Runner pickers. On a message (`sessionId`) they CONFIGURE the session
    // (EXP-1376, like `sessions.configure`; `cli` stays the session's) and
    // `account` SWITCHES its login (EXP-849, claude only; the host device
    // resumes the same row on it between turns); either may be sent alone,
    // with no text. EXP-1252: `deviceId` on a message = MOVE the
    // session to that device after its turn (its current device = cancel a
    // pending move); may be sent alone, `account` = the login to use there.
    deviceId: z.string().min(1).max(128).optional(),
    cli: z.string().min(1).max(16).optional(),
    account: z.string().min(1).max(64).optional(),
    model: z.string().max(64).optional(),
    effort: z.string().max(32).optional(),
    // EXP-1583: claude only, a NEW session's subagent model (fixed at start).
    subagentModel: z.string().max(64).optional(),
    computerUse: z.boolean().optional(),
    mcpServerIds: z.array(sendUuid).max(20).optional(),
    // #EXP-1656: the team skills the session runs with (fixtures/skills.json
    // limits.perSession); a child without one inherits its parent's.
    skillIds: z.array(sendUuid).max(SKILLS_PER_SESSION_MAX).optional(),
    // The message.
    // EXP-1458: plaintext, or a body envelope sealed to the target tree
    // (`exp-sealed:v1:…`, fixtures/sealed-content.json): the server stores
    // it as is and never reads it. The writer then composes the whole
    // message (a prompt's body, an app brief) and names its clear
    // metadata below.
    text: z
      .string()
      .max(sealedBodyMax(SESSIONS_SEND_TEXT_MAX) + SEALED_FILES_LIST_MAX)
      .refine(sendTextWithin(SESSIONS_SEND_TEXT_MAX), `text is too long`)
      .refine((value) => !value.includes(`\u0000`), `contains NUL bytes`)
      .optional(),
    // Rendered beside the body (`messages.attachment_ids`); a plaintext
    // body also gets an embed line per file it does not reference.
    attachmentIds: z.array(sendUuid).max(SEALED_FILES_MAX_ATTACHMENTS).optional(),
    // #EXP-2969: the chat (root session) an envelope with files names
    // inside. A start gives the new root this id, one the sender picks;
    // a message that would land in another chat is refused.
    rootId: sendUuid.optional(),
    // #EXP-2969: an envelope with files passes on sealed files of messages
    // the sender can read: `from` copied under `to`, an id the sender picks
    // (the envelope names it) and lists in `attachmentIds`.
    sealedCopies: z.array(z.object({ from: sendUuid, to: sendUuid })).max(SEALED_FILES_MAX_ATTACHMENTS).optional(),
    // #EXP-2969: the readable uploads (`id`) this message sends sealed
    // (`by`, one of `attachmentIds`): removed once nothing needs them.
    sealedFrom: z.array(z.object({ id: sendUuid, by: sendUuid })).max(SEALED_FILES_MAX_ATTACHMENTS).optional(),
    // EXP-1458: the members the text mentions (user ids; a sealed body's
    // `@email`s are unreadable to the server): who is notified. Plaintext
    // mentions are still parsed from the text.
    mentionUserIds: z.array(z.string().min(1).max(64)).max(SESSIONS_SEND_MAX_MENTIONS).optional(),
    // EXP-1458: the issues the text references (`#IDENT`), in clear: a
    // child's start naming them gives its PR that share. Never links rows.
    refIssueIds: z.array(sendUuid).max(SESSIONS_SEND_MAX_ISSUES).optional(),
    // EXP-1341: the new session's display name (root or child).
    name: z.string().trim().min(1).max(255).optional(),
    // EXP-1458: the new session's name as a body envelope (written to
    // `sessions.sealed_title`; the plaintext title stays neutral).
    sealedName: z.string().min(1).max(sealedBodyMax(255)).refine((value) => value.startsWith(SEALED_BODY_PREFIX), `not sealed`).optional(),
    // EXP-1458: the tree key of a root that has none yet (a new chat, an
    // agent conversation, an app editor), created in the send's own
    // transaction under `sessionKeys.create`'s rules: `installId` = the
    // caller's own install (wrapped among `wraps`), every wrap a reader.
    seal: z
      .object({
        installId: sendUuid,
        publicKey: z.string().length(43),
        epoch: z.literal(1),
        // #EXP-1950: `signature` = the caller's install's over the wrap (optional).
        wraps: z
          .array(z.object({ installId: sendUuid, wrapped: z.string().min(1).max(256), signature: z.string().min(1).max(128).nullish() }))
          .min(1)
          .max(200),
        // #FEED-386 (eagent start-replay.json): the new root's plaintext
        // brief as the device gateway's HMAC-SHA256 (hex): a retry with the
        // same one returns the root it made; without it a sealed start is
        // never replayed.
        startDigest: z.string().regex(/^[0-9a-f]{64}$/).optional(),
      })
      .optional(),
    // A new root's or child's issues (rows on it); a message's FORWARDED
    // ones (the rows move to that session).
    issueIds: z.array(sendUuid).min(1).max(SESSIONS_SEND_MAX_ISSUES).optional(),
    // NEW-2: a new root run from a saved PROMPT: its body plus `text` =
    // the first message.
    promptId: sendUuid.optional(),
    repositoryId: sendUuid.optional(),
    // NEW-2: a message to an AGENT = into the caller's own conversation
    // session with it (created on first use; agents never end).
    agentId: sendUuid.optional(),
    // VAPP-110: a message to an APP = into the caller's own EDITOR session
    // with it (created on first use on `deviceId`, else the caller's
    // default device; an ended one continues). The app brief rides as the
    // first message's preface.
    appId: sendUuid.optional(),
    // #EXP-2329 (design-system-pages.json EDITOR CHAT): a message to a
    // DESIGN SYSTEM = into the caller's own editor chat for it (a new root
    // on `deviceId`, else the caller's default device; an ended one
    // continues); its brief carries the editor section. tRPC only.
    designSystemId: sendUuid.optional(),
    // #EXP-2772 (design-systems.json `composerPick`, `pickup.picked`): a NEW
    // root's or child's design system, pinned at creation: a team system id
    // (its newest published version) or `none`; omitted = the default the
    // first brief resolves (a child: its parent's pin). MCP: `designSystemId`.
    designSystemPick: z.union([sendUuid, z.literal(`none`)]).optional(),
    // NEW-1: answer the target session's open question/plan card (first
    // answer wins: a parent answering what it knows, a person the rest).
    answer: sessionAnswerSchema.optional(),
    // NEW-1: WATCH these sessions: the bus delivers their transitions to the
    // caller exactly as to their parent, until they end. #NEW-49: or EVENTS
    // (`parseSessionWatchSpec`: a PR's CI or close, an issue's move, a
    // time), each firing once; `-<id>` cancels one. Needs a caller session
    // (MCP); idempotent.
    wakeOn: z.array(sessionWatchSpecSchema).min(1).max(SESSIONS_SEND_MAX_WAKE_ON).optional(),
    // #EXP-2581 (eagent tree.json NOTE): a session's message to an ENDED
    // child continues it as a sibling only with this; without it the
    // message is kept there as a note (nothing wakes or starts). A
    // person's message (tRPC) continues it as before.
    resume: z.boolean().optional(),
    // #EXP-1720 + #EXP-2027 (composer-menu.json `teams`, eagent tree.json
    // `treeTeams`): the composer's Teams pick, the root's new scope: into
    // the Assistant's conversation (agentId / its root's sessionId; null =
    // every team the member belongs to), into a plain chat's root
    // (sessionId; null = its own team only) or on a NEW plain chat's start
    // (no sessionId/agentId/parentId: `teamId` = its primary team, these
    // the others). Never a child or a team agent's tree (the server's
    // copy.scopeNotPickable). tRPC only, never on the MCP tool.
    scopeTeamIds: z.array(sendUuid).max(SESSIONS_SEND_MAX_SCOPE_TEAMS).nullable().optional(),
    // #ARC-66: where the message was spoken (`messages.via`): `arc` = on an
    // ARC, whose device hands the agent the ARC skill for that turn.
    via: z.enum(MESSAGE_VIA).optional(),
  })
  .superRefine((input, ctx) => {
    const issue = (message: string) =>
      ctx.addIssue({ code: z.ZodIssueCode.custom, message })
    const tooMany = attachmentCapIssue(input.attachmentIds, SESSIONS_SEND_MAX_ATTACHMENTS, isFilesBody(input.text))
    if (tooMany) ctx.addIssue(tooMany)
    if (isFilesBody(input.text) !== (input.rootId !== undefined)) issue(`an encrypted message with files names its chat in rootId, and only it does`)
    const sealedIds = [...(input.sealedCopies ?? []).map((copy) => copy.to), ...(input.sealedFrom ?? []).map((file) => file.by)]
    if (sealedIds.length > 0) {
      if (!isFilesBody(input.text)) issue(`sealedCopies and sealedFrom go with an encrypted message with files`)
      if (sealedIds.some((id) => !input.attachmentIds?.includes(id))) issue(`sealedCopies and sealedFrom name files of attachmentIds`)
    }
    if (input.scopeTeamIds !== undefined && input.appId) issue(`a Teams pick is never a message to an app`)
    const rootFacets = input.promptId !== undefined || input.repositoryId !== undefined
    if (input.designSystemId) {
      if (input.sessionId || input.parentId || input.agentId || input.appId) issue(`designSystemId is a message to that design system's editor chat alone`)
      if (rootFacets || input.name || input.scopeTeamIds !== undefined) issue(`a message to a design system takes no root facets`)
      if (!input.text?.trim() && !input.attachmentIds?.length) issue(`a message needs text or attachments`)
      return
    }
    if (input.appId) {
      if (input.sessionId || input.parentId || input.agentId) issue(`appId is a message to that app's editor session alone`)
      if (rootFacets || input.name) issue(`a message to an app takes no root facets`)
      if (!input.text?.trim() && !input.attachmentIds?.length) issue(`a message needs text or attachments`)
      return
    }
    if (input.agentId) {
      if (input.sessionId || input.parentId) issue(`agentId is a message to that agent alone`)
      if (rootFacets || input.name) issue(`a message to an agent takes no root facets`)
      if (input.deviceId) issue(`an agent runs on its own device`)
      if (!input.text?.trim() && !input.attachmentIds?.length && !input.issueIds && !input.wakeOn)
        issue(`a message needs text, attachments or issues`)
      return
    }
    if (input.sessionId) {
      if (input.parentId) issue(`sessionId and parentId are exclusive`)
      if (rootFacets) issue(`a message to a session takes no root facets`)
      if (input.name) issue(`a name is for a new session`)
      if (
        !input.text?.trim() &&
        !input.attachmentIds?.length &&
        !input.account &&
        !input.issueIds &&
        !input.deviceId &&
        !input.answer &&
        !input.wakeOn &&
        // EXP-1376: a runner pick alone configures the session.
        !input.model?.trim() &&
        input.effort === undefined &&
        input.computerUse === undefined &&
        input.mcpServerIds === undefined &&
        input.skillIds === undefined
      )
        issue(`a message needs text, attachments, issues, an answer, an account, a runner pick or a device`)
      return
    }
    if (input.sealedName && input.sessionId) issue(`a name is for a new session`)
    if (input.answer) issue(`an answer goes to a session (sessionId)`)
    if (input.parentId && rootFacets) issue(`a child session takes no root facets`)
    if (!input.text?.trim() && !input.issueIds && !input.promptId && !input.wakeOn)
      // #FEED-173: the same words as sessions.send's START_NEEDS_WORK (eagent `copy.startNeedsWork`).
      issue(
        `Name the session to message (sessionId, agentId, appId or parentId), or give the new session a text or issues; wakeOn alone watches from your own session`
      )
  })
export type SessionsSendInput = z.infer<typeof sessionsSendInputSchema>

/** F21: `sessions.send`'s idempotency key, tRPC only (never on the MCP
 *  tool, like `meeting`): a sender-generated id per message; a retry naming
 *  one its sender already posted gets that message's result back. */
export const SESSIONS_SEND_CLIENT_MESSAGE_ID_MAX = 64
export const sessionsSendClientMessageIdSchema = z.string().min(1).max(SESSIONS_SEND_CLIENT_MESSAGE_ID_MAX)

/**
 * EXP-1334 `sessions.configure`: change a LIVE session's launch options
 * mid-session (same steer rule as messaging it; an ended session refuses).
 * Omitted = unchanged; `effort: null`/`""` = the agent's default. The host
 * device applies them: the model at once, everything else at
 * the next turn (a between-turn restart resuming the SAME run). On a
 * dispatcher root the picks are its WORK picks (its children's).
 */
export const sessionsConfigureInputSchema = z
  .object({
    sessionId: sendUuid,
    // The agent's model (contract codingModel / codexModel): the live run
    // switches at once (`/model`), a resume launches on it.
    model: z.string().min(1).max(64).optional(),
    effort: z.string().max(32).nullable().optional(),
    computerUse: z.boolean().optional(),
    mcpServerIds: z.array(sendUuid).max(20).optional(),
    skillIds: z.array(sendUuid).max(SKILLS_PER_SESSION_MAX).optional(),
  })
  .refine(
    (input) =>
      input.model !== undefined ||
      input.effort !== undefined ||
      input.computerUse !== undefined ||
      input.mcpServerIds !== undefined ||
      input.skillIds !== undefined,
    `nothing to configure`
  )
export type SessionsConfigureInput = z.infer<typeof sessionsConfigureInputSchema>
export interface SessionsSendResult {
  sessionId: string
  /** The `messages` row the text became; null for a start without text. */
  messageId: string | null
  /** The session's status at return. A new session is `queued` = PENDING:
   *  the call never waits for the device, which picks the row up off the
   *  sessions shape (FEED-101: a start is never reported as failed while
   *  its device is still on the way). */
  status: SessionStatus
  /** EXP-1375: the device the work was queued on is low on disk
   *  (device-doctor.json storage rule), e.g. `mint is low on disk: 6.2 GB
   *  free.`; absent otherwise. */
  warning?: string
  /** EXP-1458 (eNet agent-to-agent): the install of the device executing
   *  the target session (its host's devices row), so a writer may also
   *  deliver the message over `exp/enet/chat/1`; null when that device has
   *  no live install. */
  deliverTo?: { installId: string; endpointId: string } | null
  /** #FEED-386 (eagent start-replay.json): this new-root start from a
   *  session replayed one it made within the window: `sessionId` is that
   *  EARLIER root and nothing was started; absent otherwise. */
  reused?: true
}
