// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest"
import { TRPCError } from "@trpc/server"
import { readdirSync, readFileSync } from "node:fs"
import { resolve } from "node:path"
import { convertPackage6 } from "@exponential_app/eui/host/package7"

// #FEED-218: `apps render` resolves a screen as one viewer sees it. The DB
// side (membership, the app row, records under the read policy) is mocked;
// what is real: the SDK host following the bindings, the records evaluator,
// the bound tree and its description.

const members: Record<string, string> = { owner: `owner`, ann: `member`, bob: `member` }
const access: Record<string, string> = { owner: `write`, ann: `write`, bob: `none` }
const rows: Record<string, { id: string; kind: string; data: Record<string, unknown>; createdBy: string; authorId: string; createdAt: string; updatedAt: string }[]> = {
  owner: [
    { id: `r1`, kind: `entry`, data: { label: `Mo`, hours: 8 }, createdBy: `owner`, authorId: `owner`, createdAt: `2026-11-10T08:00:00Z`, updatedAt: `2026-11-10T08:00:00Z` },
    { id: `r2`, kind: `entry`, data: { label: `Di`, hours: 7 }, createdBy: `owner`, authorId: `owner`, createdAt: `2026-11-11T08:00:00Z`, updatedAt: `2026-11-11T08:00:00Z` },
  ],
  ann: [],
}

vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/team-membership`, () => ({
  assertTeamMember: vi.fn(async (userId: string) => {
    if (!members[userId]) throw new TRPCError({ code: `FORBIDDEN`, message: `Not a member` })
    return { role: members[userId] }
  }),
}))
vi.mock(`@/lib/team-user-ref`, () => ({
  resolveTeamUserRef: vi.fn(async (_team: string, ref: string) => (ref === `ann@example.com` ? `ann` : ref)),
}))

const pkg = {
  formatVersion: 6,
  id: `acme.hours`,
  name: `Hours`,
  version: `1.0.0`,
  catalogId: `https://ui.exponential.at/catalogs/exponential-app/v1`,
  sources: [`records:*`, `exp:team`],
  records: { entry: { schema: { type: `object`, properties: { label: { type: `string` }, hours: { type: `number` } }, required: [`label`, `hours`] } } },
  screens: [
    { template: `main`, title: `Hours` },
    { template: `other`, title: `Other` },
    { template: `teamed`, title: `Team` },
  ],
  templates: {
    main: {
      bindings: [{ path: `/entries`, source: `records:entry` }],
      components: [
        { id: `root`, component: `Stack`, children: [`total`, `list`] },
        { id: `total`, component: `Heading`, text: { "@call": `expr`, args: { expr: `string(entries.count) + ' entries'`, vars: { entries: { "@path": `/entries` } }, default: `?` } } },
        { id: `list`, component: `List`, children: { componentId: `row`, path: `/entries/rows` } },
        { id: `row`, component: `Row`, title: { "@path": `label` } },
      ],
    },
    other: { components: [{ id: `root`, component: `Text`, text: `Other` }] },
    // #FEED-334: the app's team id, as an action's CEL reads it (data.team.id).
    teamed: {
      bindings: [{ path: `/team`, source: `exp:team` }],
      components: [{ id: `root`, component: `Text`, text: { "@call": `expr`, args: { expr: `has(team.id) && has(team.slug) ? team.id + ' ' + team.slug : '?'`, vars: { team: { "@path": `/team` } }, default: `?` } } }],
    },
  },
}

const base = { id: `app1`, teamId: `team1`, slug: `hours`, name: `Hours`, headVersion: 2, publishedVersion: 1, package: pkg as unknown, draftPackage: null as unknown, express: null as unknown, expressDraft: null as unknown }
let row = base

/** The format 7 save (#FEED-420): the format 6 package converted, `button` added to its main screen. */
function envelope7(button: string): Record<string, unknown> {
  const { envelope } = convertPackage6({ package: structuredClone(pkg), triggers: null })
  const out = structuredClone(envelope) as unknown as { body: { templates: { main: { components: Record<string, unknown>[] } } } }
  const { components } = out.body.templates.main
  ;(components.find((c) => c.id === `root`)!.children as string[]).push(`added`)
  components.push({ id: `added`, component: `Button`, label: button })
  return out as unknown as Record<string, unknown>
}

vi.mock(`@/lib/apps/records-service`, async (importOriginal) => ({
  storedKindOf: (await importOriginal<typeof import("@/lib/apps/records-service")>()).storedKindOf,
  loadApp: vi.fn(async () => row),
  appAccessLevel: vi.fn(async (_db: unknown, _app: string, userId: string) => access[userId] ?? `write`),
  readAppRecordRows: vi.fn(async (_app: unknown, _kind: string, _contains: unknown, userId: string) => ({ rows: rows[userId] ?? [], truncated: false })),
  readRefLookups: vi.fn(async () => ({ refs: undefined, targets: [], issues: {} })),
  teamMemberNames: vi.fn(async () => ({ owner: `Owner`, ann: `Ann` })),
}))

const { renderAppScreen, resolveAppScreen } = await import(`@/lib/apps/render`)
const { screenshotBundle } = await import(`@/lib/apps/screenshot`)

/** Every read is empty (the gallery apps' `exp:` sources). */
const emptyTables = (): unknown => new Proxy({}, { get: (_t, key) => (key === `then` ? (done: (rows: unknown[]) => void) => done([]) : emptyTables) })

/** The teams read (no zone). */
const executor = { select: () => ({ from: () => ({ where: () => ({ limit: async () => [{ timeZone: null, slug: `acme`, name: `Acme` }] }) }) }) } as never

describe(`renderAppScreen`, () => {
  beforeEach(() => {
    vi.clearAllMocks()
    row = base
  })

  it(`renders the first screen with its records bound, as the caller`, async () => {
    const out = await renderAppScreen({ userId: `owner`, teamId: `team1`, slug: `hours` }, executor)
    expect(out.screen).toBe(`main`)
    expect(out.viewer).toEqual({ id: `owner`, role: `owner`, access: `write` })
    expect(out.nav).toBe(`sidebar: [Hours] · Other · Team`)
    expect(out.outline).toContain(`Heading#total text="2 entries"`)
    expect(out.outline).toContain(`× 2 row`)
    expect(out.outline).toContain(`Row#row title="Mo"`)
    expect(out.issues).toEqual([])
  })

  it(`asUser renders their records (an owner only) and reports the empty list`, async () => {
    const out = await renderAppScreen({ userId: `owner`, teamId: `team1`, slug: `hours`, asUser: `ann@example.com`, formFactor: `phone` }, executor)
    expect(out.viewer.id).toBe(`ann`)
    expect(out.nav).toBe(`tab bar: [Hours] · Other · Team`)
    expect(out.outline).toContain(`text="0 entries"`)
    expect(out.issues).toEqual([`list: the list at /entries/rows is empty`])
  })

  it(`a member may not render as another one`, async () => {
    await expect(renderAppScreen({ userId: `ann`, teamId: `team1`, slug: `hours`, asUser: `owner` }, executor)).rejects.toThrow(/Only a team owner/)
  })

  it(`a viewer at access none gets NOT_FOUND`, async () => {
    await expect(renderAppScreen({ userId: `bob`, teamId: `team1`, slug: `hours` }, executor)).rejects.toThrow(/App not found/)
    await expect(renderAppScreen({ userId: `owner`, teamId: `team1`, slug: `hours`, asUser: `bob` }, executor)).rejects.toThrow(/no access/)
  })

  it(`names the screens when one does not exist`, async () => {
    await expect(renderAppScreen({ userId: `owner`, teamId: `team1`, slug: `hours`, screen: `nope` }, executor)).rejects.toThrow(/screens are main, other, teamed/)
  })

  it(`a named screen renders that template`, async () => {
    const out = await renderAppScreen({ userId: `owner`, teamId: `team1`, slug: `hours`, screen: `other` }, executor)
    expect(out.outline).toBe(`Text#root text="Other"`)
  })

  it(`exp:team resolves to the app's team (#FEED-334)`, async () => {
    const out = await renderAppScreen({ userId: `ann`, teamId: `team1`, slug: `hours`, screen: `teamed` }, executor)
    expect(out.outline).toBe(`Text#root text="team1 acme"`)
    expect(out.issues).toEqual([])
  })

  // #FEED-420: a format 7 save only moves `express_draft` (`writeVersionInTx`);
  // the format 6 columns stay on the last format 6 save.
  const ask = { userId: `owner`, teamId: `team1`, slug: `hours` }
  const shot = async (version?: `head` | `published`) => JSON.stringify(screenshotBundle(await resolveAppScreen({ ...ask, version }, executor), `phone`).package)

  it(`a format 7 save after a format 6 one: head renders and screenshots the new screens`, async () => {
    row = { ...base, headVersion: 3, draftPackage: pkg, expressDraft: envelope7(`Add entry`) }
    const out = await renderAppScreen({ ...ask, version: `head` }, executor)
    expect(out.version).toBe(3)
    expect(out.outline).toContain(`Add entry`)
    // `records:Entry` reads the rows stored as `entry`.
    expect(out.outline).toContain(`Heading#total text="2 entries"`)
    expect(out.outline).toContain(`Row#row title="Mo"`)
    expect(out.issues).toEqual([])
    expect(await shot(`head`)).toContain(`Add entry`)
    // Published is still the format 6 version.
    expect((await renderAppScreen({ ...ask, version: `published` }, executor)).outline).not.toContain(`Add entry`)
    expect(await shot(`published`)).not.toContain(`Add entry`)
  })

  it(`an app with only format 7 versions renders and screenshots`, async () => {
    row = { ...base, headVersion: 1, publishedVersion: 0, package: null, expressDraft: envelope7(`Add entry`) }
    const out = await renderAppScreen(ask, executor)
    expect(out.version).toBe(1)
    expect(out.outline).toContain(`Add entry`)
    expect(out.issues).toEqual([`list: the list at /entries/rows is empty`]) // the mocked rows are kind `entry`, this app's are `Entry`
    expect(await shot()).toContain(`Add entry`)
    await expect(renderAppScreen({ ...ask, version: `published` }, executor)).rejects.toThrow(/not published yet/)
  })

  it(`published format 7: published = \`express\`, head = \`express\` until a newer draft`, async () => {
    row = { ...base, headVersion: 4, publishedVersion: 4, express: envelope7(`Live`) }
    expect((await renderAppScreen({ ...ask, version: `published` }, executor)).outline).toContain(`Live`)
    expect((await renderAppScreen(ask, executor)).outline).toContain(`Live`)
    row = { ...row, headVersion: 5, expressDraft: envelope7(`Draft`) }
    expect((await renderAppScreen({ ...ask, version: `published` }, executor)).outline).toContain(`Live`)
    expect((await renderAppScreen(ask, executor)).outline).toContain(`Draft`)
  })

  it(`a refused format 7 package is an error, never the old format 6 screens`, async () => {
    row = { ...base, headVersion: 3, expressDraft: { format: `exponential-app`, version: 7, kind: `app`, id: `acme.hours` } }
    await expect(renderAppScreen(ask, executor)).rejects.toThrow(/format 7 package is refused/)
  })

  const V7 = resolve(__dirname, `../../../../../samples/apps/v7`)
  for (const id of readdirSync(V7, { withFileTypes: true }).filter((d) => d.isDirectory()).map((d) => d.name))
    it(`the gallery's format 7 ${id} opens`, async () => {
      row = { ...base, package: null, expressDraft: JSON.parse(readFileSync(resolve(V7, id, `package.json`), `utf8`)) }
      const out = await renderAppScreen(ask, emptyTables() as never)
      expect(out.outline).not.toBe(`(no surface)`)
      expect(out.outline.length).toBeGreaterThan(0)
    })
})
