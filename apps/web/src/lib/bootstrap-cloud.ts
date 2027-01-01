import { and, eq, isNull, sql } from "drizzle-orm"
import { agentGroupChatsOn } from "@/lib/agents/group-chat-switch"
import { db } from "@/db/connection"
import { users } from "@/db/auth-schema"
import { makeKeysDeferrable } from "@/db/foreign-keys"
import { emailEnabled } from "@/lib/email-enabled"
import { GRANTABLE_ACTIONS } from "@/lib/app-grants"
import { apps } from "@/db/schema"
import { migrateA2ui10Once } from "@/lib/apps/a2ui10-migrate"
import { migrateExpress7Once } from "@/lib/apps/express-migrate"
import { reconcileBuiltinSkills } from "@/lib/skills/builtin"
// Vite's ?raw suffix inlines file contents as a string at build time. We
// do this so the server bundle ships the SQL alongside the JS, no fs reads
// required at runtime (which Vite also can't tree-shake for browser builds).
import triggersSql from "@/db/out/custom/0001_triggers.sql?raw"
// #NEW-134: optional (pgvector); a no-op on a Postgres without the extension.
import issueEmbeddingsSql from "@/db/out/custom/0002_issue_embeddings.sql?raw"

function parseAdminEmails(): string[] {
  const raw = process.env.INITIAL_ADMIN_EMAILS
  if (!raw) return []
  return raw
    .split(`,`)
    .map((email) => email.trim().toLowerCase())
    .filter(Boolean)
}

async function promoteInitialAdmins() {
  const emails = parseAdminEmails()
  if (emails.length === 0) return

  await db
    .update(users)
    .set({ isAdmin: true, updatedAt: new Date() })
    .where(
      and(
        sql`lower(${users.email}) IN (${sql.join(
          emails.map((email) => sql`${email}`),
          sql`, `
        )})`,
        // With open sign-up anyone can create a row for an admin email, so
        // promotion must wait for proven mailbox ownership. Skip the gate when
        // email flows are off (no way to ever verify on such instances).
        emailEnabled ? eq(users.emailVerified, true) : undefined,
        // EXP-1126: an account that CHANGED its email never qualifies, however
        // well it proved the new mailbox — the list names the address a person
        // registered with, and a changed one must never grant admin.
        isNull(users.emailChangedAt)
      )
    )
}

// Drizzle migrations don't run our hand-written triggers + partial unique
// index. Apply them on every boot — every statement is idempotent
// (CREATE OR REPLACE / CREATE … IF NOT EXISTS), so "already exists" is not a
// possible failure here: any error is a real one (connection blip, pool
// exhaustion, missing TRIGGER privilege) and must propagate. Several triggers
// exist ONLY via this path — swallowing a failure would leave the instance
// running trigger-less until the next restart (REV-18).
async function applyCustomSql() {
  for (const [name, content] of [
    [`0001_triggers.sql`, triggersSql],
    [`0002_issue_embeddings.sql`, issueEmbeddingsSql],
  ] as const) {
    if (!content) continue
    try {
      await db.execute(sql.raw(content))
    } catch (err) {
      throw new Error(`applying ${name} failed`, { cause: err })
    }
  }
}

// Opt-IN cloud marker (EXP-364; replaced the opt-out SELF_HOSTED flag): only
// app.exponential.at / next.exponential.at set CLOUD_INSTANCE=true. Every
// other deployment — including a hand-rolled one that sets nothing — runs in
// self-hosted mode: billing off, plan limits unlocked, no dogfood widget.
export function isCloudInstance(): boolean {
  return (process.env.CLOUD_INSTANCE ?? ``).toLowerCase() === `true`
}

/** FEED-159: drops every stored app grant that is not grantable any more
 *  (lib/app-grants.ts), on every app at once. Idempotent; touches only the
 *  rows that carry one, order of the kept names preserved. */
export async function stripUngrantableGrants(client: Pick<typeof db, `update`> = db): Promise<void> {
  const keep = sql`${sql.param([...GRANTABLE_ACTIONS])}::text[]`
  // VAPP-289: a dotted name waits for the A2UI 1.0 migration, which an operator
  // of the cloud runs after this boot (it grants nothing meanwhile).
  const kept = (name: string) => sql.raw(`(${name} LIKE 'exponential.%')`)
  await client
    .update(apps)
    .set({
      grantedTools: sql`COALESCE((SELECT jsonb_agg(t.name ORDER BY t.ord) FROM jsonb_array_elements_text(${apps.grantedTools}) WITH ORDINALITY AS t(name, ord) WHERE t.name = ANY(${keep}) OR ${kept(`t.name`)}), '[]'::jsonb)`,
      updatedAt: new Date(),
    })
    .where(
      sql`EXISTS (SELECT 1 FROM jsonb_array_elements_text(${apps.grantedTools}) AS g(name) WHERE g.name <> ALL(${keep}) AND NOT ${kept(`g.name`)})`
    )
}

let bootstrapPromise: Promise<void> | null = null
let firstAttempt: Promise<void> | null = null

// One attempt of the boot-time work, throwing on failure. Exported for tests;
// bootstrapCloud() below is the only production caller.
export async function runBootstrapPass(): Promise<void> {
  await applyCustomSql()
  // VAPP-289 (round 9 §14.1): a self-hosted instance migrates itself, once. On
  // the cloud an operator runs scripts/a2ui10-migrate.ts, nothing at boot.
  if (!isCloudInstance()) await migrateA2ui10Once(db)
  // #VAPP-324: the format 7 flag day, the same way (the cloud: scripts/express-flag-day.ts).
  if (!isCloudInstance()) await migrateExpress7Once(db)
  await promoteInitialAdmins()
  // FEED-159: a deploy that made an action owner-only or destructive strips
  // the grants apps still store for it.
  await stripUngrantableGrants()
  // #VAPP-213: every team holds the built-in skills shipped with this build.
  await reconcileBuiltinSkills()
  // #EXP-1829: package automations move onto their app agents' triggers.
  await import(`@/lib/apps/automations-migrate`).then((m) => m.migrateAppAutomations())
  // #FEED-364: an app made before #EXP-1829 gets its agent.
  await import(`@/lib/apps/app-agent`).then((m) => m.backfillAppAgents())
  // #EXP-1990: team agents' private conversations end, only once the group
  // chats' switch is on (idempotent).
  if (agentGroupChatsOn()) await import(`@/lib/agents/group-chat`).then((m) => m.runGroupChatMove())
}

const RETRY_BASE_DELAY_MS = 5 * 1000
const RETRY_MAX_DELAY_MS = 5 * 60 * 1000

const retryDelayMs = (attempt: number) => Math.min(RETRY_BASE_DELAY_MS * 2 ** (attempt - 1), RETRY_MAX_DELAY_MS)

/** On its own after the pass: a busy table may keep it waiting, and neither
 *  the pass nor a server about to listen waits with it. Never rejects. */
async function settleForeignKeys(): Promise<void> {
  for (let attempt = 1; ; attempt++) {
    try {
      const changed = await makeKeysDeferrable(db)
      if (changed > 0) console.log(`[bootstrap-cloud] ${changed} foreign keys made deferrable`)
      return
    } catch (err) {
      const delayMs = retryDelayMs(attempt)
      console.error(`[bootstrap-cloud] foreign keys, attempt ${attempt} (retrying in ${Math.round(delayMs / 1000)}s):`, err)
      await new Promise((resolve) => setTimeout(resolve, delayMs))
    }
  }
}

// Boot-time bootstrap. EXP-364 removed the dogfood machinery entirely (the
// feedback team, its comp forcing, and the widget-config seeding are
// ordinary hand-managed rows on the cloud now — nothing recreates or heals
// them); what remains is instance-agnostic.
//
// The sole caller (server-bun.ts) invokes this exactly once, fire-and-forget,
// so a failed pass would never be re-applied until the next process restart.
// Every pass is idempotent, so instead of surfacing failure we retry with
// capped backoff until the pass applies cleanly — the returned promise
// resolves only on success and never rejects (REV-18). A permanently broken
// setup (e.g. a DB role without TRIGGER privilege) keeps logging at error
// level every few minutes instead of degrading silently.
export function bootstrapCloud(): Promise<void> {
  if (bootstrapPromise) return bootstrapPromise
  let attempted = () => {}
  firstAttempt = new Promise((resolve) => (attempted = resolve))
  bootstrapPromise = (async () => {
    for (let attempt = 1; ; attempt++) {
      try {
        await runBootstrapPass()
        attempted()
        void settleForeignKeys()
        return
      } catch (err) {
        attempted()
        const delayMs = retryDelayMs(attempt)
        console.error(
          `[bootstrap-cloud] attempt ${attempt} failed (retrying in ${Math.round(delayMs / 1000)}s):`,
          err
        )
        await new Promise((resolve) => setTimeout(resolve, delayMs))
      }
    }
  })()
  return bootstrapPromise
}

/** VAPP-289: what a self-hosted server waits for before it listens: the first
 *  pass, so it serves migrated data. A failed pass does not hold the server
 *  back (it keeps retrying). The cloud never waits. */
export async function bootstrapBeforeListen(): Promise<void> {
  void bootstrapCloud()
  if (!isCloudInstance()) await firstAttempt
}

// Promote a single user if their email matches the admin list. Used by Better
// Auth's user.create.after hook (so first-sign-in promotion doesn't need to
// wait for a server restart) and again from afterEmailVerification.
//
// When email flows are enabled, promotion requires a verified email: sign-up
// is open on the cloud and does not prove mailbox ownership, so an attacker
// could otherwise register an INITIAL_ADMIN_EMAILS address before its real
// owner and walk away with a global-admin session.
//
// EXP-1126: the OTP change-email flow ALSO lands in afterEmailVerification
// with the new address verified. A changed email never promotes (the
// `email_changed_at` stamp, written by the user.update hook), so the update
// below carries the same predicate the boot pass uses; an already-admin
// account keeps its flag either way (promotion only ever adds it).
export async function maybePromoteNewUser(
  userId: string,
  email: string,
  emailVerified: boolean
) {
  if (emailEnabled && !emailVerified) return
  const emails = parseAdminEmails()
  if (emails.length === 0) return
  if (!emails.includes(email.toLowerCase())) return
  await db
    .update(users)
    .set({ isAdmin: true, updatedAt: new Date() })
    .where(and(eq(users.id, userId), isNull(users.emailChangedAt)))
}
