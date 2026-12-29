// #EXP-1153: the account OpenAI's (and any directory's) reviewers sign in with,
// and its demo team. Run by the release shepherd against the target database:
//
//   DATABASE_URL=… bun scripts/seed-review-demo.ts --email <address> --password-file <path> [--reset | --account-only]
//
// - The account: password sign-in only (no OAuth, no passkey, no 2FA),
//   verified and onboarded, a member of NOTHING but its own demo team, so it
//   reaches no real team. Created once. Its password is generated into
//   --password-file (0600) when that file does not exist yet, else read from
//   it; it is never printed. Once the account exists the file is neither
//   needed nor written (--reset works without it). An account that is there
//   but has no password is refused: nobody could sign in with it.
// - --account-only: that account and no demo team (the ARC app's reviewers,
//   #ARC-44). An account that is in a team already is refused.
// - The demo team "Northwind": boards Website (WEB) and Mobile App (MOB), three
//   placeholder teammates (no accounts, never emailed: placeholders get no
//   notification mail), labels and issues the plugin's review cases name
//   (integrations/chatgpt/plugin.json): WEB-3 with a discussion, WEB-5
//   unassigned, WEB-2 without a pull request, nothing like the issue case 3
//   creates.
// - --reset deletes the demo team (only a team of that slug whose sole member
//   is this account) and builds it again, so WEB-1… start over after a test
//   run. A connection that granted the old team by name must reconnect; one
//   that granted all teams keeps working.
import { randomBytes } from "node:crypto"
import { existsSync, readFileSync, writeFileSync } from "node:fs"
import { and, eq, inArray, isNotNull } from "drizzle-orm"
import { db } from "@/db/connection"
import { accounts, users } from "@/db/auth-schema"
import { teamMembers, teams } from "@/db/schema"
import { auth } from "@/lib/auth"
import { caller } from "@/lib/emcp/tool-groups/shared"
import type { McpUser } from "@/lib/emcp/server"

const TEAM_NAME = `Northwind`
const REVIEWER_NAME = `Riley Reviewer`
const TEAMMATES = [
  { key: `sam`, name: `Sam Lee`, email: `sam.lee@example.com` },
  { key: `alex`, name: `Alex Kim`, email: `alex.kim@example.com` },
  { key: `priya`, name: `Priya Shah`, email: `priya.shah@example.com` },
] as const
type Who = `me` | (typeof TEAMMATES)[number][`key`] | null

const day = (offset: number) => new Date(Date.now() + offset * 86_400_000).toISOString().slice(0, 10)

/** Created in this order, so WEB-1… and MOB-1… are these. */
const ISSUES: {
  board: `WEB` | `MOB`
  title: string
  description?: string
  status: `backlog` | `in_progress` | `in_review` | `done`
  priority: `urgent` | `high` | `medium` | `low` | `none`
  assignee: Who
  labels?: string[]
  due?: number
  comments?: { by: Exclude<Who, null>; body: string }[]
}[] = [
  { board: `WEB`, title: `Hero image loads slowly on mobile`, description: `The homepage hero is a 2.4 MB PNG. On a 4G connection it takes about four seconds to appear.`, status: `backlog`, priority: `medium`, assignee: `alex`, labels: [`Design`] },
  { board: `WEB`, title: `Update the pricing page copy`, description: `Marketing sent new wording for the three plans. Replace the headings and the comparison table text.`, status: `in_progress`, priority: `high`, assignee: `priya` },
  {
    board: `WEB`,
    title: `Checkout fails when the coupon field is empty`,
    description: `Submitting the checkout form with an empty coupon field shows "Something went wrong" and the order is not placed.\n\n1. Add any product to the cart\n2. Open checkout and leave the coupon field empty\n3. Press "Place order"`,
    status: `in_review`,
    priority: `high`,
    assignee: `alex`,
    labels: [`Bug`],
    comments: [
      { by: `sam`, body: `I can reproduce it in Chrome and Safari. With any coupon entered, checkout works.` },
      { by: `alex`, body: `Found it: the form sends an empty string and the API rejects it. The fix sends no coupon at all when the field is empty. It's in review now.` },
      { by: `priya`, body: `Thanks! Can we make sure this goes out before the weekend sale?` },
    ],
  },
  { board: `WEB`, title: `Add a cookie consent banner`, description: `Show a banner on the first visit with "Accept" and "Only necessary". Remember the choice for a year.`, status: `backlog`, priority: `medium`, assignee: null, labels: [`Feature`] },
  { board: `WEB`, title: `Blog archive page returns 404`, description: `/blog/archive returns a 404 since the site moved to the new host.`, status: `backlog`, priority: `low`, assignee: null, labels: [`Bug`] },
  { board: `WEB`, title: `Footer links overlap on small screens`, status: `done`, priority: `low`, assignee: `sam`, labels: [`Bug`, `Design`] },
  { board: `WEB`, title: `Move the contact form to the new API`, description: `The old form endpoint is switched off at the end of the month.`, status: `in_progress`, priority: `medium`, assignee: `me`, due: 4 },
  { board: `WEB`, title: `Write alt texts for the team photos`, status: `backlog`, priority: `none`, assignee: null },
  { board: `MOB`, title: `Push notifications arrive twice on Android`, status: `in_progress`, priority: `high`, assignee: `sam`, labels: [`Bug`] },
  { board: `MOB`, title: `Dark mode for the settings screen`, status: `backlog`, priority: `medium`, assignee: null, labels: [`Feature`, `Design`] },
  { board: `MOB`, title: `App crashes when a shared link is opened offline`, description: `Opening a shared product link without a connection closes the app instead of showing the offline screen.`, status: `backlog`, priority: `urgent`, assignee: `me`, labels: [`Bug`], due: 2 },
]

function arg(name: string): string | undefined {
  const at = process.argv.indexOf(name)
  return at >= 0 ? process.argv[at + 1] : undefined
}

function password(path: string): string {
  if (existsSync(path)) return readFileSync(path, `utf8`).trim()
  const secret = randomBytes(18).toString(`base64url`)
  writeFileSync(path, `${secret}\n`, { mode: 0o600 })
  return secret
}

/** The account and its password, together or not at all. */
export async function ensureReviewer(email: string, file: string | undefined, on: Pick<typeof db, `select` | `transaction`> = db): Promise<McpUser> {
  const [existing] = await on.select().from(users).where(eq(users.email, email)).limit(1)
  if (existing) {
    const [login] = await on
      .select({ id: accounts.id })
      .from(accounts)
      .where(and(eq(accounts.userId, existing.id), eq(accounts.providerId, `credential`), isNotNull(accounts.password)))
      .limit(1)
    if (!login) throw new Error(`${email} exists but has no password, so nobody can sign in with it; delete that account and run this again`)
    return existing as McpUser
  }
  if (!file) throw new Error(`no account ${email} yet; pass --password-file <path> to create it`)
  const secret = password(file)
  if (!secret) throw new Error(`${file} is empty`)
  const hash = await (await auth.$context).password.hash(secret)
  const id = `review-${randomBytes(8).toString(`hex`)}`
  const now = new Date()
  return on.transaction(async (tx) => {
    const [row] = await tx
      .insert(users)
      .values({ id, name: REVIEWER_NAME, email, emailVerified: true, onboardingCompletedAt: now, createdAt: now, updatedAt: now })
      .returning()
    await tx.insert(accounts).values({ id: `${id}-credential`, accountId: id, providerId: `credential`, userId: id, password: hash, createdAt: now, updatedAt: now })
    return row as McpUser
  })
}

/** `--account-only` found an account that is somebody's already. */
export async function refuseTeams(userId: string, on: Pick<typeof db, `select`> = db): Promise<void> {
  const [seat] = await on.select({ id: teamMembers.id }).from(teamMembers).where(eq(teamMembers.userId, userId)).limit(1)
  if (seat) throw new Error(`that account is in a team; --account-only is for one that is in none`)
}

/** The demo team of this account, refusing a team anyone else is in. */
async function demoTeam(reviewer: McpUser): Promise<string | null> {
  const rows = await db
    .select({ id: teams.id })
    .from(teams)
    .innerJoin(teamMembers, eq(teamMembers.teamId, teams.id))
    .where(and(eq(teamMembers.userId, reviewer.id), eq(teams.name, TEAM_NAME)))
  if (rows.length === 0) return null
  if (rows.length > 1) throw new Error(`the account is in ${rows.length} teams named ${TEAM_NAME}; fix by hand`)
  const teamId = rows[0]!.id
  const members = await db.select({ userId: teamMembers.userId }).from(teamMembers).where(eq(teamMembers.teamId, teamId))
  const mates = await db.select({ id: users.id }).from(users).where(and(inArray(users.email, TEAMMATES.map((m) => m.email)), isNotNull(users.placeholderAt)))
  const placeholders = new Set(mates.map((u) => u.id))
  if (members.some((m) => m.userId !== reviewer.id && !placeholders.has(m.userId))) throw new Error(`${TEAM_NAME} has members besides the review account and its placeholders; refusing to touch it`)
  return teamId
}

async function placeholder(teamId: string, mate: (typeof TEAMMATES)[number]): Promise<McpUser> {
  await db
    .insert(users)
    .values({ id: `review-${mate.key}-${randomBytes(4).toString(`hex`)}`, name: mate.name, email: mate.email, emailVerified: false, placeholderAt: new Date() })
    .onConflictDoNothing({ target: users.email })
  const [row] = await db.select().from(users).where(eq(users.email, mate.email)).limit(1)
  if (!row?.placeholderAt) throw new Error(`${mate.email} is a real account; refusing to use it as a placeholder`)
  await db.insert(teamMembers).values({ teamId, userId: row.id, role: `member` }).onConflictDoNothing()
  return row as McpUser
}

async function build(reviewer: McpUser): Promise<void> {
  const request = new Request(process.env.BETTER_AUTH_URL ?? `http://localhost:3000`)
  const me = caller(reviewer, request)
  const { team } = await me.teams.create({ name: TEAM_NAME })
  const mates = Object.fromEntries(await Promise.all(TEAMMATES.map(async (m) => [m.key, await placeholder(team.id, m)] as const)))
  const userOf = (who: Exclude<Who, null>) => (who === `me` ? reviewer : mates[who]!)
  const { board: web } = await me.boards.create({ teamId: team.id, name: `Website`, prefix: `WEB` })
  const { board: mob } = await me.boards.create({ teamId: team.id, name: `Mobile App`, prefix: `MOB` })
  const labelIds: Record<string, string> = {}
  for (const [name, color] of [[`Bug`, `#E5484D`], [`Feature`, `#3E63DD`], [`Design`, `#8E4EC6`]] as const) {
    const created = (await me.labels.create({ teamId: team.id, name, color })) as { label?: { id: string }; id?: string }
    labelIds[name] = created.label?.id ?? created.id!
  }
  for (const spec of ISSUES) {
    const { issue } = (await me.issues.create({
      boardId: spec.board === `WEB` ? web.id : mob.id,
      title: spec.title,
      ...(spec.description ? { description: spec.description } : {}),
      status: spec.status,
      priority: spec.priority,
      assigneeId: spec.assignee ? userOf(spec.assignee).id : null,
      ...(spec.due !== undefined ? { dueDate: day(spec.due) } : {}),
      ...(spec.labels ? { labelIds: spec.labels.map((name) => labelIds[name]!) } : {}),
    })) as { issue: { id: string; identifier: string } }
    for (const comment of spec.comments ?? []) {
      await caller(userOf(comment.by), request).comments.create({ issueId: issue.id, body: comment.body })
    }
    console.log(`${issue.identifier} ${spec.title}`)
  }
}

async function main() {
  const email = arg(`--email`)
  const file = arg(`--password-file`)
  if (!email) throw new Error(`usage: seed-review-demo.ts --email <address> [--password-file <path>] [--reset | --account-only]`)
  const accountOnly = process.argv.includes(`--account-only`)
  if (accountOnly && process.argv.includes(`--reset`)) throw new Error(`--reset is for the demo team; --account-only makes none`)
  const reviewer = await ensureReviewer(email, file)
  if (accountOnly) {
    await refuseTeams(reviewer.id)
    console.log(`ready: ${email} (no demo team)`)
    return
  }
  const existing = await demoTeam(reviewer)
  if (existing && !process.argv.includes(`--reset`)) {
    console.log(`${TEAM_NAME} exists; pass --reset to build it again`)
    return
  }
  if (existing) await db.delete(teams).where(eq(teams.id, existing))
  await build(reviewer)
  console.log(`ready: ${email}`)
}

if (import.meta.main) {
  await main()
  process.exit(0)
}
