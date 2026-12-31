// #EXP-2467: the select row schemas, drizzle-free: built on the generated
// column schemas (`rows.gen.ts`, from the Drizzle tables in schema.ts) plus
// each table's overrides, exactly as drizzle-zod's `createSelectSchema(table,
// overrides)` would. The browser's synced collections read these
// (`@exp/db-schema/rows`); schema.ts re-exports them for the server.
import { z } from "zod"
import {
  type AgentTrigger,
  type AgentTriggerState,
  type AgentVoice,
  type GuideEntry,
  type MessageCard,
  commentBodyWithAttachmentsSchema,
  eventEmitterValues,
  issueDescriptionSchema,
  issueEventTypeSchema,
  issuePrioritySchema,
  issueRelationSourceSchema,
  issueRelationTypeSchema,
  issueSourceSchema,
  issueStatusCategorySchema,
  issueStatusSchema,
  messageAuthorKindSchema,
  prStateSchema,
  sessionIssueSourceSchema,
  sessionStatusSchema,
  subscriberSourceSchema,
  teamRoleSchema,
} from "./domain"
import type {
  AppPackageJson,
  AppRecordData,
  DesignSystemDocumentJson,
  DeviceDoctor,
  DeviceModels,
  DeviceRunnerSettings,
  RepositorySync,
  SessionWatchingJson,
} from "./schema"
import {
  deviceAgentAccountsSchema,
  deviceAgentUsageSchema,
  deviceLaunchDefaultsSchema,
} from "./device-json"
import {
  agentsColumns,
  appRecordsColumns,
  appVersionsColumns,
  appsColumns,
  attachmentsColumns,
  boardsColumns,
  ciJobsColumns,
  ciRunsColumns,
  cloudDevicesColumns,
  commentsColumns,
  composerDraftsColumns,
  designSystemDefaultsColumns,
  designSystemVersionsColumns,
  designSystemsColumns,
  deviceWorktreesColumns,
  devicesColumns,
  eventsColumns,
  issueDraftsColumns,
  issueEventsColumns,
  issueLabelsColumns,
  issueRelationsColumns,
  issueStatusesColumns,
  issueSubscribersColumns,
  issuesColumns,
  labelsColumns,
  mergeTrainEventsColumns,
  mergeTrainsColumns,
  messagesColumns,
  notificationsColumns,
  promptsColumns,
  pullRequestChecksColumns,
  pullRequestIssuesColumns,
  pullRequestsColumns,
  repositoriesColumns,
  sessionIssuesColumns,
  sessionReadsColumns,
  sessionsColumns,
  sidebarLayoutColumns,
  skillsColumns,
  teamInvitesColumns,
  teamMembersColumns,
  teamsColumns,
  usersColumns,
} from "./rows.gen"

/** drizzle-zod's `createSelectSchema(table, overrides)` on generated columns:
 *  an override replaces its column's schema as-is. */
function row<C extends z.ZodRawShape, R extends z.ZodRawShape = {}>(
  columns: C,
  overrides?: R
) {
  return z.object({ ...columns, ...overrides } as unknown as Omit<C, keyof R> & R)
}

export const selectTeamSchema = row(teamsColumns)

export const selectTeamMemberSchema = row(teamMembersColumns, {
  role: teamRoleSchema,
})

export const selectTeamInviteSchema = row(teamInvitesColumns, {
  role: teamRoleSchema,
})

export const selectBoardSchema = row(boardsColumns)

export const selectIssueSchema = row(issuesColumns, {
  description: issueDescriptionSchema.nullable(),
  priority: issuePrioritySchema,
  status: issueStatusSchema,
  source: issueSourceSchema,
})

export const selectLabelSchema = row(labelsColumns)

// Named *Row* to keep clear of the IssueStatus ENUM type in domain.ts.
export const selectIssueStatusRowSchema = row(issueStatusesColumns, {
  category: issueStatusCategorySchema,
  builtinKey: issueStatusSchema.nullable(),
})

export const selectIssueLabelSchema = row(issueLabelsColumns)

export const selectIssueRelationSchema = row(issueRelationsColumns, {
  type: issueRelationTypeSchema,
  source: issueRelationSourceSchema,
})

export const selectUserSchema = row(usersColumns)

export const selectCommentSchema = row(commentsColumns, {
  body: commentBodyWithAttachmentsSchema,
})

export const selectAttachmentSchema = row(attachmentsColumns)

export const selectNotificationSchema = row(notificationsColumns)

export const selectIssueDraftSchema = row(issueDraftsColumns, {
  priority: issuePrioritySchema,
})

export const selectComposerDraftSchema = row(composerDraftsColumns)

export const selectSidebarLayoutSchema = row(sidebarLayoutColumns)

export const selectIssueSubscriberSchema = row(issueSubscribersColumns,
  {
    source: subscriberSourceSchema,
  }
)

export const selectIssueEventSchema = row(issueEventsColumns, {
  type: issueEventTypeSchema,
})

export const selectRepositorySchema = row(repositoriesColumns)

// #EXP-2171: the 34th shape's projection (routes/api/shapes/repositories.ts):
// the server's columns stay behind the allowlist. A tolerant `sync` read (a
// future mode must never brick the collection).
export const selectSyncedRepositorySchema = row(repositoriesColumns, {
  sync: z.custom<RepositorySync>((value) => typeof value === `object` && value !== null),
}).omit({
  providerConfig: true,
  remoteUrl: true,
  ciConfig: true,
  prSequence: true,
  archivedAt: true,
})

// EXP-1291: the synced projections of the session tree. Tolerant jsonb reads
// (a future card kind or trigger must never brick a collection).
export const selectSessionSchema = row(sessionsColumns, {
  status: sessionStatusSchema,
  guide: z.custom<GuideEntry[]>((value) => value === null || Array.isArray(value)),
  mcpServerIds: z.array(z.string()).nullable(),
  skillIds: z.array(z.string()).nullable(),
  watching: z.custom<SessionWatchingJson[]>((value) => value === null || value === undefined || Array.isArray(value)),
})

export const selectSyncedSessionSchema = selectSessionSchema.omit({
  mcpServerIds: true,
  skillIds: true,
  // EXP-1374: the stuck rule's clock, server-only.
  lastActivityAt: true,
  // EXP-1413 / #EXP-1402: server-only, outside the shape's columns.
  stoppedAt: true,
  continuedFromId: true,
})

// NEW-2: agents, events, prompts.
export const selectAgentSchema = row(agentsColumns, {
  triggers: z.custom<AgentTrigger[]>((value) => Array.isArray(value)),
  triggerState: z.custom<AgentTriggerState>((value) => value !== null && typeof value === `object`),
  skillIds: z.custom<string[]>((value) => Array.isArray(value)),
  voice: z.custom<AgentVoice>((value) => value !== null && typeof value === `object`),
})

export const selectSyncedAgentSchema = selectAgentSchema.omit({
  instructions: true,
  triggerState: true,
})

export const selectEventSchema = row(eventsColumns, {
  emittedBy: z.enum(eventEmitterValues),
  payload: z.custom<Record<string, unknown>>((value) => value !== null && typeof value === `object`),
})

// #EXP-2677: the event log v2 columns stay server-side (outside the shape's columns).
export const selectSyncedEventSchema = selectEventSchema.omit({
  seq: true,
  txId: true,
  subject: true,
  boardId: true,
  origin: true,
  idempotencyKey: true,
})

export const selectPromptSchema = row(promptsColumns)

export const selectSyncedPromptSchema = selectPromptSchema.omit({ body: true })

// #EXP-1656
export const selectSkillSchema = row(skillsColumns)

export const selectSyncedSkillSchema = selectSkillSchema.omit({ body: true })

// #EXP-2328: design systems (the draft rides along), their published versions
// (the document stays server-side) and the defaults.
export const selectDesignSystemSchema = row(designSystemsColumns, {
  draft: z.custom<DesignSystemDocumentJson | null>((value) => value === null || (typeof value === `object` && !Array.isArray(value))),
})

export const selectDesignSystemVersionSchema = row(designSystemVersionsColumns, {
  document: z.custom<DesignSystemDocumentJson>((value) => typeof value === `object` && value !== null && !Array.isArray(value)),
})

export const selectSyncedDesignSystemVersionSchema = selectDesignSystemVersionSchema.omit({ document: true })

export const selectDesignSystemDefaultSchema = row(designSystemDefaultsColumns)

// VAPP-110: apps (the head package rides along) and their versions (the
// package stays server-side).
export const selectAppSchema = row(appsColumns, {
  package: z.custom<AppPackageJson | null>((value) => value === null || (typeof value === `object` && !Array.isArray(value))),
})

export const selectAppVersionSchema = row(appVersionsColumns, {
  package: z.custom<AppPackageJson>((value) => typeof value === `object` && value !== null && !Array.isArray(value)),
})

export const selectSyncedAppVersionSchema = selectAppVersionSchema.omit({ package: true })

// VAPP-122: records (the app mirror stays behind the shape).
export const selectAppRecordSchema = row(appRecordsColumns, {
  data: z.custom<AppRecordData>((value) => typeof value === `object` && value !== null && !Array.isArray(value)),
})

export const selectSyncedAppRecordSchema = selectAppRecordSchema.omit({ appDeletedAt: true })

export const selectSessionIssueSchema = row(sessionIssuesColumns, {
  source: sessionIssueSourceSchema,
})

export const selectSyncedSessionIssueSchema = selectSessionIssueSchema.omit({
  boardId: true,
  boardDeletedAt: true,
  boardArchivedAt: true,
  shared: true,
  ownerId: true,
})

export const selectMessageSchema = row(messagesColumns, {
  authorKind: messageAuthorKindSchema,
  card: z.custom<MessageCard>((value) => value === null || typeof value === `object`).nullable(),
})

export const selectSyncedMessageSchema = selectMessageSchema.omit({
  shared: true,
  ownerId: true,
  // #NEW-57: server-only (the meeting prune), never synced.
  expiresAt: true,
  // F21: server-only (the send's idempotency key), never synced.
  clientMessageId: true,
})

export const selectSessionReadSchema = row(sessionReadsColumns)

// FEED-160: `provider_updated_at` is server-only (outside the shape allowlist).
export const selectPullRequestSchema = row(pullRequestsColumns, {
  state: prStateSchema,
}).omit({ providerUpdatedAt: true })

// EXP-1610: `queued_flagged_at` is server-only (outside the shape allowlist).
export const selectPullRequestCheckSchema = row(pullRequestChecksColumns).omit({
  queuedFlaggedAt: true,
})

export const selectPullRequestIssueSchema = row(pullRequestIssuesColumns)

// #EXP-1617: the synced projections of eCode's CI (server-only columns omitted).
const ciStepStateSchema = z.object({
  name: z.string(),
  status: z.string(),
  conclusion: z.string().nullable(),
  startedAt: z.number().nullable(),
  completedAt: z.number().nullable(),
})

export const selectCiRunSchema = row(ciRunsColumns)

// #EXP-2214: the merge queue's synced projections (server-only columns omitted).
export const selectMergeTrainSchema = row(mergeTrainsColumns, {
  units: z.array(z.array(z.string())),
  pending: z.array(z.array(z.array(z.string()))),
}).omit({ heads: true, runRef: true, conflicts: true, error: true })

export const selectMergeTrainEventSchema = row(mergeTrainEventsColumns, {
  checks: z.array(z.string()),
  files: z.array(z.string()),
})

export const selectCiJobSchema = row(ciJobsColumns, {
  runsOn: z.array(z.string()),
  needs: z.array(z.string()),
  matrix: z.record(z.string(), z.string()),
  steps: z.array(ciStepStateSchema),
}).omit({
  spec: true,
  jobTokenHash: true,
  secretsFetchedAt: true,
  dispatchedDeviceId: true,
  dispatchedAt: true,
  lastBeatAt: true,
  queuedFlaggedAt: true,
  logChunks: true,
  // #EXP-2928: only the shape's filter reads it.
  recent: true,
  // #EXP-2512: the device stays server-only (its label rides `heldBy`).
  heldDeviceId: true,
})

export const selectSyncedPullRequestIssueSchema = selectPullRequestIssueSchema.omit({
  boardId: true,
  boardDeletedAt: true,
  boardArchivedAt: true,
})

export const selectDeviceSchema = row(devicesColumns, {
  // #EXP-1617: tolerant like `doctor` (clients skip what they cannot name).
  runner: z
    .custom<DeviceRunnerSettings>((value) => typeof value === `object` && value !== null)
    .nullable(),
  agents: z.array(z.string()),
  caps: z.array(z.string()),
  unauthedAgents: z.array(z.string()),
  acpAgents: z.array(z.string()).nullable(),
  launchDefaults: deviceLaunchDefaultsSchema.nullable(),
  agentAccounts: deviceAgentAccountsSchema.nullable(),
  agentUsage: deviceAgentUsageSchema.nullable(),
  // EXP-1196: stored rows are already clamped server-side; the synced copy
  // is taken as-is (no transforms in a collection schema) — clients skip
  // vocabulary they cannot name.
  doctor: z
    .custom<DeviceDoctor>(
      (value) =>
        typeof value === `object` &&
        value !== null &&
        Array.isArray((value as { items?: unknown }).items)
    )
    .nullable(),
  // #EXP-2248: taken as-is like `doctor`.
  models: z
    .custom<DeviceModels>(
      (value) =>
        typeof value === `object` &&
        value !== null &&
        Array.isArray((value as { items?: unknown }).items)
    )
    .nullable(),
})

export const selectDeviceWorktreeSchema = row(deviceWorktreesColumns, {
  agents: z.array(z.string()).nullable(),
})

// The shape-synced projection: the device-worktrees shape pins a columns
// allowlist that EXCLUDES the trigger-maintained scoping mirrors (the where
// clause filters on them server-side).
export const selectSyncedDeviceWorktreeSchema = selectDeviceWorktreeSchema.omit(
  {
    userId: true,
    sharedTeamIds: true,
  }
)

// #EXP-2363: the cloud-devices shape's projection (its allowlist): the
// host, the flags, the host's VM state, the guest's auth session, the
// delete stamp and the share mirror stay server-only.
export const selectSyncedCloudDeviceSchema = row(cloudDevicesColumns).omit({
  sharedTeamIds: true,
  hostId: true,
  vmState: true,
  flags: true,
  authSessionId: true,
  deletedAt: true,
  diskKeyCiphertext: true,
  meterSeconds: true,
  meterEgressBytes: true,
  hostPeriodStart: true,
  restorePending: true,
  lastBackupAt: true,
  backupDeferred: true,
  firstUseAt: true,
  backupRetryAt: true,
})
