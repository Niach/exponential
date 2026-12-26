// #VAPP-324: the migration's engine guard over the gallery's v7 envelopes.
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { engineFindings, leftOutFields, portLines, portsLine, screenCallsLine, sealedWritesLine, unsealedWrites } from "./engine-check"

const ROOT = join(__dirname, `..`, `..`, `..`, `..`, `..`, `..`)
const v7 = (id: string) => JSON.parse(readFileSync(join(ROOT, `samples/apps/v7/${id}/package.json`), `utf8`))

describe(`engineFindings`, () => {
  // #VAPP-328: standup (a named month query + the host-filled authorId) and
  // leave planner (its Text param retyped Date?) run too.
  it.each([`time-tracker`, `crm`, `standup`, `leave-planner`])(`passes the converted template %s`, async (id) => {
    expect(await engineFindings(v7(id))).toEqual([])
  })
  it(`names what keeps one from running (a Text param into a Date field)`, async () => {
    const env = v7(`leave-planner`)
    const request = env.body.actions.request
    const broken = { ...env, body: { ...env.body, actions: { ...env.body.actions, request: { ...request, params: request.params.map((p: { name: string; type: string }) => (p.name === `end` ? { ...p, type: `Text?` } : p)) } } } }
    expect((await engineFindings(broken)).join(`; `)).toMatch(/typeMismatch at \/actions\/request/)
  })
  it(`fails a test whose run rolls back`, async () => {
    const env = v7(`time-tracker`)
    const broken = { ...env, body: { ...env.body, tests: [{ ...env.body.tests[0], expect: { outcome: `rolledBack`, code: `require` } }] } }
    expect((await engineFindings(broken))[0]).toMatch(/committed, expected rolledBack/)
  })
})

// #VAPP-340: the port-kind gate (the prod dry run held linear-sync,
// wohnung-watch and m5-admin-staging at /ports/exponential and /ports/m5_staging).
describe(`the port-kind gate`, () => {
  const converted = async (pkg: Record<string, unknown>) => {
    const { convertStored } = await import(`./index`)
    const c = await convertStored(pkg, null)
    if (`error` in c) throw new Error(c.error)
    return c.envelope
  }
  const base = { formatVersion: 6, id: `acme.gate`, name: `Gate`, version: `1.0.0`, catalogId: `https://ui.exponential.at/catalogs/exponential-app/v1`, sources: [] }
  it(`serves the exponential port: linear-sync's start passes`, async () => {
    const { LINEAR_SYNC_6 } = await import(`../express-linear-sync.fixture`)
    const env = await converted({ ...LINEAR_SYNC_6, sources: [], functions: [...LINEAR_SYNC_6.functions, `harness_toast`] })
    expect(portsLine(portLines(env.body as never))).toBe(`exponential: exponential served, ui: ui served`)
    expect(await engineFindings(env)).toEqual([])
  })
  it(`a team MCP server only the screens read is a screen upstream, not an engine port`, async () => {
    const env = await converted({
      ...base,
      upstreams: [`m5-staging`],
      templates: { main: { data: { rows: [] }, bindings: [{ path: `/rows`, source: `upstream:m5-staging/list_orders` }], components: [{ id: `root`, component: `Page`, title: `Orders` }] } },
    })
    expect(portLines(env.body as never)).toEqual([{ name: `m5_staging`, kind: `mcp`, class: `screenUpstream` }])
    expect(await engineFindings(env)).toEqual([])
  })
  it(`an upstream only converted exposes use is the broker's (m5-admin-staging)`, async () => {
    const env = await converted({
      ...base,
      upstreams: [`m5-staging`],
      exposes: [
        { name: `staging_whoami`, description: `Who am I on staging`, access: `read`, run: { upstream: `m5-staging`, tool: `whoami`, args: {} } },
        { name: `staging_list_users`, description: `List staging users`, access: `read`, run: { upstream: `m5-staging`, tool: `list_users`, args: {} } },
      ],
      templates: { main: { data: {}, components: [{ id: `root`, component: `Page`, title: `Admin` }] } },
    })
    const body = env.body as Record<string, any>
    expect(Object.keys(body.actions).sort()).toEqual([`staging_list_users`, `staging_whoami`])
    expect(portsLine(portLines(body))).toBe(`m5_staging: mcp expose upstream (broker)`)
    expect(await engineFindings(env)).toEqual([])
  })
  it(`an upstream a screen action uses is still UNSERVED`, async () => {
    const env = await converted(base)
    const body = {
      ...(env.body as Record<string, unknown>),
      ports: { m5: { kind: `mcp`, ops: [`whoami`], scope: { server: `m5` } } },
      actions: { press: { params: [], uses: [`m5`], steps: [{ op: `port`, port: `m5`, call: `whoami`, args: {} }] } },
    }
    expect(portsLine(portLines(body))).toBe(`m5: mcp UNSERVED`)
  })
  it(`a kind no host serves is its own finding and holds the app`, async () => {
    const env = await converted(base)
    const body = { ...(env.body as Record<string, unknown>), ports: { mail: { kind: `test.mail`, ops: [`send`], scope: {} } } }
    expect(portsLine(portLines(body))).toBe(`mail: test.mail UNSERVED`)
    expect(await engineFindings({ ...env, body })).toEqual([`portUnserved at /ports/mail/kind (test.mail)`])
  })
  // wohnung-watch: Start/Stop listening and Delete call Exponential straight from the screen.
  const screenPkg = (functions: string[]) => ({
    ...base,
    functions: [`records_*`, ...functions],
    templates: {
      main: {
        data: {},
        components: [
          { id: `root`, component: `Page`, title: `Watch`, children: [`start`, `del`] },
          { id: `start`, component: `Button`, label: `Start listening`, on: { press: { functionCall: { "@call": `exponential_sessions_send`, args: { deviceId: `d1`, text: `listen` } } } } },
          { id: `del`, component: `Button`, label: `Delete`, on: { press: { functionCall: { "@call": `exponential_attachments_delete`, args: { id: `a1` } } } } },
        ],
      },
    },
  })
  it(`a screen's declared exponential calls are served (wohnung-watch)`, async () => {
    const env = await converted(screenPkg([`exponential_sessions_send`, `exponential_attachments_delete`]))
    expect(screenCallsLine(env.body as never)).toBe(`exponential_attachments_delete served, exponential_sessions_send served`)
    expect(await engineFindings(env)).toEqual([])
  })
  it(`a screen call the package does not declare is UNSERVED and holds the app`, async () => {
    const env = await converted(screenPkg([`exponential_sessions_send`]))
    expect(screenCallsLine(env.body as never)).toBe(`exponential_attachments_delete UNSERVED, exponential_sessions_send served`)
    expect(await engineFindings(env)).toEqual([`screenCallUnserved exponential_attachments_delete`])
  })
  it(`#VAPP-342: the gate names the writes into a session and holds one no host seals`, async () => {
    const env = await converted(screenPkg([`exponential_sessions_send`, `exponential_attachments_delete`]))
    expect(sealedWritesLine(env.body as never)).toBe(`exponential_sessions_send sealed`)
    const ended = { ...(env.body as Record<string, unknown>), ports: { exponential: { kind: `exponential`, ops: [`sessions.end`, `sessions.send`] } } }
    expect(sealedWritesLine(ended)).toBe(`exponential_sessions_end UNSEALED, exponential_sessions_send sealed`)
    expect(sealedWritesLine({ ports: {}, templates: {} })).toBeNull()
    expect(unsealedWrites(ended)).toEqual([`sealedWriteUnsealed exponential_sessions_end`])
    expect(unsealedWrites(env.body as never)).toEqual([])
  })
})

describe(`the conversion check (VAPP-360)`, () => {
  const fields = { b: { type: `Dec?` } }
  const app = (value: string, want: string) => ({
    format: `exponential-app`, version: 7, kind: `app`, id: `t`, packageVersion: `1.0.0`, engine: 1, name: `T`,
    body: {
      records: { Note: { fields } },
      actions: { save: { params: [{ name: `id`, type: `Ref<Note>` }, { name: `b`, type: `Dec?` }], uses: [], steps: [{ op: `update`, target: `id`, fields: { b: value } }] } },
      tests: [{ name: `keeps b`, given: { state: { Note: [{ id: `a`.repeat(32), b: `7.5` }] } }, run: { action: `save`, args: { id: `a`.repeat(32) } }, expect: { outcome: `committed`, records: { Note: [{ b: want }] } } }],
    },
  })
  it(`compares the committed records, not only the outcome`, async () => {
    expect(await engineFindings(app(`b`, `7.5`))).toEqual([`test "keeps b": records.Note differ`])
    expect(await engineFindings(app(`orElse(b, id.b)`, `7.5`))).toEqual([])
  })
  it(`finds the fields a left-out param overwrites`, () => {
    expect(leftOutFields(app(`b`, `7.5`).body)).toEqual([`b`])
    expect(leftOutFields(app(`orElse(b, id.b)`, `7.5`).body)).toEqual([])
  })
})
