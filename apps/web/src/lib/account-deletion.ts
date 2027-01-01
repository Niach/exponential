import { TRPCError } from "@trpc/server"
import {
  and,
  eq,
  inArray,
  isNotNull,
  isNull,
  ne,
  or,
  sql,
} from "drizzle-orm"
import {
  agents,
  attachments,
  comments,
  conversionEvents,
  messages,
  sessions,
  emailBounces,
  emailDeliveries,
  issueDrafts,
  issueEvents,
  issues,
  teams,
  teamInvites,
  teamMembers,
  users,
  verifications,
  widgetSubmissions,
} from "@/db/schema"
import { keysCheckedAtEnd } from "@/db/foreign-keys"
import type { db as Database } from "@/db/connection"
import { lockTeamAgentsInTx } from "@/lib/agents/leaver"
import { recordCloudDeviceDeletionsInTx } from "@/lib/cloud/deletions"
import { closeAskMirrorsOf } from "@/lib/sessions/bus"
import { hostedByCondition } from "@/lib/sessions/host"
import { END_LINES, KILL_REASONS, postEndLinesInTx } from "@/lib/sessions/end-reasons"
import type { Tx } from "@/lib/sessions/tx"
import { followStartersInTx } from "@/lib/sessions/messages"
import { collectTeamStorageKeys } from "@/lib/storage/team-storage-keys"
import { collectAttachmentStorageKeys } from "@/lib/storage/issue-attachments"
import {
  findActiveSubscriptionsForTeams,
  type CancellableSubscription,
} from "@/lib/billing/creem-subscriptions"
import { deletePlaceholdersIfOrphaned, seatInvitedAsMembers } from "@/lib/placeholder-members"
import {
  ANONYMIZED_MENTION_HANDLE,
  replaceMentionTokens,
} from "@/lib/mention-refs"

// Works over the root db or a transaction — structurally typed so the helper
// can run inside the caller's delete transaction (nothing is removed when the
// stranded-owner guard throws).
type DbOrTx = Pick<typeof Database, `select` | `delete` | `update`>

export type MembershipRow = {
  teamId: string
  userId: string
  role: string
  /** Nobody can sign in to it: an invited or imported person who never came. */
  placeholder?: boolean
}

/**
 * Classify the teams a user belongs to for account deletion. Pure over
 * the membership rows so the orphan guard is unit-testable:
 *
 * - `stranded`: the user is the ONLY owner but OTHER members exist. Deleting
 *   the user would orphan the team — the membership cascade leaves the
 *   remaining members with no owner, so invites, billing, and settings all
 *   become unreachable, violating the last-owner invariant that
 *   teamMembers.remove/updateRole enforce. Fail closed on these.
 * - `solo`: the user is the entire membership (their personal team +
 *   solo teams). These are deleted along with the account so no orphaned
 *   data survives — the privacy policy promises deletion of "all associated
 *   data". Placeholders don't make a team shared: nobody could take it over,
 *   and the refusal named "members" its owner never had. Only for its real
 *   sole owner: where a placeholder was invited as an OWNER the team waits
 *   for them, as before.
 */
export function classifyTeamsForUserDeletion(
  memberships: MembershipRow[],
  userId: string
): { stranded: string[]; solo: string[] } {
  const byTeam = new Map<string, MembershipRow[]>()
  for (const row of memberships) {
    const list = byTeam.get(row.teamId) ?? []
    list.push(row)
    byTeam.set(row.teamId, list)
  }

  const stranded: string[] = []
  const solo: string[] = []
  for (const [teamId, rows] of byTeam) {
    const mine = rows.filter((r) => r.userId === userId)
    if (mine.length === 0) continue
    const others = rows.filter((r) => r.userId !== userId)
    if (others.length === 0) {
      solo.push(teamId)
      continue
    }
    const isOwner = mine.some((r) => r.role === `owner`)
    const otherOwnerExists = others.some((r) => r.role === `owner`)
    if (isOwner && !otherOwnerExists) {
      const alone = others.every((r) => r.placeholder) && !mine.some((r) => r.placeholder)
      ;(alone ? solo : stranded).push(teamId)
    }
  }
  return { stranded, solo }
}

/** Everyone in the teams `userId` belongs to. A placeholder with a login or a
 *  session is somebody already, whatever its flag still says (the claim
 *  follows the sign-in, `claimPlaceholder`). */
async function readMemberships(tx: Tx, userId: string): Promise<MembershipRow[]> {
  const myTeamIds = tx
    .select({ id: teamMembers.teamId })
    .from(teamMembers)
    .where(eq(teamMembers.userId, userId))
  return tx
    .select({
      teamId: teamMembers.teamId,
      userId: teamMembers.userId,
      role: teamMembers.role,
      placeholder: sql<boolean>`(users.placeholder_at IS NOT NULL
        AND NOT EXISTS (SELECT 1 FROM accounts a WHERE a.user_id = users.id)
        AND NOT EXISTS (SELECT 1 FROM auth_sessions s WHERE s.user_id = users.id))`,
    })
    .from(teamMembers)
    .innerJoin(users, eq(users.id, teamMembers.userId))
    .where(inArray(teamMembers.teamId, myTeamIds))
}

/** The person's ownerships end one after the other with every other change of
 *  a role or a leave there (`lockTeamMembers`, lib/trpc/team-members.ts), and
 *  their own seat comes before anybody else's, as everywhere. */
async function lockOwnerSeats(tx: Tx, userId: string): Promise<void> {
  await tx.execute(sql`
    SELECT pg_advisory_xact_lock(hashtext('team_members:' || owned.team_id))
    FROM (SELECT team_id FROM team_members WHERE user_id = ${userId} AND role = 'owner' ORDER BY team_id) owned`)
  await tx.execute(sql`SELECT id FROM team_members WHERE user_id = ${userId} AND role = 'owner' ORDER BY id FOR UPDATE`)
}

/** Until the transaction ends nobody can join `teamIds`, take over a
 *  placeholder's seat there or sign in as one. Whoever was faster is read as
 *  a real member afterwards; one statement per lock, so each sees what the
 *  one before it waited for. The seats have their own: taking one over
 *  (`mergePlaceholderIntoUser`) changes only `user_id`, which the team's lock
 *  doesn't stop; today a trigger's lock on `users` happens to. */
async function lockTeamsForDeletion(tx: Tx, teamIds: string[]): Promise<void> {
  const ids = sql.join(teamIds.map((id) => sql`${id}::uuid`), sql`, `)
  await tx.execute(sql`SELECT id FROM teams WHERE id IN (${ids}) ORDER BY id FOR UPDATE`)
  await tx.execute(sql`SELECT id FROM team_members WHERE team_id IN (${ids}) ORDER BY id FOR UPDATE`)
  await tx.execute(sql`
    SELECT id FROM users
    WHERE placeholder_at IS NOT NULL AND id IN (SELECT user_id FROM team_members WHERE team_id IN (${ids}))
    ORDER BY id FOR UPDATE`)
}

/**
 * The shared team-safety step of deleting a user, used by BOTH
 * users.deleteAccount (self-service) and admin.deleteUser. Must run inside
 * the caller's transaction, BEFORE the users-row delete:
 *
 * 1. Fail closed when the user is the sole owner of a team that still
 *    has other members (see classifyTeamsForUserDeletion) — nothing is
 *    deleted when this throws.
 * 2. Delete the GitHub repo grants this user proved (the FK would only null
 *    them out, leaving permanently unreachable rows that keep entitling the
 *    team to browse/connect the departed user's private repos).
 * 3. Delete teams whose entire membership is just this user, or this user
 *    and placeholders (whose `users` rows go too once nothing names them).
 *
 * 4. Anonymize `@<email>` mentions of the departing user in surviving issue
 *    descriptions and comment bodies (REV2-37), and delete the email residue
 *    that carries no user FK — unsuppressed bounce rows, Better Auth
 *    verification rows, and open invites addressed to them (REV2-75).
 *
 * Returns the ids of the teams actually deleted PLUS the active Creem
 * subscriptions bound to them (captured in-tx BEFORE the delete — the
 * team FK goes `set null` on delete, after which the rows are
 * unfindable). Those are the ONLY subscriptions an account deletion may
 * cancel: the teams they fund are being destroyed. Subscriptions this user
 * bought for teams that SURVIVE stay live and stay bound to their team
 * (REV2-55 + lib/billing/billing-handover.ts) — deleting an account never
 * cancels a plan someone else is still using, and never fails on billing.
 *
 * Also returns every S3 storage key the deletes will strand, plus the ids of
 * the cross-account coding sessions step 5 ended (EXP-445) — the caller
 * cancels the subscriptions, reclaims the keys from S3 and fans out the relay
 * kills after commit (all best-effort).
 *
 * 5. End the live coding sessions this account is one half of: the runs it
 *    REQUESTED on a teammate's shared server device (reassigned to the host so
 *    they survive the cascade) and the runs it HOSTS for teammates.
 */
export async function guardAndCleanupTeamsForUserDeletion(
  tx: Tx,
  userId: string,
  who: `self` | `admin`
): Promise<{
  deletedTeamIds: string[]
  doomedTeamSubscriptions: CancellableSubscription[]
  storageKeys: string[]
  endedSessionIds: string[]
  /** #EXP-2335: each ended session's kill reason (the relay fan-out after commit). */
  endedKillReasons: Map<string, string>
}> {
  await lockOwnerSeats(tx, userId)
  let memberships = await readMemberships(tx, userId)
  let { stranded, solo } = classifyTeamsForUserDeletion(memberships, userId)
  // Only the teams about to go are locked (a shared one stays writable), and
  // what is true is read again behind the locks.
  const locked = new Set<string>()
  while (stranded.length === 0 && solo.some((id) => !locked.has(id))) {
    await lockTeamsForDeletion(tx, solo)
    for (const id of solo) locked.add(id)
    memberships = await readMemberships(tx, userId)
    ;({ stranded, solo } = classifyTeamsForUserDeletion(memberships, userId))
  }
  const placeholderIds = [
    ...new Set(memberships.filter((row) => row.placeholder && solo.includes(row.teamId)).map((row) => row.userId)),
  ]

  if (stranded.length > 0) {
    const rows = await tx
      .select({ name: teams.name })
      .from(teams)
      .where(inArray(teams.id, stranded))
    const names = rows.map((w) => `"${w.name}"`).join(`, `)
    const subject = who === `self` ? `You are` : `This user is`
    const tail =
      who === `self`
        ? `before deleting your account`
        : `before deleting this user`
    throw new TRPCError({
      code: `BAD_REQUEST`,
      message: `${subject} the only owner of ${names}, which still ${rows.length === 1 ? `has` : `have`} other members. Transfer ownership or remove those members ${tail}.`,
    })
  }

  // Whom they invited as an owner and who has not joined stays as a member
  // where another owner has; with none, the team is that person's to take over.
  const joinedOwner = (teamId: string) => memberships.some((row) => row.teamId === teamId && row.userId !== userId && row.role === `owner` && !row.placeholder)
  for (const row of memberships) {
    if (row.userId === userId && row.role === `owner` && joinedOwner(row.teamId)) await seatInvitedAsMembers(tx, row.teamId, userId)
  }

  // EXP-445/1291: sessions that span TWO accounts — the requester who
  // started them and the device owner hosting them on a shared device
  // (EXP-432). Both directions are settled here, inside the delete
  // transaction, so the users-row cascade can never race them.
  const endedSessionIds: string[] = []
  const endedKillReasons = new Map<string, string>()
  const now = new Date()

  // Sessions this user STARTED on somebody else's machine (NEW-1: the host
  // is derived from the devices rows: no own row for the device, a
  // teammate's row sharing the team). `user_id` cascades, so the delete
  // would VAPORIZE these rows (a shared chat is team data, and a vanished
  // row is no kill signal for the host's device). Re-attributing them to the
  // host keeps them as host-owned rows, ended when live; the visibility
  // mirrors (`owner_id`) follow, or the messages and issue links would
  // cascade away with the account.
  // The host = the owner of the FIRST devices row (created_at, then id) for
  // the session's machine that shares the session's team
  // (`lib/sessions/host.ts`, FEED-148).
  const hostOfSession = sql`(SELECT d.user_id FROM devices d WHERE d.device_id = ${sessions.deviceId} AND d.user_id <> ${userId} AND ${sessions.teamId} = ANY(d.shared_team_ids) ORDER BY d.created_at, d.id LIMIT 1)`
  const handedOver = and(
    eq(sessions.userId, userId),
    sql`NOT EXISTS (SELECT 1 FROM devices d WHERE d.device_id = ${sessions.deviceId} AND d.user_id = ${userId})`,
    sql`EXISTS ${hostOfSession}`
  )
  const roots = await tx
    .select({
      id: sessions.id,
      teamId: sessions.teamId,
      talk: sql<boolean>`(${sessions.agentId} IS NOT NULL OR ${sessions.appId} IS NOT NULL)`,
      sandboxed: sql<boolean>`EXISTS (SELECT 1 FROM sessions s WHERE s.root_id = ${sessions.id} AND s.sandboxed)`,
    })
    .from(sessions)
    .where(and(handedOver, isNull(sessions.parentId)))
  // Their chat with an agent or an app leaves it first (the host may have one
  // of their own) and ends here; the next message opens a new one.
  const talks = roots.filter((row) => row.talk).map((row) => row.id)
  if (talks.length > 0) {
    for (const teamId of [...new Set(roots.filter((row) => row.talk).map((row) => row.teamId))].sort()) await lockTeamAgentsInTx(tx, teamId)
    await tx.update(agents).set({ groupChatId: null }).where(inArray(agents.groupChatId, talks))
    await tx.update(sessions).set({ agentId: null, appId: null }).where(inArray(sessions.rootId, talks))
  }
  // What ran in the sandbox for them is over: kept to read, never gone on with.
  const over = roots.filter((row) => row.sandboxed).map((row) => row.id)
  const requested = await tx
    .update(sessions)
    .set({ userId: hostOfSession, updatedAt: now })
    .where(handedOver)
    .returning({ id: sessions.id })
  if (requested.length > 0) {
    const ids = requested.map((row) => row.id)
    await followStartersInTx(tx, ids)
    const trees = [...new Set([...talks, ...over])]
    const ended = await tx
      .update(sessions)
      .set({ status: `ended`, endedAt: now, endReason: `stopped`, busy: false, needsInput: false })
      .where(
        and(
          or(inArray(sessions.id, ids), trees.length > 0 ? inArray(sessions.rootId, trees) : undefined),
          ne(sessions.status, `ended`),
          isNull(sessions.agentId)
        )
      )
      .returning({ id: sessions.id })
    if (over.length > 0) await tx.update(sessions).set({ endReason: `handed_over` }).where(inArray(sessions.id, over))
    endedSessionIds.push(...ended.map((row) => row.id))
    // #EXP-2335: each says why it ended (it has no summary of its own).
    await postEndLinesInTx(tx, ended.map((row) => row.id), END_LINES.starterDeleted)
    for (const row of ended) endedKillReasons.set(row.id, KILL_REASONS.starterDeleted)
  }

  // Live sessions this user HOSTS for a teammate (their device, the
  // starter owns no row for it): the device executing them authenticates as
  // the account being deleted, so they are over. FEED-148: hosted = the
  // resolved host (`hostedByCondition`), never a row that merely names the
  // machine (anyone can register a box's id).
  const hosted = await tx
    .update(sessions)
    .set({ status: `ended`, endedAt: now, endReason: `stopped`, busy: false, needsInput: false, updatedAt: now })
    .where(
      and(
        ne(sessions.userId, userId),
        ne(sessions.status, `ended`),
        isNull(sessions.agentId),
        hostedByCondition(userId)
      )
    )
    .returning({ id: sessions.id })
  endedSessionIds.push(...hosted.map((row) => row.id))
  await postEndLinesInTx(tx, hosted.map((row) => row.id), END_LINES.hostDeleted)
  for (const row of hosted) endedKillReasons.set(row.id, KILL_REASONS.hostDeleted)
  await closeAskMirrorsOf(tx, endedSessionIds, now)

  // #EXP-1984: their hidden personal team (no team_members row: their
  // Assistant and its chat) goes with them, its attachments' objects too.
  const personal = await tx
    .select({ id: teams.id })
    .from(teams)
    .where(and(eq(teams.ownerId, userId), eq(teams.kind, `personal`)))
  const soloToDelete = [...new Set([...solo, ...personal.map((row) => row.id)])]

  // The address is needed AFTER the users row is gone (mention scrub + email
  // residue), so capture it while it still exists.
  const [me] = await tx
    .select({ email: users.email })
    .from(users)
    .where(eq(users.id, userId))
    .limit(1)
  const email = me?.email ?? null

  // Collect the S3 objects the deletes below will strand — no DB cascade ever
  // touches storage (deduped; collected BEFORE any delete). Two sources:
  //
  // 1. Every attachment in the solo teams being deleted.
  // 2. EXP-878: the attachments of this user's ISSUE DRAFTS in EVERY team.
  //    `issue_drafts.user_id` cascades on the users-row delete and
  //    `attachments.draft_id` cascades with the draft, so those rows vanish
  //    in surviving teams too; without this arm their objects would sit in
  //    the bucket forever and drop out of the team's usage sum. A draft is
  //    private to its author, so nothing else can embed its files.
  //
  // NOTE (REV2-36): attachments this user UPLOADED into a surviving ISSUE
  // are deliberately NOT reclaimed. `attachments.uploader_id` is ON DELETE
  // SET NULL, so the rows outlive the account — any member may embed an image
  // into a teammate's issue, and issues.creator_id is `set null` too, so
  // reclaiming an uploader's blobs would leave broken `![](/api/attachments/…)`
  // embeds scattered through content the deletion must not touch.
  const teamStorageKeys = await collectTeamStorageKeys(tx, soloToDelete)
  const myDraftIds = tx
    .select({ id: issueDrafts.id })
    .from(issueDrafts)
    .where(eq(issueDrafts.userId, userId))
  // EXP-1291: this user's own sessions cascade away with their messages,
  // and a message's files cascade with it — collected in the same pass.
  const myMessageIds = tx
    .select({ id: messages.id })
    .from(messages)
    .where(eq(messages.ownerId, userId))
  const ownedAttachmentRows = await tx
    .select({
      storageKey: attachments.storageKey,
      posterStorageKey: attachments.posterStorageKey,
    })
    .from(attachments)
    .where(
      or(
        inArray(attachments.draftId, myDraftIds),
        inArray(attachments.messageId, myMessageIds)
      )
    )
  const storageKeys = collectAttachmentStorageKeys([
    ...teamStorageKeys.map((storageKey) => ({ storageKey })),
    ...ownedAttachmentRows,
  ])

  let deletedTeamIds: string[] = []
  let doomedTeamSubscriptions: CancellableSubscription[] = []
  if (soloToDelete.length > 0) {
    // Captured BEFORE the delete: the team FK on creem_subscriptions is
    // `set null`, so after the delete these rows can no longer be found by
    // team. These are the only subscriptions an account deletion cancels —
    // the teams paying for them cease to exist (see the module docs).
    doomedTeamSubscriptions = await findActiveSubscriptionsForTeams(
      soloToDelete,
      tx
    )
    const deleted = await keysCheckedAtEnd(tx, () =>
      tx.delete(teams).where(inArray(teams.id, soloToDelete)).returning({ id: teams.id })
    )
    deletedTeamIds = deleted.map((d) => d.id)
    // Their names and addresses came from this person (EXP-1132).
    await deletePlaceholdersIfOrphaned(tx, placeholderIds)
  }

  await forgetPersonInIssueHistory(tx, userId)
  // A report our own web app sent carries the account's id; the name and the
  // address in it stay, they are how the team answers.
  await tx.update(widgetSubmissions).set({ reporterExternalId: null }).where(eq(widgetSubmissions.reporterExternalId, userId))
  if (email) {
    // Run AFTER the solo-team deletes so the scan only walks surviving rows.
    await anonymizeMentionsOfDeletedUser(tx, email)
    await deleteEmailResidueForUser(tx, userId, email)
  }

  return {
    deletedTeamIds,
    doomedTeamSubscriptions,
    storageKeys,
    endedSessionIds,
    endedKillReasons,
  }
}

/**
 * The LAST step of deleting a person: their `users` row, with what is left of
 * their cloud device recorded for its host in the same transaction (the row's
 * cascade takes `cloud_devices` along, and the host hears nothing of a
 * cascade). Every deletion of a real account goes through here; call
 * `kickCloudScheduler()` once it committed.
 */
export async function deleteUserRowInTx(tx: Tx, userId: string): Promise<void> {
  await recordCloudDeviceDeletionsInTx(tx, userId)
  await keysCheckedAtEnd(tx, () => tx.delete(users).where(eq(users.id, userId)))
}

/** Escape a LIKE/ILIKE pattern operand (emails may legally contain `_`). */
function escapeLikeOperand(value: string): string {
  return value.replace(/[\\%_]/g, (char) => `\\${char}`)
}

/**
 * REV2-37: mentions are stored as the raw `@<email>` literal in
 * `issues.description` / `comments.body`, and nothing used to rewrite them —
 * so a deleted user's address stayed in former co-members' teams forever, and
 * displayed WORSE than before (clients render a name pill only while the
 * email resolves to a live member; once the users row is gone the raw address
 * shows). Rewrite every remaining occurrence to the neutral
 * ANONYMIZED_MENTION_HANDLE.
 *
 * Deliberately NOT team-scoped: the person may have been mentioned in a team
 * they later left, and erasure means erasure. The ILIKE prefilter keeps the
 * write set to the handful of rows that actually contain the address.
 */
async function anonymizeMentionsOfDeletedUser(
  tx: DbOrTx,
  email: string
): Promise<void> {
  const needle = `%@${escapeLikeOperand(email)}%`
  const target = email.toLowerCase()
  const anonymize = (text: string) =>
    replaceMentionTokens(text, (mentioned) =>
      mentioned === target ? ANONYMIZED_MENTION_HANDLE : null
    )

  const issueRows = await tx
    .select({ id: issues.id, description: issues.description })
    .from(issues)
    .where(sql`${issues.description} ILIKE ${needle}`)
  for (const row of issueRows) {
    if (!row.description) continue
    const next = anonymize(row.description)
    if (next === row.description) continue
    await tx
      .update(issues)
      .set({ description: next, updatedAt: new Date() })
      .where(eq(issues.id, row.id))
  }

  const commentRows = await tx
    .select({ id: comments.id, body: comments.body })
    .from(comments)
    .where(sql`${comments.body} ILIKE ${needle}`)
  for (const row of commentRows) {
    const next = anonymize(row.body)
    if (next === row.body) continue
    await tx
      .update(comments)
      .set({ body: next, updatedAt: new Date() })
      .where(eq(comments.id, row.id))
  }
}

/** Stands for a deleted person in an assignment's `from`/`to`. Never null:
 *  that reads as "nobody". Clients name an id they don't know by its last
 *  four characters ("Member 0000"), or "someone". */
export const FORMER_MEMBER_ID = `former-member-0000`

/**
 * The issue history names people in its payload too, where no key reaches:
 * who an issue was assigned to or taken from, and the names a move to another
 * team took along (`people`). The entries stay, without this person's id.
 */
async function forgetPersonInIssueHistory(tx: DbOrTx, userId: string): Promise<void> {
  const side = (key: string) =>
    sql`CASE WHEN ${issueEvents.payload} ->> ${key}::text = ${userId} THEN jsonb_build_object(${key}::text, ${FORMER_MEMBER_ID}::text) ELSE '{}'::jsonb END`
  await tx
    .update(issueEvents)
    .set({ payload: sql`${issueEvents.payload} || ${side(`from`)} || ${side(`to`)}` })
    .where(
      and(
        eq(issueEvents.type, `assignee_changed`),
        sql`(${issueEvents.payload} ->> 'from' = ${userId} OR ${issueEvents.payload} ->> 'to' = ${userId})`
      )
    )
  await tx
    .update(issueEvents)
    .set({ payload: sql`${issueEvents.payload} #- ARRAY['people', ${userId}]::text[]` })
    .where(and(eq(issueEvents.type, `board_moved`), sql`${issueEvents.payload} -> 'people' ? ${userId}`))
}

const ACCOUNT_MAIL_KINDS = [
  `team_invite`,
  `sign_in_code`,
  `email_change_code`,
  `email_changed_notice`,
  `email_verification`,
  `password_reset`,
  `password_changed`,
]

/**
 * REV2-75: the places that keep the address with no user FK to cascade
 * it away.
 *
 * - `email_bounces`: unsuppressed rows are pure PII residue. SUPPRESSED rows
 *   are kept on purpose — a suppression list is a legitimate-interest record
 *   that must outlive the account, or the next signup on the same address
 *   would immediately re-bounce mail at SES and damage the sending domain.
 * - `verifications`: the raw users-row delete bypasses Better Auth's own
 *   cleanup. Matched by identifier (the email-keyed OTP forms) OR by value
 *   (`reset-password:<token>` / `delete-account-<token>` rows store the user
 *   id), which covers every flow this instance can enable.
 * - `team_invites`: invites addressed TO this person. Only `invited_by_id`
 *   cascades, and the `email` column IS in the team-invites shape allowlist,
 *   so an un-accepted invite would keep syncing the address to every member
 *   of that team forever. An accepted invite loses only the address (its link
 *   keeps saying it was used, its maker's count keeps it): the ones sent to
 *   this address, and the ones this person accepted at another one, known from
 *   their `invite_accepted` events (cloud only). One bound to the placeholder
 *   they took over (`placeholder_user_id`) goes with the users row.
 * - `email_deliveries`: account and invitation mails recorded without a user;
 *   rows with one cascade. Mail to a widget reporter stays: it belongs to the
 *   team that got the report.
 */
async function deleteEmailResidueForUser(
  tx: DbOrTx,
  userId: string,
  email: string
): Promise<void> {
  await tx
    .delete(emailBounces)
    .where(
      and(
        sql`lower(${emailBounces.email}) = ${email.toLowerCase()}`,
        isNull(emailBounces.suppressedAt)
      )
    )

  await tx
    .delete(emailDeliveries)
    .where(
      and(
        isNull(emailDeliveries.userId),
        sql`lower(${emailDeliveries.toEmail}) = ${email.toLowerCase()}`,
        inArray(emailDeliveries.kind, ACCOUNT_MAIL_KINDS)
      )
    )

  await tx
    .delete(verifications)
    .where(
      sql`lower(${verifications.identifier}) = ${email.toLowerCase()} OR ${verifications.value} = ${userId}`
    )

  await tx
    .delete(teamInvites)
    .where(
      and(
        sql`lower(${teamInvites.email}) = ${email.toLowerCase()}`,
        isNull(teamInvites.acceptedAt)
      )
    )
  await tx
    .update(teamInvites)
    .set({ email: null })
    .where(
      and(
        isNotNull(teamInvites.email),
        isNotNull(teamInvites.acceptedAt),
        sql`(lower(${teamInvites.email}) = ${email.toLowerCase()} OR ${teamInvites.id}::text IN (
          SELECT ${conversionEvents.properties} ->> 'inviteId' FROM ${conversionEvents}
          WHERE ${conversionEvents.userId} = ${userId} AND ${conversionEvents.name} = 'invite_accepted'))`
      )
    )
}
