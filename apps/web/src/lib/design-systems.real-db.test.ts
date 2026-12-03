// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { designSystemVersions, devices, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { ensureTestRepository } from "@/test/factories"
import { FULL_ACCESS } from "@/lib/emcp/scope"
import type { McpUser } from "@/lib/emcp/server"

// #EXP-2328 (fixtures/design-systems.json) against the REAL migrated
// Postgres: the router's lifecycle (one draft, immutable versions,
// optimistic revisions), member rights (no owner-only rule), the defaults'
// precedence, the session pickup pin the brief carries, and the MCP noun.

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'design_systems') AS ok
`)
if (!ready.ok) console.info(`[design-systems.real-db] skipped: ${ready.reason}`)

const { designSystemsRouter } = await import(`@/lib/trpc/design-systems`)
const { sessionDesignSystem } = await import(`@/lib/design-systems`)
const { composeSessionBrief } = await import(`@/lib/sessions/brief`)
const { registerNounTools } = await import(`@/lib/emcp/nouns`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `ds-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@ds.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

async function team(owner: string, member?: string): Promise<string> {
  const [row] = await db.insert(teams).values({ name: `DS`, slug: `ds-${id8()}` }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values([
    { teamId: row!.id, userId: owner, role: `owner` },
    ...(member ? [{ teamId: row!.id, userId: member, role: `member` as const }] : []),
  ])
  return row!.id
}

const caller = (userId: string) =>
  designSystemsRouter.createCaller({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) } as never)

const brand = { format: 1, theme: { extends: `neutral`, modes: { light: { color: { primary: `#ea580c` } } } }, guidance: `Prefer Rows.` }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`design systems (real db, #EXP-2328)`, () => {
  it(`a MEMBER creates, edits, publishes and sets the default; versions are immutable`, async () => {
    const owner = await user()
    const member = await user()
    const teamId = await team(owner, member)
    const trpc = caller(member)

    const { designSystem } = await trpc.create({ teamId, name: `Brand`, document: brand })
    expect(designSystem).toMatchObject({ revision: 1, publishedVersion: 0 })

    const edited = await trpc.update({ id: designSystem.id, expectedRevision: 1, patch: { density: `compact` } })
    expect(edited.designSystem.revision).toBe(2)
    expect(edited.designSystem.draft).toMatchObject({ density: `compact`, guidance: `Prefer Rows.` })

    // A stale revision conflicts and writes nothing.
    await expect(trpc.update({ id: designSystem.id, expectedRevision: 1, patch: { guidance: `x` } })).rejects.toMatchObject({ code: `CONFLICT` })
    // An invalid draft is refused (eUI's theme check included).
    await expect(
      trpc.update({ id: designSystem.id, expectedRevision: 2, patch: { theme: { modes: { light: { color: { primary: `orange` } } } } } })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    await expect(
      trpc.update({ id: designSystem.id, expectedRevision: 2, patch: { theme: { tokens: { radius: { md: `big` } } } } })
    ).rejects.toThrow(/theme at theme\.tokens/)

    const published = await trpc.publish({ id: designSystem.id, expectedRevision: 2, note: `first` })
    expect(published.version.number).toBe(1)
    expect(published.designSystem).toMatchObject({ draft: null, revision: 3, publishedVersion: 1 })
    await expect(trpc.publish({ id: designSystem.id, expectedRevision: 3 })).rejects.toThrow(/no draft/)

    // Immutable: the trigger refuses an UPDATE.
    const refused = await db
      .update(designSystemVersions)
      .set({ note: `changed` })
      .where(eq(designSystemVersions.designSystemId, designSystem.id))
      .then(() => null, (e: unknown) => e as { message: string; cause?: { message?: string } })
    expect(`${refused?.message} ${refused?.cause?.message}`).toMatch(/immutable/)

    const read = await trpc.get({ id: designSystem.id, version: 1 })
    expect(read.document).toMatchObject({ density: `compact` })
    expect(read.theme).toMatchObject({ extends: `neutral`, id: `ds-${designSystem.id.slice(0, 8)}-v1`, name: `Brand` })

    await trpc.setDefault({ teamId, scope: `team`, designSystemId: designSystem.id })
    const list = await trpc.list({ teamId })
    expect(list.teamDefault).toBe(designSystem.id)
    expect(list.designSystems).toHaveLength(1)
  })

  it(`an outsider is refused`, async () => {
    const owner = await user()
    const outsider = await user()
    const teamId = await team(owner)
    await expect(caller(outsider).create({ teamId, name: `Nope` })).rejects.toBeTruthy()
    const { designSystem } = await caller(owner).create({ teamId, name: `Mine` })
    await expect(caller(outsider).get({ id: designSystem.id })).rejects.toBeTruthy()
  })

  it(`pickup: repository pin → team default → none, pinned once per session, children inherit`, async () => {
    const owner = await user()
    const teamId = await team(owner)
    const trpc = caller(owner)
    const repoA = await ensureTestRepository(teamId)
    const repoB = await ensureTestRepository(teamId)
    const { designSystem: a } = await trpc.create({ teamId, name: `A`, document: brand })
    await trpc.publish({ id: a.id, expectedRevision: 1 })
    const { designSystem: b } = await trpc.create({ teamId, name: `B` })
    await trpc.publish({ id: b.id, expectedRevision: 1 })
    await trpc.setDefault({ teamId, scope: `team`, designSystemId: a.id })
    await trpc.setDefault({ teamId, scope: `repository`, repositoryId: repoA, state: `pinned`, designSystemId: b.id, version: 1 })
    await trpc.setDefault({ teamId, scope: `repository`, repositoryId: repoB, state: `none` })
    await expect(
      trpc.setDefault({ teamId, scope: `repository`, repositoryId: repoA, state: `pinned`, designSystemId: b.id, version: 2 })
    ).rejects.toThrow(/No such published version/)

    const session = async (repositoryId: string | null, parentId?: string) => {
      const id = crypto.randomUUID()
      await db.insert(sessions).values({
        id,
        rootId: parentId ?? id,
        parentId: parentId ?? null,
        depth: parentId ? 1 : 0,
        teamId,
        userId: owner,
        deviceId: `ds-dev`,
        status: `idle`,
        repositoryId,
      } as never)
      return id
    }

    const pinned = await session(repoA)
    expect(await sessionDesignSystem(pinned)).toMatchObject({ id: b.id, version: 1, source: `repository` })
    expect(await sessionDesignSystem(await session(repoB))).toBeNull()

    const teamOnly = await session(null)
    expect(await sessionDesignSystem(teamOnly)).toMatchObject({ id: a.id, version: 1, source: `team` })
    // A later publish never moves a pinned session; a new one sees it.
    await trpc.update({ id: a.id, expectedRevision: 2, patch: { guidance: `v2` } })
    await trpc.publish({ id: a.id, expectedRevision: 3 })
    expect(await sessionDesignSystem(teamOnly)).toMatchObject({ version: 1 })
    expect(await sessionDesignSystem(await session(null))).toMatchObject({ version: 2 })
    // A child takes its parent's pin.
    expect(await sessionDesignSystem(await session(null, teamOnly))).toMatchObject({ id: a.id, version: 1 })

    // The brief: the section rides the team prompt layer.
    const brief = await composeSessionBrief(teamOnly)
    expect(brief.designSystem).toMatchObject({ id: a.id, version: 1 })
    expect(brief.teamPrompt).toContain(`## Design system`)
    expect(brief.teamPrompt).toContain(`**A** v1`)
    const [row] = await db.select({ pinnedAt: sessions.designSystemPinnedAt }).from(sessions).where(eq(sessions.id, teamOnly))
    expect(row!.pinnedAt).not.toBeNull()
  })

  it(`MCP: create, update with a stale revision, render_draft with diagnostics`, async () => {
    const owner = await user()
    const teamId = await team(owner)
    const handlers = new Map<string, (args: Record<string, unknown>, extra: unknown) => Promise<{ isError?: boolean; content: { text?: string }[] }>>()
    registerNounTools(
      { registerTool: (name: string, _def: unknown, handler: never) => void handlers.set(name, handler) } as never,
      { id: owner, email: `${owner}@ds.test`, name: `Tester` } as unknown as McpUser,
      new Request(`https://x.test/api/mcp`),
      FULL_ACCESS
    )
    const call = (tool: string, args: Record<string, unknown>) => handlers.get(tool)!(args, {})
    const created = await call(`exponential_design_systems_write`, { op: `create`, teamId, name: `MCP`, document: brand })
    expect(created.isError, created.content[0]?.text).toBeFalsy()
    const { id } = JSON.parse(created.content[0]!.text!) as { id: string }
    const stale = await call(`exponential_design_systems_write`, { op: `update`, id, expectedRevision: 9, patch: { guidance: `x` } })
    expect(stale.isError).toBe(true)
    expect(stale.content[0]!.text).toContain(`current revision 1`)
    const rendered = await call(`exponential_design_systems`, {
      op: `render_draft`,
      id,
      mode: `dark`,
      surface: { root: { id: `s`, component: `Stack`, children: [{ id: `t`, component: `Text`, props: { text: `Hi` } }, { id: `h`, component: `Hologram` }] } },
    })
    expect(rendered.isError, rendered.content[0]?.text).toBeFalsy()
    const preview = JSON.parse(rendered.content[0]!.text!) as { mode: string; theme: { extends: string }; diagnostics: { code: string }[]; designSystem: { version: string } }
    expect(preview).toMatchObject({ mode: `dark`, theme: { extends: `neutral` }, designSystem: { version: `draft` } })
    expect(preview.diagnostics.map((d) => d.code)).toContain(`unknownComponent`)
    // #EXP-2330: the draft as CSS: the override and every token neutral supplies
    const exported = await call(`exponential_design_systems`, { op: `export`, id, target: `css` })
    expect(exported.isError, exported.content[0]?.text).toBeFalsy()
    const css = JSON.parse(exported.content[0]!.text!) as { designSystem: { version: string }; files: { path: string; content: string }[]; losses: { code: string }[] }
    expect(css.designSystem.version).toBe(`draft`)
    expect(css.files.map((f) => f.path)).toEqual([`tokens.css`, `DESIGN.md`])
    expect(css.files[0]!.content).toContain(`--color-primary: #ea580c;`)
    expect(css.files[0]!.content).toContain(`--radius-md: 8px;`)
    expect(css.files[1]!.content).toContain(`Prefer Rows.`)
    const unknown = await call(`exponential_design_systems`, { op: `export`, id, target: `sketch` })
    expect(unknown.isError).toBe(true)
  })

  it(`#EXP-2329: New without a name, imports with warnings, the editor chat's brief, delete`, async () => {
    const owner = await user()
    const member = await user()
    const teamId = await team(owner, member)
    const trpc = caller(member)

    // New = the server names it, de-duplicated.
    const first = await trpc.create({ teamId })
    const second = await trpc.create({ teamId })
    expect(first.designSystem.name).toBe(`Untitled design system`)
    expect(second.designSystem.name).toBe(`Untitled design system 2`)

    // A CSS import: a valid draft whose one source lists the unmapped variable.
    const css = await trpc.import({ teamId, kind: `css`, content: `:root { --primary: #2563eb; --sidebar: #fff }` })
    expect(css.warnings).toBe(1)
    expect(css.designSystem.draft).toMatchObject({
      theme: { modes: { light: { color: { primary: `#2563eb` } } } },
      sources: [{ kind: `css`, ref: `theme.css`, linked: false, warnings: [{ path: `--sidebar` }] }],
    })
    await expect(trpc.import({ teamId, kind: `package`, content: `{nope` })).rejects.toMatchObject({ code: `BAD_REQUEST` })
    const shot = await trpc.import({ teamId, kind: `screenshot`, fileName: `home.png` })
    expect(shot.designSystem.draft).toMatchObject({ sources: [{ kind: `screenshot`, ref: `home.png`, warnings: [{ path: `theme` }] }] })

    // The viewer's editor chat: none yet, then the root naming it carries the brief section.
    expect(await trpc.editorSession({ id: css.designSystem.id })).toEqual({ sessionId: null })
    const sessionId = crypto.randomUUID()
    const deviceId = `dev-${sessionId.slice(0, 8)}`
    await db.insert(devices).values({ userId: member, deviceId, label: `mac`, kind: `desktop` })
    await db.insert(sessions).values({ id: sessionId, teamId, rootId: sessionId, depth: 0, userId: member, deviceId, status: `idle`, designSystemId: css.designSystem.id })
    expect(await trpc.editorSession({ id: css.designSystem.id })).toEqual({ sessionId })
    expect(await caller(owner).editorSession({ id: css.designSystem.id })).toEqual({ sessionId: null })
    const brief = await composeSessionBrief(sessionId)
    expect(brief.teamPrompt).toContain(`## Design system editor`)
    expect(brief.teamPrompt).toContain(css.designSystem.id)

    // Delete (any member): gone, its chat stays a plain chat.
    await trpc.delete({ id: css.designSystem.id })
    await expect(trpc.get({ id: css.designSystem.id })).rejects.toMatchObject({ code: `NOT_FOUND` })
    const [chat] = await db.select({ designSystemId: sessions.designSystemId }).from(sessions).where(eq(sessions.id, sessionId))
    expect(chat!.designSystemId).toBeNull()
  })
})
