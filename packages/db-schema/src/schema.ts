import {
  type AnyPgColumn,
  bigint,
  bigserial,
  smallint,
  doublePrecision,
  index,
  integer,
  jsonb,
  pgEnum,
  pgTable,
  primaryKey,
  text,
  timestamp,
  unique,
  uniqueIndex,
  uuid,
  check,
  varchar,
  boolean,
  date,
  customType,
} from "drizzle-orm/pg-core"
import { sql, type InferSelectModel } from "drizzle-orm"
import { createSchemaFactory } from "drizzle-zod"
import { z } from "zod"
import {
  type CodingSessionBlocked,
  type SessionEndReason,
  type SessionVoiceCall,
  type AgentTrigger,
  type AgentVoice,
  type AgentTriggerState,
  type AgentDefaults,
  type EventEmitter,
  eventEmitterValues,
  type GuideEntry,
  type MessageCard,
  messageAuthorKindValues,
  conversationKindValues,
  agentRoleValues,
  agentMemoryTypeValues,
  type AgentRole,
  conversationKindSchema,
  type ConversationKind,
  sessionIssueSourceValues,
  sessionStatusValues,
  commentAudienceValues,
  commentSourceValues,
  issueEventTypeValues,
  issueRelationTypeValues,
  issueRelationSourceValues,
  issuePriorityValues,
  issueSourceValues,
  issueStatusCategoryValues,
  type IssueStatus,
  mcpAuthSchema,
  mcpTransportSchema,
  type NotificationType,
  notificationTypeValues,
  prStateValues,
  prChecksStateValues,
  prCheckStatusValues,
  prCheckConclusionValues,
  prMergeStateValues,
  subscriberSourceValues,
  teamRoleValues,
} from "./domain"

export * from "./auth-schema"
export * from "./device-json"
import {
  deviceAgentProfileSchema,
  displayIdLength,
  displayIdSchema,
} from "./device-json"
import { users, oauthClients } from "./auth-schema"

const { createInsertSchema, createSelectSchema } = createSchemaFactory({
  zodInstance: z,
})

// ---------------------------------------------------------------------------
// Enums
// ---------------------------------------------------------------------------

// The PG type keeps the orphan `todo` label (EXP-685 migrated every Todo issue
// to Backlog, migration 0091): dropping an enum VALUE needs a full type
// recreate, and no writer or reader can produce it any more. Deliberately NOT
// derived from issueStatusValues — that list is the app vocabulary.
export const issueStatusEnum = pgEnum(`issue_status`, [
  `backlog`,
  `todo`,
  `in_progress`,
  `in_review`,
  `done`,
  `cancelled`,
  `duplicate`,
])

// EXP-314: the fixed category a custom/builtin issue status belongs to.
export const issueStatusCategoryEnum = pgEnum(
  `issue_status_category`,
  issueStatusCategoryValues
)

export const issuePriorityEnum = pgEnum(`issue_priority`, issuePriorityValues)

export const issueSourceEnum = pgEnum(`issue_source`, issueSourceValues)

export const notificationTypeEnum = pgEnum(
  `notification_type`,
  notificationTypeValues
)

export const teamMemberRoleEnum = pgEnum(`team_member_role`, teamRoleValues)

export const prStateEnum = pgEnum(`pr_state`, prStateValues)
// #EXP-1614: the forge a repository lives on (eCode's contract `provider`,
// bound by apps/web lib/ecode/ecode-spec.test.ts).
export const repositoryProviderValues = [`github`, `ecode`] as const
export const repositoryProviderEnum = pgEnum(`repository_provider`, repositoryProviderValues)
export const prChecksStateEnum = pgEnum(`pr_checks_state`, prChecksStateValues)
export const prCheckStatusEnum = pgEnum(`pr_check_status`, prCheckStatusValues)
export const prCheckConclusionEnum = pgEnum(`pr_check_conclusion`, prCheckConclusionValues)
export const prMergeStateEnum = pgEnum(`pr_merge_state`, prMergeStateValues)


export const issueEventTypeEnum = pgEnum(
  `issue_event_type`,
  issueEventTypeValues
)

export const subscriberSourceEnum = pgEnum(
  `subscriber_source`,
  subscriberSourceValues
)

export const issueRelationTypeEnum = pgEnum(
  `issue_relation_type`,
  issueRelationTypeValues
)

export const issueRelationSourceEnum = pgEnum(
  `issue_relation_source`,
  issueRelationSourceValues
)


// EXP-1291: the session tree's vocabulary.
export const sessionStatusEnum = pgEnum(`session_status`, sessionStatusValues)
export const sessionIssueSourceEnum = pgEnum(
  `session_issue_source`,
  sessionIssueSourceValues
)
export const messageAuthorKindEnum = pgEnum(
  `message_author_kind`,
  messageAuthorKindValues
)
// NEW-3: conversations.kind.
export const conversationKindEnum = pgEnum(`conversation_kind`, conversationKindValues)
export const agentRoleEnum = pgEnum(`agent_role`, agentRoleValues)
export const agentMemoryTypeEnum = pgEnum(`agent_memory_type`, agentMemoryTypeValues)

// EXP-741: who posted a comment (a person, or an agent over MCP).
export const commentSourceEnum = pgEnum(`comment_source`, commentSourceValues)
export const commentAudienceEnum = pgEnum(
  `comment_audience`,
  commentAudienceValues
)

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

const uuidPk = () =>
  uuid()
    .primaryKey()
    .default(sql`gen_random_uuid()`)

const timestamps = {
  createdAt: timestamp(`created_at`, { withTimezone: true })
    .notNull()
    .defaultNow(),
  updatedAt: timestamp(`updated_at`, { withTimezone: true })
    .notNull()
    .defaultNow(),
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

// Teams are ALWAYS private: membership is invite-only and nothing in a
// team is ever anonymously readable (EXP-180 removed the public feedback
// boards that used to be the one exception).
export const teams = pgTable(`teams`, {
  id: uuidPk(),
  name: varchar({ length: 255 }).notNull(),
  slug: varchar({ length: 255 }).notNull().unique(),
  // #EXP-2516: the slugs this team went by before, oldest first. A rename
  // appends the old one (the `teams_previous_slugs` trigger, so a SQL edit
  // counts too); `/t/<previous>/…` 301s to the current slug and the apps'
  // deep links resolve it. Never handed to another team while held here
  // (`uniqueSlug`). Synced so every client's slug lookup reads it.
  previousSlugs: text(`previous_slugs`).array().notNull().default(sql`'{}'::text[]`),
  iconUrl: text(`icon_url`),
  // Admin override: 'unlimited' lifts every limit (#EXP-2251; a paid-era
  // 'team' value reads as none). SERVER-ONLY — must stay behind the teams
  // shape columns allowlist. Honored by getTeamPlan.
  compTier: text(`comp_tier`),
  // #EXP-2251: extra free storage an admin grants on top of the cloud's
  // 500 MB, in whole GB (the admin team page's slider). SERVER-ONLY like
  // comp_tier. Future paid storage adds to the same budget in getTeamPlan.
  storageBonusGb: integer(`storage_bonus_gb`).notNull().default(0),
  // #EXP-2785: the highest storage warning level (80, 95, 100 = % of the
  // budget) its owners were told about; it drops with the use, so the next
  // crossing warns again. SERVER-ONLY like comp_tier (`warnStorageLevel`).
  storageWarnedPct: smallint(`storage_warned_pct`).notNull().default(0),
  // EXP-319 — per-team PR automation targets. NULL status_id = the builtin
  // default (In Review on open, Done on merge) — deliberately NOT "do
  // nothing", so the FK's SET NULL (target status deleted) falls back to the
  // builtin instead of silently disabling the automation. "Do nothing" is the
  // explicit *_automation=false flag. Synced through the teams shape so
  // clients can render the automation hint.
  // The `AnyPgColumn` annotations break the teams ↔ issue_statuses circular
  // type inference (issue_statuses.team_id references teams).
  prOpenedStatusId: uuid(`pr_opened_status_id`).references(
    (): AnyPgColumn => issueStatuses.id,
    { onDelete: `set null` }
  ),
  prOpenedAutomation: boolean(`pr_opened_automation`).notNull().default(true),
  prMergedStatusId: uuid(`pr_merged_status_id`).references(
    (): AnyPgColumn => issueStatuses.id,
    { onDelete: `set null` }
  ),
  prMergedAutomation: boolean(`pr_merged_automation`).notNull().default(true),
  // EXP-711 — does a merged PR END the live coding sessions on its issues
  // (EXP-498's default)? false keeps them running; the merging run's own
  // spare (`coding_sessions.merged_own_pr`) and MCP `pr_merge`'s per-call
  // `endSessions` override sit on top. Synced so every client renders the
  // toggle and the desktop's batch self-close honours it.
  endSessionsOnMerge: boolean(`end_sessions_on_merge`).notNull().default(true),
  // EXP-1105 — yolo mode, DEAD on the server since the merge train is the
  // only merge (EXP-1709): nothing reads it; it stays a synced column until
  // every client reads `merge_mode` (#EXP-1710). An old client's write maps
  // onto `merge_mode` (teams.update).
  yoloMode: boolean(`yolo_mode`).notNull().default(false),
  // EXP-1709 (merge-train.json MODE): replaces `yolo_mode`. `auto` (default,
  // every team, self-hosted included) = a ready PR
  // joins the merge train by itself; `approval` = it waits for a person's
  // Needs approval first (a documented varchar, contract teamMergeMode, like
  // `estimation_type`). Synced (the Settings select row); owners write it.
  mergeMode: varchar(`merge_mode`, { length: 16 }).notNull().default(`auto`),
  // EXP-630 — the estimate scale (contract `issueEstimation`, a documented
  // varchar): `none` (default) hides estimates everywhere; the other values
  // pick the ladder the picker offers and how a value reads (t-shirt).
  // Synced so every client renders the chip the same way.
  estimationType: varchar(`estimation_type`, { length: 16 }).notNull().default(`none`),
  // VAPP-201 (eApps §4.3, fixtures/team-zone.json): the TEAM TIME ZONE app
  // hosts read dates in (an IANA name, the triggers' ICU check); NULL = each
  // device's own zone. Synced so every host resolves it; owners write it.
  timeZone: varchar(`time_zone`, { length: 64 }),
  // EXP-1025 — the TEAM PROMPT: owner-authored markdown every coding run of
  // the team gets appended to its system prompt, after the run playbook and
  // before the repo's CLAUDE.md (rebuilt on every start AND resume). Capped
  // at contract `team.agentPromptMaxBytes`. SERVER-ONLY like `prompts.body`:
  // behind the teams shape allowlist, read through `teams.getAgentPrompt`
  // (members) and written through `teams.update` (owners); the launcher
  // fetches it at prepare time. `agent_prompt_updated_at` = the last write
  // whose normalized text DIFFERED from the stored one (`teams.update` reads
  // the row and skips the stamp otherwise), for the editors' "edited …"
  // caption.
  agentPrompt: text(`agent_prompt`).notNull().default(``),
  agentPromptUpdatedAt: timestamp(`agent_prompt_updated_at`, { withTimezone: true }),
  // #EXP-1713 — set by `imports.commit`: where this team came from (`{importId,
  // desktopId, name, importedAt}`, a Local desktop shared as a team). NULL for
  // every team made in the app. SERVER-ONLY: behind the teams shape allowlist.
  importedFrom: jsonb(`imported_from`),
  // #EXP-1720 (agent-settings.json `assistant`): `team` | `personal` (a
  // server-only varchar). A PERSONAL team = one per member
  // (`owner_id`), holding their global Assistant and its conversation: no
  // team_members row (the owner counts as its member: lib/auth/membership.ts),
  // no billing, no invites, never in the teams shape or a switcher.
  // SERVER-ONLY, behind the teams shape allowlist.
  kind: varchar({ length: 16 }).notNull().default(`team`),
  ownerId: text(`owner_id`).references(() => users.id, { onDelete: `cascade` }),
  // #EXP-1730 (one-tree model): the team's LEAD Assistant, the one every
  // member's Assistant reports to. NULL = none picked. Synced; owners write it.
  leadAssistantId: uuid(`lead_assistant_id`).references((): AnyPgColumn => agents.id, {
    onDelete: `set null`,
  }),
  // #EXP-2593 (agent-settings.json `rotationAccounts`): the agent logins (by
  // name) a run of this team may be moved onto by its device's account
  // rotation; empty = any. SERVER-ONLY like `agent_prompt`: behind the teams
  // shape allowlist, read through `teams.getRotationAccounts` (members),
  // written through `teams.update` (owners).
  rotationAccounts: text(`rotation_accounts`).array().notNull().default(sql`'{}'::text[]`),
  ...timestamps,
}, (table) => [
  uniqueIndex(`uniq_teams_personal_owner`).on(table.ownerId).where(sql`kind = 'personal'`),
  index(`idx_teams_previous_slugs`).using(`gin`, table.previousSlugs),
])

// Better Auth's Drizzle adapter resolves models by snake_case key, so this
// must be exported as `creem_subscriptions` (not camelCase). It lives here
// (rather than in auth-schema.ts) so its `team_id` FK can reference
// `teams` locally — auth-schema.ts must NOT import schema.ts (that edge
// forms an eval-time circular import that crashes `createSelectSchema`).
export const creem_subscriptions = pgTable(
  `creem_subscriptions`,
  {
    id: text(`id`).primaryKey(),
    productId: text(`product_id`).notNull(),
    // The BUYER (the Creem customer whose card is charged). NULLABLE + `set
    // null` on purpose (REV2-55): a subscription belongs to the TEAM, not to
    // the person who happened to pay for it, so it must survive the purchaser
    // deleting their account — the old `cascade` silently destroyed a surviving
    // team's billing row (and with it the local billing history) the moment the
    // buyer left. Remaining owners keep managing the subscription through the
    // team-scoped billing router; `reference_id` is only the buyer attribution
    // used by getUserPlan's free-tier owned-team guard.
    referenceId: text(`reference_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    creemCustomerId: text(`creem_customer_id`),
    // ONE row per Creem subscription, and the key never changes once set:
    // the unique index below plus the reject_creem_subscription_rekey trigger
    // (REV-12). Without the trigger, the Creem plugin's webhook persistence
    // could RE-KEY an existing row — its subscription-event fallback matches
    // by creem_customer_id when the id lookup misses and then writes the new
    // id onto whatever row it found, silently merging two paying
    // subscriptions into one local row.
    creemSubscriptionId: text(`creem_subscription_id`),
    creemOrderId: text(`creem_order_id`),
    // v5 per-seat binding: a subscription belongs to exactly one team, and
    // `seats` is the purchased quantity (Creem checkout `units`). Both are
    // bound from checkout metadata on the webhook path
    // (lib/billing/creem-binding.ts); the plugin's own persistence never
    // writes these columns, and the re-key protections above keep a later
    // webhook update from re-pointing the row's KEY out from under the
    // binding. `set null` keeps the billing history row if the team is
    // deleted.
    teamId: uuid(`team_id`).references(() => teams.id, {
      onDelete: `set null`,
    }),
    seats: integer(`seats`).default(1).notNull(),
    status: text(`status`)
      .$defaultFn(() => `pending`)
      .notNull(),
    periodStart: timestamp(`period_start`),
    periodEnd: timestamp(`period_end`),
    cancelAtPeriodEnd: boolean(`cancel_at_period_end`)
      .$defaultFn(() => false)
      .notNull(),
    createdAt: timestamp(`created_at`)
      .$defaultFn(() => /* @__PURE__ */ new Date())
      .notNull(),
    updatedAt: timestamp(`updated_at`)
      .$defaultFn(() => /* @__PURE__ */ new Date())
      .notNull(),
  },
  (table) => [
    uniqueIndex(`uniq_creem_subscriptions_creem_subscription_id`).on(
      table.creemSubscriptionId
    ),
  ]
)

export const teamMembers = pgTable(
  `team_members`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    role: teamMemberRoleEnum().notNull().default(`member`),
    ...timestamps,
  },
  (table) => [
    unique().on(table.teamId, table.userId),
    index(`idx_team_members_user`).on(table.userId),
  ]
)

export const teamInvites = pgTable(
  `team_invites`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    invitedById: text(`invited_by_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    role: teamMemberRoleEnum().notNull().default(`member`),
    token: varchar({ length: 255 }).notNull().unique(),
    // Optional recipient address (EXP-188 invite-by-email). Display metadata
    // only — accept() stays token-bound, never recipient-bound.
    email: varchar({ length: 255 }),
    // EXP-630: the placeholder member this email invite created up front
    // (users.placeholder_at) — already on the roster, assignable and
    // attributable before the person joins. accept() claims it: the accepting
    // account IS the placeholder (signed in through its email) or absorbs it
    // (attributions move to the accepter, the placeholder row goes).
    // Cascades: revoking keeps the row, deleting the placeholder drops the
    // invite. Synced (team-invites shape) so member lists can badge the row.
    placeholderUserId: text(`placeholder_user_id`).references(
      () => users.id,
      { onDelete: `cascade` }
    ),
    acceptedAt: timestamp(`accepted_at`, { withTimezone: true }),
    // EXP-1076: when the invite LINK was issued (mail attempted, or the token
    // handed to the owner). NULL = the roster row exists but nobody was ever
    // invited — the import's placeholder members (Settings → Members shows
    // "Not invited" with a "Send invite" action). Such rows are also stamped
    // `expires_at = created_at`, so every expiry-based reader (accept, seat
    // counts, pending lists) already treats them as dead.
    sentAt: timestamp(`sent_at`, { withTimezone: true }),
    expiresAt: timestamp(`expires_at`, { withTimezone: true }).notNull(),
    ...timestamps,
  },
  (table) => [
    index(`idx_team_invites_team`).on(table.teamId),
    index(`idx_team_invites_placeholder_user`).on(table.placeholderUserId),
  ]
)

export const boards = pgTable(
  `boards`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    name: varchar({ length: 255 }).notNull(),
    slug: varchar({ length: 255 }).notNull(),
    // Uppercase, letter-led, max 4 chars (REV-4 — was 10; migration 0069
    // truncated longer ones). Unique per team so `{PREFIX}-{number}`
    // identifiers stay team-unique — reviews/mentions/branches resolve
    // issues by bare identifier.
    prefix: varchar({ length: 4 }).notNull(),
    // #EXP-2767 (renames.json): the slugs and prefixes this board went by
    // before, oldest first. A rename appends the old one (the
    // `boards_previous_names` trigger, so a SQL edit counts too; a prefix
    // change also rewrites the board's issue identifiers). `/boards/<old>`
    // links and `<OLD>-<n>` identifiers keep resolving to this board; no
    // other board of the team may take them. Synced (boards shape).
    previousSlugs: text(`previous_slugs`).array().notNull().default(sql`'{}'::text[]`),
    previousPrefixes: text(`previous_prefixes`).array().notNull().default(sql`'{}'::text[]`),
    color: varchar({ length: 7 }).notNull().default(`#6366f1`),
    // Curated display icon (boardIconValues in domain.ts / the domain
    // contract). NULL = clients derive a fallback from repo presence.
    icon: text(),
    // #EXP-2171: the board's DEFAULT repository (Board settings › Default
    // repository): a chat started from one of its issues with no pick, no
    // live PR of the issue elsewhere, uses it (coding-readiness.json
    // `chatRepo`). Not a link: an issue's PRs may live in any repository of
    // the team. Nullable; `set null`: removing a repository clears the
    // default of the boards naming it (after a confirm). One repo may be
    // several boards' default (monorepo).
    repositoryId: uuid(`repository_id`).references(() => repositories.id, {
      onDelete: `set null`,
    }),
    // EXP-712: the branch THIS board's coding sessions branch from and its PRs
    // target. NULL = follow the repo (its team-pinned `default_branch_override`,
    // else GitHub's default). Lets two boards on one repo develop on
    // different branches (release/1.x vs main). Synced (boards shape); reset
    // to NULL whenever the board is retargeted to another repo.
    defaultBranch: text(`default_branch`),
    sortOrder: doublePrecision(`sort_order`).notNull().default(0),
    // Soft-delete (trash) marker. Non-null = trashed; the purge sweep hard-deletes
    // it (cascade) once deletedAt + BOARD_TRASH_RETENTION_MS has passed. Purge
    // time is computed, never stored (constant retention). Trashed boards drop
    // out of every membership/public scope but keep their rows for restore.
    deletedAt: timestamp(`deleted_at`, { withTimezone: true }),
    // Archive marker (EXP-500) — the non-purging sibling of deletedAt. Non-null
    // = archived: the board and every one of its issues drop out of the Electric
    // shapes and of every server read surface, exactly like the trash, but
    // NOTHING ever deletes them. Owners bring a board back with boards.unarchive.
    // Archiving previously shipped as a SYNCED column each client filtered by
    // hand and was deleted for leaking (REV2-103); it is server-side now.
    archivedAt: timestamp(`archived_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    unique().on(table.teamId, table.slug),
    // Duplicate prefixes minted colliding identifiers (two boards' WEB-7);
    // like the slug, a trashed board keeps its prefix reserved until purge.
    unique().on(table.teamId, table.prefix),
    index(`idx_boards_repository`).on(table.repositoryId),
    // Serves the purge sweep + trash-aware shape filter; near-empty in steady
    // state (only trashed rows are indexed).
    index(`idx_boards_deleted`)
      .on(table.deletedAt)
      .where(sql`deleted_at IS NOT NULL`),
    // Serves boards.listArchived; near-empty in steady state, like the trash
    // index above (only archived rows are indexed).
    index(`idx_boards_archived`)
      .on(table.archivedAt)
      .where(sql`archived_at IS NOT NULL`),
  ]
)

export const issues = pgTable(
  `issues`,
  {
    id: uuidPk(),
    boardId: uuid(`board_id`)
      .notNull()
      .references(() => boards.id, { onDelete: `cascade` }),
    // Trigger-denormalized from the board (populate_issue_board_context —
    // writers pass the value they already resolved for auth, the trigger
    // overwrites with board-derived truth) so the issues Electric shape can be
    // TEAM-scoped: a per-user board-id where clause rotated the shape identity
    // on every board create/trash in ANY of the user's teams (REV2-5).
    // Server-only — excluded from the shape via its columns allowlist (native
    // schemas don't carry it).
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // Mirrors of the parent board's deleted_at / archived_at, maintained by
    // populate_issue_board_context on insert/move and fanned out by
    // propagate_board_deleted_at / propagate_board_archived_at on
    // trash/restore and archive/unarchive. Lets the shape's hide filters be
    // the STATIC predicates `board_deleted_at IS NULL` +
    // `board_archived_at IS NULL` instead of a per-request board-id list
    // (REV2-5, EXP-500). Server-only, shape-excluded.
    boardDeletedAt: timestamp(`board_deleted_at`, { withTimezone: true }),
    boardArchivedAt: timestamp(`board_archived_at`, { withTimezone: true }),
    number: integer().notNull().default(0),
    identifier: varchar({ length: 20 }).notNull().default(``),
    title: varchar({ length: 500 }).notNull(),
    // Plain GFM markdown (was jsonb `{ text }`).
    description: text(),
    // Narrowed to the app vocabulary: the PG type also carries the orphan
    // `todo` label (EXP-685) that no row holds any more.
    status: issueStatusEnum().$type<IssueStatus>().notNull().default(`backlog`),
    // EXP-314: the precise per-team status row; `status` above stays the
    // dual-written builtin anchor. NULLABLE + SET NULL so a status delete or
    // team cascade can never wedge an issue; the populate_issue_status_id
    // trigger derives it for enum-only writers and clients fall back to the
    // anchor when it's NULL/unresolvable.
    statusId: uuid(`status_id`).references(() => issueStatuses.id, {
      onDelete: `set null`,
    }),
    priority: issuePriorityEnum().notNull().default(`none`),
    assigneeId: text(`assignee_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    // #EXP-1383: an issue assigned to a team AGENT instead of a person.
    // Mutually exclusive with `assignee_id` (issues_single_assignee_check).
    // SYNCED.
    assigneeAgentId: uuid(`assignee_agent_id`).references(
      (): AnyPgColumn => agents.id,
      { onDelete: `set null` }
    ),
    // NULLABLE: widget-filed feedback issues have no user creator (EXP: the
    // synthetic per-widget bot user was removed). `set null` (not cascade):
    // deleting a user now leaves their authored issues in place with a null
    // creator instead of erasing them.
    creatorId: text(`creator_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    // Where the issue came from: `user` (a signed-in member filed it — the
    // default) or `widget` (filed anonymously through the embeddable feedback
    // widget; pairs with a null creator_id). Clients key the "Feedback widget"
    // origin off this.
    source: issueSourceEnum().notNull().default(`user`),
    // #EXP-1383: the agent whose session created the issue (`creator_id`
    // keeps the member behind it). SYNCED.
    creatorAgentId: uuid(`creator_agent_id`).references(
      (): AnyPgColumn => agents.id,
      { onDelete: `set null` }
    ),
    // VAPP-229 (via-app.json): the app whose exposed tool or automation
    // created it (the apps broker's server-side context, never input);
    // reads "via <app>" ×4. NULL = a person's or agent's own write. SYNCED.
    viaAppId: uuid(`via_app_id`).references((): AnyPgColumn => apps.id, {
      onDelete: `set null`,
    }),
    dueDate: date(`due_date`),
    // EXP-630: story points. A plain non-negative integer (Linear's
    // fibonacci/linear/t-shirt scales all import as their point value);
    // NULL = not estimated. SYNCED (appended to the issues shape allowlist).
    estimate: integer(),
    sortOrder: doublePrecision(`sort_order`).notNull().default(0),
    completedAt: timestamp(`completed_at`, { withTimezone: true }),
    // Duplicate resolution: this issue is a duplicate of the canonical issue.
    // 1:1 (no relation graph); pairs with status='duplicate'.
    duplicateOfId: uuid(`duplicate_of_id`).references(
      (): AnyPgColumn => issues.id,
      { onDelete: `set null` }
    ),
    // EXP-1231: the issue DRAFT this issue was created from (`issues.create
    // ({ draftId })` consumed that `issue_drafts` row in the same
    // transaction). No FK: the draft row is gone by the time this is
    // written. SYNCED, so a draft page still open on another client sees
    // "created elsewhere" and lands on this issue instead of resurrecting
    // the draft; `issueDrafts.upsert` refuses a consumed id.
    draftId: uuid(`draft_id`),
    // #EXP-1797 (issue-lifecycle.json `trash`): the issue's own trash.
    // Non-null = deleted: hidden from the issues shape (static predicate
    // `deleted_at IS NULL`) and every read; its child rows' board_deleted_at
    // mirror carries it (propagate_issue_deleted_at). Nothing cascades until
    // the trash sweep purges it after the retention window or an owner
    // deletes it forever. `deleted_by` = the member, `deleted_by_agent_id` =
    // the acting agent (null for a person). Server-only, shape-excluded.
    deletedAt: timestamp(`deleted_at`, { withTimezone: true }),
    deletedBy: text(`deleted_by`).references(() => users.id, {
      onDelete: `set null`,
    }),
    deletedByAgentId: uuid(`deleted_by_agent_id`).references(
      (): AnyPgColumn => agents.id,
      { onDelete: `set null` }
    ),
    ...timestamps,
  },
  (table) => [
    index(`idx_issues_board_status`).on(table.boardId, table.status),
    // #EXP-1797: the trash sweep + issues.listDeleted; only trashed rows.
    index(`idx_issues_deleted`)
      .on(table.teamId, table.deletedAt)
      .where(sql`deleted_at IS NOT NULL`),
    // The deleted_by / deleted_by_agent_id SET NULL sweeps on a user or
    // agent delete (partial: only trashed rows carry them).
    index(`idx_issues_deleted_by`)
      .on(table.deletedBy)
      .where(sql`deleted_by IS NOT NULL`),
    index(`idx_issues_deleted_by_agent`)
      .on(table.deletedByAgentId)
      .where(sql`deleted_by_agent_id IS NOT NULL`),
    // EXP-1231: "was this draft already created?" — the upsert guard and
    // the clients' created-elsewhere lookup. Partial — most issues have none.
    index(`idx_issues_draft_id`)
      .on(table.draftId)
      .where(sql`draft_id IS NOT NULL`),
    index(`idx_issues_team`).on(table.teamId),
    index(`idx_issues_assignee`).on(table.assigneeId),
    index(`idx_issues_assignee_agent`)
      .on(table.assigneeAgentId)
      .where(sql`assignee_agent_id IS NOT NULL`),
    check(
      `issues_single_assignee_check`,
      sql`assignee_id IS NULL OR assignee_agent_id IS NULL`
    ),
    index(`idx_issues_creator`).on(table.creatorId),
    index(`idx_issues_due_date`).on(table.dueDate),
    // The duplicate_of_id SET NULL RI trigger fires on every issue delete;
    // without this it seq-scans issues per deleted row inside the cascade.
    index(`idx_issues_duplicate_of`)
      .on(table.duplicateOfId)
      .where(sql`duplicate_of_id IS NOT NULL`),
    // Serves the status_id FK's SET NULL sweep and the statuses.delete
    // reassignment scan (same rationale as idx_issues_duplicate_of).
    index(`idx_issues_status_id`)
      .on(table.statusId)
      .where(sql`status_id IS NOT NULL`),
    // Backstop under generate_issue_number()'s counter allocator (see
    // issue_number_counters below): any residual allocation race fails loudly
    // instead of committing two issues with the same identifier.
    uniqueIndex(`uniq_issues_board_number`).on(table.boardId, table.number),
    // Serves issues.search's FTS branch (REV-14). The expression must stay
    // byte-identical to the query's tsvector expression in
    // apps/web/src/lib/issue-search-sql.ts (ISSUE_TSVECTOR) —
    // Postgres matches index and predicate on the parse tree, and 'english'
    // is pinned because the session default config is not immutable.
    index(`idx_issues_fts`).using(
      `gin`,
      sql`to_tsvector('english', coalesce(${table.title}, '') || ' ' || coalesce(${table.description}, ''))`
    ),
  ]
)

// Per-board monotonic issue-number allocator — server-only, NEVER
// Electric-synced (no shape proxy). The
// generate_issue_number() trigger (custom trigger file, re-applied at every
// boot by bootstrap-cloud applyCustomSql) increments this row under its row
// lock: serializes concurrent inserts (no duplicate numbers) and never
// decreases (deleting the top-numbered issue can't recycle its identifier —
// #PREFIX-n mentions and exp/PREFIX-n branches stay unambiguous). Keyed 1:1 by
// board on purpose (deliberate deviation from the uuid-surrogate-PK
// convention). No zod/insert-schema exports — no TS code queries it; only the
// trigger touches it.
export const issueNumberCounters = pgTable(`issue_number_counters`, {
  boardId: uuid(`board_id`)
    .primaryKey()
    .references(() => boards.id, { onDelete: `cascade` }),
  counter: integer().notNull(),
  ...timestamps,
})

export const labels = pgTable(
  `labels`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    name: varchar({ length: 255 }).notNull(),
    color: varchar({ length: 7 }).notNull().default(`#6366f1`),
    sortOrder: doublePrecision(`sort_order`).notNull().default(0),
    ...timestamps,
  },
  (table) => [
    index(`idx_labels_team`).on(table.teamId),
    // One label per (team, name), case-insensitive — labels.create/update
    // pre-check and map its violation to a readable CONFLICT (EXP-254).
    uniqueIndex(`uniq_labels_team_name_ci`).on(
      table.teamId,
      sql`lower(${table.name})`
    ),
  ]
)

// EXP-314 — per-team custom issue statuses (Linear-style), grouped into the
// fixed issue_status_category set. Every team carries 6 locked builtin rows
// (builtin_key != NULL, seeded by the seed_builtin_issue_statuses trigger and
// the migration backfill; values mirror contract.json issueStatusDefaults) —
// not renamable, not recolorable, not deletable; customs (builtin_key NULL)
// are member-managed. `issues.status_id` points here while `issues.status`
// keeps the dual-written builtin ANCHOR (CATEGORY_ANCHOR in domain.ts) so
// every enum-keyed subsystem and old client keeps working.
export const issueStatuses = pgTable(
  `issue_statuses`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // Immutable after create (router-enforced — no update path accepts it).
    category: issueStatusCategoryEnum().notNull(),
    name: varchar({ length: 255 }).notNull(),
    color: varchar({ length: 7 }).notNull(),
    sortOrder: doublePrecision(`sort_order`).notNull().default(0),
    // NULL = custom status; non-null marks the locked builtin row for that
    // enum value (at most one per team).
    builtinKey: issueStatusEnum(`builtin_key`).$type<IssueStatus>(),
    ...timestamps,
  },
  (table) => [
    index(`idx_issue_statuses_team`).on(table.teamId),
    // One status per (team, name), case-insensitive — statuses.create/update
    // pre-check and map its violation to a readable CONFLICT (labels pattern).
    uniqueIndex(`uniq_issue_statuses_team_name_ci`).on(
      table.teamId,
      sql`lower(${table.name})`
    ),
    uniqueIndex(`uniq_issue_statuses_team_builtin`)
      .on(table.teamId, table.builtinKey)
      .where(sql`builtin_key IS NOT NULL`),
  ]
)

export const issueLabels = pgTable(
  `issue_labels`,
  {
    issueId: uuid(`issue_id`)
      .notNull()
      .references(() => issues.id, { onDelete: `cascade` }),
    labelId: uuid(`label_id`)
      .notNull()
      .references(() => labels.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // Denormalized from issue→board by populate_issue_child_board_id so the
    // trash fan-out can target a board's child rows (Electric where clauses
    // are single-table).
    boardId: uuid(`board_id`)
      .notNull()
      .references(() => boards.id, { onDelete: `cascade` }),
    // Mirrors of the parent board's deleted_at / archived_at
    // (trigger-maintained, REV2-5 + EXP-500) — the shape's static trash and
    // archive predicates. Server-only, shape-excluded.
    boardDeletedAt: timestamp(`board_deleted_at`, { withTimezone: true }),
    boardArchivedAt: timestamp(`board_archived_at`, { withTimezone: true }),
  },
  (table) => [
    primaryKey({ columns: [table.issueId, table.labelId] }),
    index(`idx_issue_labels_label`).on(table.labelId),
    index(`idx_issue_labels_team`).on(table.teamId),
    index(`idx_issue_labels_board`).on(table.boardId),
  ]
)

// EXP-736 issue relations. One row per (issue, related, type) in the
// CANONICAL direction (see domain.ts issueRelationTypeValues); the source
// column is named `issue_id` so the shared populate_issue_child_* triggers
// derive team/board + the trash/archive mirrors from the SOURCE issue's board
// unchanged. Synced as the 20th shape (mirrors excluded by the allowlist).
export const issueRelations = pgTable(
  `issue_relations`,
  {
    id: uuidPk(),
    issueId: uuid(`issue_id`)
      .notNull()
      .references(() => issues.id, { onDelete: `cascade` }),
    relatedIssueId: uuid(`related_issue_id`)
      .notNull()
      .references(() => issues.id, { onDelete: `cascade` }),
    type: issueRelationTypeEnum().notNull(),
    source: issueRelationSourceEnum().notNull().default(`user`),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    boardId: uuid(`board_id`)
      .notNull()
      .references(() => boards.id, { onDelete: `cascade` }),
    boardDeletedAt: timestamp(`board_deleted_at`, { withTimezone: true }),
    boardArchivedAt: timestamp(`board_archived_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    uniqueIndex(`uniq_issue_relations_pair_type`).on(
      table.issueId,
      table.relatedIssueId,
      table.type
    ),
    index(`idx_issue_relations_related`).on(table.relatedIssueId),
    index(`idx_issue_relations_team`).on(table.teamId),
    index(`idx_issue_relations_board`).on(table.boardId),
    check(
      `chk_issue_relations_not_self`,
      sql`${table.issueId} <> ${table.relatedIssueId}`
    ),
  ]
)

export const comments = pgTable(
  `comments`,
  {
    id: uuidPk(),
    issueId: uuid(`issue_id`)
      .notNull()
      .references(() => issues.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // Denormalized from issue→board (populate_issue_child_board_id) so the
    // trash fan-out can target a board's child rows.
    boardId: uuid(`board_id`)
      .notNull()
      .references(() => boards.id, { onDelete: `cascade` }),
    // Mirrors of the parent board's deleted_at / archived_at
    // (trigger-maintained, REV2-5 + EXP-500) — the shape's static trash and
    // archive predicates. Server-only, shape-excluded.
    boardDeletedAt: timestamp(`board_deleted_at`, { withTimezone: true }),
    boardArchivedAt: timestamp(`board_archived_at`, { withTimezone: true }),
    // SLOP-4: NULLABLE — a widget reporter's words (`source = reporter`)
    // have no users row behind them; the card names the submission's
    // reporter (widgets.submissionForIssue) or "Anonymous visitor".
    authorId: text(`author_id`).references(() => users.id, {
      onDelete: `cascade`,
    }),
    // EXP-741: the top-level comment this one replies to — ONE level deep
    // (`comments.create` flattens a reply-to-a-reply onto the root), same
    // issue. NULL = a top-level comment. SET NULL, never cascade: deleting a
    // root must not delete a teammate's reply (EXP-398 — nobody deletes
    // someone else's words), and the same goes for the account-deletion
    // cascade off `author_id`. An orphaned reply FLATTENS to a top-level card:
    // every client's nesting helper already renders a reply whose parent is
    // missing as top-level (lib/comment-replies.ts, iOS CommentReplies,
    // Android TimelineCollapse, desktop timeline.rs).
    parentId: uuid(`parent_id`).references((): AnyPgColumn => comments.id, {
      onDelete: `set null`,
    }),
    // EXP-741: `mcp` when an agent posted it over MCP (the card header shows
    // "via MCP"); stamped server-side from the MCP context, never by input.
    // SLOP-4: `reporter` when the widget reporter wrote it through their
    // magic-link page (author_id NULL, body server-escaped GFM).
    source: commentSourceEnum().notNull().default(`user`),
    // #EXP-1383: the agent whose session wrote it (`author_id` keeps the
    // member behind it); the card names the agent. SYNCED.
    authorAgentId: uuid(`author_agent_id`).references(
      (): AnyPgColumn => agents.id,
      { onDelete: `set null` }
    ),
    // #VAPP-186: the app whose MCP tool wrote it (/api/mcp/apps runs it as
    // the calling member, `source` mcp): the caption reads "via <app>"
    // instead of "via MCP". Stamped by the broker, never by input; a
    // deleted app falls back to "via MCP". SYNCED.
    viaAppId: uuid(`via_app_id`).references((): AnyPgColumn => apps.id, {
      onDelete: `set null`,
    }),
    // SLOP-4: who may read it. `team` (default) never leaves the team;
    // `reporter` shows on the reporter's magic-link page and, from a member,
    // is emailed to the submission's reporter address. Reporter-written rows
    // are always `reporter`. Synced (every member sees both).
    audience: commentAudienceEnum().notNull().default(`team`),
    // SLOP-4: the outbound email that carried a member's reporter-audience
    // reply (audit; NULL for team comments, reporter rows and no-transport
    // sends). Server-only, shape-excluded.
    emailDeliveryId: uuid(`email_delivery_id`).references(
      () => emailDeliveries.id,
      { onDelete: `set null` }
    ),
    // Plain GFM markdown (was jsonb `{ text }`).
    body: text().notNull(),
    editedAt: timestamp(`edited_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    index(`idx_comments_issue`).on(table.issueId),
    index(`idx_comments_team`).on(table.teamId),
    index(`idx_comments_board`).on(table.boardId),
    index(`idx_comments_parent`).on(table.parentId),
    // Serves issues.search's comment-body FTS branch (REV-14) — its twin
    // lives in apps/web/src/lib/issue-search-sql.ts, not trpc/issues.ts. Same
    // byte-identical-expression contract as idx_issues_fts.
    index(`idx_comments_body_fts`).using(
      `gin`,
      sql`to_tsvector('english', ${table.body})`
    ),
  ]
)


export const attachments = pgTable(
  `attachments`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // NULLABLE since EXP-878: a row is owned by EITHER an issue OR an issue
    // draft (`attachments_owner_check`). Draft rows (`draft_id` set, issue_id
    // and board_id NULL) are reparented to the created issue by
    // `issues.create({ draftId })` and die with the draft (cascade + S3
    // reclaim in `issueDrafts.delete`). The attachments SHAPE excludes them
    // (`issue_id IS NOT NULL`), so the natives' non-optional issueId holds.
    issueId: uuid(`issue_id`).references(() => issues.id, {
      onDelete: `cascade`,
    }),
    // Denormalized from issue→board (populate_issue_child_board_id) so the
    // trash fan-out can target a board's child rows. Attachment byte reads
    // are member-only too (EXP-180). NULL on draft rows: their board is the
    // draft's, and the trash purge collects them through issue_drafts.
    boardId: uuid(`board_id`).references(() => boards.id, {
      onDelete: `cascade`,
    }),
    // EXP-878: the owning draft. Cascade: deleting the draft removes the row
    // (the router reclaims the blob after commit).
    draftId: uuid(`draft_id`).references(() => issueDrafts.id, {
      onDelete: `cascade`,
    }),
    // EXP-1291: the conversation message the file rides (`sessions.send
    // ({attachmentIds})` claims eager uploads; replaces session_attachments).
    // NULL on all three owners = an upload not yet sent (the orphan sweep
    // reclaims it after the grace window). Never synced (the attachments
    // shape keeps `issue_id IS NOT NULL`); bytes via /api/attachments/{id}.
    messageId: uuid(`message_id`).references((): AnyPgColumn => messages.id, {
      onDelete: `cascade`,
    }),
    // Mirrors of the parent board's deleted_at / archived_at
    // (trigger-maintained, REV2-5 + EXP-500) — the shape's static trash and
    // archive predicates. Server-only, shape-excluded.
    boardDeletedAt: timestamp(`board_deleted_at`, { withTimezone: true }),
    boardArchivedAt: timestamp(`board_archived_at`, { withTimezone: true }),
    commentId: uuid(`comment_id`).references(() => comments.id, {
      onDelete: `set null`,
    }),
    // NULLABLE: widget screenshot attachments have no user uploader (the
    // synthetic per-widget bot user was removed). `set null` on user delete
    // (REV2-36): an attachment is embedded in an issue description or comment
    // as `![alt](/api/attachments/{id})`, and those bodies survive the
    // uploader's account deletion (issues.creator_id is `set null`, and any
    // member may embed an image into a teammate's issue) — cascading the
    // attachment away left permanently broken images in content the deletion
    // was never supposed to touch. Blobs are only reclaimed for the teams the
    // deletion itself destroys (lib/account-deletion.ts).
    uploaderId: text(`uploader_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    filename: varchar({ length: 500 }).notNull(),
    contentType: varchar(`content_type`, { length: 255 }).notNull(),
    sizeBytes: bigint(`size_bytes`, { mode: `number` }).notNull(),
    storageKey: text(`storage_key`).notNull(),
    url: text().notNull(),
    // Intrinsic pixel dimensions, probed at upload time. Nullable so legacy
    // rows and attachments whose format we can't measure stay valid; clients
    // use them to reserve aspect-ratio space and avoid layout shift.
    width: integer(),
    height: integer(),
    // EXP-824: inline video/audio. `duration_ms` is probed from the MP4/MOV
    // header at upload (or supplied by the normalising client for containers
    // the server does not parse); the poster frame is a SECOND blob keyed by
    // `poster_storage_key` on the same row (never its own attachments row, so
    // it can't be swept as an unreferenced image and dies with its video —
    // every reclaim path collects both keys via `attachmentStorageKeys`).
    // Served by the byte route as `/api/attachments/{id}?poster=1`.
    durationMs: integer(`duration_ms`),
    posterStorageKey: text(`poster_storage_key`),
    // The poster blob's byte size, so the team storage budget counts it
    // (`getTeamUsage` sums it beside `size_bytes`). SERVER-ONLY: not in the
    // attachments shape allowlist. NULL when the row has no poster.
    posterSizeBytes: integer(`poster_size_bytes`),
    // EXP-1247: uploaded through a FILE/paperclip path, so the row lists in
    // Files even when its type would inline (an image picked as a file); the
    // unreferenced-image sweep exempts it. Image button / paste / drop = false.
    asFile: boolean(`as_file`).notNull().default(false),
    // VAPP-221 (eApps R7): uploaded for this app's records (`POST
    // /api/apps/{id}/files`). No other owner: a record references it by
    // `/api/attachments/{id}` in an `attachment` field, and the records
    // service accepts only refs to rows of the record's own app and team.
    // The app-file sweep reclaims a row no record of its app references
    // (a trashed record still does, until the trash purge). `set null` on
    // the app's deletion hands it to the orphan sweep. Never synced.
    appId: uuid(`app_id`).references((): AnyPgColumn => apps.id, {
      onDelete: `set null`,
    }),
    // #EXP-2115 (SERVER-ONLY, no shape): the Storage sweep marked this
    // unreferenced issue image; it stays readable, a read or a reference
    // found by the purge (30 days) clears the mark (lib/swept-images.ts).
    sweptAt: timestamp(`swept_at`, { withTimezone: true }),
    // #EXP-1730 (one-tree model): a RESULT, the session that filed it
    // (a Guide picture). Not an owner (`attachments_owner_check`): a result
    // also names its issue. SYNCED. #FEED-425: also a LOOSE upload's
    // session, whose tree may read it (never synced: no issue).
    sessionId: uuid(`session_id`).references((): AnyPgColumn => sessions.id, {
      onDelete: `set null`,
    }),
    // #EXP-2969 (sealed-file.json), SERVER-ONLY: the stored object is a file
    // the sender encrypted; its key, name and type are inside the message
    // that carries it. Never an issue's, a draft's, a comment's or an app's.
    sealed: boolean().notNull().default(false),
    // #EXP-2969, SERVER-ONLY (lib/replaced-uploads.ts): the sealed file that
    // was sent in place of this readable upload, and when: said by the sender
    // alone. `removing_at` = decided, nobody can use it any more; the row
    // stays until the storage confirms that the object is gone.
    replacedBy: uuid(`replaced_by`).references((): AnyPgColumn => attachments.id, {
      onDelete: `set null`,
    }),
    replacedAt: timestamp(`replaced_at`, { withTimezone: true }),
    removingAt: timestamp(`removing_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    index(`idx_attachments_replaced`)
      .on(table.replacedBy)
      .where(sql`replaced_by IS NOT NULL`),
    index(`idx_attachments_removing`)
      .on(table.removingAt)
      .where(sql`removing_at IS NOT NULL`),
    index(`idx_attachments_session`)
      .on(table.sessionId)
      .where(sql`session_id IS NOT NULL`),
    index(`idx_attachments_swept`)
      .on(table.sweptAt)
      .where(sql`swept_at IS NOT NULL`),
    index(`idx_attachments_app`)
      .on(table.appId)
      .where(sql`app_id IS NOT NULL`),
    check(
      `attachments_owner_check`,
      sql`num_nonnulls(issue_id, draft_id, message_id) <= 1`
    ),
    check(
      `attachments_sealed_check`,
      sql`NOT sealed OR num_nonnulls(issue_id, draft_id, comment_id, app_id) = 0`
    ),
    index(`idx_attachments_issue`).on(table.issueId),
    index(`idx_attachments_team`).on(table.teamId),
    index(`idx_attachments_board`).on(table.boardId),
    // EXP-878: the draft FK cascade + the reparent UPDATE. Partial — most
    // attachments belong to issues.
    index(`idx_attachments_message`)
      .on(table.messageId)
      .where(sql`message_id IS NOT NULL`),
    index(`idx_attachments_draft`)
      .on(table.draftId)
      .where(sql`draft_id IS NOT NULL`),
    // The comment_id SET NULL RI trigger fires on every comment delete.
    // Partial — most attachments aren't comment-embedded.
    index(`idx_attachments_comment`)
      .on(table.commentId)
      .where(sql`comment_id IS NOT NULL`),
  ]
)


// One row per (token, user): several accounts signed in on one device each
// keep their own registration of the shared FCM device token, so pushes reach
// every account instead of only the most recently registered one. Dead-row
// cleanup deletes by capability: the relay answers 410/401 for a gone install
// or revoked capability.
export const fcmTokens = pgTable(
  `fcm_tokens`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    token: text().notNull(),
    platform: varchar({ length: 20 }).notNull(),
    // The push relay's accountless mode (EXP-1428): the device's capability
    // (`cap_…`, minted by the relay for its install) and its X25519 push
    // public key (base64url, 32 bytes). Every registration sets both since
    // NEW-14 (pushTokens.register requires them) and every push is sealed
    // via POST /push; a leftover bare row from an older build is never
    // pushed and ages out via lib/fcm-token-sweep.ts. Server-only: no shape
    // syncs this table.
    relayCapability: text(`relay_capability`),
    pushPublicKey: text(`push_public_key`),
    // #EXP-1639 (live-activity.json): the build draws Live Activities / Live
    // Updates (iOS: it set its push-to-start token on the relay install).
    liveActivities: boolean(`live_activities`).notNull().default(false),
    // The sign-in that registered it: it ends with that one.
    signInId: text(`sign_in_id`),
    ...timestamps,
  },
  (table) => [
    unique().on(table.token, table.userId),
    // Per-recipient push lookups (fcm.ts, push-tokens router) filter by user;
    // the (token, user_id) unique can't serve them.
    index(`idx_fcm_tokens_user`).on(table.userId),
  ]
)

// #EXP-1639 (live-activity.json): one followed session on one push
// registration: what was last sent, so the sync pushes only a change, and
// the relay's per-activity id the phone registered (iOS; null until then and
// on Android). Server-only: no shape syncs this table.
export const liveActivityFollows = pgTable(
  `live_activity_follows`,
  {
    id: uuidPk(),
    sessionId: uuid(`session_id`)
      .notNull()
      .references(() => sessions.id, { onDelete: `cascade` }),
    fcmTokenId: uuid(`fcm_token_id`)
      .notNull()
      .references(() => fcmTokens.id, { onDelete: `cascade` }),
    relayActivityId: text(`relay_activity_id`),
    content: text().notNull(),
    sentAt: timestamp(`sent_at`, { withTimezone: true }).notNull(),
    ...timestamps,
  },
  (table) => [unique().on(table.sessionId, table.fcmTokenId), index(`idx_live_activity_follows_token`).on(table.fcmTokenId)]
)

// EXP-481: a device's SERVER-AUTHORITATIVE per-agent launch defaults. The
// devices row is the source of truth; the device's local settings.json is a
// converging cache (it applies server changes on heartbeat/nudge and pushes
// local edits up via devices.setLaunchDefaults with a compare-and-set on
// launch_defaults_updated_at). Inner keys are camelCase verbatim on every
// client — column mappers only rename top-level columns. Vocabulary
// validation (agent ids, model/effort sets) lives in the web app; this schema
// is structural bounds only, byte-parity with the relay online-frame shape.
export interface DeviceAgentLaunchDefaults {
  model?: string
  effort?: string
  /** EXP-1082 §6: rotate to another logged-in account of this agent when
   * the active one hits its usage wall (claude only in practice; the
   * schema just allows the key). Absent = off. Seam only: no UI yet. */
  autoRotateAccounts?: boolean
}
export interface DeviceLaunchDefaults {
  /** EXP-1158: the LAST USED agent, written by the DEVICE when a person
   * starts a run on it (clients never send it; a save without it keeps the
   * stored one). The last used ACCOUNT is that agent's `active` profile in
   * `agent_accounts`. */
  defaultAgent?: string
  /** EXP-1196: runs on this device get a local computer-use MCP server
   * (screen, click, type). Device-level, absent = off; a save without it
   * clears it, like an explicit null (every client sends the switch it
   * shows). */
  computerUse?: boolean | null
  /** EXP-1236: the model alias the run's screen-driving subagents run on
   * (contract `computerUseModel`); absent = contract
   * `deviceComputerUseDefaults.model`. A save without it clears it, as for
   * `computerUse`. */
  computerUseModel?: string | null
  /** NEW-59 / #FEED-161: the WORK SCREEN, the stable `id` of the display
   * (in the device's own `doctor.displays` list) agents drive with computer
   * use; absent / null = Auto (every display without a fullscreen app). A
   * save without it keeps the stored one, an explicit null clears it to Auto
   * (spec: domain-contract `fixtures/work-screen.json`). */
  computerUseDisplayId?: string | null
  /** #EXP-2524: the genUI model runs on this device write views with
   * (`generate_ui`): a hosted alias or `local:<id>`; absent = Off. A save
   * without it clears it, as for `computerUseModel` (spec: domain-contract
   * `fixtures/genui-model.json`). */
  genuiModel?: string | null
  /** #EXP-2524: the model `generate_ui` falls back to (`off` or a hosted
   * alias); absent = the fixture's `fallbackDefault` (haiku). Saved like
   * `genuiModel`. */
  genuiFallback?: string | null
  agents?: Record<string, DeviceAgentLaunchDefaults>
}

// EXP-484: the machine's READ-ONLY per-agent auth + usage status, collected
// locally by the device (it never holds, copies or refreshes a credential)
// and shipped on register/heartbeat. Keyed by contract `codingAgent` id;
// inner keys are camelCase verbatim on every client (column mappers only
// rename top-level columns). `checkedAt`/`fetchedAt`/`resetsAt` are ISO
// strings, `percent` is 0-100. Presentation (window selection, severity,
// freshness, captions) is hand-mirrored ×4 — web `lib/agent-usage.ts`.
export interface DeviceAgentAccount {
  signedIn: boolean
  email?: string
  plan?: string
  checkedAt?: string
  /** EXP-849: how USABLE the login is, as the device's usage probe saw it
   * (`auth status` is identity only, never health) — a probe that came back
   * Unauthorized is `needs_relogin`, a successful one `ok`, a profile that is
   * not signed in `signed_out`, and one signed in but never probed
   * `unknown`. Absent on pre-EXP-849 devices: derive it from `signedIn`
   * (true → `ok`, false → `signed_out`). */
  health?: DeviceAgentHealth
  /** EXP-792 (EXP-747 B5): every profile on the device, ≤`MAX_AGENT_PROFILES`;
   * absent on pre-profile clients. The top-level fields stay the ACTIVE
   * profile. */
  profiles?: DeviceAgentProfileEntry[]
  /** The agent CLI's installed version as the device's doctor last read it
   * (`2.1.281`). A property of the INSTALL, never of a login, so it rides
   * the top-level row only. The device settings' Update section shows it
   * beside the per-agent "Update" control. */
  version?: string
}
export interface DeviceAgentProfileEntry {
  id: string
  signedIn: boolean
  email?: string
  plan?: string
  active?: boolean
  checkedAt?: string
  /** When a sign-in or import last COMMITTED into this profile (ISO). An open
   * sign-in dialog lands when this moves. */
  lastLoginAt?: string
  /** EXP-849: this profile's own health, same vocabulary + same fallback as
   * the account's. */
  health?: DeviceAgentHealth
  /** EXP-849: this login's IDENTITY ships but its usage numbers are not
   * collected — it sits past the device's usage-probe cap
   * (`coding::agent_usage::MAX_USAGE_PROFILES`), so one heartbeat cannot fan
   * out into a probe per login. Absent = monitored. */
  unmonitored?: boolean
  usage?: DeviceAgentUsage
  /** EXP-1533: when this claude login's long-lived `claude setup-token`
   * login stops working (ISO); present while the profile holds one. */
  tokenExpiresAt?: string
  /** EXP-1626: `token` = this persisted login's usage comes from its
   * long-lived token (its browser login's refresh grant died); absent = the
   * browser login feeds it. Clients show which one is active. */
  usageSource?: `token`
}

/** EXP-849: the four health values, byte-identical with the desktop's
 * `coding::agent_accounts::AgentHealth` wire strings. The server clamp keeps
 * ONLY these (an unknown value is dropped, never a 400 — a newer device must
 * lose a field, not its whole heartbeat). */
export const deviceAgentHealthValues = [
  `ok`,
  `needs_relogin`,
  `signed_out`,
  `unknown`,
] as const
export type DeviceAgentHealth = (typeof deviceAgentHealthValues)[number]
export type DeviceAgentAccounts = Record<string, DeviceAgentAccount>

export interface DeviceUsageWindow {
  key: string
  label: string
  percent: number
  resetsAt?: string | null
}
export interface DeviceAgentUsage {
  fetchedAt?: string
  stale?: boolean
  windows: DeviceUsageWindow[]
}
export type DeviceAgentUsageMap = Record<string, DeviceAgentUsage>


// EXP-1196/1218/1219: the device's readiness report (`coding::device_doctor`),
// shipped on register + heartbeat and rendered by every client as ONE block
// (spec: domain-contract `fixtures/device-doctor.json`). The device writes
// `detail`; clients never compose it. The key/group/state/action sets below
// are the fixture's closed vocabulary, but the schema PARSES LENIENTLY: an
// unknown string is kept (length-capped) so a newer device never 400s its
// register; clients skip what they cannot name.
export const deviceDoctorKeys = [
  `git`,
  `claude`,
  `codex`,
  `computer_use`,
  `screen_recording`,
  `accessibility`,
  // NEW-78: the voice device's microphone (IDE only, Push to talk on).
  `microphone`,
  // NEW-55: whether the voice device can speak (IDE only; S-3: whenever it
  // is the member's voice device, speak-back is always on).
  `speech`,
  // S-3: the wake word's state on the voice device (IDE only, wakeWord on):
  // ok while listening, else off; `detail` = its `wakeDetail` text, which
  // every other client's Wake word row shows verbatim (voice.json).
  `wake`,
  // EXP-1375: free disk (the kept worktree rows are `worktree-<n>`, labelled).
  `disk`,
  // NEW-57: the voice device's desktop audio (IDE only, desktopAudio not off).
  `desktop_audio`,
] as const
export const deviceDoctorGroups = [
  `required`,
  `agents`,
  `computer_use`,
  `voice`,
  `storage`,
] as const
export const deviceDoctorStates = [
  `ok`,
  `action`,
  `missing`,
  `off`,
  `error`,
] as const
export const deviceDoctorActions = [
  `install`,
  `update`,
  `sign_in`,
  `grant`,
] as const
export type DeviceDoctorKey = (typeof deviceDoctorKeys)[number]
export type DeviceDoctorGroup = (typeof deviceDoctorGroups)[number]
export type DeviceDoctorState = (typeof deviceDoctorStates)[number]
export type DeviceDoctorAction = (typeof deviceDoctorActions)[number]
export interface DeviceDoctorItem {
  key: DeviceDoctorKey | (string & {})
  group: DeviceDoctorGroup | (string & {})
  parent?: string
  /** EXP-1375: the row's own label (a kept worktree's directory name). */
  label?: string
  state: DeviceDoctorState | (string & {})
  detail?: string
  action?: DeviceDoctorAction | (string & {})
}
/** NEW-59: one display as the device reports it (the OS's order, pixels). */
export interface DeviceDisplay {
  /** #FEED-161: stable across reconnects and reorders (1..128 code points), the
   * value `launch_defaults.computerUseDisplayId` stores. */
  id: string
  /** 1-based position in the OS's order, for the label only. */
  number: number
  width: number
  height: number
  primary: boolean
}
// #EXP-1617: a device's CI runner settings (`devices.runner`). `labels` =
// what its jobs' `runsOn` may ask for (lowercase, eCode's label rule; the
// OS and arch labels are added by the daemon); `slots` = parallel jobs;
// `timeoutMin` = the cap on any job's own timeout. #EXP-2193: `memoryMaxMb`
// = the job's memory cap (its systemd scope), `pauseWhenBusy` = pause jobs
// while a game or full-screen app runs (unset = runner-settings defaults).
export interface DeviceRunnerSettings {
  enabled: boolean
  labels: string[]
  slots: number
  timeoutMin: number
  memoryMaxMb?: number
  pauseWhenBusy?: boolean
  /** #FEED-378: the GitHub Actions runner's jobs may use the host's Docker
   *  socket (root-equal on the host); unset = hidden from them. */
  actionsDocker?: boolean
  /** CI queue: jobs beside `slots` that only a short check may take
   *  (`ci_config.lightChecks`, lib/ci/light.ts); unset = none. */
  lightSlots?: number
}

// #EXP-1617: `repositories.ci_config`.
/** #EXP-2171: `repositories.sync`. */
export interface RepositorySync {
  mode: `none` | `mirror` | `import`
  url?: string | null
  lastSyncedAt?: string | null
  lastError?: string | null
  /** #EXP-2176: when the error was recorded (a failed mirror retries after a pause). */
  failedAt?: string | null
  /** #EXP-2176: the newest ref change a mirror has to carry (ISO). */
  changedAt?: string | null
  /** #EXP-2534: false = a mirror push never deletes the other side's own
   *  branches (a hand-over); absent = true. */
  prune?: boolean
}

export interface RepositoryCiConfig {
  /** Our CI plans runs at all: opt-in on GitHub repos (unset = off there),
   *  on by default for ecode repos (unset = on). `ciEnabled` reads it. */
  enabled?: boolean
  requiredChecks?: string[]
  githubStatuses?: boolean
  /** GitHub repos: the team's runner devices also serve its Actions as
   *  self-hosted runners (`lib/ci/actions-runners.ts`). */
  actionsRunners?: boolean
  /** #EXP-2180: pull request runs get the repository's secrets too (owner
   *  only; unset = off: only default-branch, tag and merge-train runs). */
  pullRequestSecrets?: boolean
  /** #EXP-2860: hosted repos: the default branch changes only through a pull
   *  request (unset = off). Written only by `setDefaultBranchProtection`. */
  protectedDefaultBranch?: boolean
  /** #EXP-2866: when it was last switched on (ISO): a merge train from before
   *  is composed again. */
  protectedSince?: string
  /** #EXP-2377: at most this many of the repository's jobs run at once over
   *  every runner (unset = no cap), so one repo never takes every slot. */
  maxRunning?: number
  /** CI queue: the checks that may use a runner's `lightSlots` while their
   *  last runs were short (lib/ci/light.ts); unset = none. */
  lightChecks?: string[]
}

// #EXP-1617: one step of a CI job as the runner reports it.
export interface CiStepState {
  name: string
  status: `queued` | `in_progress` | `completed`
  conclusion: string | null
  startedAt: number | null
  completedAt: number | null
}

// #EXP-1617: what a runner runs for one job (server-only `ci_jobs.spec`):
// the planner's steps with their merged env, the secret NAMES and the job's
// env. Values of secrets never live here.
export interface CiJobSpec {
  env: Record<string, string>
  secrets: string[]
  steps: Array<{
    name: string
    run: string
    env: Record<string, string>
    timeoutMin: number | null
    continueOnError: boolean
    workingDirectory: string | null
  }>
  /** #EXP-2942: on the one job of a run whose pipeline file waits to be read
   *  (no runner online): what planning needs that the run does not hold. */
  plan?: { base: string | null; fork: boolean; only?: string }
  /** #EXP-2866: the pipeline file was read by the forge itself or on an
   *  owner's device: only then may the job get secrets. */
  ownerRead?: boolean
}

// #EXP-2248: the device's local models (`devices.models`), domain-contract
// fixtures/device-models.json. Bundled pins only: the build knows every model
// it can hold; this is what it holds. Vocabulary lenient (clients skip an
// unknown kind, draw an unknown state as Unknown); strings length-capped.
export interface DeviceModelItem {
  id: string
  kind: `voice` | `ui` | `llm` | `runtime` | (string & {})
  role: string
  name: string
  version?: string
  quant?: string
  bytes: number
  state: `installed` | `bundled` | `downloading` | `queued` | `failed` | `absent` | `unsupported` | (string & {})
  received?: number
  error?: string
  active?: boolean
  needs?: { vramMb?: number; ramMb?: number }
  /** #EXP-2302: an imported `ui` model's manifest hash (lowercase hex). */
  sha256?: string
}
export interface DeviceModels {
  dir: string
  freeBytes?: number
  hardware?: { gpu?: string; vramMb?: number; ramMb?: number }
  items: DeviceModelItem[]
}
/** #EXP-2302 (device-models.json STORAGE): the `ui` items the report ingest
 *  moved out of `devices.models`; server-only, read by the owner alone. */
export interface DeviceModelsPrivate {
  items: DeviceModelItem[]
}
/** #EXP-2302: a report as stored: every `ui` item moves to the server-only
 *  `models_private`, the rest stays in the synced `models`. */
export function splitDeviceModels(report: DeviceModels): { models: DeviceModels; modelsPrivate: DeviceModelsPrivate } {
  return {
    models: { ...report, items: report.items.filter((item) => item.kind !== `ui`) },
    modelsPrivate: { items: report.items.filter((item) => item.kind === `ui`) },
  }
}
export const MAX_DEVICE_MODEL_ITEMS = 32
const modelCut = (max: number) => z.string().max(4096).transform((v) => v.slice(0, max))
const modelOptCut = (max: number) =>
  z
    .string()
    .max(4096)
    .nullish()
    .transform((v) => (v == null || v.length === 0 ? undefined : v.slice(0, max)))
const modelOptCount = z.number().int().min(0).max(Number.MAX_SAFE_INTEGER).nullish().transform((v) => v ?? undefined)
export const deviceModelItemSchema = z.object({
  id: z.string().min(1).max(64),
  kind: z.string().min(1).max(32),
  role: z.string().min(1).max(32),
  name: modelCut(80),
  version: modelOptCut(32),
  quant: modelOptCut(32),
  bytes: z.number().int().min(0).max(Number.MAX_SAFE_INTEGER),
  state: z.string().min(1).max(32),
  received: modelOptCount,
  // Truncated, never refused: the device's own sentence.
  error: modelOptCut(200),
  active: z.boolean().nullish().transform((v) => v ?? undefined),
  needs: z
    .object({ vramMb: modelOptCount, ramMb: modelOptCount })
    .nullish()
    .transform((v) => (v && (v.vramMb !== undefined || v.ramMb !== undefined) ? v : undefined)),
  // #EXP-2302: dropped, never refused, unless it is a sha256 in hex.
  sha256: z
    .string()
    .max(128)
    .nullish()
    .transform((v) => (v && /^[0-9a-fA-F]{64}$/.test(v) ? v.toLowerCase() : undefined)),
})
export const deviceModelsSchema = z.object({
  dir: modelCut(512),
  freeBytes: modelOptCount,
  hardware: z
    .object({ gpu: modelOptCut(80), vramMb: modelOptCount, ramMb: modelOptCount })
    .nullish()
    .transform((v) => v ?? undefined),
  // Extra items are dropped, not refused.
  items: z
    .array(deviceModelItemSchema)
    .max(128)
    .transform((items) => items.slice(0, MAX_DEVICE_MODEL_ITEMS)),
})

export interface DeviceDoctor {
  checkedAt: string
  items: DeviceDoctorItem[]
  /** NEW-59: the device's displays (the Work screen picker's options);
   * absent = not reported (an older build, a daemon without a display). */
  displays?: DeviceDisplay[]
  /** NEW-57: what desktop audio the voice device can capture and the apps
   * playing audio right now (meeting.json); absent = `none` and `[]`. */
  desktopAudio?: DeviceDesktopAudio
}
/** NEW-57: `capability` stays a lenient string (clients read an unknown one
 * as `none`). */
export interface DeviceDesktopAudio {
  capability: `none` | `system` | `per_app` | (string & {})
  apps: { id: string; name: string }[]
}
export const MAX_DESKTOP_AUDIO_APPS = 32
// EXP-1375: room for up to 12 kept worktree rows beside the checks.
export const MAX_DEVICE_DOCTOR_ITEMS = 32
export const deviceDoctorItemSchema = z.object({
  key: z.string().min(1).max(32),
  group: z.string().min(1).max(32),
  parent: z.string().max(32).nullish(),
  label: z
    .string()
    .nullish()
    .transform((v) => (v == null ? v : v.slice(0, 120))),
  state: z.string().min(1).max(32),
  // Truncated, never refused: a long device-written line must not 400.
  detail: z
    .string()
    .nullish()
    .transform((v) => (v == null ? v : v.slice(0, 120))),
  action: z.string().max(32).nullish(),
  // EXP-1532: an old device's retired `import` is stripped.
})
export const deviceDoctorSchema = z.object({
  checkedAt: z.string().max(64),
  // Extra items are dropped, not refused.
  items: z
    .array(deviceDoctorItemSchema)
    .max(64)
    .transform((items) => items.slice(0, MAX_DEVICE_DOCTOR_ITEMS)),
  // NEW-59: see DeviceDoctor.displays. #FEED-161: lenient, an entry without
  // a usable `id` is dropped, never a reason to 400 the heartbeat.
  displays: z
    .preprocess(
      (value) =>
        Array.isArray(value)
          ? value.filter(
              (entry) =>
                typeof entry === `object` &&
                entry !== null &&
                typeof (entry as { id?: unknown }).id === `string` &&
                displayIdLength((entry as { id: string }).id) >= 1 &&
                displayIdLength((entry as { id: string }).id) <= 128
            )
          : value,
      z.array(
        z.object({
          id: displayIdSchema,
          number: z.number().int().min(1).max(16),
        width: z.number().int().min(1).max(100000),
        height: z.number().int().min(1).max(100000),
        primary: z.boolean(),
        })
      )
      .max(16)
    )
    .nullish(),
  // NEW-57: see DeviceDoctor.desktopAudio. Lenient: extra apps are dropped,
  // long names truncated, never refused.
  desktopAudio: z
    .object({
      capability: z.string().min(1).max(32),
      apps: z
        .array(
          z.object({
            id: z.string().min(1).max(256),
            name: z
              .string()
              .max(512)
              .transform((v) => v.slice(0, 64)),
          })
        )
        .max(256)
        .transform((apps) => apps.slice(0, MAX_DESKTOP_AUDIO_APPS)),
    })
    .nullish(),
})

// EXP-403 registered devices — since EXP-481 an Electric shape (own rows plus
// team-shared server rows; EXP-639 retired the devices router `list`).
// One row per (user, deviceId): desktops and headless `exponential` daemon
// servers register on control-channel/daemon start and heartbeat
// `last_seen_at` (~30s; online = freshness within the contract window).
// `kind` is a documented varchar (`desktop` | `server`), no contract enum.
export const devices = pgTable(
  `devices`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    // The steer deviceId (settings.json `deviceId`, ≤128 chars on the relay).
    deviceId: varchar(`device_id`, { length: 128 }).notNull(),
    label: varchar({ length: 255 }).notNull(),
    kind: varchar({ length: 32 }).notNull(),
    platform: varchar({ length: 64 }),
    // EXP-924: the owner-picked display icon (deviceIconValues in domain.ts /
    // the contract's deviceIcon). NULL = the kind default every client
    // derives (`monitor` for a desktop, `server` for a daemon), so register
    // never writes it and new machines keep those two glyphs.
    icon: varchar({ length: 32 }),
    // The client's marketing version (`0.8.52`), refreshed on every register.
    version: varchar({ length: 32 }),
    // Web "Update" button (EXP-403): set by devices.requestUpdate, surfaced
    // to the daemon via the heartbeat response, cleared by the next register
    // (the daemon re-registers after acting on the request).
    updateRequestedAt: timestamp(`update_requested_at`, { withTimezone: true }),
    // #EXP-2873: every sign-in of this device was ended (a password reset, a
    // removed way to sign in). False again once it beats on one that stands.
    signedOut: boolean(`signed_out`).notNull().default(false),
    // EXP-411: live coding sessions the daemon supervises, refreshed on every
    // heartbeat (off-cadence whenever the count changes). Heartbeat-owned —
    // register never touches it. A pending update request parks until this
    // reaches 0, and the machine rows say "Update queued" instead of spinning
    // forever. Stays 0 for desktops and pre-EXP-411 daemons omitting the field.
    activeSessions: integer(`active_sessions`).notNull().default(0),
    // FEED-145: the last heartbeat's `liveSessionIds` (NEW-5). Server-only.
    // A session listed here on an online device has a live process whose
    // own stall watchdog (FEED-25) guards its turn, so the server watchdog
    // never flags it `stuck` for a long, report-free turn. NULL = the
    // device never claimed (an older client): the 30-minute rule applies.
    liveSessionIds: text(`live_session_ids`).array(),
    agents: jsonb()
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    caps: jsonb()
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    lastSeenAt: timestamp(`last_seen_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
    // EXP-432/FEED-33: the teams this device is shared with (server-kind
    // only, router-enforced; sorted + deduped by `devices.setShared`).
    // Teammates of any listed team see the device in that team's device
    // list and may remote-start sessions on it; the resulting rows are
    // requester-owned with host_user_id = this row's owner. `{}` = private
    // (the default). An array carries no FK: trigger #16
    // (unshare_deleted_team) strips a deleted team's id.
    sharedTeamIds: uuid(`shared_team_ids`)
      .array()
      .notNull()
      .default(sql`'{}'::uuid[]`),
    // #EXP-2305 (fixtures/device-sharing.json): the teams whose CI and
    // hosted-repository (eCode) jobs this device runs, the owner's pick
    // (replaces the runner's on/off switch: `runner.enabled` is derived).
    // A deleted team or one the owner leaves drops out (trigger #16, the
    // leave path). Synced.
    runnerTeamIds: uuid(`runner_team_ids`)
      .array()
      .notNull()
      .default(sql`'{}'::uuid[]`),
    // #EXP-2942: the teams it ran CI for when its CI was SWITCHED OFF (the
    // tray's switch, `ci.setRunnerTeams {paused: true}`): the runner is still
    // set up, so those teams' runs wait for it instead of not starting. Any
    // other change of the set empties it. Server-only.
    runnerPausedTeamIds: uuid(`runner_paused_team_ids`)
      .array()
      .notNull()
      .default(sql`'{}'::uuid[]`),
    // #EXP-2161 (fixtures/member-space.json): the teams whose members may run
    // their private Assistant here (the OWNER's opt-in, per team). Always a
    // subset of `shared_team_ids` (trigger `clamp_device_assistant_teams`).
    assistantTeamIds: uuid(`assistant_team_ids`)
      .array()
      .notNull()
      .default(sql`'{}'::uuid[]`),
    // #EXP-2231 (fixtures/device-sandbox.json): teammates' sessions here run
    // in the sandbox. Synced. The first share turns it on (while
    // `sandbox_decided_at` is null); the owner may turn it off.
    sandbox: boolean().notNull().default(false),
    // SERVER-ONLY (shape-excluded): when the owner (or the first share)
    // decided the sandbox; null = never.
    sandboxDecidedAt: timestamp(`sandbox_decided_at`, { withTimezone: true }),
    // Synced: the owner's `host:port` allowlist on the local network.
    sandboxHosts: text(`sandbox_hosts`)
      .array()
      .notNull()
      .default(sql`'{}'::text[]`),
    // #EXP-2161: set = this row is a member SPACE (`device_id` =
    // `space-<uuid>`, `user_id` = the member): the host's devices row and the
    // team it was picked through. Never a device of the person's lists.
    spaceHostId: uuid(`space_host_id`).references((): AnyPgColumn => devices.id, {
      onDelete: `cascade`,
    }),
    spaceTeamId: uuid(`space_team_id`).references((): AnyPgColumn => teams.id, {
      onDelete: `set null`,
    }),
    // EXP-622: the OWNER's default machine — the one every device picker
    // prefills when several are candidates. At most one true row per user
    // (`devices.setDefault` clears the others in the same transaction).
    // Meaningless to a teammate reading a SHARED row: it is the owner's
    // preference, so clients honour the flag only on their own rows.
    isDefault: boolean(`is_default`).notNull().default(false),
    // EXP-481: agents installed but signed out — persisted mirror of the
    // EXP-409 live advertisement, refreshed on register, so offline rows can
    // still explain themselves.
    unauthedAgents: jsonb(`unauthed_agents`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    // EXP-749: the subset of `agents` the machine's ACP engine can drive
    // (the doctor's per-agent `acp` verdict), refreshed on register. NULL =
    // the build never reported (pre-EXP-749) and clients assume every
    // runnable agent, exactly the old behaviour; EXP-773: an agent listed
    // in `agents` but not here cannot start a session there at all, and
    // remote pickers say so instead of letting the launch fail.
    acpAgents: jsonb(`acp_agents`).$type<string[]>(),
    // EXP-481: server-authoritative launch defaults (see the doc block on
    // DeviceLaunchDefaults above). NULL = the device never reported and no
    // client ever edited — clients seed static contract defaults.
    launchDefaults: jsonb(`launch_defaults`).$type<DeviceLaunchDefaults>(),
    // The compare-and-set stamp for device pushes: a device echoes the stamp
    // it last converged to and the server refuses stale writes (server wins
    // offline-concurrent races). Equality compare, never `>` — no clock-skew
    // semantics.
    launchDefaultsUpdatedAt: timestamp(`launch_defaults_updated_at`, {
      withTimezone: true,
    }),
    // EXP-484: per-agent sign-in status (see DeviceAgentAccount above) as the
    // machine last probed it. NULL = never reported — clients
    // render no Agents section rather than claiming "signed out".
    agentAccounts: jsonb(`agent_accounts`).$type<DeviceAgentAccounts>(),
    // EXP-484: per-agent usage windows as the machine last fetched them,
    // plus the stamp of that write. The stamp moves every few minutes and is
    // NEVER a convergence trigger: the desktop watches
    // `launch_defaults_updated_at` only, or every usage refresh would nudge
    // the fleet.
    agentUsage: jsonb(`agent_usage`).$type<DeviceAgentUsageMap>(),
    // #EXP-1534: the logins (`agentSignOutKey`: agent + profile) whose
    // healthy → signed_out/needs_relogin move already notified the owner;
    // a key leaves only when that login reads `ok` again, so a re-register
    // or a repeated heartbeat never notifies twice. Server-only, outside
    // the shape allowlist.
    agentSignOutNotified: jsonb(`agent_sign_out_notified`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    agentUsageAt: timestamp(`agent_usage_at`, { withTimezone: true }),
    // EXP-1196: the device's readiness report (DeviceDoctor above), written
    // on register + heartbeat. NULL = not reported yet: clients render
    // no readiness block.
    doctor: jsonb().$type<DeviceDoctor>(),
    // #EXP-2248: the device's local models (DeviceModels above), sent on
    // register and on a heartbeat whose report changed. NULL = never
    // reported: no Models block anywhere (device-models.json).
    models: jsonb().$type<DeviceModels>(),
    // #EXP-2302: the report's `ui` items (private local genUI models), moved
    // here by the ingest (`splitDeviceModels`). Server-only, outside the
    // shape allowlist: the owner reads it via tRPC `devices.privateModels`.
    modelsPrivate: jsonb(`models_private`).$type<DeviceModelsPrivate>(),
    // FEED-154: the machine's ed25519 public key (64 hex chars) the LAST
    // register PROVED it holds (a fresh signature over user + device id).
    // Server-only, outside the shape allowlist. A share needs it to equal
    // the machine's pin (`device_keys`): an account that only knows a box's
    // id cannot share it. NULL = registered without a proof (a desktop).
    publicKey: varchar(`public_key`, { length: 64 }),
    // #EXP-1617: the CI runner settings the OWNER picked on the device
    // detail ({enabled, labels, slots, timeoutMin}). NULL = never set up
    // (not a runner). The server dispatches `ci_job` commands only to an
    // enabled runner whose caps carry `ci-runner` (a build that runs jobs).
    runner: jsonb().$type<DeviceRunnerSettings>(),
    ...timestamps,
  },
  (table) => [
    unique().on(table.userId, table.deviceId),
    index(`idx_devices_user`).on(table.userId),
    // Serves the per-team shared listing (`&&` / `@>` on the array).
    index(`idx_devices_shared_teams`).using(`gin`, table.sharedTeamIds),
    // #EXP-2305: dispatch picks a team's runners by `@>`.
    index(`idx_devices_runner_teams`).using(`gin`, table.runnerTeamIds),
    // #EXP-2161: at most one space per member; a host's spaces.
    uniqueIndex(`uniq_devices_space_user`)
      .on(table.userId)
      .where(sql`${table.spaceHostId} IS NOT NULL`),
    index(`idx_devices_space_host`)
      .on(table.spaceHostId)
      .where(sql`${table.spaceHostId} IS NOT NULL`),
  ]
)

// EXP-1457 / VAPP-37: the eNet install registry. One row per app install
// (desktop, daemon, iOS, Android, web) that holds its own ed25519 identity:
// `endpoint_id` = the lowercase hex of the 32-byte public key, which IS the
// install's iroh endpoint id, and `x25519_public` (base64url, 32 bytes) the
// key peers seal to. `installs.register` accepts a row only with a fresh
// signature by that identity over the caller's user id (proof of
// possession), so an endpoint id belongs to exactly one account. Teammates
// discover each other's installs through `installs.list` (computed from
// team membership, so leaving a team needs no cleanup). `revoked_at` is
// final: a revoked endpoint never registers again. desktop/daemon installs
// point at their `devices` row. Server-only: no Electric shape syncs it.
export const installs = pgTable(
  `installs`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    // `desktop` | `daemon` | `ios` | `android` | `web` | `space` (#EXP-2161:
    // a member space's daemon, on its space row; router-validated).
    kind: varchar({ length: 16 }).notNull(),
    deviceId: uuid(`device_id`).references(() => devices.id, {
      onDelete: `set null`,
    }),
    label: varchar({ length: 64 }),
    platform: varchar({ length: 32 }),
    // #EXP-2082: the app version THIS install last registered with (the
    // `x-client-version` header; `devices.version` is per machine, and a
    // desktop app and a daemon on one machine may differ). NULL = a build
    // that never said, or a phone / the web. Server-only.
    appVersion: varchar(`app_version`, { length: 32 }),
    // #EXP-2934: the sign-in it last registered on (`auth_sessions.id` or an
    // API key's id): revoked with it when its computer is removed. No FK.
    signInId: text(`sign_in_id`),
    endpointId: varchar(`endpoint_id`, { length: 64 }).notNull().unique(),
    x25519Public: varchar(`x25519_public`, { length: 43 }).notNull(),
    createdAt: timestamp(`created_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
    lastSeenAt: timestamp(`last_seen_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
    revokedAt: timestamp(`revoked_at`, { withTimezone: true }),
    // #EXP-1950: the newest registration's signature (base64url, 64 bytes)
    // and its `signedAt` EXACTLY as signed (text: the string is in the
    // message), so a client re-checks that `x25519_public` and the user
    // belong to `endpoint_id` (`installMessage`). Null until it registers again.
    registrationSignature: varchar(`registration_signature`, { length: 86 }),
    registrationSignedAt: varchar(`registration_signed_at`, { length: 64 }),
    // #EXP-1950 (fixtures/install-trust.json): a build that follows the
    // trust rule and is not approved yet asked for approval
    // (`installs.requestApproval`). Null = never asked (an older build).
    approvalRequestedAt: timestamp(`approval_requested_at`, { withTimezone: true }),
  },
  (table) => [index(`idx_installs_user`).on(table.userId), index(`idx_installs_sign_in`).on(table.signInId)]
)

// #EXP-1950 (fixtures/install-trust.json): the signed approvals between
// installs, stored and relayed, never judged: every client checks each
// signature itself and decides whom it pins. `kind` = `root` (an install
// starts its account's chain, signed by itself), `approve` (a trusted
// install of the same account), `reset` (a team-mate's install confirms a
// member's new root), `decline` (a team-mate turns that reset down) or
// `space` (#EXP-2161: the member's install lets a space's install read its
// Assistant conversation, never `approve`).
// `signature` = the approver's ed25519 over `approvalMessage(kind, subject)`
// (base64url); the endpoint ids are kept beside the rows they name.
// Server-only, served by `installs.trust`.
export const installApprovals = pgTable(
  `install_approvals`,
  {
    id: uuidPk(),
    kind: varchar({ length: 16 }).notNull(),
    subjectInstallId: uuid(`subject_install_id`)
      .notNull()
      .references(() => installs.id, { onDelete: `cascade` }),
    subjectEndpointId: varchar(`subject_endpoint_id`, { length: 64 }).notNull(),
    approverInstallId: uuid(`approver_install_id`).references(() => installs.id, { onDelete: `set null` }),
    approverEndpointId: varchar(`approver_endpoint_id`, { length: 64 }).notNull(),
    signature: varchar({ length: 86 }).notNull(),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    uniqueIndex(`uniq_install_approvals_subject_approver_kind`).on(table.subjectInstallId, table.approverEndpointId, table.kind),
    index(`idx_install_approvals_approver`).on(table.approverEndpointId),
  ]
)

// FEED-154: the key PINNED for a machine id, trust-on-first-use: the first
// proven register of the id pins its key, and only the pinning account may
// rotate it (a fresh data dir). It outlives the devices rows on purpose: the
// box owner's Remove must not hand the pin to a teammate's squat of the id.
// An instance admin clears a wrong pin (`admin.clearDeviceKey`). Server-only.
export const deviceKeys = pgTable(`device_keys`, {
  deviceId: varchar(`device_id`, { length: 128 }).primaryKey(),
  publicKey: varchar(`public_key`, { length: 64 }).notNull(),
  userId: text(`user_id`)
    .notNull()
    .references(() => users.id, { onDelete: `cascade` }),
  ...timestamps,
})

// FEED-159: the account that registered a machine id FIRST, the owner signal
// for pinning (`pinDeviceKeyInTx`). The id shows in team-visible sessions
// only after the real daemon registered it, so the first account to
// register it is the box's. Written insert-or-ignore on every register and
// NEVER deleted by Remove: the eldest `devices` row stopped being that signal
// once the owner's Remove + relaunch made its row younger than a squat's. An
// instance admin moves it (`admin.clearDeviceKey({pinTo})`). Deleting the
// first-seen ACCOUNT frees the id (the FK cascades): the next account to
// register it becomes first-seen. FEED-165: 0213 recomputed every row from
// the earliest evidence (lib/device-first-seen-audit.ts). Server-only.
export const deviceFirstSeen = pgTable(`device_first_seen`, {
  deviceId: varchar(`device_id`, { length: 128 }).primaryKey(),
  userId: text(`user_id`)
    .notNull()
    .references(() => users.id, { onDelete: `cascade` }),
  firstSeenAt: timestamp(`first_seen_at`, { withTimezone: true }).notNull().defaultNow(),
})

// EXP-1417: a machine its owner REMOVED. A running daemon or desktop app
// re-registered the row on its next heartbeat miss or re-dial, so Remove
// never stuck; while this row stands only a fresh launch of that build
// (`register({launch: true})`) brings the machine back. Server-only.
export const deviceRemovals = pgTable(
  `device_removals`,
  {
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    deviceId: varchar(`device_id`, { length: 128 }).notNull(),
    removedAt: timestamp(`removed_at`, { withTimezone: true }).notNull().defaultNow(),
    // #EXP-2934: the machine comes back only with a sign-in newer than the
    // removal. False = a removal from before that rule: its next launch
    // brings it back.
    signInRequired: boolean(`sign_in_required`).notNull().default(false),
    // The machine's `devices.last_seen_at` when it was removed: which other
    // device still used its sign-in (lib/auth/device-sign-ins.ts).
    lastSeenAt: timestamp(`last_seen_at`, { withTimezone: true }),
  },
  (table) => [primaryKey({ columns: [table.userId, table.deviceId] })]
)

// #EXP-2970: when all access of a person was last ended, and whether that is
// still due (lib/auth/access-ends.ts). Server-only.
export const accessEnds = pgTable(
  `access_ends`,
  {
    userId: text(`user_id`)
      .primaryKey()
      .references(() => users.id, { onDelete: `cascade` }),
    endedAt: timestamp(`ended_at`, { withTimezone: true }),
    // Set = to be ended; the retry looks for these.
    dueAt: timestamp(`due_at`, { withTimezone: true }),
    // The sign-in that stays (no FK: it may end by itself).
    keepSignInId: text(`keep_sign_in_id`),
  },
  (table) => [index(`access_ends_due_at_idx`).on(table.dueAt).where(sql`${table.dueAt} IS NOT NULL`)]
)

// #EXP-2934: the sign-ins (`auth_sessions.id`, or the API key's id) each
// machine registered with, so Remove ends them and the keys they made
// (lib/auth/device-sign-ins.ts). A history without FKs on purpose: a key
// outlives the expired sign-in that made it. Server-only.
export const deviceSignIns = pgTable(
  `device_sign_ins`,
  {
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    deviceId: varchar(`device_id`, { length: 128 }).notNull(),
    signInId: text(`sign_in_id`).notNull(),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [primaryKey({ columns: [table.userId, table.deviceId, table.signInId] })]
)

// EXP-481: per-device worktree inventory, reported by the device
// (devices.reportWorktrees, full current set diff-upserted server-side) —
// powers resume offers, listing and prune even while the device is offline.
// Synced shape #18. `user_id` + `shared_team_ids` are trigger-maintained
// mirrors of the owning devices row (populate_device_worktree_owner +
// propagate_device_shared_team) so the shape's where clause stays
// single-table and its identity rotates ONLY on team-membership changes
// (REV2-5 stance); both stay OUT of the shape's column allowlist.
export const deviceWorktrees = pgTable(
  `device_worktrees`,
  {
    id: uuidPk(),
    deviceRowId: uuid(`device_row_id`)
      .notNull()
      .references(() => devices.id, { onDelete: `cascade` }),
    // Trigger-derived mirrors — never client input.
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    sharedTeamIds: uuid(`shared_team_ids`)
      .array()
      .notNull()
      .default(sql`'{}'::uuid[]`),
    repoFullName: varchar(`repo_full_name`, { length: 255 }).notNull(),
    branch: varchar({ length: 255 }).notNull(),
    // `exp/<IDENTIFIER>` linkage as the DEVICE parsed it (the branch prefix
    // is a device-local setting); clients join against their own synced
    // issues — no server enrichment.
    issueIdentifier: varchar(`issue_identifier`, { length: 64 }),
    // Agents recorded in the worktree's .exp-agents resume marker; NULL =
    // pre-marker worktree (any agent may resume).
    agents: jsonb().$type<string[]>(),
    // Documented varchar (`clean` | `untracked` | `tracked` | `unknown`), no
    // contract enum — a future device vocabulary must not break old servers.
    dirty: varchar({ length: 32 }).notNull().default(`unknown`),
    // A live local session currently holds this worktree's branch.
    busy: boolean().notNull().default(false),
    reportedAt: timestamp(`reported_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
    ...timestamps,
  },
  (table) => [
    unique().on(table.deviceRowId, table.repoFullName, table.branch),
    index(`idx_device_worktrees_user`).on(table.userId),
    index(`idx_device_worktrees_shared_teams`).using(
      `gin`,
      table.sharedTeamIds
    ),
  ]
)

// EXP-481: owner→device work queue (SERVER-ONLY, never synced — a bilateral
// concern, not team product data). Created by the owner via
// devices.createCommand, delivered on the device's heartbeat (plus a relay
// check_in nudge for immediacy), completed via devices.completeCommand.
// Rows stay `pending` until completed — redelivery on a missed cycle is free
// idempotency. `kind` is a documented varchar (EXP-1060 retired
// `worktree_remove`/`worktree_prune`): `agent_login` (EXP-484, payload {agent, switch: "true"|"false", profileId?,
// newProfileLabel?}: the device runs the agent CLI's own login flow inside
// the named account profile (EXP-827: `profileId` = an existing profile,
// `newProfileLabel` = create one first, neither = the ambient login) and
// completes the command EARLY, as soon as the sign-in URL is on
// screen, with the JSON progress in `result` ({agent, phase, url?, code?,
// message?, profileId}, `profileId` = the id it signed into, `system` when
// none was named)) |
// `agent_login_code` (payload {agent, code} — the typed device code for a
// pending login) |
// `agent_usage_refresh` (EXP-747 C4, payload {agent, profileId} — force a
// usage collection past the shared TTL, never past the rate-limit floor) |
// `agent_profile_remove` (EXP-862, payload {agent, profileId} — delete THIS
// machine's copy of a login: the profile dir and its index row, never the
// account; EXP-1137: `system` = sign the ambient login out there and hide
// its row until it signs in again, cap `account-sign-out`) |
// `agent_profile_sign_out` (EXP-1137, payload {agent, profileId} — sign ONE
// login out on the machine and keep its row: claude's own `auth logout` in
// that profile's config dir, codex's credential file deleted, never `codex
// logout`; cap `account-sign-out`) |
// `update_now` (FEED-36, payload {} — end every live session on the machine
// and restart on the queued self-update; cap-gated on `update-now`) |
// `agent_update` (payload {agent} — run that agent CLI's own self-updater on
// the machine, `claude update`/`codex update`, and re-probe so the heartbeat's
// `agent_accounts.<agent>.version` moves; the result names the version move;
// idempotent).
export const deviceCommands = pgTable(
  `device_commands`,
  {
    id: uuidPk(),
    deviceRowId: uuid(`device_row_id`)
      .notNull()
      .references(() => devices.id, { onDelete: `cascade` }),
    // The device OWNER (the only allowed creator) — denormalized so
    // completeCommand/getCommand authorize on one indexed predicate.
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    kind: varchar({ length: 32 }).notNull(),
    // #EXP-2193: `ci_job` carries numbers and booleans too.
    payload: jsonb()
      .$type<Record<string, string | number | boolean>>()
      .notNull()
      .default(sql`'{}'::jsonb`),
    // pending → done | failed.
    status: varchar({ length: 16 }).notNull().default(`pending`),
    // Device-reported result message (aggregated prune summary, refusal
    // reason, ...).
    result: text(),
    completedAt: timestamp(`completed_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    // Serves the heartbeat pickup; partial — terminal rows are history.
    index(`idx_device_commands_pending`)
      .on(table.deviceRowId)
      .where(sql`status = 'pending'`),
  ]
)

// #FEED-295: device-to-device file transfers, ONE row per transfer = the
// log (SERVER-ONLY, never synced; read through `devices.transfers` and MCP
// `exponential_devices {op: "transfers"}`). Both machines are the SAME
// person's (`user_id` owns both devices rows at creation). The bytes never
// touch the server: the source gets a `file_send` command, the destination
// a `file_receive` one, and the destination pulls over eNet (enet-core
// `xfer`: resumable, BLAKE3 per file). Machines are named by their public
// `device_id` (no FK) so the log outlives a removed machine.
// status: `queued` → `running` → `done` | `failed` | `cancelled`.
export const deviceTransfers = pgTable(
  `device_transfers`,
  {
    id: uuidPk(),
    // The start order (created_at ties inside one transaction; #EXP-2872).
    seq: bigint({ mode: `number` }).generatedAlwaysAsIdentity(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    // The session that asked (it wakes when the transfer ends); null = a person.
    sessionId: uuid(`session_id`).references(() => sessions.id, {
      onDelete: `set null`,
    }),
    fromDeviceId: varchar(`from_device_id`, { length: 128 }).notNull(),
    toDeviceId: varchar(`to_device_id`, { length: 128 }).notNull(),
    srcPath: text(`src_path`).notNull(),
    destPath: text(`dest_path`).notNull(),
    status: varchar({ length: 16 }).notNull().default(`queued`),
    files: integer(),
    filesDone: integer(`files_done`).notNull().default(0),
    bytes: bigint({ mode: `number` }),
    bytesDone: bigint(`bytes_done`, { mode: `number` }).notNull().default(0),
    // Symlinks, special files and protected paths the source left out.
    skipped: jsonb().$type<string[]>(),
    error: text(),
    startedAt: timestamp(`started_at`, { withTimezone: true }),
    completedAt: timestamp(`completed_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [index(`idx_device_transfers_user`).on(table.userId, table.createdAt)]
)

// EXP-1111: one-time CLI install tokens (SERVER-ONLY, never synced). The Add
// device dialog mints one (`devices.createInstallToken`) and bakes it into
// the install one-liner as EXP_INSTALL_TOKEN; the freshly installed daemon
// trades it ONCE at the anonymous `POST /api/cli/install-token/redeem` for a
// regular Better Auth session token — the same credential the device-code
// login yields. Only the sha256 hex of the token is stored; `used_at` is the
// atomic single-use claim; rows are short-lived (15-minute TTL).
export const cliInstallTokens = pgTable(
  `cli_install_tokens`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    tokenHash: text(`token_hash`).notNull().unique(),
    // #EXP-2363: set = a cloud device's guest token (minted by cloud.create
    // and reset, handed to the host): the session it redeems for is bound to
    // that device (`cloud_devices.auth_session_id`), and only such a session
    // registers a `cloud` devices row. Null = the Add device dialog's token.
    cloudDeviceId: uuid(`cloud_device_id`).references((): AnyPgColumn => cloudDevices.id, {
      onDelete: `cascade`,
    }),
    // The minting sign-in's (lib/auth/signed-in-with.ts).
    signedInWith: text(`signed_in_with`),
    expiresAt: timestamp(`expires_at`, { withTimezone: true }).notNull(),
    usedAt: timestamp(`used_at`, { withTimezone: true }),
    createdAt: timestamp(`created_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
  },
  (table) => [index(`idx_cli_install_tokens_user`).on(table.userId)]
)

// ─── Cloud devices (#EXP-2363, spec fixtures/cloud-device.json #EXP-2362) ───
// A Firecracker VM on one of our hosts that registers as an ordinary device
// (`devices.kind = 'cloud'`). These tables are the server's record: the
// boxes (`cloud_hosts`), the guest images (`cloud_images`), who may have one
// (`cloud_entitlements`), the device itself (`cloud_devices`, the one synced
// table) and its log (`cloud_device_events`). The scheduler (#EXP-2366)
// converges the VMs to `cloud_devices.state`; until it lands an action only
// writes that state and an `action` event row.

// SERVER-ONLY: one row per box running `exponential-cloud-host`
// (apps/desktop/crates/cloud-host). `name` = the daemon's configured hostId;
// `public_key` = its ed25519 key (64 hex), every frame it sends is signed
// with it. `status`: `active` (takes new devices) | `draining` (keeps its
// devices, takes none) | `disabled`. `capacity` = the box's last `hello`.
export const cloudHosts = pgTable(
  `cloud_hosts`,
  {
    id: uuidPk(),
    name: varchar({ length: 64 }).notNull().unique(),
    publicKey: varchar(`public_key`, { length: 64 }).notNull(),
    status: varchar({ length: 16 }).notNull().default(`active`),
    capacity: jsonb().$type<{ vcpu: number; ramMb: number; diskGb: number }>(),
    maxVms: integer(`max_vms`).notNull().default(150),
    version: varchar({ length: 32 }),
    lastSeenAt: timestamp(`last_seen_at`, { withTimezone: true }),
    // #EXP-2366: the web process holding the host's socket (its process id;
    // null = not connected). Commands reach the host through
    // `cloud_host_commands`, claimed by this process.
    connectedTo: text(`connected_to`),
    ...timestamps,
  }
)

// SERVER-ONLY: the guest images (the `cloud-image-v*` builds, #EXP-2365).
// A new device boots `is_default` (at most one); a retired image is never
// placed again. The hashes pin what a host downloads.
export const cloudImages = pgTable(
  `cloud_images`,
  {
    id: uuidPk(),
    version: varchar({ length: 64 }).notNull().unique(),
    kernelSha256: varchar(`kernel_sha256`, { length: 64 }).notNull(),
    rootfsSha256: varchar(`rootfs_sha256`, { length: 64 }).notNull(),
    isDefault: boolean(`is_default`).notNull().default(false),
    retiredAt: timestamp(`retired_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    uniqueIndex(`uniq_cloud_images_default`)
      .on(table.isDefault)
      .where(sql`${table.isDefault}`),
  ]
)

// SERVER-ONLY: who may run a cloud device, and which tier. Active =
// `starts_at <= now`, `ends_at` null or later, `revoked_at` null; several
// active rows = the highest tier wins. `source` (cloudEntitlementSourceValues):
// `comp` (an admin grant, `granted_by`), `trial`, `creem` (#EXP-2286 writes
// these from the subscription). A revoke stamps `revoked_at`, never deletes.
export const cloudEntitlements = pgTable(
  `cloud_entitlements`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    tier: varchar({ length: 8 }).notNull(),
    source: varchar({ length: 16 }).notNull(),
    startsAt: timestamp(`starts_at`, { withTimezone: true }).notNull().defaultNow(),
    endsAt: timestamp(`ends_at`, { withTimezone: true }),
    revokedAt: timestamp(`revoked_at`, { withTimezone: true }),
    grantedBy: text(`granted_by`).references(() => users.id, { onDelete: `set null` }),
    note: text(),
    creemSubscriptionId: text(`creem_subscription_id`).references(() => creem_subscriptions.id, {
      onDelete: `set null`,
    }),
    ...timestamps,
  },
  (table) => [index(`idx_cloud_entitlements_user`).on(table.userId)]
)

// The member's cloud device: at most one per person that is not `deleted`
// (the partial unique index). Synced through ONE member-only shape
// (`/api/shapes/cloud-devices`: the owner's row, and a row whose devices row
// is shared with one of the caller's teams); `host_id`, `flags`, `vm_state`
// and the `shared_team_ids` mirror stay server-only behind the allowlist.
// `state` (CloudState) = the lifecycle state of the spec, written by the
// actions (cloudAction) and the system events (transition); `queued` = a
// create waiting for a host (the Queued badge); `step` = the create/reset
// progress step (`createSteps` key). Delete keeps the row as `deleted`
// (history + events) and the shape drops it.
export const cloudDevices = pgTable(
  `cloud_devices`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    // The devices row the guest's daemon registered (null until it signs in).
    deviceRowId: uuid(`device_row_id`).references(() => devices.id, { onDelete: `set null` }),
    // Trigger-derived mirror of the devices row's share (shape filter only).
    sharedTeamIds: uuid(`shared_team_ids`)
      .array()
      .notNull()
      .default(sql`'{}'::uuid[]`),
    tier: varchar({ length: 8 }).notNull(),
    state: varchar({ length: 16 }).notNull().default(`creating`),
    queued: boolean().notNull().default(false),
    step: varchar({ length: 16 }),
    // #EXP-2372 (cloud-device.json ZERO-SETUP ONBOARDING): SERVER-ONLY, the
    // team `cloud.create` named (kept only when the caller owns it); its
    // starter hosted repository (`exp://<team>/hello`, synced) is created and
    // cloned on the guest's register.
    starterTeamId: uuid(`starter_team_id`).references((): AnyPgColumn => teams.id, { onDelete: `set null` }),
    starterRepositoryId: uuid(`starter_repository_id`).references((): AnyPgColumn => repositories.id, {
      onDelete: `set null`,
    }),
    imageVersion: varchar(`image_version`, { length: 64 }),
    // The accounting period (cloud-device.json `periodEnd`): active seconds
    // and egress bytes count from `period_start` (host reports).
    periodStart: timestamp(`period_start`, { withTimezone: true }).notNull().defaultNow(),
    activeSeconds: integer(`active_seconds`).notNull().default(0),
    egressBytes: bigint(`egress_bytes`, { mode: `number` }).notNull().default(0),
    diskBytes: bigint(`disk_bytes`, { mode: `number` }).notNull().default(0),
    lastActiveAt: timestamp(`last_active_at`, { withTimezone: true }),
    deletedAt: timestamp(`deleted_at`, { withTimezone: true }),
    // SERVER-ONLY: the box it is placed on (null = not placed / queued).
    hostId: uuid(`host_id`).references(() => cloudHosts.id, { onDelete: `set null` }),
    // SERVER-ONLY: what the host last reported for the VM (VmState).
    vmState: varchar(`vm_state`, { length: 16 }),
    // SERVER-ONLY: the Better Auth session the guest's daemon got for this
    // device's install token: the one session whose register is `cloud`.
    authSessionId: text(`auth_session_id`),
    // SERVER-ONLY: abuse and operator flags (#EXP-2367: `miner`, `throttled`…).
    flags: jsonb()
      .$type<Record<string, string | number | boolean>>()
      .notNull()
      .default(sql`'{}'::jsonb`),
    // SERVER-ONLY (#EXP-2366, the scheduler's bookkeeping, lib/cloud/):
    // the per-device LUKS key, sealed by the vault (`cloudDiskKeySlot`),
    // handed to the host on create/resume/reset/backup/restore; a reset
    // makes a new one (the old: `cloud_retired_disk_keys`), a delete clears it.
    diskKeyCiphertext: text(`disk_key_ciphertext`),
    // The host's period counters at its last report (running seconds,
    // egress bytes): a report adds what grew since (a VM placed anew
    // counts from 0), so hours survive a move to another host.
    meterSeconds: bigint(`meter_seconds`, { mode: `number` }).notNull().default(0),
    meterEgressBytes: bigint(`meter_egress_bytes`, { mode: `number` }).notNull().default(0),
    // The period the host's counters are in; behind `period_start` = the
    // host gets `newPeriod` (counters to 0, full speed again).
    hostPeriodStart: timestamp(`host_period_start`, { withTimezone: true }),
    // The host was lost: the next wake restores the newest backup on
    // another host (`restoreBackup`; none = an empty disk, the same key).
    restorePending: boolean(`restore_pending`).notNull().default(false),
    // The newest finished backup (the first soon after the first use, then
    // nightly, keep 7) and a `deferred:` one
    // that runs after the next suspend.
    lastBackupAt: timestamp(`last_backup_at`, { withTimezone: true }),
    backupDeferred: boolean(`backup_deferred`).notNull().default(false),
    // When the current disk was first used (a session send), and, after a
    // failed backup, when the next one may go out.
    firstUseAt: timestamp(`first_use_at`, { withTimezone: true }),
    backupRetryAt: timestamp(`backup_retry_at`, { withTimezone: true }),
    // A failed command: nothing new is sent before `retry_at`; a failed
    // restore backs off (cloud-device.json `restoreRetry`), counted in
    // `restore_failures` until a restore boots or a person acts.
    retryAt: timestamp(`retry_at`, { withTimezone: true }),
    restoreFailures: integer(`restore_failures`).notNull().default(0),
    // The `sessionBusy` the host was last sent (null = unknown: send it).
    busySent: boolean(`busy_sent`),
    ...timestamps,
  },
  (table) => [
    uniqueIndex(`uniq_cloud_devices_live_user`)
      .on(table.userId)
      .where(sql`${table.state} <> 'deleted'`),
    index(`idx_cloud_devices_device_row`).on(table.deviceRowId),
    index(`idx_cloud_devices_host`).on(table.hostId),
    index(`idx_cloud_devices_shared_teams`).using(`gin`, table.sharedTeamIds),
  ]
)

// SERVER-ONLY: the disk keys a reset replaced (lib/cloud/disk-keys.ts), as
// they were stored: sealed by the vault for the device's `cloudDiskKeySlot`.
// Each stays until a host confirmed that the disk and the backups it opens
// are gone. `host_id` = the host that was sent the reset; `settled_at` null =
// it has not confirmed yet: when it is lost now, the oldest such key is the
// one the backups have.
export const cloudRetiredDiskKeys = pgTable(
  `cloud_retired_disk_keys`,
  {
    id: uuidPk(),
    deviceId: uuid(`device_id`)
      .notNull()
      .references(() => cloudDevices.id, { onDelete: `cascade` }),
    hostId: uuid(`host_id`).references(() => cloudHosts.id, { onDelete: `set null` }),
    ciphertext: text().notNull(),
    settledAt: timestamp(`settled_at`, { withTimezone: true }),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().default(sql`clock_timestamp()`),
  },
  (table) => [index(`idx_cloud_retired_disk_keys_device`).on(table.deviceId)]
)

// SERVER-ONLY: a cloud device's log. `kind`: `action` (a person's create,
// wake, restart, reset, suspend, delete: `actor_user_id`), `system` (a
// transition event: booted, failed, idle, hoursUsedUp, hostLost, crashed),
// `host` (a host report). `from_state` → `to_state` as written. The
// scheduler (#EXP-2366) picks up `action` rows with `handled_at` null.
export const cloudDeviceEvents = pgTable(
  `cloud_device_events`,
  {
    id: uuidPk(),
    cloudDeviceId: uuid(`cloud_device_id`)
      .notNull()
      .references(() => cloudDevices.id, { onDelete: `cascade` }),
    kind: varchar({ length: 16 }).notNull(),
    name: varchar({ length: 32 }).notNull(),
    fromState: varchar(`from_state`, { length: 16 }),
    toState: varchar(`to_state`, { length: 16 }),
    actorUserId: text(`actor_user_id`).references(() => users.id, { onDelete: `set null` }),
    detail: jsonb().$type<Record<string, unknown>>(),
    handledAt: timestamp(`handled_at`, { withTimezone: true }),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    index(`idx_cloud_device_events_device`).on(table.cloudDeviceId, table.createdAt),
    index(`idx_cloud_device_events_pending`)
      .on(table.createdAt)
      .where(sql`${table.kind} = 'action' AND ${table.handledAt} IS NULL`),
  ]
)

// SERVER-ONLY (#EXP-2366): the commands to the hosts. Any web process
// enqueues (the reconcile, a host's report); the process holding the host's
// socket (`cloud_hosts.connected_to`) claims the row (`claimed_by`) on its
// tick or on `NOTIFY cloud_host_commands`, fills in the secrets, signs and
// sends it; the host's result settles it (`handled_at`, `ok`, `error`). At
// most one open command per device (+ one backup, one sessionBusy): the
// partial unique indexes keep two processes' reconciles from doubling one.
// `stale` = a leftover VM of a device that is not (or no longer) on that host.
export const cloudHostCommands = pgTable(
  `cloud_host_commands`,
  {
    id: uuidPk(),
    hostId: uuid(`host_id`)
      .notNull()
      .references(() => cloudHosts.id, { onDelete: `cascade` }),
    // The VM id (= the cloud device's id; a stale one may name no device).
    deviceId: uuid(`device_id`).notNull(),
    type: varchar({ length: 16 }).notNull(),
    meta: jsonb().$type<Record<string, unknown>>(),
    stale: boolean().notNull().default(false),
    claimedBy: text(`claimed_by`),
    claimedAt: timestamp(`claimed_at`, { withTimezone: true }),
    handledAt: timestamp(`handled_at`, { withTimezone: true }),
    ok: boolean(),
    error: text(),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    index(`idx_cloud_host_commands_open`)
      .on(table.hostId, table.createdAt)
      .where(sql`${table.handledAt} IS NULL`),
    uniqueIndex(`uniq_cloud_host_commands_device`)
      .on(table.deviceId)
      .where(sql`${table.handledAt} IS NULL AND NOT ${table.stale} AND ${table.type} NOT IN ('backup', 'sessionBusy')`),
    uniqueIndex(`uniq_cloud_host_commands_backup`)
      .on(table.deviceId)
      .where(sql`${table.handledAt} IS NULL AND ${table.type} = 'backup'`),
    uniqueIndex(`uniq_cloud_host_commands_busy`)
      .on(table.deviceId)
      .where(sql`${table.handledAt} IS NULL AND ${table.type} = 'sessionBusy'`),
    uniqueIndex(`uniq_cloud_host_commands_stale`)
      .on(table.hostId, table.deviceId)
      .where(sql`${table.handledAt} IS NULL AND ${table.stale}`),
    index(`idx_cloud_host_commands_handled`).on(table.handledAt),
  ]
)

// SERVER-ONLY: what is left to delete of the cloud devices whose account was
// deleted (lib/cloud/deletions.ts). Written in the account deletion's own
// transaction, names no person and has no FK to the device, so it outlives
// both. One row per host that may hold the disk, plus one with `host_id` null:
// the backups, which any host can wipe. The scheduler sends the host's
// `delete` until it confirms; then the row goes. ONLY such a row deletes a VM
// whose device the server doesn't know: an unknown VM by itself never is.
export const cloudDeviceDeletions = pgTable(
  `cloud_device_deletions`,
  {
    id: uuidPk(),
    deviceId: uuid(`device_id`).notNull(),
    // A host taken out of service takes its row along; the backups' row stays.
    hostId: uuid(`host_id`).references(() => cloudHosts.id, { onDelete: `cascade` }),
    // Refusals of a host in a row, and when the next try is due.
    attempts: integer().notNull().default(0),
    retryAt: timestamp(`retry_at`, { withTimezone: true }),
    lastError: text(`last_error`),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    uniqueIndex(`uniq_cloud_device_deletions_host`).on(table.deviceId, table.hostId),
    uniqueIndex(`uniq_cloud_device_deletions_backups`)
      .on(table.deviceId)
      .where(sql`${table.hostId} IS NULL`),
    index(`idx_cloud_device_deletions_host`).on(table.hostId),
  ]
)

/** #VAPP-357 (notification-actions.json APP ACTIONS): one action an app's
 *  notification offers: `action` of the app with fixed `args`; `input` = the
 *  member types one param right on the notification. */
export interface AppNotificationAction {
  title: string
  action: string
  args?: Record<string, unknown>
  input?: { param: string; kind: `number` | `text`; placeholder?: string }
}

export const notifications = pgTable(
  `notifications`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    issueId: uuid(`issue_id`).references(() => issues.id, {
      onDelete: `cascade`,
    }),
    // Trigger-denormalized from the issue (0001_triggers.sql §7) so the
    // trash fan-out can target a board's notification rows. Server-only
    // scoping — excluded from the shape via its columns allowlist, like
    // emailed_at. Nullable like issue_id: an issue-less notification carries
    // no board identity.
    boardId: uuid(`board_id`).references(() => boards.id, {
      onDelete: `cascade`,
    }),
    // Mirrors of the parent board's deleted_at / archived_at
    // (trigger-maintained, REV2-5 + EXP-500) — the shape's static trash and
    // archive predicates; both stay NULL on issue-less rows, which therefore
    // always sync. Server-only, shape-excluded.
    boardDeletedAt: timestamp(`board_deleted_at`, { withTimezone: true }),
    boardArchivedAt: timestamp(`board_archived_at`, { withTimezone: true }),
    // App-written team pointer for ISSUE-LESS rows (`agent_message`,
    // `session_blocked`): with no issue to resolve a team from, clients need
    // this to route the row. Synced (in the shape allowlist), unlike
    // board_id. Stays NULL on issue-anchored rows — their team comes from
    // the issue.
    teamId: uuid(`team_id`).references(() => teams.id, {
      onDelete: `cascade`,
    }),
    // EXP-980: the coding run a `session_blocked` row is about. Synced (in
    // the shape allowlist) so the inbox row routes to the run ×4; SET NULL
    // keeps the delivered row when the run's row is pruned.
    sessionId: uuid(`session_id`).references(() => sessions.id, {
      onDelete: `set null`,
    }),
    // #EXP-1534: the device an `agent_signed_out` row is about (the inbox
    // row and its push open that device's settings ×4). Synced; SET NULL
    // keeps the delivered row when the device is removed.
    deviceId: uuid(`device_id`).references(() => devices.id, {
      onDelete: `set null`,
    }),
    // #EXP-2292 (notification-actions.json CLEARS): the question/plan card a
    // push is about; answering the card anywhere reads the row and pulls
    // the push off every phone. Server-only (not in the shape allowlist), no
    // FK: the card's message may be pruned while the row stays.
    messageId: uuid(`message_id`),
    // #VAPP-356 (inbox-route.json): an app's own notification: the app, the
    // screen a tap opens (NULL = its home) and that screen's params. Synced.
    appId: uuid(`app_id`).references((): AnyPgColumn => apps.id, {
      onDelete: `cascade`,
    }),
    appScreen: text(`app_screen`),
    appParams: jsonb(`app_params`).$type<Record<string, string>>(),
    // #VAPP-357 (notification-actions.json APP ACTIONS): the app's actions the
    // notification offers (synced), and when one ran (server-only: a second
    // tap on another device answers CONFLICT).
    appActions: jsonb(`app_actions`).$type<AppNotificationAction[]>(),
    appActedAt: timestamp(`app_acted_at`, { withTimezone: true }),
    type: notificationTypeEnum().notNull(),
    title: varchar({ length: 500 }).notNull(),
    body: text(),
    readAt: timestamp(`read_at`, { withTimezone: true }),
    pushedAt: timestamp(`pushed_at`, { withTimezone: true }),
    // Stamped once the hourly email digest has handled this row (bundled into
    // a digest email OR claimed as email-opted-out). NULL = the digest hasn't
    // considered it yet. Server-only delivery bookkeeping — excluded from the
    // notifications shape via its columns allowlist.
    emailedAt: timestamp(`emailed_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    index(`idx_notifications_user_unread`).on(table.userId, table.readAt),
    index(`idx_notifications_board`).on(table.boardId),
    // notifications is the largest table (one row per recipient per event) and
    // its issue_id FK cascade fires per deleted issue — without this every
    // issue delete (and issues.move's board_id rewrite) seq-scans the table.
    index(`idx_notifications_issue`).on(table.issueId),
    index(`idx_notifications_app`).on(table.appId, table.createdAt),
    // Bounds the deliver()/deliverToTeam 30s dedupe NOT EXISTS (recipient +
    // recency) — without it the team-wide fan-out walks each recipient's
    // full notification history per event.
    index(`idx_notifications_user_created`).on(
      table.userId,
      table.createdAt.desc()
    ),
    // The hourly digest sweep's scan: unread, never-emailed rows by age.
    index(`idx_notifications_digest_pending`)
      .on(table.createdAt)
      .where(sql`read_at IS NULL AND emailed_at IS NULL`),
    // The admin Performance tab's 90-day totals/by-day windows filter on
    // created_at alone (EXP-553) — without this each 60s poll seq-scans the
    // largest table.
    index(`idx_notifications_created`).on(table.createdAt),
    // EXP-980: the session_id SET NULL fires per deleted run; partial, since
    // only `session_blocked` rows carry one.
    index(`idx_notifications_session`)
      .on(table.sessionId)
      .where(sql`session_id IS NOT NULL`),
    // #EXP-1534: the device_id SET NULL fires per removed device.
    index(`idx_notifications_device`)
      .on(table.deviceId)
      .where(sql`device_id IS NOT NULL`),
    // #EXP-2292: an answered card reads its rows.
    index(`idx_notifications_message`)
      .on(table.messageId)
      .where(sql`message_id IS NOT NULL`),
  ]
)

// Who is subscribed to an issue (D7). Auto-populated on create/assign/comment/
// mention; a `manual` row with `unsubscribed=true` suppresses auto-resubscribe.
// Drives both the inbox feed and the notification push fan-out.
// External widget reporters are modeled directly (no throwaway users row):
// `userId` null + `email` set + source='widget_reporter'.
export const issueSubscribers = pgTable(
  `issue_subscribers`,
  {
    id: uuidPk(),
    issueId: uuid(`issue_id`)
      .notNull()
      .references(() => issues.id, { onDelete: `cascade` }),
    // Nullable: widget_reporter rows carry `email` instead.
    userId: text(`user_id`).references(() => users.id, {
      onDelete: `cascade`,
    }),
    // Set for widget_reporter rows; null for member rows.
    email: varchar({ length: 320 }),
    // Denormalized from issue→board by populate_issue_subscriber_team_id.
    // Scopes the Electric shape filter (team-stable, REV2-5) and serves the
    // notification fan-out and team-level queries.
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // Denormalized from issue→board (populate_issue_child_board_id).
    boardId: uuid(`board_id`)
      .notNull()
      .references(() => boards.id, { onDelete: `cascade` }),
    // Mirrors of the parent board's deleted_at / archived_at
    // (trigger-maintained, REV2-5 + EXP-500) — the shape's static trash and
    // archive predicates. Server-only, shape-excluded.
    boardDeletedAt: timestamp(`board_deleted_at`, { withTimezone: true }),
    boardArchivedAt: timestamp(`board_archived_at`, { withTimezone: true }),
    source: subscriberSourceEnum().notNull(),
    unsubscribed: boolean().notNull().default(false),
    ...timestamps,
  },
  (table) => [
    uniqueIndex(`uniq_issue_subscribers_user`)
      .on(table.issueId, table.userId)
      .where(sql`user_id IS NOT NULL`),
    uniqueIndex(`uniq_issue_subscribers_email`)
      .on(table.issueId, table.email)
      .where(sql`email IS NOT NULL`),
    // Plain (non-partial) on issue_id: the RI cascade's unconditional
    // `DELETE … WHERE issue_id = $1` can't use the partial uniques above (no
    // predicate implication), nor can issues.move's board_id rewrite.
    index(`idx_issue_subscribers_issue`).on(table.issueId),
    index(`idx_issue_subscribers_user`).on(table.userId),
    index(`idx_issue_subscribers_team`).on(table.teamId),
    index(`idx_issue_subscribers_board`).on(table.boardId),
  ]
)

// ---------------------------------------------------------------------------
// NEW-1: ONE session tree, root = worker
// ---------------------------------------------------------------------------
// A chat IS a root session (`parent_id` NULL); children are sub-sessions
// on any device. Every session does its own work (the composer's model and
// plan mode, a worktree when `repository_id` is set) and spawns children
// only when it fans out; there is no dispatcher. The chat facets live on
// the root (`title`, `guide`; its issues = the UNION of the tree's
// `session_issues`, its PRs via `pull_requests`). Every start and message
// is `sessions.send` and the DATABASE is the bus: a new session is a
// `queued` row naming its device, which picks it up off the sessions shape;
// the SERVER posts every child transition into the parent's conversation
// (`lib/sessions/bus.ts`) and into every live session whose watch
// names the child, and a watchdog (`lib/sessions/watchdog.ts`) flags what
// stalls.
//
// NEW-2: a team AGENT is a definition row (`agents`, below) and RUNS as
// conversation sessions: one root per (agent, member) = that member's
// private DM with it (`agent_id` set, `user_id` = the member, the agent's
// device and login), never ending. Its name, icon and color live on the
// agent definition only (NEW-8 dropped the session mirrors).
//
// Visibility (ONE rule ×4): `shared` is stamped at creation = the device is
// shared with the team (a child inherits its root's). Shared rows sync to
// every team member (read, post, answer, Stop); unshared rows to the starter
// only. The shape = `team_id IN (member teams) AND (shared OR user_id = me)`;
// every child table carries `shared` + `owner_id` mirrors so its shape stays
// single-table. The account that RUNS a session is derived from the devices
// rows (`lib/sessions/host.ts`): the starter's own row for `device_id`, else
// the row sharing the team.
export const sessions = pgTable(
  `sessions`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // The tree. NULL parent = a root. `root_id` = the root's id (its own on
    // a root), written by the app at insert; `depth` = 0 on a root
    // (follow-up cap: contract sessionsSend.treeMaxDepth).
    parentId: uuid(`parent_id`).references((): AnyPgColumn => sessions.id, {
      onDelete: `cascade`,
    }),
    rootId: uuid(`root_id`)
      .notNull()
      .references((): AnyPgColumn => sessions.id, { onDelete: `cascade` }),
    depth: integer().notNull().default(0),
    // SERVER-ONLY (#EXP-1402): the ENDED row this one continues (written by
    // `sessions.send` when an ended child continues as a sibling, or a moved
    // root as its child). A logical session = this lineage, never `branch`.
    continuedFromId: uuid(`continued_from_id`).references((): AnyPgColumn => sessions.id, {
      onDelete: `set null`,
    }),
    // NEW-2: the agent this is a conversation session OF (a root; one per
    // (agent, user_id)); its children carry nothing (they resolve through
    // the root). NULL = a chat.
    agentId: uuid(`agent_id`).references((): AnyPgColumn => agents.id, {
      onDelete: `cascade`,
    }),
    // #EXP-1383: a ROOT a team agent's session started (a chat its
    // conversation spawned): the tree acts as that agent and stays in its
    // team like the conversation itself (acting agent = `agent_id ??
    // started_by_agent_id`). SYNCED.
    startedByAgentId: uuid(`started_by_agent_id`).references(
      (): AnyPgColumn => agents.id,
      { onDelete: `set null` }
    ),
    // VAPP-110: the APP this is a member's EDITOR session OF (a root; one
    // per (app, user_id), live only while that member has the editor open:
    // leaving ends the tree, the next message revives the same root). NULL = not an
    // editor session.
    appId: uuid(`app_id`).references((): AnyPgColumn => apps.id, {
      onDelete: `cascade`,
    }),
    // VAPP-229 (via-app.json): the app whose exposed tool or automation
    // created it (NOT `app_id`, the editor session's app; the apps broker's server-side context, never input);
    // reads "via <app>" ×4. NULL = a person's or agent's own write. SYNCED.
    viaAppId: uuid(`via_app_id`).references((): AnyPgColumn => apps.id, {
      onDelete: `set null`,
    }),
    // ── runner ──
    // The STARTER (the real person; a teammate's start on a shared server
    // device stays theirs). Visibility keys on it.
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    // The steer deviceId of the machine that runs it (no FK: devices rows
    // are per (user, deviceId)). The device picks up `queued` rows naming it.
    deviceId: varchar(`device_id`, { length: 128 }).notNull(),
    // The agent CLI (contract codingAgent), its account profile, model,
    // effort and launch switches — the composer's pickers, fixed at start;
    // a child inherits its parent's.
    cli: varchar({ length: 16 }),
    account: varchar({ length: 64 }),
    model: varchar({ length: 64 }),
    effort: varchar({ length: 32 }),
    // EXP-1583: claude only, the model its SUBAGENTS run on
    // (`CLAUDE_CODE_SUBAGENT_MODEL`); NULL = the device's own default.
    subagentModel: varchar(`subagent_model`, { length: 64 }),
    computerUse: boolean(`computer_use`).notNull().default(false),
    // SERVER-ONLY (EXP-1140): the team MCP servers this session picked —
    // the only ids `mcpServers.resolveForLaunch` hands credentials for.
    mcpServerIds: jsonb(`mcp_server_ids`).$type<string[]>(),
    // SERVER-ONLY (#EXP-1656): the team skills this session picked (+ menu,
    // an agent's defaults, or inherited from the parent) — the only ids
    // `skills.resolveForLaunch` hands bodies for.
    skillIds: jsonb(`skill_ids`).$type<string[]>(),
    // SERVER-ONLY (#EXP-2328, fixtures/design-systems.json `pickup`): the
    // design system this session resolved at its first brief (repository
    // override → team default → none), pinned for its whole life; a child
    // takes its parent's pin. `design_system_pinned_at` null = not resolved
    // yet; set with a null version = resolved to none.
    designSystemVersionId: uuid(`design_system_version_id`).references((): AnyPgColumn => designSystemVersions.id, {
      onDelete: `set null`,
    }),
    designSystemPinnedAt: timestamp(`design_system_pinned_at`, { withTimezone: true }),
    // SERVER-ONLY (#EXP-2772, design-systems.json `pickup.picked`): the pin
    // came from the start's `designSystemPick` (or a picked parent's), so the
    // brief names its source `picked`.
    designSystemPicked: boolean(`design_system_picked`).notNull().default(false),
    // SERVER-ONLY (#EXP-2329, design-system-pages.json EDITOR CHAT): the
    // design system this root is the viewer's EDITOR CHAT for (`sessions.send
    // {designSystemId}`); its brief carries the editor section. Deleting the
    // system leaves the chat as a plain one.
    designSystemId: uuid(`design_system_id`).references((): AnyPgColumn => designSystems.id, { onDelete: `set null` }),
    repositoryId: uuid(`repository_id`).references(() => repositories.id, {
      onDelete: `set null`,
    }),
    // The session's working branch (device-written at claim).
    branch: varchar({ length: 255 }),
    // SERVER-ONLY (#FEED-348, merge-train.json `holders`): the branch the
    // device cut the worktree from (`sessions.report {baseBranch}`, desktop
    // + CLI); the train holds a PR only for a busy descendant that feeds its
    // head. Null = not recorded (an older client: it holds, as before).
    baseBranch: varchar(`base_branch`, { length: 255 }),
    // ── state ──
    status: sessionStatusEnum().notNull().default(`queued`),
    // Device-written turn state (EXP-848): the ONLY list-spinner input ×4.
    busy: boolean().notNull().default(false),
    // EXP-1374: busy ONLY because background tasks (shells, subagents,
    // workflows) still run after the turn ended (device-written); the slot
    // stays occupied, the card reads "Background task".
    background: boolean().notNull().default(false),
    // A question/plan card waits for a person (the "Needs you" group); the
    // server also holds it true while `blocked` is set.
    needsInput: boolean(`needs_input`).notNull().default(false),
    // Why the session cannot proceed (contract codingSessionBlocked.kinds):
    // the usage wall (device-written), or the watchdog's `device_offline`,
    // `unclaimed`, `stuck`. A blocked session stays live.
    blocked: jsonb().$type<CodingSessionBlocked>(),
    startedAt: timestamp(`started_at`, { withTimezone: true }),
    lastTurnAt: timestamp(`last_turn_at`, { withTimezone: true }),
    // EXP-1374: the latest sign of life beyond a row write (SERVER-ONLY):
    // the heartbeat's per-session activity (a tool call, terminal output),
    // an MCP call by the session, a push to its branch. The stuck watchdog
    // measures from greatest(updated_at, last_activity_at).
    lastActivityAt: timestamp(`last_activity_at`, { withTimezone: true }),
    // EXP-1413 (SERVER-ONLY): a person's Stop interrupted a busy turn; set
    // until the session works again. The yolo automerge waits on it, so a
    // stopped turn's half-done work never merges.
    stoppedAt: timestamp(`stopped_at`, { withTimezone: true }),
    endedAt: timestamp(`ended_at`, { withTimezone: true }),
    // #EXP-2583: the saved prompt a root was started with (sessions_send
    // {promptId}). Server-only, shape-excluded (MCP sessions list/get).
    promptId: uuid(`prompt_id`).references((): AnyPgColumn => prompts.id, { onDelete: `set null` }),
    // #EXP-2583 (eagent fixtures/end-reasons.json): why it ended, stamped as
    // the row flips (done | usage | login | offline | watchdog | stopped |
    // gone); NULL = live, or ended before it existed. Server-only,
    // shape-excluded (MCP sessions list/get read it): no client floor.
    endReason: varchar(`end_reason`, { length: 16 }).$type<SessionEndReason>(),
    // #FEED-386 (eagent start-replay.json): ROOT rows a calling SESSION
    // started: that session, and the sha256 hex of the normalised start
    // (`startReplayKey`; NULL = a sealed start without the gateway's
    // `startDigest`, never replayed). A retried start returns the root.
    // Server-only, shape-excluded.
    startedBySessionId: uuid(`started_by_session_id`).references((): AnyPgColumn => sessions.id, { onDelete: `set null` }),
    startDigest: varchar(`start_digest`, { length: 64 }),
    // ── visibility ── (stamped at creation, never changes)
    shared: boolean().notNull().default(false),
    // #EXP-2231 (device-sandbox.json): runs in its device's sandbox, decided
    // at start (the device's sandbox on and the tree not its owner's). Synced.
    sandboxed: boolean().notNull().default(false),
    // ── chat facets (roots) ──
    // Set by a person or the agent; NULL = derived for display
    // (session-title.json). On a child: the CLI's auto-name (EXP-905).
    title: varchar({ length: 255 }),
    // The chat's ONE Guide = every PR body (`guide_write`, FOR UPDATE).
    guide: jsonb().$type<GuideEntry[]>(),
    // #EXP-1383: when this session's device last fetched its brief
    // (`sessions.brief` stamps it): the agent instructions it runs on are
    // the ones of that moment. SYNCED (chats.json `agentHint`).
    agentInstructionsAt: timestamp(`agent_instructions_at`, {
      withTimezone: true,
    }),
    // ── sealed content (EXP-1458, fixtures/sealed-content.json) ──
    // ROOT rows only: the tree's X25519 public key (base64url, 32 bytes) and
    // its current epoch; both NULL until a key exists (`sessionKeys.create`).
    // SYNCED: anyone who may write to the tree seals to it.
    sealPublicKey: varchar(`seal_public_key`, { length: 43 }),
    sealEpoch: integer(`seal_epoch`),
    // #FEED-177: the epoch a ROTATION must supersede, set when the tree
    // turned private and teammates' wraps were dropped (an install that
    // unwrapped the key could still open what is sealed to it); the next
    // key `create` (`seal_epoch + 1`, by the starter or the executing
    // device's holder) clears it. SYNCED: the holders read it.
    sealRotateEpoch: integer(`seal_rotate_epoch`),
    // The title as a body envelope (`exp-sealed:v1:…`); `title` stays a
    // neutral fallback. SYNCED.
    sealedTitle: text(`sealed_title`),
    // #EDE-97 (sealed-content.json `clearTree`): ROOT rows only: an outside
    // MCP client (no device gateway, no `seal`) started this tree, so it
    // stays in clear FOR LIFE (that client cannot encrypt, yet keeps sending
    // and reading): nobody keys it (`sessionKeys.create` / an inline `seal`
    // refused), writers send plaintext. Every other tree is sealed. SYNCED.
    clearTree: boolean(`clear_tree`).notNull().default(false),
    // #EXP-2161 (member-space.json, TEAMS): ROOT rows only: started through a
    // member space. Nothing it starts ever runs on its member's own machines.
    // Server-only.
    viaSpace: boolean(`via_space`).notNull().default(false),
    // #EXP-1730 (one-tree model): the list digest of this session's messages
    // (domain-contract `conversationDigest`), mirrored from its kind-session
    // conversation by trigger `mirror_conversation_digest` until phase B
    // drops `conversations`. A digest-only write never bumps `updated_at`.
    // SYNCED.
    digest: jsonb().$type<ConversationDigestJson>(),
    // #EXP-1720 (emcp access.json `assistantScope`): the Assistant's
    // conversation ROOT only = the teams its member picked for the latest
    // turn (the composer's Teams row); NULL = every team they belong to. The
    // gate clamps the tree to the pick ∩ their teams. SYNCED (the picker).
    scopeTeamIds: uuid(`scope_team_ids`).array(),
    // #EXP-1961 (etalk voice-call.json `callSession`): non-null = a CALL
    // session, a child of the chat it runs under (the server's mark, like a
    // meeting's; never on the wire). Its call's times, whether its next
    // reply is the summary, and how far it read the chat. SYNCED (the call
    // card, phase 4).
    voiceCall: jsonb(`voice_call`).$type<SessionVoiceCall>(),
    // #EXP-1731 (eagent subagents.json): non-null = a CLI SUBAGENT row the
    // device writes (`sessions.subagent`): the CLI's own id of it (Claude's
    // Task/Agent tool id, Codex's spawned thread). It shares its parent's
    // device, worktree and branch, takes no messages (a send goes to its
    // parent) and holds no tree slot. Unique per parent.
    subagentKey: text(`subagent_key`),
    // #NEW-49 (eagent wakeups.json WATCH EVENTS): what this session waits
    // on, the PUBLIC projection of its `session_watches` rows (oldest
    // first: {id, kind, label}), rewritten in the same transaction as every
    // watch change (`lib/sessions/watches.ts syncWatching`). SYNCED: the
    // row, the header and the Dock say "Waiting on …" from it.
    watching: jsonb().$type<SessionWatchingJson[]>(),
    ...timestamps,
  },
  (table) => [
    // #EXP-1731: one row per (parent, subagent key): two racing first edges
    // make one row (ON CONFLICT).
    uniqueIndex(`uniq_sessions_subagent_key`)
      .on(table.parentId, table.subagentKey)
      .where(sql`subagent_key IS NOT NULL`),
    // One conversation per (agent, member).
    uniqueIndex(`uniq_sessions_agent_conversation`)
      .on(table.agentId, table.userId)
      .where(sql`agent_id IS NOT NULL AND parent_id IS NULL`),
    index(`idx_sessions_agent`).on(table.agentId),
    // VAPP-110: one editor session per (app, member).
    uniqueIndex(`uniq_sessions_app_editor`)
      .on(table.appId, table.userId)
      .where(sql`app_id IS NOT NULL AND parent_id IS NULL`),
    index(`idx_sessions_app`).on(table.appId),
    check(
      `sessions_root_check`,
      sql`(parent_id IS NULL AND depth = 0 AND root_id = id) OR (parent_id IS NOT NULL AND depth > 0)`
    ),
    index(`idx_sessions_team`).on(table.teamId),
    index(`idx_sessions_parent`).on(table.parentId),
    index(`idx_sessions_root`).on(table.rootId),
    index(`idx_sessions_user`).on(table.userId),
    // #FEED-386: a start's replay lookup (the caller's recent roots).
    index(`idx_sessions_started_by_session`)
      .on(table.startedBySessionId, table.createdAt)
      .where(sql`started_by_session_id IS NOT NULL`),
    // The device pickup + the watchdog.
    index(`idx_sessions_device_live`)
      .on(table.deviceId, table.status)
      .where(sql`status <> 'ended'`),
  ]
)

// #NEW-49 (eagent wakeups.json WATCH EVENTS): what a session WAITS ON, one
// row per watch. `session` = another session (the bus delivers its every
// transition here as to its parent, until it ends: `sessions.send({wakeOn})`;
// a root started from inside a session is watched by its starter);
// `pr_checks` = a PR's CI settled; `pr_closed` = a PR merged or closed;
// `issue_status` = an issue moved (to `status` when set); `at` = a time.
// Every event watch fires ONCE (one pending line, then the row is gone); a
// gone subject fires it too. `label` = what a person reads ("CI #1130",
// "EXP-12", "14:30"), resolved when the watch is made. SERVER-ONLY: the
// synced projection is `sessions.watching`.
export const sessionWatches = pgTable(
  `session_watches`,
  {
    id: uuidPk(),
    // #NEW-147 (emcp tasks.json): the WATCHER is a session (`watcher_kind`
    // session, `session_id`) or an external host's MCP task (`mcp_task`,
    // `task_id`): exactly one of the two is set.
    sessionId: uuid(`session_id`).references(() => sessions.id, { onDelete: `cascade` }),
    watcherKind: varchar(`watcher_kind`, { length: 16 }).$type<SessionWatcherKind>().notNull().default(`session`),
    taskId: varchar(`task_id`, { length: 64 }).references((): AnyPgColumn => mcpTasks.id, { onDelete: `cascade` }),
    kind: varchar({ length: 16 }).$type<SessionWatchKind>().notNull(),
    // The watched session, PR or issue (null for `at`). No FK: a gone
    // subject fires its watches (`gone`), it never cascades them silently.
    subjectId: uuid(`subject_id`),
    status: varchar({ length: 32 }),
    at: timestamp({ withTimezone: true }),
    label: varchar({ length: 64 }).notNull(),
    // #EXP-2384: a `pr_checks` watch stays while its PR is live; what it last
    // fired for (`<headSha>:<state>`), so a second settling write for the
    // same head wakes nobody twice. Null = never fired.
    fired: varchar({ length: 160 }),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    index(`idx_session_watches_session`).on(table.sessionId),
    index(`idx_session_watches_task`).on(table.taskId),
    check(
      `session_watches_one_watcher`,
      sql`(watcher_kind = 'session' AND session_id IS NOT NULL AND task_id IS NULL) OR (watcher_kind = 'mcp_task' AND task_id IS NOT NULL AND session_id IS NULL)`
    ),
    // The firing lookups: who watches this subject; which times are due.
    index(`idx_session_watches_subject`).on(table.subjectId, table.kind),
    index(`idx_session_watches_at`).on(table.at).where(sql`kind = 'at'`),
    // An equal watch is held once (eagent `sameWatch`).
    unique(`uniq_session_watches_same`)
      .on(table.sessionId, table.taskId, table.kind, table.subjectId, table.status, table.at)
      .nullsNotDistinct(),
  ]
)

// #EXP-2582 `lane`: the watcher's own job was granted a device lane (eagent
// lanes.json): subject = the watcher itself, `status` = the lane class.
export type SessionWatchKind = `session` | `pr_checks` | `pr_closed` | `issue_status` | `at` | `lane`
/** #NEW-147: who waits (packages/eagent fixtures/rules.json `watcher`). */
export type SessionWatcherKind = `session` | `mcp_task`
export type McpTaskStatus = `working` | `input_required` | `completed` | `cancelled` | `failed`

// #NEW-147 (packages/emcp fixtures/tasks.json): an external MCP host's
// TASK, the second kind of watcher on `session_watches`. SERVER-ONLY, no
// shape: the host polls `tasks/get` (derived live from the watched session).
// `id` = the taskId (`tsk_` + 32 random bytes base64url), `principal` =
// `user:<id>|client:<grant>`; `status` holds the terminal outcome (and
// `working` while live); `result` / `error` the terminal payload.
export const mcpTasks = pgTable(
  `mcp_tasks`,
  {
    id: varchar({ length: 64 }).primaryKey(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    grant: varchar({ length: 160 }).notNull(),
    principal: varchar({ length: 256 }).notNull(),
    teamId: uuid(`team_id`).references(() => teams.id, { onDelete: `cascade` }),
    // `session` (ref = the watched session) | `events` (its event watches) |
    // #FEED-295 `transfer` (ref = the watched device_transfers row).
    kind: varchar({ length: 16 }).$type<`session` | `events` | `transfer`>().notNull(),
    ref: uuid(),
    status: varchar({ length: 24 }).$type<McpTaskStatus>().notNull().default(`working`),
    statusMessage: text(`status_message`),
    result: jsonb().$type<Record<string, unknown>>(),
    error: jsonb().$type<{ code: number; message: string }>(),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
    lastUpdatedAt: timestamp(`last_updated_at`, { withTimezone: true }).notNull().defaultNow(),
    expiresAt: timestamp(`expires_at`, { withTimezone: true }).notNull(),
  },
  (table) => [
    index(`idx_mcp_tasks_principal`).on(table.principal, table.status),
    index(`idx_mcp_tasks_ref`).on(table.ref),
    index(`idx_mcp_tasks_expires`).on(table.expiresAt),
  ]
)

// #NEW-147: the MRTR requestStates already redeemed (single use across
// restarts, packages/emcp fixtures/protocol.json `stateCases` `replayed`):
// one row per spent `jti`, kept until the state's own expiry. Server-only.
export const mcpRequestStates = pgTable(
  `mcp_request_states`,
  {
    jti: varchar({ length: 64 }).primaryKey(),
    expiresAt: timestamp(`expires_at`, { withTimezone: true }).notNull(),
  },
  (table) => [index(`idx_mcp_request_states_expires`).on(table.expiresAt)]
)

// #NEW-149 (packages/emcp fixtures/files.json, D5): an MCP file staged
// out of band (`upload_required`): the attachment its signed PUT creates
// is not the caller's until the tool's retry finalizes it, which deletes
// this row; the watchdog deletes what nobody finalized (the attachment
// row and its object) after `staging.ttlMs`. No FK: the attachment row
// does not exist until the bytes land.
export const mcpFileStagings = pgTable(
  `mcp_file_stagings`,
  {
    attachmentId: uuid(`attachment_id`).primaryKey(),
    userId: text(`user_id`).notNull(),
    expiresAt: timestamp(`expires_at`, { withTimezone: true }).notNull(),
  },
  (table) => [index(`idx_mcp_file_stagings_expires`).on(table.expiresAt)]
)

// #NEW-147 (packages/emcp fixtures/elicitation.json URL MODE): the row an
// URL elicitation `${APP_URL}/mcp/elicit/<id>` names: why (`purpose`), for
// whom (`user_id` = the state principal's member) and where the page sends
// the member after checking it is them (`target`, a same-origin path or the
// GitHub App's install page). Server-only; swept at expiry.
export const mcpElicitations = pgTable(
  `mcp_elicitations`,
  {
    id: varchar({ length: 64 }).primaryKey(),
    purpose: varchar({ length: 32 }).notNull(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    grant: varchar({ length: 160 }).notNull(),
    target: text().notNull(),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
    openedAt: timestamp(`opened_at`, { withTimezone: true }),
    expiresAt: timestamp(`expires_at`, { withTimezone: true }).notNull(),
  },
  (table) => [index(`idx_mcp_elicitations_expires`).on(table.expiresAt)]
)

/** #NEW-49: one entry of the synced `sessions.watching`. */
export interface SessionWatchingJson {
  id: string
  /** #EXP-2582: a `lane` wait is never projected (the device queue shows it). */
  kind: Exclude<SessionWatchKind, `lane`>
  /** The watched session, PR or issue (null for `at`). */
  subjectId: string | null
  label: string
  /** `at` only (ISO). */
  at?: string | null
  /** #EXP-2443: when the watch was set (ISO; absent on rows synced before). */
  createdAt?: string | null
}

// EXP-1458: a session tree's secret, wrapped (`push_seal`) for each reader
// install, per epoch (fixtures/sealed-content.json). The readers rule and
// the key API live in `lib/trpc/session-keys.ts`. Server-only, no shape.
export const sessionKeys = pgTable(
  `session_keys`,
  {
    id: uuidPk(),
    rootId: uuid(`root_id`)
      .notNull()
      .references((): AnyPgColumn => sessions.id, { onDelete: `cascade` }),
    epoch: integer().notNull(),
    installId: uuid(`install_id`)
      .notNull()
      .references(() => installs.id, { onDelete: `cascade` }),
    // base64url(push_seal(installs.x25519_public, tree_secret)), 81 bytes.
    wrapped: text().notNull(),
    createdByInstallId: uuid(`created_by_install_id`).references(
      () => installs.id,
      { onDelete: `set null` }
    ),
    // #EXP-1950 (fixtures/wrap-signature.json): the maker's ed25519
    // signature over (root, epoch, tree public key, recipient endpoint id,
    // wrapped), base64url, verified on write, and the maker's endpoint id
    // (kept when `created_by_install_id` goes null). Both null = unsigned.
    signature: varchar({ length: 86 }),
    signerEndpointId: varchar(`signer_endpoint_id`, { length: 64 }),
    // #EXP-2119 (sealed-content.json OLDER EPOCHS): the tree public key of a
    // SUPERSEDED epoch, stamped by the rotation. Null = the root's current
    // epoch, or superseded before this column existed.
    treePublicKey: varchar(`tree_public_key`, { length: 43 }),
    createdAt: timestamp(`created_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
  },
  (table) => [
    uniqueIndex(`uniq_session_keys_root_epoch_install`).on(
      table.rootId,
      table.epoch,
      table.installId
    ),
    index(`idx_session_keys_install`).on(table.installId),
  ]
)

// NEW-2: a team AGENT = a definition (WHO, HOW, WHEN), never a session.
// Name, icon and color like a board; server-only `instructions` (every turn's
// system append in its conversations and their children); `triggers` (a
// cron schedule or an event name, evaluated by the SERVER each watchdog
// tick, `lib/agents/triggers.ts`) with their server-only `trigger_state`;
// the runner: `device_id` + `cli` + `account` + `model` (the composer's
// picks, fixed per agent) and `owner_id` = the member whose conversation
// session a trigger wakes. Owner-written (`agents` router + MCP
// `agents_list`), member-read; synced MINUS `instructions`/`trigger_state`.
// Deleting an agent cascades its conversation sessions (and their trees).
export const agents = pgTable(
  `agents`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    name: varchar({ length: 64 }).notNull(),
    icon: varchar({ length: 64 }),
    color: varchar({ length: 7 }),
    // SERVER-ONLY (tRPC `agents.get`).
    instructions: text().notNull().default(``),
    // #EXP-1383: when `instructions` last CHANGED (create + an update that
    // edits the text; nothing else). SYNCED: the chat's "Instructions
    // changed" hint compares it with `sessions.agent_instructions_at`.
    instructionsUpdatedAt: timestamp(`instructions_updated_at`, {
      withTimezone: true,
    }),
    triggers: jsonb()
      .$type<AgentTrigger[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    // SERVER-ONLY: per-trigger bookkeeping (last evaluated tick, last fire).
    triggerState: jsonb(`trigger_state`)
      .$type<AgentTriggerState>()
      .notNull()
      .default(sql`'{}'::jsonb`),
    // #EXP-2583: its runs = the wakes the server posts into it (a trigger
    // firing, an assignment): the last one and how many. SERVER-ONLY (MCP
    // agents list/get read them): no client floor.
    lastRunAt: timestamp(`last_run_at`, { withTimezone: true }),
    runCount: integer(`run_count`).notNull().default(0),
    // #EXP-1730 (one-tree model): the runner defaults as one object
    // `{deviceId, cli, account, model}`. #EXP-2715 (phase B): the legacy
    // `device_id`/`cli`/`account`/`model` columns are gone (contract step
    // 0346); their trigger `sync_agent_defaults` kept them in step until the
    // step ran. SYNCED.
    defaults: jsonb()
      .$type<AgentDefaults>()
      .notNull()
      .default(sql`'{}'::jsonb`),
    // #EXP-1656: the team skills every run of this agent starts with (its
    // conversation and trigger sessions; children inherit). SYNCED.
    skillIds: jsonb(`skill_ids`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    // #EXP-1793: the team MCP servers every run of this agent starts with
    // (its conversation sessions, trigger firings and the roots its tree
    // starts; children inherit). SYNCED (ids only; `mcp_servers` stays
    // server-only).
    mcpServerIds: jsonb(`mcp_server_ids`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    // #EXP-1847 (agent-settings.json `voice`): this agent's own voice:
    // language, the reference clip (an `attachments` row uploaded through
    // /api/agents/{id}/voice-clip, never swept while named here), what the
    // clip says, and its wake phrase. `{}` = the member's voice settings.
    // SYNCED.
    voice: jsonb()
      .$type<AgentVoice>()
      .notNull()
      .default(sql`'{}'::jsonb`),
    ownerId: text(`owner_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    // S-3 / #EXP-1989 (agent-settings.json `assistant`): `assistant` = the
    // owner's ONE Assistant across their teams, in their personal team (only
    // they read it in lists and edit it; never deleted; `uniq_agents_assistant`
    // holds one per owner); `agent` = a team agent. SYNCED.
    role: agentRoleEnum(`role`).notNull().default(`agent`).$type<AgentRole>(),
    // #EXP-1990 (agent-settings.json `groupChat`): a team agent's ONE chat,
    // its group chat root (never set for an Assistant or an app's agent;
    // NULL = none yet, or the switch is off). Written with the root, under
    // this row's lock. SYNCED: clients open the chat by this id.
    groupChatId: uuid(`group_chat_id`).references((): AnyPgColumn => sessions.id, {
      onDelete: `set null`,
    }),
    sortOrder: doublePrecision(`sort_order`).notNull().default(0),
    // #FEED-365 (agent-settings.json `repository`): the team repository every
    // conversation of this team agent starts in (a root with
    // `repository_id`: its own worktree); NULL = the scratch dir.
    // SERVER-ONLY (tRPC `agents.get`, MCP agents get): no client floor.
    repositoryId: uuid(`repository_id`).references((): AnyPgColumn => repositories.id, {
      onDelete: `set null`,
    }),
    ...timestamps,
  },
  (table) => [
    index(`idx_agents_team`).on(table.teamId),
    index(`idx_agents_defaults_device`).on(sql`(defaults->>'deviceId')`),
    uniqueIndex(`uniq_agents_assistant`)
      .on(table.ownerId)
      .where(sql`role = 'assistant'`),
  ]
)

// NEW-2: EVENTS, the team's event stream (synced, listed on the Agents
// page). A row = a NAME (free text: the server builtins
// `issue.created` / `issue.status_changed` / `pr.opened` / `pr.merged` /
// `session.ended`, or anything an agent emits over MCP `events_emit`, e.g.
// `ui-changed`) + a jsonb payload + who emitted it (a session, a person, or
// the server). An agent trigger `{kind: event, name}` makes the server post
// the event into the agent owner's conversation session as it lands
// (`lib/events.ts`); an agent never fires on its own emit. Rows older than
// contract `events.retentionDays` are pruned by the watchdog.
export const eventEmitterEnum = pgEnum(`event_emitter`, eventEmitterValues)
// #EXP-2677: a transaction id (`xid8`), read as a decimal string.
const xid8 = customType<{ data: string; driverData: string }>({ dataType: () => `xid8` })
export const events = pgTable(
  `events`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    name: varchar({ length: 128 }).notNull(),
    payload: jsonb().$type<Record<string, unknown>>().notNull().default(sql`'{}'::jsonb`),
    emittedBy: eventEmitterEnum(`emitted_by`).notNull().$type<EventEmitter>(),
    sessionId: uuid(`session_id`).references((): AnyPgColumn => sessions.id, {
      onDelete: `set null`,
    }),
    userId: text(`user_id`).references(() => users.id, { onDelete: `set null` }),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
    // #EXP-2677 (event core P1, @exp/emcp fixtures/events.json): the
    // resumable ORDER (`id` is a uuid and one tx's rows share created_at):
    // the cursor of MCP `events/poll` and the `events_seq` NOTIFY payload.
    // Rows written before migration 0340 got theirs in table order (no
    // backfill). The four columns below are SERVER-ONLY (not in the shape's
    // allowlist: no client floor).
    seq: bigserial({ mode: `number` }).notNull(),
    // The writing transaction (pg_current_xact_id()). seq is taken at
    // INSERT, not at commit, so two writers can commit out of seq order: a
    // reader returns only rows whose transaction is older than every one
    // still running (pg_snapshot_xmin) and orders by (tx_id, seq), so a
    // cursor never steps over a row that commits later.
    txId: xid8(`tx_id`).notNull().default(sql`pg_current_xact_id()`),
    // The resource the event is about, a URI (`exp://issues/<id>`).
    subject: varchar({ length: 512 }),
    // The board of an issue/comment/label event: a board filter never scans payload.
    boardId: uuid(`board_id`),
    // Who caused the write when it was not a person or session acting
    // directly: `app:<appId>` | `upstream:<serverId>` (echo suppression).
    origin: varchar({ length: 160 }),
    // One event per key and team: a second emit with the key is a no-op.
    idempotencyKey: varchar(`idempotency_key`, { length: 255 }),
  },
  (table) => [
    index(`idx_events_team_created`).on(table.teamId, table.createdAt),
    index(`idx_events_team_name`).on(table.teamId, table.name),
    uniqueIndex(`uniq_events_seq`).on(table.seq),
    index(`idx_events_team_tx_seq`).on(table.teamId, table.txId, table.seq),
    index(`idx_events_tx_seq`).on(table.txId, table.seq),
    index(`idx_events_board_tx_seq`).on(table.boardId, table.txId, table.seq).where(sql`board_id IS NOT NULL`),
    uniqueIndex(`uniq_events_idempotency`)
      .on(table.teamId, table.idempotencyKey)
      .where(sql`idempotency_key IS NOT NULL`),
  ]
)

// #EXP-2679 (event core P3, @exp/emcp fixtures/events.json `webhook`;
// SEP-3415 §Webhook-Based Delivery): the MCP `events/subscribe` webhook
// subscriptions (lib/events-webhooks.ts). SERVER-ONLY, both tables: no shape
// proxy, so no client floor. A row is keyed by (principal, url, name,
// arguments) (§Subscription identity); `public_id` is the derived
// `X-MCP-Subscription-Id`. The secret is client-supplied and sealed with the
// eMCP vault (slot `event_webhook_subscriptions.secret_ciphertext.<id>`); a
// rotated one keeps signing beside the new one until
// `previous_secret_until` (§Webhook security: dual-sign). The read position
// (`position_tx_id`, `position_seq`) is the last event the enqueue pass has
// looked past, in the feed's (tx_id, seq) order. `expires_at` null = no
// expiry (only when the client asked `ttlMs: null`; §Subscription TTL), so
// the row and its `verified_at` are durable (§Webhook security: a
// persisted no-expiry subscription persists its verification).
export const eventWebhookSubscriptions = pgTable(
  `event_webhook_subscriptions`,
  {
    id: uuidPk(),
    publicId: varchar(`public_id`, { length: 32 }).notNull(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    /** The OAuth client that subscribed (its grant is rechecked per pass). */
    clientId: text(`client_id`),
    /** The `mcp_sign_ins` row that subscribed (null = the member's own
     *  credential); no FK, a revoked sign-in's subscription is terminated. */
    signInId: uuid(`sign_in_id`),
    /** The subscribing key's or session's (lib/auth/signed-in-with.ts). */
    signedInWith: text(`signed_in_with`),
    name: varchar({ length: 128 }).notNull(),
    arguments: jsonb().$type<Record<string, string>>().notNull().default(sql`'{}'::jsonb`),
    argumentsKey: text(`arguments_key`).notNull(),
    url: text().notNull(),
    /** The teams the subscription reads, as resolved at subscribe time. */
    teamIds: jsonb(`team_ids`).$type<string[]>().notNull().default(sql`'[]'::jsonb`),
    secretCiphertext: text(`secret_ciphertext`).notNull(),
    previousSecretCiphertext: text(`previous_secret_ciphertext`),
    previousSecretUntil: timestamp(`previous_secret_until`, { withTimezone: true }),
    positionTxId: xid8(`position_tx_id`).notNull(),
    positionSeq: bigint(`position_seq`, { mode: `number` }).notNull(),
    /** When the enqueue pass last moved past the position (a retention gap
     *  when older than the event retention). */
    positionAt: timestamp(`position_at`, { withTimezone: true }).notNull().defaultNow(),
    expiresAt: timestamp(`expires_at`, { withTimezone: true }),
    active: boolean().notNull().default(true),
    verifiedAt: timestamp(`verified_at`, { withTimezone: true }),
    /** Set when a `terminated` envelope is queued: nothing else is enqueued
     *  and the row goes once it is sent (or given up on). */
    terminatedAt: timestamp(`terminated_at`, { withTimezone: true }),
    lastDeliveryAt: timestamp(`last_delivery_at`, { withTimezone: true }),
    lastError: varchar(`last_error`, { length: 32 }),
    failedSince: timestamp(`failed_since`, { withTimezone: true }),
    windowStartedAt: timestamp(`window_started_at`, { withTimezone: true }),
    windowAttempts: integer(`window_attempts`).notNull().default(0),
    windowFailures: integer(`window_failures`).notNull().default(0),
    ...timestamps,
  },
  (table) => [
    unique(`uniq_event_webhook_subscriptions_key`).on(table.userId, table.url, table.name, table.argumentsKey, table.clientId, table.signInId).nullsNotDistinct(),
    uniqueIndex(`uniq_event_webhook_subscriptions_public_id`).on(table.publicId),
    index(`idx_event_webhook_subscriptions_expires`).on(table.expiresAt).where(sql`expires_at IS NOT NULL`),
  ]
)

// #EXP-2679: the durable webhook OUTBOX (SERVER-ONLY): one row per message
// to one subscription (an event, or a `gap` / `terminated` control
// envelope). `webhook_id` is minted here (`msg_<random>`, control
// `msg_<type>_<random>`; never derived from the event id) and kept across
// retries; each attempt re-signs with a fresh timestamp (§Webhook security).
// `payload` is the body WITHOUT its `cursor` (the safe-to-persist watermark
// is computed per attempt from the pending rows' positions, §Webhook event
// delivery).
export const eventWebhookDeliveries = pgTable(
  `event_webhook_deliveries`,
  {
    id: uuidPk(),
    subscriptionId: uuid(`subscription_id`)
      .notNull()
      .references(() => eventWebhookSubscriptions.id, { onDelete: `cascade` }),
    webhookId: varchar(`webhook_id`, { length: 64 }).notNull(),
    // Documented varchar: event | gap | terminated.
    kind: varchar({ length: 16 }).notNull(),
    payload: jsonb().$type<Record<string, unknown>>().notNull(),
    txId: xid8(`tx_id`),
    seq: bigint({ mode: `number` }),
    attempts: integer().notNull().default(0),
    nextAttemptAt: timestamp(`next_attempt_at`, { withTimezone: true }).notNull().defaultNow(),
    firstAttemptAt: timestamp(`first_attempt_at`, { withTimezone: true }),
    // Documented varchar: pending | delivered | abandoned.
    status: varchar({ length: 16 }).notNull().default(`pending`),
    lastError: varchar(`last_error`, { length: 32 }),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
    deliveredAt: timestamp(`delivered_at`, { withTimezone: true }),
  },
  (table) => [
    uniqueIndex(`uniq_event_webhook_deliveries_webhook_id`).on(table.webhookId),
    index(`idx_event_webhook_deliveries_due`).on(table.nextAttemptAt).where(sql`status = 'pending'`),
    index(`idx_event_webhook_deliveries_sub_pending`).on(table.subscriptionId, table.txId, table.seq).where(sql`status = 'pending'`),
  ]
)

// NEW-2: PROMPTS replace actions: a name, a curated icon and a markdown
// body, nothing else (no inputs, triggers, repository or pick types). They
// live in the composer's `/` menu and Settings → Prompts; running one =
// `sessions.send({promptId, text})`: a root whose first message is the body
// plus what was typed, titled after the prompt. Synced MINUS `body` (tRPC
// `prompts.get` / MCP `prompts_get`); owner-written, member-read.
export const prompts = pgTable(
  `prompts`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    name: varchar({ length: 255 }).notNull(),
    icon: varchar({ length: 64 }),
    body: text().notNull(),
    sortOrder: doublePrecision(`sort_order`).notNull().default(0),
    // #EXP-2583: the sessions started with it (`sessions.prompt_id`): the
    // last one and how many. SERVER-ONLY (MCP prompts list/get): no floor.
    lastRunAt: timestamp(`last_run_at`, { withTimezone: true }),
    runCount: integer(`run_count`).notNull().default(0),
    ...timestamps,
  },
  (table) => [
    unique().on(table.teamId, table.name),
    index(`idx_prompts_team`).on(table.teamId),
  ]
)

// #EXP-1656: team SKILLS (Claude's SKILL.md: a name, a description that
// triggers it, a markdown body; no files, no history in v1). Picked per
// session (+ menu, `sessions.skill_ids`) or per agent (`agents.skill_ids`);
// `enabled_by_default` preselects the pick. Synced MINUS `body` (tRPC
// `skills.get`; the running device fetches `skills.resolveForLaunch`);
// owner-written, member-read. Spec: domain-contract fixtures/skills.json.
export const skills = pgTable(
  `skills`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // ^[a-z0-9-]+$, ≤ 64 (Claude's skill-name rule; enforced in the router).
    name: varchar({ length: 64 }).notNull(),
    description: varchar({ length: 1024 }).notNull(),
    body: text().notNull(),
    enabledByDefault: boolean(`enabled_by_default`).notNull().default(false),
    // #VAPP-213: a BUILT-IN (fixtures/skills.json `builtin`): seeded into every
    // team and reconciled on boot to the set shipped with the server
    // (packages/exponential-ui/skills); read-only for everyone, body and
    // files served from the shipped set.
    builtin: boolean().notNull().default(false),
    createdById: text(`created_by_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    ...timestamps,
  },
  (table) => [
    unique().on(table.teamId, table.name),
    index(`idx_skills_team`).on(table.teamId),
  ]
)

// Team-shared AGENT MEMORY (part of #EXP-2584; spec: domain-contract
// fixtures/agent-memory.json). Claude's own memory files, synced by the
// launcher: `sessions.brief {withMemories}` hands a run its rows (team-wide
// + its repository's + the member's private ones), the launcher writes them
// into the profile's memory/ dir and renders MEMORY.md from them (the index
// is never stored), and `memories.upsert` brings new, changed and deleted
// files back. SERVER-ONLY: no shape, no MCP tool. `repository_id` null =
// team-wide; `user_id` set = the member's PRIVATE `user`-type memory (only
// ever handed to that member's own launcher). `updated_at` is the write's
// time (last writer wins per name), set explicitly: no updated_at trigger.
export const agentMemories = pgTable(
  `agent_memories`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    repositoryId: uuid(`repository_id`).references(() => repositories.id, { onDelete: `cascade` }),
    userId: text(`user_id`).references(() => users.id, { onDelete: `cascade` }),
    // ^[a-z0-9][a-z0-9-]*$, ≤ 64 (the memory file's stem; the router enforces it).
    name: varchar({ length: 64 }).notNull(),
    description: varchar({ length: 1024 }).notNull(),
    type: agentMemoryTypeEnum(`type`).notNull(),
    body: text().notNull(),
    createdBySessionId: uuid(`created_by_session_id`).references((): AnyPgColumn => sessions.id, {
      onDelete: `set null`,
    }),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp(`updated_at`, { withTimezone: true }).notNull().defaultNow(),
    archivedAt: timestamp(`archived_at`, { withTimezone: true }),
  },
  (table) => [
    unique(`uniq_agent_memories_scope_name`)
      .on(table.teamId, table.repositoryId, table.userId, table.name)
      .nullsNotDistinct(),
    index(`idx_agent_memories_team`).on(table.teamId),
  ]
)

// #EXP-2328 (phase 1 of #EXP-2323; spec: packages/domain-contract
// fixtures/design-systems.json): TEAM DESIGN SYSTEMS, the genUI theme as a
// team object (tokens, guidance, catalogue extensions, provenance). Members
// read, create, edit, publish and set defaults like any team object. `draft`
// = THE one editable draft (null after a publish until the next edit);
// `revision` = the optimistic counter every update and publish checks and
// bumps; `published_version` = the newest number in `design_system_versions`
// (0 = never published).
export type DesignSystemDocumentJson = Record<string, unknown>
export const designSystems = pgTable(
  `design_systems`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    name: varchar({ length: 64 }).notNull(),
    description: varchar({ length: 1024 }).notNull().default(``),
    draft: jsonb().$type<DesignSystemDocumentJson>(),
    revision: integer().notNull().default(1),
    publishedVersion: integer(`published_version`).notNull().default(0),
    createdById: text(`created_by_id`).references(() => users.id, { onDelete: `set null` }),
    updatedById: text(`updated_by_id`).references(() => users.id, { onDelete: `set null` }),
    ...timestamps,
  },
  (table) => [unique().on(table.teamId, table.name), index(`idx_design_systems_team`).on(table.teamId)]
)

// #EXP-2328: a design system's PUBLISHED versions, numbered from 1. Immutable:
// no code path updates one and `design_system_versions_immutable`
// (0001_triggers.sql) refuses an UPDATE.
export const designSystemVersions = pgTable(
  `design_system_versions`,
  {
    id: uuidPk(),
    designSystemId: uuid(`design_system_id`)
      .notNull()
      .references(() => designSystems.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    number: integer().notNull(),
    document: jsonb().$type<DesignSystemDocumentJson>().notNull(),
    note: varchar({ length: 1024 }),
    publishedById: text(`published_by_id`).references(() => users.id, { onDelete: `set null` }),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    unique().on(table.designSystemId, table.number),
    index(`idx_design_system_versions_team`).on(table.teamId),
  ]
)

// #EXP-2328: the DEFAULTS. `repository_id` null = the team default (follows
// the newest published version of `design_system_id`; null system = none);
// a repository row = that repository's override: `state` inherit | pinned
// (a published `version_id`) | none (explicit: no design system).
export const designSystemDefaults = pgTable(
  `design_system_defaults`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    repositoryId: uuid(`repository_id`).references(() => repositories.id, { onDelete: `cascade` }),
    state: varchar({ length: 16 }).$type<`inherit` | `pinned` | `none` | `team`>().notNull(),
    designSystemId: uuid(`design_system_id`).references(() => designSystems.id, { onDelete: `cascade` }),
    versionId: uuid(`version_id`).references(() => designSystemVersions.id, { onDelete: `cascade` }),
    setById: text(`set_by_id`).references(() => users.id, { onDelete: `set null` }),
    ...timestamps,
  },
  (table) => [
    uniqueIndex(`uniq_design_system_defaults_team`).on(table.teamId).where(sql`repository_id IS NULL`),
    uniqueIndex(`uniq_design_system_defaults_repository`).on(table.repositoryId).where(sql`repository_id IS NOT NULL`),
  ]
)

// VAPP-110: Exponential APPS. An app is a DECLARATIVE PACKAGE (the Exponential
// UI SDK's package format: a manifest + A2UI templates + bindings + a
// function allowlist, data never code) owned by a team and rendered inside
// every client by the Exponential UI renderers through the app host. The
// row carries the HEAD version's package (synced, so the editor's live
// preview follows every upsert; NULL until the first version lands);
// `app_versions` keeps every version (no git: the DB is the history).
// Authoring in slice 1 is agents only: a member's EDITOR session
// (`sessions.app_id`) writes versions over MCP `apps upsert`. `deleted_at`
// = the trash mirror of the apps shape. Contract caps: `contract.apps`.
export type AppPackageJson = Record<string, unknown>
export type AppAutomationState = Record<string, { checkedAt?: string; paused?: string | null; pausedAt?: string | null }>
export const apps = pgTable(
  `apps`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // The handle in URLs and MCP calls (`/t/<team>/apps/<slug>`), unique per team.
    slug: varchar({ length: 64 }).notNull(),
    name: varchar({ length: 64 }).notNull(),
    // The board icon set (a curated glyph + colour), like boards and agents.
    icon: varchar({ length: 64 }),
    color: varchar({ length: 7 }),
    description: text().notNull().default(``),
    // eApps V1 (#VAPP-210): the PUBLISHED version's package, the one members,
    // exposed tools and automations run; NULL = never published.
    package: jsonb().$type<AppPackageJson>(),
    headVersion: integer(`head_version`).notNull().default(0),
    // eApps V1: the published version's number (0 = never published) and the
    // HEAD's package while the head is ahead of it (the editor's draft; NULL
    // when head = published, so `draftPackage ?? package` is always the head).
    publishedVersion: integer(`published_version`).notNull().default(0),
    draftPackage: jsonb(`draft_package`).$type<AppPackageJson>(),
    // eApps A1 (#VAPP-220): who published the running version (an
    // automation's default SPONSOR, @exp/emcp automations.json) and the
    // automations' server state (`{<name>: {checkedAt?, pausedAt?, paused?}}`:
    // a schedule's last checked minute, a pause already notified). SERVER-ONLY
    // (behind the apps shape's column allowlist; tRPC `apps.automations`).
    publishedBy: text(`published_by`).references(() => users.id, { onDelete: `set null` }),
    automationState: jsonb(`automation_state`).$type<AppAutomationState>().notNull().default({}),
    // Release train 2026-10-23: apps are shared team content, so a deleted
    // account leaves its apps behind (NULL creator = owner-only to manage).
    createdBy: text(`created_by`).references(() => users.id, { onDelete: `set null` }),
    // VAPP-120: the typed host actions (`exponential.<noun>.<op>`, exact
    // names) the app may run as the viewer WITHOUT the consent card; the
    // creator or an owner grants them on the app's settings page.
    grantedTools: jsonb(`granted_tools`).$type<string[]>().notNull().default([]),
    // #VAPP-183: the exposed MCP tools (`exposes[].name`) an owner switched
    // off: the broker (`/api/mcp/apps`) never lists or runs them. SERVER-ONLY
    // (behind the apps shape's column allowlist; tRPC `apps.mcp`).
    mcpDisabledTools: jsonb(`mcp_disabled_tools`).$type<string[]>().notNull().default([]),
    // #FEED-242 (@exp/emcp access.json `memberPolicy`): the level of a member
    // without an `app_access` row ("Everyone else"): none | read | write;
    // the creator and team owners are exempt (write). SERVER-ONLY (behind
    // the apps shape's column allowlist; tRPC `appAccess.levels`).
    defaultAccess: varchar(`default_access`, { length: 8 }).notNull().default(`write`),
    // #EXP-1730 (one-tree model): the app's agent (its editor = the agent's
    // root session, its automations = the agent's triggers); creating an app
    // creates it. NULL = a standalone app (an exported one). SYNCED.
    agentId: uuid(`agent_id`).references((): AnyPgColumn => agents.id, {
      onDelete: `set null`,
    }),
    // #VAPP-324 (format 7 flag day, docs/spec/apps-flag-day.md): the
    // PUBLISHED format 7 envelope (App Express), the head's while it is ahead
    // (`expressDraft ?? express` = the head, like the format 6 pair), and the
    // published one's content address (`blake3:<hex>`). Hosts that read
    // format 7 read ONLY these; `package`/`draft_package` keep the last
    // format 6 package for the clients older than the cutover. SYNCED.
    express: jsonb().$type<AppPackageJson>(),
    expressDraft: jsonb(`express_draft`).$type<AppPackageJson>(),
    expressHash: varchar(`express_hash`, { length: 71 }),
    deletedAt: timestamp(`deleted_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    // Release train 2026-10-23: a trashed app frees its slug.
    uniqueIndex(`uniq_apps_team_slug`)
      .on(table.teamId, table.slug)
      .where(sql`deleted_at IS NULL`),
    index(`idx_apps_team`).on(table.teamId),
    uniqueIndex(`uniq_apps_agent`).on(table.agentId).where(sql`agent_id IS NOT NULL`),
  ]
)

// VAPP-110: every version of an app's package, numbered from 1 per app. A
// row is written by `apps upsert` (MCP, from the member's editor session)
// or by Restore (a new head copying an older one). `package` stays BEHIND
// the shape (tRPC `apps.version` / MCP `apps get {version}` on demand); the
// head's package rides on `apps`.
export const appVersions = pgTable(
  `app_versions`,
  {
    id: uuidPk(),
    appId: uuid(`app_id`)
      .notNull()
      .references(() => apps.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    number: integer().notNull(),
    package: jsonb().$type<AppPackageJson>().notNull(),
    // What changed, one line (the agent's, or `Restored v3`).
    note: text(),
    // The editor session that wrote it (NULL = a person's restore).
    sessionId: uuid(`session_id`).references(() => sessions.id, { onDelete: `set null` }),
    createdBy: text(`created_by`).references(() => users.id, { onDelete: `set null` }),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
    // eApps R8 (#VAPP-233): the record sweep a publish of this version
    // started (record-migrations.json SWEEP): null = none, running | done |
    // failed | superseded (a later publish took over); `migration_done` of
    // `migration_total` records; the first error.
    migrationState: varchar(`migration_state`, { length: 16 }).$type<`running` | `done` | `failed` | `superseded`>(),
    // The version published before it: the shape of records written before R8 (schema_version 0).
    migrationFrom: integer(`migration_from`).notNull().default(0),
    migrationTotal: integer(`migration_total`).notNull().default(0),
    migrationDone: integer(`migration_done`).notNull().default(0),
    migrationError: text(`migration_error`),
    // Who published it (the sweep's history events are theirs).
    migrationBy: text(`migration_by`).references(() => users.id, { onDelete: `set null` }),
    // #EXP-2222: a SEEDED sweep the watchdog never advances or supersedes (the
    // capture seed's "Migrating records 12 of 40", `app-versions-sweep`), so
    // every platform's walk finds it whenever it reaches the Versions tab.
    // Server-only; nothing but seed-screenshots.ts sets it.
    migrationPinned: boolean(`migration_pinned`).notNull().default(false),
    // #VAPP-324: the package format of `package` (6 = the A2UI 1.0 package,
    // 7 = an App Express envelope), a format 7 version's content address
    // (`blake3:<hex>`, the lookup key with the app: the same id + hash the
    // desktop's Install from file store uses; a Restore repeats a hash), and when the flag day superseded a
    // format 6 version (kept for the rollback, never served to a format 7 host).
    format: smallint().notNull().default(6),
    packageHash: varchar(`package_hash`, { length: 71 }),
    // A format 7 version written as format 6 (the converting upsert until the
    // cutover, the flag-day script): that format 6 source, which a publish
    // puts on `apps.package` so old clients and the server's format 6
    // readers (automations, exposes, share links) follow the edit.
    package6: jsonb(`package6`).$type<AppPackageJson>(),
    supersededAt: timestamp(`superseded_at`, { withTimezone: true }),
  },
  (table) => [
    unique().on(table.appId, table.number),
    index(`idx_app_versions_app_hash`).on(table.appId, table.packageHash).where(sql`package_hash IS NOT NULL`),
    index(`idx_app_versions_app`).on(table.appId),
    index(`idx_app_versions_team`).on(table.teamId),
  ]
)

// VAPP-122: an app's RECORDS, its own data: one JSON object (`data`) of a
// `kind` the app's manifest declares (`records: {<kind>: {schema}}`, a JSON
// Schema subset the SDK validates), owned by the TEAM under the app. One
// synced shape `app-records` (member-only, team-scoped); `deleted_at` and
// the trigger-kept `app_deleted_at` mirror of the app's trash are the
// shape's STATIC predicates, so trash never reaches a client. Reads = the
// `records:<kind>?…` binding every app host resolves; writes = tRPC
// `apps.records.*` (the host functions `records.*`, MCP `apps
// records_*`), validated against the kind's schema, capped by contract
// `apps.recordMaxBytes` and the team's plan quota (`appRecords`).
export type AppRecordData = Record<string, unknown>
export const appRecords = pgTable(
  `app_records`,
  {
    id: uuidPk(),
    appId: uuid(`app_id`)
      .notNull()
      .references(() => apps.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    kind: varchar({ length: 32 }).notNull(),
    data: jsonb().$type<AppRecordData>().notNull(),
    createdBy: text(`created_by`).references(() => users.id, { onDelete: `set null` }),
    // VAPP-187 (app-records.json `ownership`): whose record it is (set by
    // every writer on create) and the last writer. Only the author or
    // a team owner may update/delete.
    authorId: text(`author_id`).references(() => users.id, { onDelete: `set null` }),
    updatedBy: text(`updated_by`).references(() => users.id, { onDelete: `set null` }),
    // VAPP-229 (via-app.json): the app whose exposed tool or automation
    // created it (on create only; an app writing its OWN records through its UI = none) (the apps broker's server-side context, never input);
    // reads "via <app>" ×4. NULL = a person's or agent's own write. SYNCED.
    viaAppId: uuid(`via_app_id`).references((): AnyPgColumn => apps.id, {
      onDelete: `set null`,
    }),
    // VAPP-241 (app-share.json): the public link that created it: its author
    // is the link's sponsor, clients DISPLAY Guest. NULL = anyone else. SYNCED.
    shareName: varchar(`share_name`, { length: 24 }),
    // eApps R8 (#VAPP-233): the published package `number` the record's data
    // is shaped for (every write stamps it; the publish sweep moves it).
    // 0 = written before R8 (the published version at the first sweep).
    // Server-only, shape-excluded.
    schemaVersion: integer(`schema_version`).notNull().default(0),
    deletedAt: timestamp(`deleted_at`, { withTimezone: true }),
    // Mirror of the app's deleted_at (trigger-maintained): the shape's static
    // trash predicate. Server-only, shape-excluded.
    appDeletedAt: timestamp(`app_deleted_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    index(`idx_app_records_app_kind`).on(table.appId, table.kind),
    index(`idx_app_records_team`).on(table.teamId),
    // VAPP-159: the purge's walk (trashed rows only, oldest first).
    index(`idx_app_records_trashed`)
      .on(sql`least(${table.deletedAt}, ${table.appDeletedAt})`)
      .where(sql`least(${table.deletedAt}, ${table.appDeletedAt}) IS NOT NULL`),
  ]
)

// VAPP-215 (R4, app-records.json `history`): one row per records-service
// write, inserted in the write's own transaction under role `eapps` (RLS:
// team + app, like app_records). Server-only (no shape): read on demand by
// `apps.records.history`. Kept 90 days (the watchdog purge); a record's hard
// delete takes its events.
export const appRecordEvents = pgTable(
  `app_record_events`,
  {
    id: uuidPk(),
    // The write order inside one transaction (created_at ties there).
    seq: bigint({ mode: `number` }).generatedAlwaysAsIdentity(),
    recordId: uuid(`record_id`)
      .notNull()
      .references(() => appRecords.id, { onDelete: `cascade` }),
    appId: uuid(`app_id`)
      .notNull()
      .references(() => apps.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    kind: varchar({ length: 32 }).notNull(),
    op: varchar({ length: 16 }).$type<`create` | `update` | `delete` | `restore`>().notNull(),
    actor: text().references(() => users.id, { onDelete: `set null` }),
    author: text().references(() => users.id, { onDelete: `set null` }),
    via: varchar({ length: 48 }).$type<`editor` | `app` | `mcp` | `action` | `import` | `migration` | `share:${string}`>().notNull(),
    patch: jsonb().$type<AppRecordData>(),
    before: jsonb().$type<AppRecordData>(),
    // VAPP-235 (O1): the client write id of an outbox replay (the dedupe key:
    // the same app + actor + write id answers the first write's result).
    writeId: uuid(`write_id`),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    index(`idx_app_record_events_record`).on(table.recordId, table.createdAt),
    index(`idx_app_record_events_created`).on(table.createdAt),
    index(`idx_app_record_events_write`).on(table.appId, table.writeId).where(sql`write_id IS NOT NULL`),
  ]
)

// A session's issues (n ↔ n: an issue may sit in several sessions). NEW-1:
// a row sits on the session that HOLDS the issue (a worker's link, the
// issues a start names, a filed issue); a forward moves the row; a root's
// list = the union over its tree. Carries the issue's board mirrors
// (trash/archive, REV2-5) and the holder's visibility mirrors (`shared`,
// `owner_id`), all trigger-maintained.
export const sessionIssues = pgTable(
  `session_issues`,
  {
    id: uuidPk(),
    sessionId: uuid(`session_id`)
      .notNull()
      .references(() => sessions.id, { onDelete: `cascade` }),
    issueId: uuid(`issue_id`)
      .notNull()
      .references(() => issues.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // Server-only mirrors (shape-excluded; the where clause filters on them).
    boardId: uuid(`board_id`).references(() => boards.id, {
      onDelete: `cascade`,
    }),
    boardDeletedAt: timestamp(`board_deleted_at`, { withTimezone: true }),
    boardArchivedAt: timestamp(`board_archived_at`, { withTimezone: true }),
    shared: boolean().notNull().default(false),
    ownerId: text(`owner_id`).references(() => users.id, {
      onDelete: `cascade`,
    }),
    source: sessionIssueSourceEnum().notNull().default(`user`),
    addedBy: text(`added_by`).references(() => users.id, {
      onDelete: `set null`,
    }),
    // Provenance: the session whose agent linked it (never its location).
    addedBySessionId: uuid(`added_by_session_id`).references(
      (): AnyPgColumn => sessions.id,
      { onDelete: `set null` }
    ),
    sortOrder: doublePrecision(`sort_order`).notNull().default(0),
    ...timestamps,
  },
  (table) => [
    unique().on(table.sessionId, table.issueId),
    index(`idx_session_issues_issue`).on(table.issueId),
    index(`idx_session_issues_team`).on(table.teamId),
    index(`idx_session_issues_board`).on(table.boardId),
    index(`idx_session_issues_added_by_session`).on(table.addedBySessionId),
  ]
)

// NEW-3: CONVERSATIONS, the chat primitive (plan 3.9). A row = where
// messages live: kind `session` = a session's own conversation (EVERY
// session has exactly one, created by the `create_session_conversation`
// trigger, `session_id` set; an agent DM IS the agent's conversation session
// for that member, NEW-2), `dm` / `channel` = people talking to people
// (step 2, NEW-8: `session_id` NULL).
// Visibility: a session conversation follows the session rule through the
// mirrored `shared` / `owner_id` (trigger-written, immutable like a
// message's), a dm/channel = its members. Synced (`/api/shapes/conversations`).
/** #EXP-1380: `conversations.digest` (domain-contract `ConversationDigest`). */
export interface ConversationDigestJson {
  first: ConversationDigestMessageJson | null
  preview: ConversationDigestMessageJson | null
  waiting: ConversationDigestMessageJson | null
  /** #FEED-191: every waiting card, newest first (absent on older digests). */
  waits?: ConversationDigestMessageJson[]
  agentAt: string | null
  agentTimes: string[]
}
export interface ConversationDigestMessageJson {
  id: string
  authorKind: string
  authorSessionId: string | null
  body: string
  card: { kind: string; question?: string; plan?: string; title?: string } | null
  answeredAt: string | null
  createdAt: string
}

export const conversations = pgTable(
  `conversations`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    kind: conversationKindEnum().notNull().$type<ConversationKind>(),
    // The session this conversation belongs to (kind `session`), one each.
    sessionId: uuid(`session_id`).references((): AnyPgColumn => sessions.id, {
      onDelete: `cascade`,
    }),
    // A channel's name; NULL on a dm and a session conversation.
    title: varchar({ length: 255 }),
    // Mirrors of the session (trigger-written, immutable); NULL/false on a
    // dm/channel, whose readers are its members.
    shared: boolean().notNull().default(false),
    ownerId: text(`owner_id`).references(() => users.id, { onDelete: `cascade` }),
    // #EXP-1380: the list's digest of the messages (trigger-written,
    // `conversation_digest`; domain-contract `conversationDigest`), so the
    // web list never syncs a transcript. NULL until the first boot fills it.
    digest: jsonb().$type<ConversationDigestJson>(),
    ...timestamps,
  },
  (table) => [
    uniqueIndex(`uniq_conversations_session`).on(table.sessionId),
    index(`idx_conversations_team`).on(table.teamId),
  ]
)

// The Conversation: one row per person message, per agent turn reply (the
// turn's FINAL text, written by the device), per card. The raw tool
// transcript stays on the device (journal + relay) and shows only when a
// session is opened. A person's message is the bus: the device delivers it
// into the session (resuming an idle one) and stamps `consumed_at`.
export const messages = pgTable(
  `messages`,
  {
    id: uuidPk(),
    // NEW-3: the conversation the row lives in (kind `session` = a
    // session's own; NEW-8: a message's session is its conversation's
    // `session_id`, never a column here).
    conversationId: uuid(`conversation_id`)
      .notNull()
      .references(() => conversations.id, { onDelete: `cascade` }),
    // #EXP-1730 (one-tree model): the session the row lives in. Phase A:
    // trigger `populate_message_session_id` keeps it and `conversation_id`
    // in step (either one written fills the other); NULL only on a dm/channel
    // row (phase B deletes those and drops `conversation_id`). SYNCED.
    sessionId: uuid(`session_id`).references((): AnyPgColumn => sessions.id, {
      onDelete: `cascade`,
    }),
    // Mirrors of the conversation's session (app-written at insert,
    // immutable; `populate_message_session_mirrors` derives them).
    rootId: uuid(`root_id`)
      .notNull()
      .references(() => sessions.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    shared: boolean().notNull().default(false),
    ownerId: text(`owner_id`).references(() => users.id, {
      onDelete: `cascade`,
    }),
    authorKind: messageAuthorKindEnum(`author_kind`).notNull(),
    // The person (author_kind user); NULL for agent/system rows.
    authorId: text(`author_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    // EXP-1323: the SESSION that posted it (a `sessions_send` through a
    // session's MCP key, a child's `report`); NULL = a person or the server.
    authorSessionId: uuid(`author_session_id`).references(
      (): AnyPgColumn => sessions.id,
      { onDelete: `set null` }
    ),
    // S-3: a bus COPY of another row (a child's relayed turn in its
    // parent): the row it copies, so an edit of the origin patches every
    // copy. SERVER-ONLY: never in the shape's columns. NULL = an original.
    originMessageId: uuid(`origin_message_id`).references((): AnyPgColumn => messages.id, {
      onDelete: `set null`,
    }),
    // Plain GFM (images `![alt](/api/attachments/{id})`, mentions `@email`,
    // refs `#IDENT`). Empty on a pure card.
    body: text().notNull().default(``),
    card: jsonb().$type<MessageCard>(),
    // A question/plan card's answer time (the answer lives in `card`).
    answeredAt: timestamp(`answered_at`, { withTimezone: true }),
    // A person's message: when the device delivered it into the agent.
    // NULL = queued (the queue bar ×4).
    consumedAt: timestamp(`consumed_at`, { withTimezone: true }),
    // #FEED-237 (message-delivery.json): a person's message: when the
    // session's DEVICE received it (`sessions.delivered`, before the turn
    // takes it). NULL = not on the device yet (the bubble's clock). SYNCED.
    deliveredAt: timestamp(`delivered_at`, { withTimezone: true }),
    // #NEW-57: a meeting transcript batch (`sessions.send {meeting: true}`)
    // expires `contract.meeting.retentionDays` after it lands; the watchdog
    // deletes it then. NULL = kept. SERVER-ONLY: never in the shape's columns.
    expiresAt: timestamp(`expires_at`, { withTimezone: true }),
    // F21: the sender's idempotency key (`sessions.send {clientMessageId}`,
    // tRPC only): a retried send naming it again returns this row instead
    // of posting twice. SERVER-ONLY: never in the shape's columns.
    clientMessageId: varchar(`client_message_id`, { length: 64 }),
    // ── EXP-1458: clear metadata of a (possibly sealed) message ──
    // The attachments it carries (claimed at send): clients render them
    // beside the body, which the server never edits when sealed. SYNCED.
    attachmentIds: uuid(`attachment_ids`).array(),
    // The people it mentions (the writer names them; plaintext = parsed
    // from `@email`): who a notification reaches. SERVER-ONLY.
    mentionUserIds: text(`mention_user_ids`).array(),
    // The issues it references (`#IDENT`; the writer names them when the
    // body is sealed): a PR's share (lib/sessions/pr-issues.ts). SERVER-ONLY.
    refIssueIds: uuid(`ref_issue_ids`).array(),
    // #EXP-1584: the Issues section (identifier, title, description) of the
    // issues this message FORWARDED into a session already under way
    // (fixtures/session-brief.json `issueBriefCases`): clear even when the
    // body is sealed; the device appends it to what the agent reads. SYNCED.
    // Kept only until the message is consumed (the `clear_issue_brief`
    // trigger) when `forwarded_issue_ids` names the issues.
    issueBrief: text(`issue_brief`),
    // The forwarded issues themselves, in order (session-brief.json
    // FORWARDED ISSUES): their section is composed when it is read
    // (lib/sessions/forwarded-issues.ts). No FK: an issue that is gone reads
    // as unavailable. NULL = none, or a message older than this column.
    // SERVER-ONLY.
    forwardedIssueIds: uuid(`forwarded_issue_ids`).array(),
    // How many there are: a device that sees a count fetches them
    // (`sessions.forwardedIssues`) and never delivers without. SYNCED.
    forwardedIssueCount: integer(`forwarded_issue_count`),
    // #ARC-66: where the person's message was spoken (`sessions.send {via}`,
    // `messageVia`: `arc` = said on an ARC): clear even when the body is
    // sealed; the device hands the agent that surface's skill with this one
    // input. NULL = typed as ever. SYNCED.
    via: text(),
    // #EXP-1720: the Teams pick this turn was sent with (a message into the
    // Assistant's conversation; it also became the root's scope_team_ids).
    // SERVER-ONLY (audit).
    scopeTeamIds: uuid(`scope_team_ids`).array(),
    ...timestamps,
  },
  (table) => [
    // F21: one row per (conversation, client message id); the key leads
    // (a retry looks it up by key + sender).
    uniqueIndex(`uq_messages_client_message_id`)
      .on(table.clientMessageId, table.conversationId)
      .where(sql`client_message_id IS NOT NULL`),
    // #NEW-57: the watchdog's prune.
    index(`idx_messages_expires`).on(table.expiresAt).where(sql`expires_at IS NOT NULL`),
    index(`idx_messages_conversation_created`).on(table.conversationId, table.createdAt),
    index(`idx_messages_session_created`).on(table.sessionId, table.createdAt),
    index(`idx_messages_root`).on(table.rootId),
    index(`idx_messages_team`).on(table.teamId),
    // The device's pickup of a PERSON's queued messages. EXP-1323 widened
    // the pending set (`pendingInput()`: `author_kind = 'user' OR
    // author_session_id IS NOT NULL`); another session's input rides
    // `idx_messages_author_session` instead, so this predicate stays as is.
    index(`idx_messages_pending`)
      .on(table.conversationId)
      .where(sql`author_kind = 'user' AND consumed_at IS NULL`),
    index(`idx_messages_author_session`).on(table.authorSessionId),
    index(`idx_messages_origin`).on(table.originMessageId).where(sql`origin_message_id IS NOT NULL`),
    // #EXP-1399: one `ask` mirror of a card per conversation (escalate
    // twice, or the bus and escalate, never insert twice).
    uniqueIndex(`uq_messages_ask_mirror`)
      .on(table.conversationId, sql`(card->>'messageId')`)
      .where(sql`card->>'kind' = 'ask'`),
  ]
)

// EXP-1323: per-user read state of a session (a chat = its root's row).
// Opening a chat or a session upserts `read_at` (`sessions.markRead`); a
// list row is bold while its tree's newest agent message is newer. Synced
// like `issue_drafts`: a STATIC per-user shape (`user_id = me`), never trash-scoped;
// a row renders only beside a synced session.
export const sessionReads = pgTable(
  `session_reads`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    sessionId: uuid(`session_id`)
      .notNull()
      .references(() => sessions.id, { onDelete: `cascade` }),
    readAt: timestamp(`read_at`, { withTimezone: true }).notNull().defaultNow(),
    // #EXP-1388: the viewer archived the chat (on the ROOT's row; NULL = in
    // the list). Per viewer, like the read; `sessions.setArchived`.
    archivedAt: timestamp(`archived_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    uniqueIndex(`uniq_session_reads_user_session`).on(table.userId, table.sessionId),
    index(`idx_session_reads_session`).on(table.sessionId),
  ]
)

// A chat's pull requests (n: a tree, a stack or independent). All PR and
// branch state lives here, never on `issues`. Team-visible (an issue's PR
// badge is team data; GitHub shows it anyway). `base_pull_request_id` = the
// open PR this one is stacked on (native GitHub stacks).
export const pullRequests = pgTable(
  `pull_requests`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    rootSessionId: uuid(`root_session_id`).references(() => sessions.id, {
      onDelete: `set null`,
    }),
    // The session that opened it (`pr_open`).
    sessionId: uuid(`session_id`).references(() => sessions.id, {
      onDelete: `set null`,
    }),
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    number: integer().notNull(),
    url: text().notNull(),
    title: varchar({ length: 500 }),
    head: varchar({ length: 255 }).notNull(),
    base: varchar({ length: 255 }).notNull(),
    basePullRequestId: uuid(`base_pull_request_id`).references(
      (): AnyPgColumn => pullRequests.id,
      { onDelete: `set null` }
    ),
    state: prStateEnum().notNull().default(`open`),
    mergedAt: timestamp(`merged_at`, { withTimezone: true }),
    // FEED-160: the forge's `updated_at` of the last PR state (draft/open)
    // we applied; a generic delivery older than it never flips the draft
    // flag. `updated_at` moves on any write, so it cannot guard. Server-only.
    // #EXP-1614: replaced `github_updated_at` (dropped by a contract step).
    providerUpdatedAt: timestamp(`provider_updated_at`, { withTimezone: true }),
    // S-3: `pr_open`'s notRun (the UI screens the agent could not run,
    // `<platform>: <screen>`): the body renders it, a later open keeps it.
    // Server-only (never in the shape's columns).
    notRun: text(`not_run`),
    // EXP-1610: the aggregate over its `pull_request_checks` rows
    // (contract prChecksState). `none` = no checks known.
    checksState: prChecksStateEnum(`checks_state`).notNull().default(`none`),
    // EXP-1709 (merge-train.json STATE): the merge train's state of this PR
    // (contract prMergeState), written only by the train worker
    // (`lib/merge-train`). `merge_wait` = what a `checks` PR still waits for
    // (draft | failing | checks | session | approval | stack, null = ready): the
    // status pill reads it (`Session working`, `Needs approval`); a queued
    // one's `runner` | `owner` = no CI runner that may test it is online.
    // `merge_attempts` = train bounces; `merge_hold` = the hold reason
    // (person | bounces | timeout | no_checks | conflict, null = none); `merge_queued_since` = the
    // 24 h clock (first entry to queued); `merge_ready_at` = the latest
    // entry to queued (queue order); `merge_now` = an owner's Merge now;
    // `merge_position` = the unit's 1-based queue place (`Queued · 2nd`);
    // `merge_train_id` = the run testing it (`Testing with N` = the other
    // PRs sharing it). `merge_approved_at` (server-only) = a person pressed
    // Needs approval (approval mode), for the commit `merge_approved_head`
    // (#EXP-3000, server-only): another head asks again;
    // `merge_approved_parent_head` (server-only) = the head its stack parent
    // had then: only a parent that landed with it lets the approval follow.
    mergeState: prMergeStateEnum(`merge_state`).notNull().default(`checks`),
    mergeWait: varchar(`merge_wait`, { length: 16 }),
    mergeAttempts: integer(`merge_attempts`).notNull().default(0),
    mergeHold: varchar(`merge_hold`, { length: 16 }),
    mergeQueuedSince: timestamp(`merge_queued_since`, { withTimezone: true }),
    mergeReadyAt: timestamp(`merge_ready_at`, { withTimezone: true }),
    mergeNow: boolean(`merge_now`).notNull().default(false),
    mergePosition: integer(`merge_position`),
    mergeTrainId: uuid(`merge_train_id`).references((): AnyPgColumn => mergeTrains.id, {
      onDelete: `set null`,
    }),
    mergeApprovedAt: timestamp(`merge_approved_at`, { withTimezone: true }),
    mergeApprovedHead: varchar(`merge_approved_head`, { length: 64 }),
    mergeApprovedParentHead: varchar(`merge_approved_parent_head`, { length: 64 }),
    // #FEED-307 (merge-train.json READINESS, SERVER-ONLY): its stack was
    // asked for (`stack: true`), so it may ride on its live parent; and the
    // last change of `base` (a required check that started before it says
    // nothing about the new base).
    mergeWithStack: boolean(`merge_with_stack`).notNull().default(false),
    mergeBaseChangedAt: timestamp(`merge_base_changed_at`, { withTimezone: true }),
    // #FEED-293 (merge-train.json `merge_now`, SERVER-ONLY): the record of
    // the latest Merge now: who forced it (the person, or the person whose
    // agent passed `pr merge {force}`) and the gated checks red right then.
    mergeNowBy: text(`merge_now_by`).references(() => users.id, { onDelete: `set null` }),
    mergeNowRed: jsonb(`merge_now_red`).$type<string[]>(),
    // #EXP-2994 (pr-checks.json FIRST, SERVER-ONLY): a team owner put its
    // checks first in the CI queue, and who; null once they passed.
    checksFirstAt: timestamp(`checks_first_at`, { withTimezone: true }),
    checksFirstBy: text(`checks_first_by`).references(() => users.id, { onDelete: `set null` }),
    // EXP-1709 (server-only): the head the train last composed; a bounced
    // (conflict/failing) PR re-queues only once its head moved (a push).
    mergeHeadSha: varchar(`merge_head_sha`, { length: 64 }),
    // #EXP-1616 (eCode's own forge, SERVER-ONLY): on an `ecode` repo the row
    // IS the PR, so the forge's own fields live here. `body` = the PR text
    // (GitHub holds it elsewhere), `head_sha` = the head's commit when it
    // merged or closed, `merged_sha` = the squash commit on the base.
    // #FEED-315 (pr-checks.json ROWS): on a GitHub repo `head_sha` = the
    // PR's CURRENT head (pull_request opened/synchronize/reopened, a repair
    // read of the head branch); a check write for another commit is dropped.
    body: text(),
    headSha: varchar(`head_sha`, { length: 64 }),
    mergedSha: varchar(`merged_sha`, { length: 64 }),
    ...timestamps,
  },
  (table) => [
    unique().on(table.repositoryId, table.number),
    index(`idx_pull_requests_merge_state`).on(table.repositoryId, table.mergeState),
    uniqueIndex(`uniq_pull_requests_url`).on(table.url),
    index(`idx_pull_requests_team`).on(table.teamId),
    index(`idx_pull_requests_root`).on(table.rootSessionId),
    index(`idx_pull_requests_session`).on(table.sessionId),
    index(`idx_pull_requests_head`).on(table.repositoryId, table.head),
    index(`idx_pull_requests_base_pr`).on(table.basePullRequestId),
  ]
)

// EXP-1610: CI on a PR — one row per check (by name) at the PR's head
// commit; a newer head replaces the older head's rows. Provider-neutral (no
// provider columns): GitHub's check_run/check_suite/workflow_run webhooks
// write it today, eCode's own CI later. Team-scoped shape.
export const pullRequestChecks = pgTable(
  `pull_request_checks`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    pullRequestId: uuid(`pull_request_id`)
      .notNull()
      .references(() => pullRequests.id, { onDelete: `cascade` }),
    headSha: varchar(`head_sha`, { length: 64 }).notNull(),
    name: varchar({ length: 255 }).notNull(),
    status: prCheckStatusEnum().notNull(),
    // Null until completed.
    conclusion: prCheckConclusionEnum(),
    // A required check of the base branch (branch protection / rulesets).
    required: boolean().notNull().default(false),
    startedAt: timestamp(`started_at`, { withTimezone: true }),
    completedAt: timestamp(`completed_at`, { withTimezone: true }),
    detailsUrl: text(`details_url`),
    // Server-only: when a check queued too long was flagged into the PR's
    // session (once per check).
    queuedFlaggedAt: timestamp(`queued_flagged_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    unique(`uniq_pull_request_checks_name`).on(table.pullRequestId, table.name),
    index(`idx_pull_request_checks_team`).on(table.teamId),
  ]
)

// EXP-1709 (merge-train.json): one train run = one
// pipeline dispatch testing `units` (PR ids per unit, a stack bottom first)
// composed on `base_sha` of `base`. `tested_sha` = the composed commit the
// pipeline reports (null until composed); landing fast-forwards `base` to
// it, expecting `base_sha`. `attempt` 0 = the first run, 1 = the re-run;
// `bisect_of` = the red run this half was split from; `pending` = the
// halves still to test after it; `heads` = the PR heads it composed. state: dispatching →
// composing → testing → green → landed | red | conflict | cancelled |
// error. `conflicts` = the pipeline's unmatched files per PR number.
// #EXP-2214 (ci-page.json MERGE QUEUE TAB): synced (shape merge-trains,
// member-only by `team_id`) WITHOUT `heads`, `run_ref`, `conflicts` and
// `error` (server-only): what is being tested, on which base commit, the
// attempt and the bisect halves still to go.
export const mergeTrains = pgTable(
  `merge_trains`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    base: varchar({ length: 255 }).notNull(),
    baseSha: varchar(`base_sha`, { length: 64 }),
    units: jsonb().$type<string[][]>().notNull(),
    state: varchar({ length: 16 }).notNull().default(`dispatching`),
    attempt: integer().notNull().default(0),
    bisectOf: uuid(`bisect_of`).references((): AnyPgColumn => mergeTrains.id, {
      onDelete: `set null`,
    }),
    // The bisect halves still to test after this run, in order (each a list
    // of units), carried from run to run until the batch is resolved.
    pending: jsonb().$type<string[][][]>().notNull().default([]),
    // PR id → the head sha this run composed: a PR pushed since never lands
    // from it.
    heads: jsonb().$type<Record<string, string>>().notNull().default({}),
    // Untested on purpose: a Merge now, or a repo without CI.
    untested: boolean().notNull().default(false),
    testedSha: varchar(`tested_sha`, { length: 64 }),
    // The forge's handle on the run (a workflow run id / URL), display only.
    runRef: text(`run_ref`),
    conflicts: jsonb().$type<Record<string, string[]>>(),
    error: text(),
    // #EXP-2580 (server-only, outside the shape's allowlist; merge-train.json
    // `pipeline.retry`): when a red run re-ran its failed jobs on the same
    // head, and the gated checks that were red then.
    retriedAt: timestamp(`retried_at`, { withTimezone: true }),
    retryFailing: jsonb(`retry_failing`).$type<string[]>(),
    finishedAt: timestamp(`finished_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    index(`idx_merge_trains_repo_state`).on(table.repositoryId, table.state),
    index(`idx_merge_trains_tested_sha`).on(table.repositoryId, table.testedSha),
  ]
)

// EXP-1709 (SERVER-ONLY, no shape): CI results per COMMIT, provider-neutral
// (no provider columns): GitHub's check_run / check_suite / status webhooks
// write it today, eCode's own CI later. The merge train reads it for the
// composed train commit, which no PR's `pull_request_checks` covers.
export const commitChecks = pgTable(
  `commit_checks`,
  {
    id: uuidPk(),
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    sha: varchar({ length: 64 }).notNull(),
    name: varchar({ length: 255 }).notNull(),
    status: prCheckStatusEnum().notNull(),
    // Null until completed.
    conclusion: prCheckConclusionEnum(),
    detailsUrl: text(`details_url`),
    startedAt: timestamp(`started_at`, { withTimezone: true }),
    completedAt: timestamp(`completed_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [unique(`uniq_commit_checks_name`).on(table.repositoryId, table.sha, table.name)]
)

// #EXP-2580 (SERVER-ONLY, no shape yet; merge-train.json `pipeline.retry`):
// the flake registry, one row per repository + check name: a train check
// that was red and passed on the same-head retry counts one flake. Read by
// `repositories runs {flakes: true}`.
export const ciFlakes = pgTable(
  `ci_flakes`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    name: varchar({ length: 255 }).notNull(),
    flakes: integer().notNull().default(1),
    firstSeenAt: timestamp(`first_seen_at`, { withTimezone: true }).notNull().defaultNow(),
    lastSeenAt: timestamp(`last_seen_at`, { withTimezone: true }).notNull().defaultNow(),
    lastMergeTrainId: uuid(`last_merge_train_id`).references(() => mergeTrains.id, { onDelete: `set null` }),
    lastSha: varchar(`last_sha`, { length: 64 }),
    ...timestamps,
  },
  (table) => [unique(`uniq_ci_flakes_name`).on(table.repositoryId, table.name)]
)

// #EXP-2214 (ci-page.json MERGE QUEUE TAB, synced: shape merge-train-events,
// member-only by `team_id`): the merge queue's history, one row per PR edge
// the worker posts (`merge-train.json` steps): `landed` (sha = the commit on
// the base), `failing` (checks = the red required checks, ci_job_id = our
// job or `job_url` = the forge's job, the one-click log), `conflict` (files),
// `held` (reason = merge_hold), `merge_now` (by = who pressed it), `resumed`.
// `attempt` = the PR's bounce count after the edge. Written only by the
// worker; never edited.
export const mergeTrainEvents = pgTable(
  `merge_train_events`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    pullRequestId: uuid(`pull_request_id`)
      .notNull()
      .references(() => pullRequests.id, { onDelete: `cascade` }),
    mergeTrainId: uuid(`merge_train_id`).references(() => mergeTrains.id, { onDelete: `set null` }),
    kind: varchar({ length: 16 }).notNull(),
    base: varchar({ length: 255 }).notNull(),
    attempt: integer().notNull().default(0),
    reason: varchar({ length: 16 }),
    checks: jsonb().$type<string[]>().notNull().default([]),
    ciJobId: uuid(`ci_job_id`).references((): AnyPgColumn => ciJobs.id, { onDelete: `set null` }),
    jobUrl: text(`job_url`),
    files: jsonb().$type<string[]>().notNull().default([]),
    sha: varchar({ length: 64 }),
    byUserId: text(`by_user_id`).references(() => users.id, { onDelete: `set null` }),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    index(`idx_merge_train_events_team`).on(table.teamId),
    index(`idx_merge_train_events_repo`).on(table.repositoryId, table.createdAt),
    index(`idx_merge_train_events_pr`).on(table.pullRequestId),
  ]
)

// #EXP-1617 eCode's own CI. One run = one pipeline plan (`.exponential/ci.json`,
// packages/ecode fixtures/pipeline.json) at one commit for one trigger; its
// jobs are the planner's checks, scheduled by fixtures/runner.json's rules
// (`lib/ci`). Synced (member-only, `team_id`); results ALSO land in
// `commit_checks` + `pull_request_checks`, so the Merge pill, wake-ups and
// the merge train read them like any provider's. `state` = the run's rollup
// (checks.json: pending | success | failure); `error` = why the pipeline
// file could not be planned (then the run is a failure with no jobs).
export const ciRuns = pgTable(
  `ci_runs`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    // Per repository, from 1 (the run page's `#12`).
    number: integer().notNull(),
    // The pipeline's `name` (the file's, or `ci`).
    name: varchar({ length: 64 }).notNull(),
    sha: varchar({ length: 64 }).notNull(),
    // The branch or tag that triggered it (null = a bare commit).
    ref: varchar({ length: 255 }),
    // eCode trigger: push | pull_request | tag | merge_train | manual.
    trigger: varchar({ length: 16 }).notNull(),
    pullRequestId: uuid(`pull_request_id`).references(() => pullRequests.id, {
      onDelete: `set null`,
    }),
    // pending | success | failure (the rollup over the jobs).
    state: varchar({ length: 16 }).notNull().default(`pending`),
    // #EXP-2724: the stored outcome beside `state` (ci-run.json
    // `runStatus`): null while pending, else success | failure | cancelled
    // (failure unless every stopped job was cancelled; GitHub: the run's
    // own conclusion). Written wherever `state` is, so the clients' lists
    // never need a finished run's jobs (the ci-jobs shape keeps ~30 h).
    conclusion: varchar({ length: 16 }),
    error: text(),
    // The run this one re-runs (Re-run failed).
    rerunOf: uuid(`rerun_of`).references((): AnyPgColumn => ciRuns.id, {
      onDelete: `set null`,
    }),
    createdByUserId: text(`created_by_user_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    startedAt: timestamp(`started_at`, { withTimezone: true }),
    completedAt: timestamp(`completed_at`, { withTimezone: true }),
    // #EXP-2172: who ran it. `exponential` = our runner (everything above);
    // `github` = a GitHub Actions workflow run ingested from the App's
    // `workflow_run` webhook: `number` = GitHub's run number (unique per
    // workflow, not per repository), `external_id` = the run id, `external_url`
    // = its page, `external_attempt` = the attempt the row shows,
    // `external_access` = the installation's Actions permission when it was
    // last written (`read` | `write`; null = unknown): Re-run and Cancel need
    // `write`, else the run page offers Open on GitHub. Our scheduler, ticks,
    // numbering and check reports never touch a `github` row.
    provider: varchar({ length: 16 }).notNull().default(`exponential`),
    externalId: varchar(`external_id`, { length: 64 }),
    externalUrl: text(`external_url`),
    externalAttempt: integer(`external_attempt`),
    externalAccess: varchar(`external_access`, { length: 8 }),
    // #EXP-2214: the merge queue run this CI run tests (trigger
    // merge_train): our dispatch sets it, GitHub ingest reads it from the
    // `exp-train/<id>` head branch. Null for every other run.
    mergeTrainId: uuid(`merge_train_id`).references((): AnyPgColumn => mergeTrains.id, {
      onDelete: `set null`,
    }),
    // #EXP-2172 (the approved CI redesign): what the run is about, the CI
    // list's and the run page's title: the head commit's first line or the
    // pull request's title (GitHub: the run's `display_title`). Null = not
    // known (a hosted push): the clients fall back to the pipeline's name.
    title: varchar({ length: 255 }),
    ...timestamps,
  },
  (table) => [
    uniqueIndex(`uniq_ci_runs_number`)
      .on(table.repositoryId, table.number)
      .where(sql`provider = 'exponential'`),
    unique(`uniq_ci_runs_external`).on(table.repositoryId, table.externalId),
    index(`idx_ci_runs_team`).on(table.teamId),
    index(`idx_ci_runs_repo_sha`).on(table.repositoryId, table.sha),
  ]
)

// #EXP-1617: one planned check of a run (a job × one matrix combination).
// `needs` = job ids of this run. `steps` = [{name, status, conclusion,
// startedAt, completedAt}] as the runner reports them (the run page's
// trace). The log lives in the bucket as chunks under `log_key`
// (`lib/ci/logs.ts`; #PERF-33: chunks not uploaded yet wait in `ci_log_tail`);
// `log_bytes` counts toward the team's storage. Server
// only (outside the shape allowlist): `spec` (the planned steps with their
// scripts, env and secret NAMES), the job token's hash, the dispatch and
// beat stamps and the chunk index.
export const ciJobs = pgTable(
  `ci_jobs`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    runId: uuid(`run_id`)
      .notNull()
      .references(() => ciRuns.id, { onDelete: `cascade` }),
    // The job's key in the file and its check name (`name (v1, v2)`).
    key: varchar({ length: 64 }).notNull(),
    check: varchar({ length: 255 }).notNull(),
    // Queue order inside the run (the planner's order).
    position: integer().notNull(),
    runsOn: jsonb(`runs_on`).$type<string[]>().notNull().default([]),
    needs: jsonb().$type<string[]>().notNull().default([]),
    matrix: jsonb().$type<Record<string, string>>().notNull().default({}),
    timeoutMin: integer(`timeout_min`).notNull().default(60),
    status: prCheckStatusEnum().notNull().default(`queued`),
    conclusion: prCheckConclusionEnum(),
    // Why it completed without running: a planned skip (`fork`, `paths`),
    // `needs`, `runner_lost`, `reused` (a re-run kept the old success).
    reason: varchar({ length: 32 }),
    runnerDeviceId: uuid(`runner_device_id`).references(() => devices.id, {
      onDelete: `set null`,
    }),
    steps: jsonb().$type<CiStepState[]>().notNull().default([]),
    logKey: text(`log_key`),
    logBytes: bigint(`log_bytes`, { mode: `number` }).notNull().default(0),
    queuedAt: timestamp(`queued_at`, { withTimezone: true }).notNull().defaultNow(),
    startedAt: timestamp(`started_at`, { withTimezone: true }),
    completedAt: timestamp(`completed_at`, { withTimezone: true }),
    // Server-only from here.
    // #ERR-40: the `ci-jobs` shape's window: false once the job completed over
    // 24 h ago (`sweepRecentCiJobs`, every minute). A column, so the shape's
    // filter never changes and Electric keeps ONE shape per set of teams.
    recent: boolean().notNull().default(true),
    spec: jsonb().$type<CiJobSpec>().notNull(),
    jobTokenHash: text(`job_token_hash`),
    secretsFetchedAt: timestamp(`secrets_fetched_at`, { withTimezone: true }),
    dispatchedDeviceId: uuid(`dispatched_device_id`),
    dispatchedAt: timestamp(`dispatched_at`, { withTimezone: true }),
    lastBeatAt: timestamp(`last_beat_at`, { withTimezone: true }),
    queuedFlaggedAt: timestamp(`queued_flagged_at`, { withTimezone: true }),
    // #EXP-2193: when a lost or quitting runner handed it back (once; the
    // next loss fails it `runner_lost`).
    requeuedAt: timestamp(`requeued_at`, { withTimezone: true }),
    // #EXP-2512: why a queued job waits — a runner declined it (pr-checks.json
    // HELD): `held_reason` game | fullscreen | update | other, or (#EXP-2942)
    // `offline` = no runner is online or switched on (the server's own), `owner`
    // (#EXP-2866) = only a team owner's may take it and none is; `held_by` =
    // that device's label when it declined (synced: a viewer may not see
    // the device row), `held_device_id` the device (server-only). Cleared
    // when a runner claims the job.
    heldDeviceId: uuid(`held_device_id`).references(() => devices.id, { onDelete: `set null` }),
    heldBy: varchar(`held_by`, { length: 255 }),
    heldReason: varchar(`held_reason`, { length: 16 }),
    // Byte length of each log chunk object, in order.
    logChunks: jsonb(`log_chunks`).$type<number[]>().notNull().default([]),
    // #EXP-2172: `github` = a GitHub Actions job (`workflow_job` webhook):
    // `external_id` = the job id, `external_url` = its page; its log is read
    // from GitHub on demand, `spec` is empty, no runner device.
    provider: varchar({ length: 16 }).notNull().default(`exponential`),
    externalId: varchar(`external_id`, { length: 64 }),
    externalUrl: text(`external_url`),
    ...timestamps,
  },
  (table) => [
    index(`idx_ci_jobs_run`).on(table.runId),
    index(`idx_ci_jobs_team`).on(table.teamId),
    index(`idx_ci_jobs_open`)
      .on(table.status)
      .where(sql`status <> 'completed'`),
    index(`idx_ci_jobs_external`).on(table.runId, table.externalId),
    index(`idx_ci_jobs_recent`)
      .on(table.completedAt)
      .where(sql`recent`),
    index(`idx_ci_jobs_runner`).on(table.runnerDeviceId),
  ]
)

// #EXP-1617 (SERVER-ONLY, no shape): a repository's CI secrets, sealed with
// the eMCP vault (slot `ci_secrets.value_ciphertext.<id>`). A runner gets
// the ones its job names ONCE, at job start, with the job's one-time token
// (`ci.jobSecrets`); they never enter `device_commands` payloads, a log
// (the runner redacts them) or a client.
export const ciSecrets = pgTable(
  `ci_secrets`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    name: varchar({ length: 128 }).notNull(),
    valueCiphertext: text(`value_ciphertext`).notNull(),
    updatedByUserId: text(`updated_by_user_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    ...timestamps,
  },
  (table) => [unique(`uniq_ci_secrets_name`).on(table.repositoryId, table.name)]
)

// #EXP-1540 (SERVER-ONLY, no shape): the latest push of each branch (GitHub
// `push` webhook, `lib/sessions/push-attribution.ts`), dated by its payload,
// and the session credited with it (null = nobody). Only ever moves forward,
// so a late-delivered older push never credits anyone. A PR with no recorded
// session resolves its author through its head's row.
export const branchPushes = pgTable(
  `branch_pushes`,
  {
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    branch: varchar({ length: 255 }).notNull(),
    pushedAt: timestamp(`pushed_at`, { withTimezone: true }).notNull(),
    sessionId: uuid(`session_id`).references(() => sessions.id, {
      onDelete: `set null`,
    }),
  },
  (table) => [primaryKey({ columns: [table.repositoryId, table.branch] })]
)

// Which issues a PR closes (n ↔ n). Carries the issue's board mirrors.
export const pullRequestIssues = pgTable(
  `pull_request_issues`,
  {
    id: uuidPk(),
    pullRequestId: uuid(`pull_request_id`)
      .notNull()
      .references(() => pullRequests.id, { onDelete: `cascade` }),
    issueId: uuid(`issue_id`)
      .notNull()
      .references(() => issues.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    boardId: uuid(`board_id`).references(() => boards.id, {
      onDelete: `cascade`,
    }),
    boardDeletedAt: timestamp(`board_deleted_at`, { withTimezone: true }),
    boardArchivedAt: timestamp(`board_archived_at`, { withTimezone: true }),
    // EXP-1706: server-only. false = a REFERENCE (`pr unlink` keeps the row
    // as evidence instead of deleting it): it never moves the issue and the
    // shape hides it, so clients see it unlinked.
    closes: boolean().notNull().default(true),
    ...timestamps,
  },
  (table) => [
    unique().on(table.pullRequestId, table.issueId),
    index(`idx_pull_request_issues_issue`).on(table.issueId),
    index(`idx_pull_request_issues_team`).on(table.teamId),
    index(`idx_pull_request_issues_board`).on(table.boardId),
  ]
)

// EXP-878: issue drafts — what the create-issue dialog keeps when it is
// closed with content in it, on every client. Per USER like pins (the shape
// is the static `user_id = me`, never team- or trash-scoped; a row renders
// only when its board resolves from the boards shape). The id is minted by
// the CLIENT (a fresh uuid per dialog session, the row's id when reopened)
// so a close is one idempotent upsert and create can delete the draft in the
// same transaction. `description` is GFM whose images are already final
// `/api/attachments/{id}` URLs: uploads are eager into draft-owned
// attachments rows (`attachments.draft_id`), reparented on create.
// `label_ids` carries no FK; clients drop ids they cannot resolve.
export const issueDrafts = pgTable(
  `issue_drafts`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    boardId: uuid(`board_id`)
      .notNull()
      .references(() => boards.id, { onDelete: `cascade` }),
    title: text().notNull().default(``),
    description: text().notNull().default(``),
    // NULL = the team's Backlog builtin.
    statusId: uuid(`status_id`).references(() => issueStatuses.id, {
      onDelete: `set null`,
    }),
    priority: issuePriorityEnum().notNull().default(`none`),
    assigneeId: text(`assignee_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    // #EXP-1383: an agent assignee (exclusive with `assignee_id`).
    assigneeAgentId: uuid(`assignee_agent_id`).references(
      (): AnyPgColumn => agents.id,
      { onDelete: `set null` }
    ),
    labelIds: uuid(`label_ids`)
      .array()
      .notNull()
      .default(sql`'{}'::uuid[]`),
    dueDate: date(`due_date`),
    // EXP-1284: the chat a "New issue in this chat" draft files into
    // (`issues.create` consuming the draft links the issue there). SET NULL:
    // a deleted chat leaves a plain draft.
    sessionId: uuid(`session_id`).references(() => sessions.id, {
      onDelete: `set null`,
    }),
    ...timestamps,
  },
  (table) => [
    index(`idx_issue_drafts_user`).on(table.userId),
    index(`idx_issue_drafts_team`).on(table.teamId),
    index(`idx_issue_drafts_board`).on(table.boardId),
    check(
      `issue_drafts_single_assignee_check`,
      sql`assignee_id IS NULL OR assignee_agent_id IS NULL`
    ),
  ]
)

// An unsent upload the session-attachment sweep deleted: its id and whose it
// was, nothing else. A composer still open then sends without it, and only its
// uploader ever learns that it is gone (lib/sessions/gone-files.ts). Server
// only; the same sweep drops a row after 90 days.
export const goneUploads = pgTable(
  `gone_uploads`,
  {
    attachmentId: uuid(`attachment_id`).primaryKey(),
    uploaderId: text(`uploader_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    goneAt: timestamp(`gone_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [index(`idx_gone_uploads_uploader`).on(table.uploaderId), index(`idx_gone_uploads_gone_at`).on(table.goneAt)]
)

// #FEED-219: every composer's DRAFT (composer-draft.json) — the text a
// comment, reply, session, agent, app or New chat composer holds, kept per
// USER and per TARGET key (`<kind>:<id>`) so a tab switch, a reload or
// another device shows it again. Same sync posture as `issue_drafts`: the
// shape is the static `user_id = me`. `team_id` = the team the target lives
// in (the cascade, and what a drafts surface narrows by); the key carries no
// FK (a target that is gone leaves a row nobody opens; the team cascade and
// the next send/discard clean it up).
export const composerDrafts = pgTable(
  `composer_drafts`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    key: varchar({ length: 80 }).notNull(),
    text: text().notNull().default(``),
    // #EXP-2696 (composer-draft.json `state`): what reopening the New
    // composer restores besides the text; null for every other kind.
    state: jsonb(),
    ...timestamps,
  },
  (table) => [
    unique(`composer_drafts_user_key_unique`).on(table.userId, table.key),
    index(`idx_composer_drafts_team`).on(table.teamId),
  ]
)

// #EXP-1832: the member's own SIDEBAR LAYOUT (sidebar-folders.json): folders
// and the placement of every board, agent and app they dragged in the Boards,
// Agents and Apps groups. #EXP-2027 (sidebar-tree.json): section `team` = ONE
// mixed list per team (boards, agents, apps and the root sessions the member
// placed; the target's table is resolved from its uuid, never stored). The
// per-kind sections (board, agent, app) were its projection for older clients
// until floor step B (#EXP-2504): the server writes `team` only, and
// (#EXP-2713) the CHECK holds only `team`. Per USER like the drafts (the shape is the static
// `user_id = me`), team-scoped for the cascade and for grouping. One row per
// node: a FOLDER (`name`, top level only: two layers max) or an ITEM placing
// `target_id` (a board / repository / agent / app / session id; no FK, the section names the table:
// a row whose target is gone simply never resolves) at the top level or in a
// folder (`parent_id`). A target with no row keeps the default order, so
// nothing moves until the member drags. `sort_order` = position in its
// container (fractional room). `section` and `kind` are TEXT + CHECK, not pg
// enums: the clients only ever read them as strings.
export const sidebarLayout = pgTable(
  `sidebar_layout`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    section: varchar({ length: 16 }).notNull(),
    kind: varchar({ length: 16 }).notNull(),
    targetId: uuid(`target_id`),
    parentId: uuid(`parent_id`),
    name: varchar({ length: 80 }),
    sortOrder: doublePrecision(`sort_order`).notNull().default(0),
    ...timestamps,
  },
  (table) => [
    check(`sidebar_layout_section_check`, sql`section IN ('team')`),
    check(
      `sidebar_layout_kind_check`,
      sql`(kind = 'folder' AND parent_id IS NULL AND (target_id IS NULL OR section <> 'team')) OR (kind = 'item' AND target_id IS NOT NULL)`
    ),
    uniqueIndex(`uniq_sidebar_layout_user_target`)
      .on(table.userId, table.section, table.targetId)
      .where(sql`target_id IS NOT NULL`),
    index(`idx_sidebar_layout_user`).on(table.userId),
    index(`idx_sidebar_layout_team`).on(table.teamId),
  ]
)

// Activity log (D9): status/assignee/label/PR/plan/error events, rendered as a
// Linear-style timeline on every client. `payload` carries event-specific data
// (e.g. { from, to } for a status change).
export const issueEvents = pgTable(
  `issue_events`,
  {
    id: uuidPk(),
    issueId: uuid(`issue_id`)
      .notNull()
      .references(() => issues.id, { onDelete: `cascade` }),
    // Denormalized from issue→board by populate_issue_event_team_id.
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // Denormalized from issue→board (populate_issue_child_board_id).
    boardId: uuid(`board_id`)
      .notNull()
      .references(() => boards.id, { onDelete: `cascade` }),
    // Mirrors of the parent board's deleted_at / archived_at
    // (trigger-maintained, REV2-5 + EXP-500) — the shape's static trash and
    // archive predicates. Server-only, shape-excluded.
    boardDeletedAt: timestamp(`board_deleted_at`, { withTimezone: true }),
    boardArchivedAt: timestamp(`board_archived_at`, { withTimezone: true }),
    actorUserId: text(`actor_user_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    // #EXP-1383: the agent whose session acted (`actor_user_id` keeps the
    // member behind it); the timeline names the agent. SYNCED.
    actorAgentId: uuid(`actor_agent_id`).references(
      (): AnyPgColumn => agents.id,
      { onDelete: `set null` }
    ),
    // FEED-87: who acted — `via_mcp` = an MCP call (an agent), `session_id`
    // = the coding run that made it (X-Exp-Session-Id; no FK, runs purge).
    // Server-only, shape-excluded; read by exponential_issues_activity.
    viaMcp: boolean(`via_mcp`).notNull().default(false),
    sessionId: uuid(`session_id`),
    type: issueEventTypeEnum().notNull(),
    payload: jsonb(),
    ...timestamps,
  },
  (table) => [
    index(`idx_issue_events_issue`).on(table.issueId),
    index(`idx_issue_events_team`).on(table.teamId),
    index(`idx_issue_events_board`).on(table.boardId),
  ]
)

// Team repository registry (tRPC-managed). #EXP-2171: synced as the 34th
// shape (`routes/api/shapes/repositories.ts`) behind a column allowlist:
// `provider_config`, `ci_config`, `pr_sequence` and `remote_url` stay on
// the server. One row per GitHub repo or hosted (`ecode`) repo; the sidebar
// lists them as an item kind (sidebar-tree.json `teamItems`).
// GitHub itself stays storage-free (App JWT → JIT installation token on demand).
export const repositories = pgTable(
  `repositories`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // #EXP-1614: the forge it lives on; every pre-eCode row is GitHub's.
    provider: repositoryProviderEnum().notNull().default(`github`),
    // The repo's name on its forge (`owner/name` on GitHub).
    fullName: text(`full_name`).notNull(),
    // #EXP-2171: the route key (`/t/$teamSlug/repos/$slug`), unique per
    // team. Written by the `populate_repository_slug` trigger when an insert
    // leaves it '' (the default): the name's last segment, the whole
    // owner/name on a clash (repo-page.json `slug`).
    slug: varchar({ length: 100 }).notNull().default(``),
    // #EXP-2171: a line of prose under the name (repository page, New
    // repository). NULL = none.
    description: text(),
    // #EXP-2171: moved out of `provider_config` (`mirrorUrl`/`mirrorEnabled`):
    // `mode` none | mirror (Exponential is the source, pushed on every ref
    // change, #EXP-2176) | import (a one-time copy); `url` the other side;
    // `lastSyncedAt` / `lastError` its last outcome. Synced (the URL is a
    // remote, never a credential: tokens are minted per push).
    sync: jsonb()
      .$type<RepositorySync>()
      .notNull()
      .default({ mode: `none` }),
    // #EXP-2176 (SERVER-ONLY, never in the shape): the sealed deploy token a
    // non-GitHub mirror or import authenticates with (eMCP vault, slot
    // `repositories.sync_token_ciphertext.<id>`; `user:token` or a token).
    // NULL = none (GitHub gets the App's installation token per job).
    syncTokenCiphertext: text(`sync_token_ciphertext`),
    // The git remote devices fetch and push (`repositories.credentials`
    // hands it out). NULL = the provider's default (GitHub:
    // `https://github.com/<full_name>.git`).
    remoteUrl: text(`remote_url`),
    // Provider-specific settings (GitHub: `{installationId}`, the cached App
    // installation; nullable, the App JWT can still resolve it on demand).
    // SERVER-ONLY: never synced; `repositories.list` returns only its
    // `installationId`. Replaced the `installation_id` column (#EXP-1614).
    providerConfig: jsonb(`provider_config`)
      .$type<{ installationId?: number | null } & Record<string, unknown>>()
      .notNull()
      .default({}),
    defaultBranch: text(`default_branch`).notNull().default(`main`),
    // Team-chosen default branch (EXP-462, e.g. `develop` while GitHub's
    // default stays `master`). NULL = follow GitHub. When set, it wins
    // everywhere the product means "the default branch" — the heal passes keep
    // maintaining `default_branch` underneath it.
    defaultBranchOverride: text(`default_branch_override`),
    private: boolean().notNull().default(false),
    // The App lost access to this repo (installation_repositories webhook, or a
    // verified token mint failed). NULL = accessible as far as we know. Cleared
    // by connect, a webhook re-grant, and the list heal pass.
    inaccessibleAt: timestamp(`inaccessible_at`, { withTimezone: true }),
    // EXP-557 per-user sharing: the member whose GitHub connection put this
    // repo into the team. The sharer and team owners manage the row (remove,
    // branch pin); everyone can code on it. SET NULL (account deletion) and
    // pre-EXP-557 rows stay NULL = managed by owners only.
    sharedByUserId: text(`shared_by_user_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    sortOrder: doublePrecision(`sort_order`).notNull().default(0),
    archivedAt: timestamp(`archived_at`, { withTimezone: true }),
    // #EXP-1617: the repo's CI settings: `requiredChecks` (check names that
    // gate the merge train, ON TOP of the forge's own protection) and
    // `githubStatuses` (our CI also reports as GitHub commit statuses).
    ciConfig: jsonb(`ci_config`)
      .$type<RepositoryCiConfig>()
      .notNull()
      .default({}),
    // #EXP-1616: an `ecode` repo numbers its own PRs (the last number
    // handed out; `ecodeForge.openPullRequest` bumps it atomically).
    prSequence: integer(`pr_sequence`).notNull().default(0),
    ...timestamps,
  },
  (table) => [
    unique().on(table.teamId, table.fullName),
    unique(`repositories_team_slug_unique`).on(table.teamId, table.slug),
    index(`idx_repositories_team`).on(table.teamId),
    // EXP-835: the admin console's per-user correlated subqueries filter on
    // the sharer alone — without this they seq-scan the whole registry.
    index(`idx_repositories_shared_by`).on(table.sharedByUserId),
  ]
)

// #EXP-1616 (eCode's own git, SERVER-ONLY, never a shape): the team bucket
// IS the remote. A `repo_refs` row = one ref of an `ecode` repo; every move
// is a compare-and-swap on `sha` (`lib/ecode/git-store.ts`), the ONE
// serialization point (Store::update_ref). No git process runs here.
export const repoRefs = pgTable(
  `repo_refs`,
  {
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    // The full ref name (`refs/heads/main`).
    ref: varchar({ length: 255 }).notNull(),
    sha: varchar({ length: 64 }).notNull(),
    updatedAt: timestamp(`updated_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [primaryKey({ columns: [table.repositoryId, table.ref] })]
)

// #EXP-1616 (SERVER-ONLY): the objects of an `ecode` repo, as packs and
// bundle snapshots in the team bucket (devices move them over presigned
// URLs). `bytes` = the stored object's size (read back from the bucket at
// commit): it counts toward team storage (`billing.ts getTeamUsage`).
// `kind`: `pack` (a push's objects; a fetch reads every live pack in `seq`
// order) | `bundle` (a backup: every ref at one landing) | `upload` (granted,
// not committed yet: it counts toward storage, and the watchdog's sweep
// deletes it past a grace). `superseded_at` =
// a repack replaced it (its bytes stop counting; the object goes next).
export const repoPacks = pgTable(
  `repo_packs`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    kind: varchar({ length: 16 }).notNull().default(`pack`),
    key: text().notNull().unique(),
    bytes: bigint({ mode: `number` }).notNull(),
    seq: bigserial({ mode: `number` }).notNull(),
    // A bundle: the refs it holds (ref → sha).
    refs: jsonb().$type<Record<string, string>>(),
    supersededAt: timestamp(`superseded_at`, { withTimezone: true }),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    index(`idx_repo_packs_repo`).on(table.repositoryId, table.kind, table.seq),
    index(`idx_repo_packs_team`).on(table.teamId),
  ]
)

// #EXP-2226 (SERVER-ONLY, never a shape): bytes as Postgres `bytea`.
const bytea = customType<{ data: Uint8Array; driverData: Uint8Array }>({
  dataType: () => `bytea`,
})

// #EXP-2226 (SERVER-ONLY): the server's own index of one pack
// (`lib/ecode/code/pack.ts` `serializeIndex`: every object's sha, byte span,
// type, delta base and size), built once from the pack's bytes with the
// trailer and every object's sha checked. Code reads range-read the pack
// through it; no device. Goes with its pack (cascade).
export const repoPackIndexes = pgTable(`repo_pack_indexes`, {
  packId: uuid(`pack_id`)
    .primaryKey()
    .references(() => repoPacks.id, { onDelete: `cascade` }),
  repositoryId: uuid(`repository_id`)
    .notNull()
    .references(() => repositories.id, { onDelete: `cascade` }),
  objects: integer().notNull(),
  data: bytea().notNull(),
  createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
})

// #PERF-33 (SERVER-ONLY, never a shape): a CI log chunk the runner appended
// that is not in the bucket yet. `ci.appendLog` writes it here (one row, no
// object-storage round trip), a background flush uploads it as the chunk
// object `<log_key>/<seq>` (`lib/ci/logs.ts`) and only then deletes the row;
// a read takes a chunk from here first, else from the bucket. Goes with its
// job (cascade).
export const ciLogTail = pgTable(
  `ci_log_tail`,
  {
    logKey: text(`log_key`).notNull(),
    seq: integer().notNull(),
    jobId: uuid(`job_id`)
      .notNull()
      .references(() => ciJobs.id, { onDelete: `cascade` }),
    body: bytea().notNull(),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [primaryKey({ columns: [table.logKey, table.seq] }), index(`idx_ci_log_tail_job`).on(table.jobId), index(`idx_ci_log_tail_created`).on(table.createdAt)]
)

// #EXP-2226 (SERVER-ONLY): every commit of an `ecode` repo, written at push
// (`lib/ecode/code/commit-index.ts`), so the Code tab's last commit per
// entry and a path's History are ONE query over these rows, never a walk
// through the objects. A row exists only once all its ancestors have one
// (written parents first). `paths` = the files the commit changed (a merge:
// only those differing from EVERY parent, git's history simplification);
// `paths_truncated` = more than the cap (it counts as touching every path).
export const repoCommits = pgTable(
  `repo_commits`,
  {
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    sha: varchar({ length: 64 }).notNull(),
    parents: text().array().notNull(),
    tree: varchar({ length: 64 }).notNull(),
    authorName: text(`author_name`).notNull(),
    authorEmail: text(`author_email`).notNull(),
    authoredAt: timestamp(`authored_at`, { withTimezone: true }).notNull(),
    committedAt: timestamp(`committed_at`, { withTimezone: true }).notNull(),
    /** The message's first line. */
    message: text().notNull(),
    paths: text().array().notNull(),
    pathsTruncated: boolean(`paths_truncated`).notNull().default(false),
  },
  (table) => [
    primaryKey({ columns: [table.repositoryId, table.sha] }),
    index(`idx_repo_commits_time`).on(table.repositoryId, table.committedAt),
  ]
)

// #EXP-2226 (SERVER-ONLY): a file's blame, computed lazily by the server
// (`lib/ecode/code/blame.ts`) and kept by blob and by the last commit that
// touched the path (every later commit's blame of the same file is the
// same answer). `ranges` = [startLine, endLine, commit sha] (1-based).
export const repoBlames = pgTable(
  `repo_blames`,
  {
    repositoryId: uuid(`repository_id`)
      .notNull()
      .references(() => repositories.id, { onDelete: `cascade` }),
    blobSha: varchar(`blob_sha`, { length: 64 }).notNull(),
    commitSha: varchar(`commit_sha`, { length: 64 }).notNull(),
    path: text().notNull(),
    ranges: jsonb().$type<Array<[number, number, string]>>().notNull(),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [primaryKey({ columns: [table.repositoryId, table.blobSha, table.commitSha, table.path] })]
)

// EXP-792: team MCP servers a coding run may connect to besides Exponential's
// own `/api/mcp` — the ONE registry (no repo `.mcp.json`, no per-device
// servers). SERVER-ONLY (tRPC `mcpServers`, never a shape — the natives
// have no decode). The row itself is NON-SECRET: it names the headers / env
// variables a credential fills, never their values. Each MEMBER connects
// once and the server holds that member's credential encrypted in
// `mcp_credentials`, so it works on every device, remote start and
// automation. `auth`: `none` (connect as-is), `oauth` (the server runs
// discovery + PKCE and the hosted callback exchanges the code), `secret` (a
// value the member types, for the ONE declared header/env name).
// `transport`: `http` (url + header names) or `stdio` (command + args + env
// names). `scopes` is advisory (the OAuth scope request); `enabled_by_default`
// preselects the server in the launch pickers.
export const mcpServers = pgTable(
  `mcp_servers`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    name: varchar({ length: 64 }).notNull(),
    // Documented varchar (mcpTransportValues in domain.ts).
    transport: varchar({ length: 16 }).notNull().default(`http`),
    url: text(),
    headerNames: jsonb(`header_names`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    command: text(),
    args: jsonb().$type<string[]>().notNull().default(sql`'[]'::jsonb`),
    envNames: jsonb(`env_names`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    scopes: jsonb().$type<string[]>().notNull().default(sql`'[]'::jsonb`),
    // Documented varchar (mcpAuthValues in domain.ts).
    auth: varchar({ length: 16 }).notNull().default(`none`),
    enabledByDefault: boolean(`enabled_by_default`).notNull().default(false),
    createdById: text(`created_by_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    // VAPP-239 (eApps M2, @exp/emcp upstream.json `device`): the member's
    // device (desktop app or CLI daemon) this server RUNS ON for app calls:
    // a stdio command, or an http URL only that device's network reaches.
    // Set by the device's owner only (`mcpServers.setDevice`); only that
    // owner's calls (or an automation they sponsor) route there over the
    // relay's control socket. NULL = the server broker calls it (http).
    deviceId: uuid(`device_id`).references(() => devices.id, {
      onDelete: `set null`,
    }),
    ...timestamps,
  },
  (table) => [
    unique().on(table.teamId, table.name),
    index(`idx_mcp_servers_team`).on(table.teamId),
  ]
)

// One member's credential for one team MCP server: the OAuth token set the
// hosted callback exchanged, or the secret they typed (`mcpServers.setSecret`).
// `ciphertext` = AES-256-GCM JSON {accessToken?, refreshToken?, tokenType?,
// tokenEndpoint?, value?} sealed by the vault (#EXP-1491, lib/emcp/vault.ts:
// `ev1.<kid>…`, bound to the row id, so a reconnect writes a fresh id; a key
// rotation re-seals in the sweep, a value that does not open reads as not
// connected). `expires_at` = the OAuth access expiry,
// `issuer` + `client_id` = the client the tokens belong to (the refresh
// needs it), `error` = the last refresh failure. Server-only, never synced,
// never returned: `mcpServers.resolveForLaunch` hands the caller's OWN
// values to their launcher, and only for the servers its live run picked
// (`coding_sessions.mcp_server_ids`, EXP-1140). On a shared device the
// caller is the device OWNER, so a teammate's run there spends the owner's
// credentials, like its `expu_` key and GitHub token.
export const mcpCredentials = pgTable(
  `mcp_credentials`,
  {
    id: uuidPk(),
    serverId: uuid(`server_id`)
      .notNull()
      .references(() => mcpServers.id, { onDelete: `cascade` }),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    ciphertext: text().notNull(),
    expiresAt: timestamp(`expires_at`, { withTimezone: true }),
    issuer: text(),
    clientId: text(`client_id`),
    error: text(),
    // FEED-73: the member's own toggle (`mcpServers.setShared`). A shared
    // credential is spent by every run of an ACTION in this team whose list
    // (`actions.mcp_server_ids`) names the server, as an extra
    // `<server>-as-<member>` entry. Disconnect and a server retarget delete
    // the row, so a reconnect starts unshared.
    shared: boolean().notNull().default(false),
    ...timestamps,
  },
  (table) => [
    unique().on(table.serverId, table.userId),
    index(`idx_mcp_credentials_user`).on(table.userId),
  ]
)

// VAPP-239 (eApps M2): ONE app call routed to a member's device (@exp/emcp
// upstream.json `device`). The relay carries only `id`; the device CLAIMS the
// row over its own authenticated API (`mcpServers.claimDeviceCall`: the
// member's own row on that device, unexpired, once), which resolves the
// credential at claim time, so no secret is ever stored here. `veto` = the
// read/call check the device runs on the tool's live annotations,
// `reply_public` = the X25519 key (base64url) the device seals its answer to
// (its secret lives only in the awaiting request). Pruned by the watchdog.
// Server-only, never synced.
export const mcpDeviceCalls = pgTable(
  `mcp_device_calls`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    serverId: uuid(`server_id`)
      .notNull()
      .references(() => mcpServers.id, { onDelete: `cascade` }),
    deviceId: uuid(`device_id`)
      .notNull()
      .references(() => devices.id, { onDelete: `cascade` }),
    tool: varchar({ length: 128 }).notNull(),
    args: jsonb().$type<Record<string, unknown>>().notNull(),
    veto: jsonb().$type<{ kind: `read`; sources: string[] } | { kind: `call`; access: string }>().notNull(),
    replyPublic: varchar(`reply_public`, { length: 43 }).notNull(),
    expiresAt: timestamp(`expires_at`, { withTimezone: true }).notNull(),
    claimedAt: timestamp(`claimed_at`, { withTimezone: true }),
    createdAt: timestamp(`created_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
  },
  (table) => [index(`idx_mcp_device_calls_expires`).on(table.expiresAt)]
)

// #VAPP-325 (@exp/eengine fixtures/ports.json `inbound.relay`): ONE row per
// public webhook delivery the server relayed (or tried to) to a member's
// desktop. SERVER-ONLY, never a shape. The audit and the per (device,
// token) rate cap; NEVER the body, never the token (`token_digest` = a
// sha256 hex prefix). `status` is null while the delivery is in flight.
// The watchdog drops rows older than a day.
export const deviceHookDeliveries = pgTable(
  `device_hook_deliveries`,
  {
    id: uuidPk(),
    deviceId: uuid(`device_id`)
      .notNull()
      .references(() => devices.id, { onDelete: `cascade` }),
    tokenDigest: varchar(`token_digest`, { length: 64 }).notNull(),
    bytes: integer().notNull(),
    status: integer(),
    code: varchar({ length: 64 }),
    createdAt: timestamp(`created_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
  },
  (table) => [
    index(`idx_device_hook_deliveries_key`).on(table.deviceId, table.tokenDigest, table.createdAt),
    index(`idx_device_hook_deliveries_created`).on(table.createdAt),
  ]
)

// #EXP-2680 (event core P5, @exp/emcp upstream.json `events`): ONE
// subscription to an upstream MCP server's event (SEP-3415), made by a team
// owner for the team (`app_id` null) or for an app binding (`app_id`), acting
// as that owner's connection (`user_id`). `delivery` = `webhook` (the server
// POSTs to /api/mcp-events/<id>, signed with the vault-sealed `whsec_`
// secret; `upstream_id` = its `sub_...` id, refreshed before
// `refresh_before`), `poll` (the watchdog polls from `cursor` at
// `next_poll_at`) or `device` (the member's device hub streams it and
// forwards occurrences). Each occurrence becomes one team event
// `upstream.<server>.<name>`. SERVER-ONLY, never a shape (no client floor).
export const mcpEventSubscriptions = pgTable(
  `mcp_event_subscriptions`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    serverId: uuid(`server_id`)
      .notNull()
      .references(() => mcpServers.id, { onDelete: `cascade` }),
    appId: uuid(`app_id`).references((): AnyPgColumn => apps.id, { onDelete: `cascade` }),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    name: varchar({ length: 255 }).notNull(),
    arguments: jsonb().$type<Record<string, unknown>>().notNull().default(sql`'{}'::jsonb`),
    // sha256 of the canonical JSON of `arguments`: the identity (§Subscription identity).
    argsKey: varchar(`args_key`, { length: 71 }).notNull(),
    // Documented varchar: webhook | poll | device.
    delivery: varchar({ length: 16 }).notNull(),
    // Documented varchar: pending | active | failed.
    status: varchar({ length: 16 }).notNull().default(`pending`),
    error: text(),
    cursor: text(),
    upstreamId: varchar(`upstream_id`, { length: 255 }),
    secretCiphertext: text(`secret_ciphertext`),
    refreshBefore: timestamp(`refresh_before`, { withTimezone: true }),
    nextPollAt: timestamp(`next_poll_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    unique(`mcp_event_subscriptions_identity`).on(table.serverId, table.appId, table.name, table.argsKey).nullsNotDistinct(),
    index(`idx_mcp_event_subscriptions_team`).on(table.teamId),
    index(`idx_mcp_event_subscriptions_poll`).on(table.nextPollAt).where(sql`delivery = 'poll'`),
  ]
)

// The RFC 7591 dynamic-registration cache: one client per (issuer,
// redirect_uri, registration_endpoint), shared by every team and member of
// the instance (a CIMD provider needs no row — the client id IS our
// client.json URL). The registration endpoint is part of the key so a
// metadata document naming another endpoint for the same issuer can never
// reuse (or overwrite) a client registered elsewhere.
// `client_secret_ciphertext` only when the AS issued a confidential client
// (AAD-bound to issuer + registration endpoint).
export const mcpOauthClients = pgTable(
  `mcp_oauth_clients`,
  {
    id: uuidPk(),
    issuer: text().notNull(),
    redirectUri: text(`redirect_uri`).notNull(),
    registrationEndpoint: text(`registration_endpoint`).notNull(),
    clientId: text(`client_id`).notNull(),
    clientSecretCiphertext: text(`client_secret_ciphertext`),
    tokenEndpointAuthMethod: varchar(`token_endpoint_auth_method`, {
      length: 32,
    })
      .notNull()
      .default(`none`),
    createdAt: timestamp(`created_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
  },
  (table) => [
    unique(`mcp_oauth_clients_cache_key`).on(
      table.issuer,
      table.redirectUri,
      table.registrationEndpoint
    ),
  ]
)

// One member's MCP OAuth sign-in in flight. Minted by `mcpServers.connect`
// (state = 32 random bytes, base64url; 10-minute TTL, single use) with the
// PKCE verifier ENCRYPTED; the anonymous hosted callback matches `state`,
// exchanges the code SERVER-side and upserts `mcp_credentials`.
// `return_to` = a same-origin relative path the callback 302s to.
// `status`: pending → done | failed.
export const mcpOauthFlows = pgTable(
  `mcp_oauth_flows`,
  {
    id: uuidPk(),
    state: varchar({ length: 64 }).notNull().unique(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    serverId: uuid(`server_id`)
      .notNull()
      .references(() => mcpServers.id, { onDelete: `cascade` }),
    codeVerifierCiphertext: text(`code_verifier_ciphertext`).notNull(),
    clientId: text(`client_id`).notNull(),
    issuer: text().notNull(),
    tokenEndpoint: text(`token_endpoint`).notNull(),
    resource: text().notNull(),
    redirectUri: text(`redirect_uri`).notNull(),
    returnTo: text(`return_to`),
    status: varchar({ length: 16 }).notNull().default(`pending`),
    error: text(),
    createdAt: timestamp(`created_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
    completedAt: timestamp(`completed_at`, { withTimezone: true }),
  },
  (table) => [index(`idx_mcp_oauth_flows_user`).on(table.userId)]
)

// Per-user notification delivery prefs (SERVER-ONLY). Missing row = all
// defaults (email on, daily digest). Email is a free delivery channel, never a
// notification type and never plan-gated.
export const userNotificationPrefs = pgTable(`user_notification_prefs`, {
  userId: text(`user_id`)
    .primaryKey()
    .references(() => users.id, { onDelete: `cascade` }),
  emailEnabled: boolean(`email_enabled`).notNull().default(true),
  // Per-type opt-outs; a type absent from the map defaults to on. Keys are
  // notification_type values (issue_assigned, issue_comment, …).
  typePrefs: jsonb(`type_prefs`)
    .$type<Partial<Record<NotificationType, boolean>>>()
    .notNull()
    .default(sql`'{}'::jsonb`),
  // off (hourly) | daily — documented varchar (server-only logic, no native
  // picker). Defaults to the quieter daily digest.
  digest: varchar({ length: 16 }).notNull().default(`daily`),
  // Local hour (0–23, full hours only) the DAILY digest goes out at, read in
  // the user's `users.timezone`. Ignored by the legacy hourly (`off`) cadence.
  digestHour: integer(`digest_hour`).notNull().default(8),
  // EXP-801: may OTHER members' agents send this user an `agent_message`
  // over MCP? False blocks the send outright (no inbox row, no push) — unlike
  // type_prefs, which only mutes delivery. The user's own agents always pass.
  allowAgentMessages: boolean(`allow_agent_messages`).notNull().default(true),
  // #EXP-1815 (notification-delivery.json): the session-source switches
  // (Personal Assistant, each team agent, Temporary sessions); absent = on.
  // A muted source still writes the inbox row, with pushed_at NULL and no
  // push, desktop toast or email.
  sourcePrefs: jsonb(`source_prefs`)
    .$type<{ assistant?: boolean; temporary?: boolean; agents?: Record<string, boolean> }>()
    .notNull()
    .default(sql`'{}'::jsonb`),
  // Stable per-user secret embedded in one-click List-Unsubscribe links.
  unsubscribeToken: varchar(`unsubscribe_token`, { length: 64 })
    .notNull()
    .unique(),
  ...timestamps,
})

// NEW-67 (voice plan v3): the member's ONE voice settings row
// (`fixtures/voice.json`), SERVER-ONLY like the notification prefs: read
// with `voice.get`, written with `voice.update`, handed to the member's
// devices on every heartbeat. Missing row = the fixture's `defaults`.
// Replaces the per-device `launch_defaults.voice` of NEW-53 (migrated).
export const userVoiceSettings = pgTable(`user_voice_settings`, {
  userId: text(`user_id`)
    .primaryKey()
    .references(() => users.id, { onDelete: `cascade` }),
  // A `devices.device_id` of the member's own desktop; null = none. Not a
  // FK: device rows are keyed by their uuid `id`, and a removed device
  // simply stops being found (the page reads None).
  voiceDeviceId: varchar(`voice_device_id`, { length: 128 }),
  agentId: uuid(`agent_id`).references(() => agents.id, { onDelete: `set null` }),
  // S-3: the push-to-talk binding in `voice.json` `shortcutGrammar`'s
  // canonical text; empty = no key bound = push to talk off.
  pttShortcut: varchar(`ptt_shortcut`, { length: 32 }).notNull().default(``),
  wakeWord: boolean(`wake_word`).notNull().default(false),
  // Empty = `Hey {agent}`.
  wakePhrase: varchar(`wake_phrase`, { length: 64 }).notNull().default(``),
  // #NEW-73: one of `voice.json` `languages` values (the spoken replies).
  language: varchar(`language`, { length: 8 }).notNull().default(`en`),
  // A reference WAV's path ON the voice device (never uploaded) and what the
  // clip says; empty = the built-in voice.
  voiceFile: varchar(`voice_file`, { length: 512 }).notNull().default(``),
  voiceTranscript: varchar(`voice_transcript`, { length: 500 }).notNull().default(``),
  // #NEW-57 (meeting.json): which desktop audio a meeting transcribes beside
  // the microphone (`desktopAudioValues`), the apps `include` picks /
  // `exclude` leaves out (<= `limits.apps` {id, name}), and the running
  // meeting (null = none; written only by voice.startMeeting / stopMeeting).
  desktopAudio: varchar(`desktop_audio`, { length: 16 }).notNull().default(`off`),
  desktopAudioApps: jsonb(`desktop_audio_apps`).$type<{ id: string; name: string }[]>().notNull().default(sql`'[]'::jsonb`),
  meetingStartedAt: timestamp(`meeting_started_at`, { withTimezone: true }),
  // #FEED-163: the meeting's auto-stop in hours (meeting.json `autoStop.hoursValues`).
  meetingAutoStopHours: integer(`meeting_auto_stop_hours`).notNull().default(4),
  // #EXP-1859 (agent-settings.json `voice.wake`): the team agents the member
  // switched on to listen on the voice device, in order (<= `maxIds`; an
  // agent deleted or left behind is skipped on read). Written only by
  // voice.wakeAgent.
  wakeAgentIds: jsonb(`wake_agent_ids`).$type<string[]>().notNull().default(sql`'[]'::jsonb`),
  ...timestamps,
}, (table) => [
  check(`user_voice_settings_language_check`, sql`${table.language} IN ('en', 'de')`),
  check(
    `user_voice_settings_desktop_audio_check`,
    sql`${table.desktopAudio} IN ('off', 'all', 'include', 'exclude')`
  ),
])

// #EXP-2975 (fixtures/diff/viewed.json): the files of a pull request one
// person marked as viewed. SERVER-ONLY and private: read with
// `pullRequests.files`, written with `pullRequests.setFileViewed`, only ever
// the caller's own rows. `file_key` is the hash of the file's patch
// (lib/pr-viewed-files.ts), so a patch that changed has no row and reads as
// unread. Never consulted by approvals, checks or the merge train.
export const pullRequestViewedFiles = pgTable(
  `pull_request_viewed_files`,
  {
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    pullRequestId: uuid(`pull_request_id`)
      .notNull()
      .references(() => pullRequests.id, { onDelete: `cascade` }),
    fileKey: varchar(`file_key`, { length: 64 }).notNull(),
    viewedAt: timestamp(`viewed_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    primaryKey({ columns: [table.userId, table.pullRequestId, table.fileKey] }),
    index(`idx_pull_request_viewed_files_pr`).on(table.pullRequestId),
  ]
)

// #AOS-4: the person's ONE model per job (`fixtures/model-jobs.json`),
// SERVER-ONLY like the voice settings: read with `modelJobs.get`, written
// with `modelJobs.update`, handed to the person's computers on every
// heartbeat. Missing row = nothing was ever picked. `updated_at` is the
// stamp a computer's push compares.
export const userModelJobs = pgTable(`user_model_jobs`, {
  userId: text(`user_id`)
    .primaryKey()
    .references(() => users.id, { onDelete: `cascade` }),
  jobs: jsonb(`jobs`).$type<Record<string, unknown>>().notNull(),
  ...timestamps,
})

// Email audit ledger (SERVER-ONLY). One row per outbound app email — hourly
// digests and external widget-reporter mail (null userId). Per-notification email idempotency does NOT live here: it is the
// notifications.emailed_at claim the digest sweep stamps before sending.
export const emailDeliveries = pgTable(
  `email_deliveries`,
  {
    id: uuidPk(),
    // Nullable: external widget reporters have no users row.
    userId: text(`user_id`).references(() => users.id, { onDelete: `cascade` }),
    toEmail: varchar(`to_email`, { length: 320 }).notNull(),
    // NULL on rows written before the column existed and on rows whose send
    // never produced a result (queued-only digest rows, invite-cap refusals).
    subject: text(),
    issueId: uuid(`issue_id`).references(() => issues.id, {
      onDelete: `set null`,
    }),
    // digest|reporter_reply|reporter_confirmation|widget_resolution
    // |team_invite|password_reset|password_changed|email_verification
    // |contact — documented
    // varchar (legacy rows: notification, support_reply,
    // support_confirmation).
    kind: varchar({ length: 32 }).notNull(),
    // queued|sent|failed|suppressed|bounced|complained — documented varchar
    // (suppressed = the send-time application-side suppression check refused
    // the address; bounced/complained are stamped post-send by the SES
    // feedback webhook).
    status: varchar({ length: 16 }).notNull().default(`queued`),
    provider: varchar({ length: 16 }), // ses|smtp (legacy rows: resend)
    providerMessageId: text(`provider_message_id`),
    error: text(),
    sentAt: timestamp(`sent_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    index(`idx_email_deliveries_user`).on(table.userId),
    index(`idx_email_deliveries_issue`).on(table.issueId),
    // The admin console's global sent-mail list orders by created_at desc.
    index(`idx_email_deliveries_created`).on(table.createdAt),
  ]
)

// Bounce/complaint feedback per recipient ADDRESS (SERVER-ONLY, admin
// console). One upserted row per address, fed by the SES→SNS feedback
// webhook (/api/webhooks/ses); `suppressed_at` records the admin putting the
// address on the SES account-level suppression list (EXP-227 — repeated
// sends to bouncing addresses damage sender reputation).
export const emailBounces = pgTable(`email_bounces`, {
  id: uuidPk(),
  email: varchar({ length: 320 }).notNull().unique(),
  // bounce|complaint — the LAST event's kind (documented varchar), EXCEPT
  // that a suppressing classification (complaint, or bounce_type Permanent)
  // is sticky: the webhook upsert keeps it when a later Transient/
  // non-suppressing event arrives out of order (REV-43).
  kind: varchar({ length: 16 }).notNull(),
  // SES bounce classification of the last event (e.g. Permanent/General;
  // sticky once Permanent, see `kind`); complaints carry the feedback type
  // in bounceSubType.
  bounceType: varchar(`bounce_type`, { length: 32 }),
  bounceSubType: varchar(`bounce_sub_type`, { length: 64 }),
  diagnostic: text(),
  eventCount: integer(`event_count`).notNull().default(1),
  lastEventAt: timestamp(`last_event_at`, { withTimezone: true }).notNull(),
  suppressedAt: timestamp(`suppressed_at`, { withTimezone: true }),
  ...timestamps,
})

// VAPP-289 (round 9 §14.1): one row per one-shot stored-data migration: boot
// runs it under an advisory lock and writes the row when the run finishes,
// failures included (its report holds them). Server-only: no shape.
export const dataMigrations = pgTable(`data_migrations`, {
  name: text(`name`).primaryKey(),
  finishedAt: timestamp(`finished_at`, { withTimezone: true }).notNull().defaultNow(),
  report: jsonb(`report`).$type<unknown>().notNull(),
})

// First-party conversion-funnel event log (SERVER-ONLY, admin console;
// EXP-362). Append-only — no updated_at on purpose. Cookieless: anonymous_id
// is a daily-rotating salted hash of ip+ua computed server-side (nothing is
// ever stored on the visitor's device), so it links events within one UTC day
// and nothing across days.
export const conversionEvents = pgTable(
  `conversion_events`,
  {
    id: uuidPk(),
    // set null (not cascade): the funnel history survives account deletion.
    userId: text(`user_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    anonymousId: varchar(`anonymous_id`, { length: 64 }),
    // landing|return_visit|signup|onboarding_completed|team_created|
    // invite_sent|invite_accepted|first_issue_created|checkout_started|
    // subscription_first_active|seats_updated|plan_changed|cancel_scheduled|
    // subscription_resumed|subscription_canceled — documented varchar (typed
    // union in lib/conversion/events.ts), not a pg enum, so new names never
    // need an ALTER TYPE migration.
    name: varchar({ length: 64 }).notNull(),
    properties: jsonb().$type<Record<string, unknown>>(),
    createdAt: timestamp(`created_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
  },
  (table) => [
    index(`idx_conversion_events_name_created`).on(table.name, table.createdAt),
    index(`idx_conversion_events_user`).on(table.userId),
    index(`idx_conversion_events_anon`).on(table.anonymousId),
    // The idempotency mechanism: writers always insert with ON CONFLICT DO
    // NOTHING, and these partial uniques decide what "once" means. Landing
    // dedupes to once per visitor per day because the anonymous id itself
    // rotates daily.
    uniqueIndex(`uniq_conversion_events_once_per_user`)
      .on(table.userId, table.name)
      .where(sql`name in ('signup', 'first_issue_created')`),
    uniqueIndex(`uniq_conversion_events_once_per_sub`)
      .on(table.name, sql`(properties->>'creemSubscriptionId')`)
      .where(
        sql`name in ('subscription_first_active', 'subscription_canceled')`
      ),
    uniqueIndex(`uniq_conversion_events_landing_daily`)
      .on(table.name, table.anonymousId)
      .where(sql`name = 'landing'`),
    // return_visit dedupes to once per signed-in user per UTC day; the day
    // string rides properties (writer: lib/conversion/capture.ts) because a
    // created_at date expression would need an AT TIME ZONE cast here.
    uniqueIndex(`uniq_conversion_events_return_visit_daily`)
      .on(table.userId, sql`(properties->>'day')`)
      .where(sql`name = 'return_visit'`),
  ]
)

// EXP-1530: P2P connection analytics (SERVER-ONLY, admin console; never
// synced, no shape proxy). One row per accepted eCore envelope posted to
// `connStats.record` (fixtures/steer-enet.json `connStats`). Privacy-safe by
// construction: NO user, team, session or device column. `id` = the client's
// envelope id (ON CONFLICT DO NOTHING makes a retried flush idempotent).
// Rows older than `connStats.retentionDays` are deleted by the periodic sweep
// (lib/steer-conn-stats.ts).
export const steerConnectionEvents = pgTable(
  `steer_connection_events`,
  {
    id: varchar({ length: 64 }).primaryKey(),
    // The client's clock (envelope `at`); bucketing uses received_at.
    at: timestamp({ withTimezone: true }).notNull(),
    receivedAt: timestamp(`received_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
    kind: varchar({ length: 32 }).notNull(),
    phase: varchar({ length: 16 }).notNull(),
    platform: varchar({ length: 16 }).notNull(),
    version: varchar({ length: 64 }).notNull(),
    outcome: varchar({ length: 16 }).notNull(),
    path: varchar({ length: 32 }),
    firstFrameMs: integer(`first_frame_ms`),
    errorClass: varchar(`error_class`, { length: 32 }),
    fallbacks: integer(),
    reconnects: integer(),
    durationMs: integer(`duration_ms`),
    failures: jsonb().$type<Record<string, number>>(),
  },
  (table) => [
    index(`idx_steer_connection_events_received`).on(table.receivedAt),
  ]
)

// EXP-2110: ONE durable record per streamed voice call (SERVER-ONLY: no shape
// proxy, no client sync; etalk voice-call.json `record` is the spec). Metadata
// only: ids, instants, who ended it and why, frame counts; NEVER a word, a
// caption, a name or a frame. Inserted when the server mints the call,
// `ended_*` written once the relay reports the end (or the sweep closes it
// with a reason), `host_*` by the host's hang-up report. Rows are deleted
// `record.retentionDays` after the mint; both FKs cascade, so deleting the
// account or the team takes them too.
export const voiceCalls = pgTable(
  `voice_calls`,
  {
    callId: uuid(`call_id`).primaryKey(),
    // The id's first eight hex digits: the tag in every side's log.
    tag: varchar({ length: 8 }).notNull(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    // The called agent's team: whose owners may read the record.
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    agentId: uuid(`agent_id`).references(() => agents.id, { onDelete: `set null` }),
    // The steer device the call rings.
    deviceId: varchar(`device_id`, { length: 128 }).notNull(),
    // web | desktop | android | ios | phone (a phone that names itself not).
    platform: varchar({ length: 16 }).notNull(),
    appVersion: varchar(`app_version`, { length: 64 }),
    // call | turn (EXP-1859).
    mode: varchar({ length: 8 }).notNull().default(`call`),
    sealed: boolean().notNull(),
    mintedAt: timestamp(`minted_at`, { withTimezone: true }).notNull(),
    // Facts of the host: its ticket, and its own report of the hang-up.
    hostTicketAt: timestamp(`host_ticket_at`, { withTimezone: true }),
    answeredMs: integer(`answered_ms`),
    hostEndedBy: varchar(`host_ended_by`, { length: 16 }),
    hostReason: varchar(`host_reason`, { length: 64 }),
    // Facts of the relay (its clock).
    relayBoot: varchar(`relay_boot`, { length: 64 }),
    rangAt: timestamp(`rang_at`, { withTimezone: true }),
    pairedAt: timestamp(`paired_at`, { withTimezone: true }),
    firstDownAt: timestamp(`first_down_at`, { withTimezone: true }),
    lastUpAt: timestamp(`last_up_at`, { withTimezone: true }),
    lastDownAt: timestamp(`last_down_at`, { withTimezone: true }),
    framesUp: integer(`frames_up`).notNull().default(0),
    framesDown: integer(`frames_down`).notNull().default(0),
    framesDropped: integer(`frames_dropped`).notNull().default(0),
    framesSkipped: integer(`frames_skipped`).notNull().default(0),
    // null = the call is not over yet.
    endedAt: timestamp(`ended_at`, { withTimezone: true }),
    // caller | host | relay | server (the sweep).
    endedBy: varchar(`ended_by`, { length: 16 }),
    reason: varchar({ length: 64 }),
  },
  (table) => [
    index(`idx_voice_calls_tag`).on(table.tag),
    index(`idx_voice_calls_minted`).on(table.mintedAt),
    index(`idx_voice_calls_team_minted`).on(table.teamId, table.mintedAt),
    index(`idx_voice_calls_user`).on(table.userId),
    index(`idx_voice_calls_open`)
      .on(table.mintedAt)
      .where(sql`ended_at IS NULL`),
  ]
)

// EXP-2110: the steer relay's process-wide counters, one row per relay
// process (SERVER-ONLY): its latest cumulative values, upserted each minute,
// so a relay restart loses at most a minute; a total = the sum over boots.
// Same retention as `voice_calls`.
export const steerRelayBoots = pgTable(
  `steer_relay_boots`,
  {
    boot: varchar({ length: 64 }).primaryKey(),
    startedAt: timestamp(`started_at`, { withTimezone: true }).notNull(),
    seenAt: timestamp(`seen_at`, { withTimezone: true }).notNull(),
    counters: jsonb().$type<Record<string, number>>().notNull(),
  },
  (table) => [index(`idx_steer_relay_boots_seen`).on(table.seenAt)]
)

// EXP-759: durable per-user client-platform ledger (SERVER-ONLY, admin
// console; never synced — no shape proxy). Touched by lib/auth/resolve-bearer.ts
// on every authenticated API request (in-process throttled): natives identify
// themselves through the `x-client-version` header, a cookie session is the
// web app. `platform` = web|ios|android|desktop|cli — a documented varchar
// (the typed union lives in lib/client-platforms.ts), not a pg enum. Sessions
// expire and devices rows get re-registered, so this is the ONE durable
// "which clients has this user used" record.
export const userClientPlatforms = pgTable(
  `user_client_platforms`,
  {
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    platform: varchar({ length: 16 }).notNull(),
    firstSeenAt: timestamp(`first_seen_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
    lastSeenAt: timestamp(`last_seen_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
    // Marketing version from x-client-version (`0.14.24`); NULL for web.
    lastVersion: varchar(`last_version`, { length: 32 }),
  },
  (table) => [
    primaryKey({ columns: [table.userId, table.platform] }),
    index(`idx_user_client_platforms_platform`).on(table.platform),
  ]
)

// Embeddable feedback-widget configs (server-only, NOT Electric-synced; read
// via the `widgets` tRPC router). One row = one paste-in snippet: a public
// key scoped to a destination team+board, plus the domain allowlist
// that gates cross-origin submissions.
export const widgetConfigs = pgTable(
  `widget_configs`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    // Where every submission lands (SLOP-4: ONE path, a submission IS an
    // issue, so the board is REQUIRED again). Cascade: a board delete takes
    // its widgets with it — a widget cannot exist without a target.
    boardId: uuid(`board_id`)
      .notNull()
      .references(() => boards.id, { onDelete: `cascade` }),
    name: varchar({ length: 255 }).notNull(),
    // `expw_` + 32 base62 chars. Public by design (it ships inside the host
    // page's snippet); the domain allowlist + rate limiting are the controls,
    // so it is stored in plaintext for direct lookup.
    publicKey: varchar(`public_key`, { length: 64 }).notNull().unique(),
    // Hostname[:port] patterns; `*.example.com` matches subdomains only.
    // Must be non-empty to serve — an empty list blocks the key at serve
    // time (EXP-209 removed allow-all); create/update require ≥1 domain.
    allowedDomains: jsonb(`allowed_domains`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    enabled: boolean().notNull().default(true),
    // FEED-217: the two AUTOMATIC reporter mails, per widget (on = today's
    // behaviour). Submit = the "we got your report" confirmation, close = the
    // resolution notice. A member's explicit "Reply to reporter" always mails.
    notifyReporterOnSubmit: boolean(`notify_reporter_on_submit`)
      .notNull()
      .default(true),
    notifyReporterOnClose: boolean(`notify_reporter_on_close`)
      .notNull()
      .default(true),
    // Appearance/behavior overrides served to the widget loader. Validated
    // by formConfigSchema (apps/web lib/trpc/widgets.ts) on write and
    // re-sanitized field-by-field on read (lib/widget/service.ts):
    // { buttonLabel?, accentColor?, launcher?, emailRequired?,
    //   collectEmail?, collectName?, nameRequired?, customFields?,
    //   labelIds?, theme? }. (SLOP-4 dropped `modes`: one form.)
    formConfig: jsonb(`form_config`).$type<Record<string, unknown>>(),
    createdByUserId: text(`created_by_user_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    ...timestamps,
  },
  (table) => [index(`idx_widget_configs_team`).on(table.teamId)]
)

// One row per widget submission (server-only, NOT synced): the structured
// reporter contact + page/env context that must survive description edits.
// SLOP-4: every submission IS an issue (`issue_id` NOT NULL); the row is the
// issue's "Reported via widget" card and the reporter's identity for the
// magic-link conversation (`reporter_email` = the reply channel).
export const widgetSubmissions = pgTable(
  `widget_submissions`,
  {
    id: uuidPk(),
    // `set null` so deleting a config keeps reporter contact info on issues.
    widgetConfigId: uuid(`widget_config_id`).references(
      () => widgetConfigs.id,
      { onDelete: `set null` }
    ),
    issueId: uuid(`issue_id`)
      .notNull()
      .unique()
      .references(() => issues.id, { onDelete: `cascade` }),
    reporterEmail: varchar(`reporter_email`, { length: 320 }),
    reporterName: varchar(`reporter_name`, { length: 255 }),
    // Host-app user id passed via identify(); opaque to us.
    reporterExternalId: varchar(`reporter_external_id`, { length: 255 }),
    pageUrl: text(`page_url`),
    userAgent: text(`user_agent`),
    viewportWidth: integer(`viewport_width`),
    viewportHeight: integer(`viewport_height`),
    screenWidth: integer(`screen_width`),
    screenHeight: integer(`screen_height`),
    devicePixelRatio: doublePrecision(`device_pixel_ratio`),
    customData: jsonb(`custom_data`).$type<Record<string, unknown>>(),
    // Set-once when the reporter's one-way resolution email was sent (issue
    // closed). Never cleared on reopen — no re-notify on status churn.
    resolvedNotifiedAt: timestamp(`resolved_notified_at`, {
      withTimezone: true,
    }),
    // SLOP-4: when the reporter last opened their magic-link page (stamped
    // by /api/support/conversation, best-effort) — the card's read receipt.
    lastReporterSeenAt: timestamp(`last_reporter_seen_at`, {
      withTimezone: true,
    }),
    ...timestamps,
  },
  (table) => [index(`idx_widget_submissions_config`).on(table.widgetConfigId)]
)

// What one MCP sign-in may touch (SERVER-ONLY, written by the /auth/consent
// page). One row per SIGN-IN: `authorization_code_id` is the hash of the code
// that consent minted, and oauth-provider carries it on every access and
// refresh token issued from it, rotations included. Many installations share
// one OAuth client id (metadata documents), so a client id never identifies a
// connection. A row is written once and never changed by another sign-in.
// `teamIds` grants whole teams (including boards created later); `boardIds`
// grants individual boards. A token whose sign-in has NO row gets no access:
// the holder must re-authenticate through the consent page. Session-cookie and UNSCOPED
// personal api-key access to /api/mcp is never grant-scoped (the user's own
// credentials keep full membership access); a personal key minted with the
// same team/board selection (FEED-76) carries it in `apikeys.metadata.scope`
// and is confined the same way, on /api/mcp only.
// #VAPP-181 (@exp/emcp fixtures/access.json), `kind`: `builtin` = the
// /api/mcp grant above; `apps` = a /api/mcp/apps grant: exactly ONE team in `team_ids`, no boards,
// `all_apps` (apps created later included) XOR a non-empty `app_ids`, and
// `access` read | full (a builtin grant is always full). A malformed row
// grants nothing.
export const mcpSignIns = pgTable(
  `mcp_sign_ins`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    clientId: text(`client_id`)
      .notNull()
      .references(() => oauthClients.clientId, { onDelete: `cascade` }),
    authorizationCodeId: text(`authorization_code_id`).notNull().unique(),
    // The consenting browser's sign-in's (lib/auth/signed-in-with.ts).
    signedInWith: text(`signed_in_with`),
    allTeams: boolean(`all_teams`).notNull().default(false),
    teamIds: jsonb(`team_ids`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    boardIds: jsonb(`board_ids`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    // Documented varchar (@exp/emcp GRANT_KINDS): builtin | apps.
    kind: varchar({ length: 16 }).notNull().default(`builtin`),
    allApps: boolean(`all_apps`).notNull().default(false),
    appIds: jsonb(`app_ids`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    // Documented varchar (@exp/emcp GRANT_ACCESS): read | full.
    access: varchar({ length: 8 }).notNull().default(`full`),
    /** Its last audited call, to the minute (audit.ts): the list never reads
     *  the large `mcp_calls`. Null = none since sign-ins have rows. */
    lastUsedAt: timestamp(`last_used_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [index(`idx_mcp_sign_ins_user_client`).on(table.userId, table.clientId)]
)

// The table before `mcp_sign_ins`. No request reads it: it stays for a
// previous release still serving during a deploy (or a rollback), and a
// sign-in or revocation deletes the pair's rows.
export const mcpGrants = pgTable(
  `mcp_grants`,
  {
    id: uuidPk(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    clientId: text(`client_id`)
      .notNull()
      .references(() => oauthClients.clientId, { onDelete: `cascade` }),
    allTeams: boolean(`all_teams`).notNull().default(false),
    teamIds: jsonb(`team_ids`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    boardIds: jsonb(`board_ids`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    // Documented varchar (@exp/emcp GRANT_KINDS): builtin | apps.
    kind: varchar({ length: 16 }).notNull().default(`builtin`),
    allApps: boolean(`all_apps`).notNull().default(false),
    appIds: jsonb(`app_ids`)
      .$type<string[]>()
      .notNull()
      .default(sql`'[]'::jsonb`),
    // Documented varchar (@exp/emcp GRANT_ACCESS): read | full.
    access: varchar({ length: 8 }).notNull().default(`full`),
    ...timestamps,
  },
  (table) => [unique(`mcp_grants_user_client_kind_unique`).on(table.userId, table.clientId, table.kind)]
)

// #VAPP-183 (@exp/emcp access.json `memberPolicy`): the member × app access
// policy, the Settings › MCP Access table. One row per (app, member) an
// owner set: `level` none | read | write; no row = the app's
// `default_access` (#FEED-242; creator + owners: `write`). The broker intersects it with the client's grant and the
// tool's level. SERVER-ONLY (tRPC `appAccess`), never a shape. Rows go with
// the app (cascade) and with the member's leaving the team (B5,
// lib/emcp/revoke.ts).
export const appAccess = pgTable(
  `app_access`,
  {
    id: uuidPk(),
    appId: uuid(`app_id`)
      .notNull()
      .references(() => apps.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    // Documented varchar (@exp/emcp POLICY_LEVELS): none | read | write.
    level: varchar({ length: 8 }).notNull(),
    ...timestamps,
  },
  (table) => [
    unique(`app_access_app_user_unique`).on(table.appId, table.userId),
    index(`idx_app_access_team_user`).on(table.teamId, table.userId),
  ]
)

// #VAPP-237 (eApps A3): an app's inbound webhook secrets, one per hook (app
// + the `on.webhook.name` of its automations). SERVER-ONLY, never a shape:
// `secret_ciphertext` = the vault-sealed (ev1, slot
// `app_hooks.secret_ciphertext.<id>`) HMAC secret, minted and rotated by a
// team owner (shown once), re-sealed by the vault sweep.
// VAPP-241 (app-share.json): a public link of an app. ONE row per share name;
// `token` is server-only (no shape): owners read links through tRPC.
export const appShareLinks = pgTable(
  `app_share_links`,
  {
    id: uuidPk(),
    appId: uuid(`app_id`)
      .notNull()
      .references(() => apps.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    name: varchar({ length: 24 }).notNull(),
    token: varchar({ length: 64 }).notNull(),
    // The sponsor: the owner who enabled it, every record's author.
    enabledBy: text(`enabled_by`).references(() => users.id, { onDelete: `set null` }),
    expiresAt: timestamp(`expires_at`, { withTimezone: true }),
    revokedAt: timestamp(`revoked_at`, { withTimezone: true }),
    rotatedAt: timestamp(`rotated_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [unique(`app_share_links_app_name_unique`).on(table.appId, table.name), unique(`app_share_links_token_unique`).on(table.token)]
)

// VAPP-241: the audit of every submission (app-share.json `caps.auditDays`).
// `ip_hash` = a keyed hash, never the address.
export const appShareSubmissions = pgTable(
  `app_share_submissions`,
  {
    id: uuidPk(),
    linkId: uuid(`link_id`)
      .notNull()
      .references(() => appShareLinks.id, { onDelete: `cascade` }),
    appId: uuid(`app_id`)
      .notNull()
      .references(() => apps.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    recordId: uuid(`record_id`),
    ipHash: varchar(`ip_hash`, { length: 64 }).notNull(),
    outcome: varchar({ length: 16 }).$type<`created` | `honeypot` | `invalid` | `rate_limited` | `quota`>().notNull(),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [index(`app_share_submissions_link_created_idx`).on(table.linkId, table.createdAt), index(`app_share_submissions_link_ip_idx`).on(table.linkId, table.ipHash, table.createdAt)]
)

export const appHooks = pgTable(
  `app_hooks`,
  {
    id: uuidPk(),
    appId: uuid(`app_id`)
      .notNull()
      .references(() => apps.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    name: varchar({ length: 40 }).notNull(),
    secretCiphertext: text(`secret_ciphertext`).notNull(),
    rotatedBy: text(`rotated_by`).references(() => users.id, { onDelete: `set null` }),
    ...timestamps,
  },
  (table) => [unique(`app_hooks_app_name_unique`).on(table.appId, table.name)]
)

// #VAPP-254 (@exp/emcp upstream.json `mapping`): which team server fills an
// upstream this app declares, set by a team owner. No row = the server of
// exactly that name. Never exported with the app. SERVER-ONLY (never a shape).
export const appUpstreamBindings = pgTable(
  `app_upstream_bindings`,
  {
    id: uuidPk(),
    appId: uuid(`app_id`)
      .notNull()
      .references(() => apps.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    upstream: varchar({ length: 64 }).notNull(),
    serverId: uuid(`server_id`)
      .notNull()
      .references(() => mcpServers.id, { onDelete: `cascade` }),
    setBy: text(`set_by`).references(() => users.id, { onDelete: `set null` }),
    ...timestamps,
  },
  (table) => [unique(`app_upstream_bindings_app_upstream_unique`).on(table.appId, table.upstream), index(`app_upstream_bindings_server_idx`).on(table.serverId)]
)

// #VAPP-237: the replay cache: every accepted delivery's signature (its
// nonce) per hook, kept 2 x the timestamp window, pruned by the watchdog.
// SERVER-ONLY.
export const appHookNonces = pgTable(
  `app_hook_nonces`,
  {
    hookId: uuid(`hook_id`)
      .notNull()
      .references(() => appHooks.id, { onDelete: `cascade` }),
    nonce: varchar({ length: 64 }).notNull(),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [primaryKey({ columns: [table.hookId, table.nonce] }), index(`idx_app_hook_nonces_created`).on(table.createdAt)]
)

// #VAPP-347 (event core P4, @exp/eengine fixtures/express-events.json
// REPLAY): the server's replay of the team event log into an app's `on`
// handlers and its agent's record triggers. SERVER-ONLY, never a shape.
// `app_event_cursors` = the (tx_id, seq) of the last row the catch-up read
// for the app, in the log's reading order (events.tx_id: only rows of
// transactions older than every running one, so it never steps over a row
// that commits later; it re-reads from there after a restart); `app_event_runs` =
// one claim per (app, event seq, handler): a handler (`on:<index>`) or the
// record triggers (`triggers`) run at most once per event, whichever path
// (the post-commit dispatch, the catch-up, a second process) gets there.
export const appEventCursors = pgTable(`app_event_cursors`, {
  appId: uuid(`app_id`)
    .primaryKey()
    .references(() => apps.id, { onDelete: `cascade` }),
  txId: xid8(`tx_id`).notNull().default(sql`'0'::xid8`),
  seq: bigint({ mode: `number` }).notNull().default(0),
  updatedAt: timestamp(`updated_at`, { withTimezone: true }).notNull().defaultNow(),
})

export const appEventRuns = pgTable(
  `app_event_runs`,
  {
    appId: uuid(`app_id`)
      .notNull()
      .references(() => apps.id, { onDelete: `cascade` }),
    seq: bigint({ mode: `number` }).notNull(),
    handler: varchar({ length: 64 }).notNull(),
    createdAt: timestamp(`created_at`, { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [primaryKey({ columns: [table.appId, table.seq, table.handler] }), index(`idx_app_event_runs_created`).on(table.createdAt)]
)

// #EXP-1491: the eMCP audit, one row per MCP tool call on /api/mcp (and the
// coming /api/mcp/apps), written after the call by lib/emcp/audit.ts and
// never in its way. SERVER-ONLY, never a shape. The columns are
// @exp/emcp's `fixtures/audit.json`: `user_id` = the member the call acted
// as, `client_id` = the OAuth client (null for a cookie or an `expu_` key),
// `app_id` = the app whose tool ran (null for a built-in tool), `tool` =
// the name as called, `status` ok | denied | invalid | failed | upstream,
// `error` = a short code (never a message or an argument), `args_hash` =
// `sha256:` of the canonical JSON of the arguments (never the arguments).
// The daily sweep purges rows past 90 days. No FKs on purpose: an audit row
// outlives the app, client or team it names until retention takes it.
export const mcpCalls = pgTable(
  `mcp_calls`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`),
    userId: text(`user_id`).notNull(),
    clientId: text(`client_id`),
    // The `mcp_sign_ins` row the call ran under (null: no OAuth token).
    signInId: uuid(`sign_in_id`),
    appId: uuid(`app_id`),
    tool: varchar({ length: 128 }).notNull(),
    // #NEW-147: the JSON-RPC method (`tools/call`, `skills/list`,
    // `tasks/get`…): every request is audited; `tool` = its tool, prompt,
    // uri or taskId, else the method.
    method: varchar({ length: 64 }).notNull().default(`tools/call`),
    // Documented varchar (CALL_STATUSES in @exp/emcp/audit).
    status: varchar({ length: 16 }).notNull(),
    error: varchar({ length: 64 }),
    latencyMs: integer(`latency_ms`).notNull(),
    argsHash: varchar(`args_hash`, { length: 80 }).notNull(),
    // EXP-1798: the caller's verified session, and `<op>:<id>` of a
    // destructive call (@exp/emcp deletes.json `destructiveTarget`).
    sessionId: uuid(`session_id`),
    target: varchar({ length: 256 }),
    createdAt: timestamp(`created_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
  },
  (table) => [
    index(`idx_mcp_calls_team_created`).on(table.teamId, table.createdAt),
    index(`idx_mcp_calls_user_created`).on(table.userId, table.createdAt),
    index(`idx_mcp_calls_created`).on(table.createdAt),
  ]
)

// EXP-630: tracker imports (Linear today; any adapter that produces an
// ImportBundle tomorrow). SERVER-ONLY, tRPC-managed — never an Electric
// shape. One row per wizard run: the pasted credential lives here ONLY while
// the job is live (nulled by the same UPDATE that reaches a terminal state
// and by the worker's 24h sweep), `payload` holds the adapter's snapshot (or
// the raw bundle for `source='bundle'`), `preview`/`plan`/`progress`/`counts`
// are the wizard's read model. `status` is a documented varchar (draft |
// previewing | ready | running | completed | failed | cancelled) — zod-typed
// in apps/web/src/lib/import/bundle.ts, no pg enum (nothing syncs it).
// `claim_token` fences the worker: every write while running carries it, so a
// replica that lost its claim (stale heartbeat, reclaimed elsewhere) aborts
// instead of writing over the new owner.
export const importJobs = pgTable(
  `import_jobs`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    createdByUserId: text(`created_by_user_id`).references(() => users.id, {
      onDelete: `set null`,
    }),
    source: varchar({ length: 32 }).notNull(),
    status: varchar({ length: 16 }).notNull().default(`draft`),
    credential: text(),
    payload: jsonb(),
    preview: jsonb(),
    plan: jsonb(),
    progress: jsonb(),
    counts: jsonb(),
    error: text(),
    claimToken: uuid(`claim_token`),
    claimedAt: timestamp(`claimed_at`, { withTimezone: true }),
    startedAt: timestamp(`started_at`, { withTimezone: true }),
    finishedAt: timestamp(`finished_at`, { withTimezone: true }),
    // EXP-1076: the owner cleared the Recent imports list. Hides the row from
    // `imports.list` WITHOUT touching `import_entity_map` — the re-import
    // idempotency key must outlive the card.
    dismissedAt: timestamp(`dismissed_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    index(`idx_import_jobs_team`).on(table.teamId, table.createdAt),
    index(`idx_import_jobs_live`)
      .on(table.status)
      .where(sql`status in ('previewing', 'ready', 'running')`),
  ]
)

// EXP-630: external id → local id, one row per imported entity. The unique
// index IS the idempotency key: a crashed job resumes past what it already
// wrote, a re-run of the same source creates nothing new, and a later
// incremental re-sync would key on it. `external_ref` keeps the human handle
// (e.g. `MET-1092`) for boards that had to renumber.
export const importEntityMap = pgTable(
  `import_entity_map`,
  {
    id: uuidPk(),
    jobId: uuid(`job_id`)
      .notNull()
      .references(() => importJobs.id, { onDelete: `cascade` }),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    source: varchar({ length: 32 }).notNull(),
    // board | status | label | user | issue | comment | attachment
    externalKind: varchar(`external_kind`, { length: 16 }).notNull(),
    externalId: text(`external_id`).notNull(),
    externalRef: text(`external_ref`),
    localId: text(`local_id`).notNull(),
    createdAt: timestamp(`created_at`, { withTimezone: true })
      .notNull()
      .defaultNow(),
  },
  (table) => [
    uniqueIndex(`uniq_import_entity_map_external`).on(
      table.teamId,
      table.source,
      table.externalKind,
      table.externalId
    ),
    index(`idx_import_entity_map_job`).on(table.jobId),
  ]
)

// #EXP-1713: TEAM IMPORTS (Share a Local desktop as a team, #EDE-57): one row
// per `imports.create`, SERVER-ONLY, tRPC-managed, never a shape. The team
// is made in the same transaction and stays INVISIBLE until the commit: it
// has no member row until then, so no shape, list or access check sees it
// (and the slug is reserved). `status` is a documented varchar (importing |
// committed | failed). `manifest` is what the client declared (the local
// identity, its device, the counts); `counts` is what arrived per table.
// The sweep purges an import (with its team) that is still `importing` or
// `failed` after fixtures/team-import.json `abandonedAfterHours`.
export const teamImports = pgTable(
  `imports`,
  {
    id: uuidPk(),
    teamId: uuid(`team_id`)
      .notNull()
      .references(() => teams.id, { onDelete: `cascade` }),
    createdByUserId: text(`created_by_user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    status: varchar({ length: 16 }).notNull().default(`importing`),
    manifest: jsonb().notNull(),
    counts: jsonb().notNull().default({}),
    error: text(),
    committedAt: timestamp(`committed_at`, { withTimezone: true }),
    ...timestamps,
  },
  (table) => [
    index(`idx_imports_team`).on(table.teamId),
    index(`idx_imports_live`)
      .on(table.status, table.createdAt)
      .where(sql`status in ('importing', 'failed')`),
  ]
)

// #EXP-1713: the staged rows of an import, exactly as the client sent them
// (`imports.chunk`): (import, seq, ordinal) is the key, so a repeated seq
// changes nothing. Read back in that order by the commit and deleted with
// the import row (or by the commit once applied).
export const importRows = pgTable(
  `import_rows`,
  {
    importId: uuid(`import_id`)
      .notNull()
      .references(() => teamImports.id, { onDelete: `cascade` }),
    seq: integer().notNull(),
    ordinal: integer().notNull(),
    tableName: varchar(`table_name`, { length: 32 }).notNull(),
    localId: text(`local_id`).notNull(),
    row: jsonb().notNull(),
  },
  (table) => [
    primaryKey({ columns: [table.importId, table.seq, table.ordinal] }),
    index(`idx_import_rows_table`).on(table.importId, table.tableName),
  ]
)

// #EXP-1713: a local id the commit had to replace (a primary key that
// already existed on the server), per table. Ids are otherwise kept, so this
// holds only the collisions; a client reconciling its local file after a
// share reads it through `imports.commit`'s answer.
export const importIdMap = pgTable(
  `import_id_map`,
  {
    importId: uuid(`import_id`)
      .notNull()
      .references(() => teamImports.id, { onDelete: `cascade` }),
    tableName: varchar(`table_name`, { length: 32 }).notNull(),
    localId: text(`local_id`).notNull(),
    serverId: text(`server_id`).notNull(),
  },
  (table) => [primaryKey({ columns: [table.importId, table.tableName, table.localId] })]
)

// ---------------------------------------------------------------------------
// Zod schemas
// ---------------------------------------------------------------------------

export * from "./rows"
import type { selectSyncedCloudDeviceSchema } from "./rows"

export const createTeamSchema = createInsertSchema(teams).omit({
  id: true,
  createdAt: true,
  updatedAt: true,
})

export const createBoardSchema = createInsertSchema(boards).omit({
  id: true,
  createdAt: true,
  updatedAt: true,
})

export const createIssueSchema = createInsertSchema(issues).omit({
  id: true,
  number: true,
  identifier: true,
  // Server-derived (populate_issue_board_context) — never client input.
  teamId: true,
  boardDeletedAt: true,
  boardArchivedAt: true,
  createdAt: true,
  updatedAt: true,
})

export const createLabelSchema = createInsertSchema(labels).omit({
  id: true,
  createdAt: true,
  updatedAt: true,
})

export const createCommentSchema = createInsertSchema(comments).omit({
  id: true,
  createdAt: true,
  updatedAt: true,
})

export type SyncedRepository = Omit<
  InferSelectModel<typeof repositories>,
  `providerConfig` | `remoteUrl` | `ciConfig` | `prSequence` | `archivedAt`
>

// NEW-3
export const selectConversationSchema = createSelectSchema(conversations, {
  kind: conversationKindSchema,
})

export const selectSyncedConversationSchema = selectConversationSchema.omit({
  shared: true,
  ownerId: true,
})

export const selectMcpServerSchema = createSelectSchema(mcpServers, {
  transport: mcpTransportSchema,
  auth: mcpAuthSchema,
  headerNames: z.array(z.string()),
  args: z.array(z.string()),
  envNames: z.array(z.string()),
  scopes: z.array(z.string()),
})

export const selectWidgetConfigSchema = createSelectSchema(widgetConfigs, {
  allowedDomains: z.array(z.string()),
  formConfig: z.record(z.string(), z.unknown()).nullable(),
})

export const selectWidgetSubmissionSchema = createSelectSchema(
  widgetSubmissions,
  {
    customData: z.record(z.string(), z.unknown()).nullable(),
  }
)

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

export type Team = InferSelectModel<typeof teams>
export type TeamMember = InferSelectModel<typeof teamMembers>
export type TeamInvite = InferSelectModel<typeof teamInvites>
export type Board = InferSelectModel<typeof boards>
export type Issue = InferSelectModel<typeof issues>
export type Label = InferSelectModel<typeof labels>
export type IssueStatusRow = InferSelectModel<typeof issueStatuses>
export type IssueLabel = InferSelectModel<typeof issueLabels>
export type IssueRelation = InferSelectModel<typeof issueRelations>
export type Comment = InferSelectModel<typeof comments>
export type Attachment = InferSelectModel<typeof attachments>

export type User = InferSelectModel<typeof users>
export type Notification = InferSelectModel<typeof notifications>
export type SessionRead = InferSelectModel<typeof sessionReads>
export type IssueDraft = InferSelectModel<typeof issueDrafts>
export type ComposerDraft = InferSelectModel<typeof composerDrafts>
export type SidebarLayoutRow = InferSelectModel<typeof sidebarLayout>
export type IssueSubscriber = InferSelectModel<typeof issueSubscribers>
export type IssueEvent = InferSelectModel<typeof issueEvents>
export type Session = InferSelectModel<typeof sessions>
export type SessionWatch = InferSelectModel<typeof sessionWatches>
export type SessionIssue = InferSelectModel<typeof sessionIssues>
export type Message = InferSelectModel<typeof messages>
// NEW-3
export type Conversation = InferSelectModel<typeof conversations>
export type PullRequest = InferSelectModel<typeof pullRequests>
export type PullRequestIssue = InferSelectModel<typeof pullRequestIssues>
export type PullRequestCheck = InferSelectModel<typeof pullRequestChecks>
export type CiRun = InferSelectModel<typeof ciRuns>
export type MergeTrain = InferSelectModel<typeof mergeTrains>
export type MergeTrainEvent = InferSelectModel<typeof mergeTrainEvents>
export type CiJob = InferSelectModel<typeof ciJobs>
export type Repository = InferSelectModel<typeof repositories>
export type McpServer = InferSelectModel<typeof mcpServers>
export type McpDeviceCall = InferSelectModel<typeof mcpDeviceCalls>
export type McpEventSubscription = InferSelectModel<typeof mcpEventSubscriptions>
export type McpCredential = InferSelectModel<typeof mcpCredentials>
export type McpOauthClient = InferSelectModel<typeof mcpOauthClients>
export type McpOauthFlow = InferSelectModel<typeof mcpOauthFlows>
export type DeviceAgentProfile = z.infer<typeof deviceAgentProfileSchema>
export type Agent = InferSelectModel<typeof agents>
export type SyncedAgent = Omit<Agent, `instructions` | `triggerState` | `lastRunAt` | `runCount`>
export type Event = InferSelectModel<typeof events>
export type EventWebhookSubscription = InferSelectModel<typeof eventWebhookSubscriptions>
export type EventWebhookDelivery = InferSelectModel<typeof eventWebhookDeliveries>
export type Prompt = InferSelectModel<typeof prompts>
export type Skill = InferSelectModel<typeof skills>
export type AgentMemory = InferSelectModel<typeof agentMemories>
export type DesignSystem = InferSelectModel<typeof designSystems>
export type DesignSystemVersion = InferSelectModel<typeof designSystemVersions>
export type DesignSystemDefault = InferSelectModel<typeof designSystemDefaults>
export type SyncedPrompt = Omit<Prompt, `body` | `lastRunAt` | `runCount`>
export type SyncedSkill = Omit<Skill, `body`>
// VAPP-110
export type App = InferSelectModel<typeof apps>
export type AppVersion = InferSelectModel<typeof appVersions>
export type SyncedAppVersion = Omit<AppVersion, `package`>
export type AppRecord = InferSelectModel<typeof appRecords>
export type SyncedAppRecord = Omit<AppRecord, `appDeletedAt`>
export type AppRecordEvent = InferSelectModel<typeof appRecordEvents>
export type UserNotificationPrefs = InferSelectModel<
  typeof userNotificationPrefs
>
export type EmailDelivery = InferSelectModel<typeof emailDeliveries>
export type ConversionEvent = InferSelectModel<typeof conversionEvents>
export type SteerConnectionEventRow = InferSelectModel<
  typeof steerConnectionEvents
>
export type UserClientPlatformRow = InferSelectModel<typeof userClientPlatforms>
export type WidgetConfig = InferSelectModel<typeof widgetConfigs>
export type WidgetSubmission = InferSelectModel<typeof widgetSubmissions>
export type McpSignIn = InferSelectModel<typeof mcpSignIns>
export type Device = InferSelectModel<typeof devices>
export type Install = InferSelectModel<typeof installs>
export type DeviceWorktree = InferSelectModel<typeof deviceWorktrees>
export type SyncedDeviceWorktree = Omit<
  DeviceWorktree,
  `userId` | `sharedTeamIds`
>
export type VoiceCallRecord = InferSelectModel<typeof voiceCalls>
export type DeviceCommand = InferSelectModel<typeof deviceCommands>
export type DeviceTransfer = InferSelectModel<typeof deviceTransfers>
// #EXP-2363
export type CloudHost = InferSelectModel<typeof cloudHosts>
export type CloudImage = InferSelectModel<typeof cloudImages>
export type CloudEntitlement = InferSelectModel<typeof cloudEntitlements>
export type CloudDevice = InferSelectModel<typeof cloudDevices>
export type SyncedCloudDevice = z.infer<typeof selectSyncedCloudDeviceSchema>
export type CloudDeviceEvent = InferSelectModel<typeof cloudDeviceEvents>
export type CloudHostCommand = InferSelectModel<typeof cloudHostCommands>
