// #VAPP-324: the web's format 7 run path against the time tracker's v7
// envelope and the COMMITTED engine wasm: hostView's marked view, the engine
// call (hostState + hostArgs), the commit mapping, the ui effects after the
// commit, and the failed-action toast on a rollback.
import { describe, expect, test } from "vitest"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { expressEngine, type ExpressWasm } from "@exp/eengine/express"
import * as wasm from "@exp/eengine/wasm/eengine_express_wasm.js"
import envelope from "../../../../../samples/apps/v7/time-tracker/package.json"
import { commitWrites, expressApp, runExpressAction, type CommitWrite, type ExpressRunDeps, type UiEffect } from "@exp/eengine/express-run"

wasm.initSync({ module: readFileSync(resolve(__dirname, `../../../../../packages/eengine/wasm/eengine_express_wasm_bg.wasm`)) })
const engine = expressEngine(wasm as unknown as ExpressWasm)

const APP = `0b5c9a52-6f43-4c1e-9a8e-2f7c2d1e3a40`
const ENTRY = `5d2b8f3e-1a4c-4e6b-8f9a-0c1d2e3f4a5b`
const app = expressApp(envelope)!

function harness(rows: ExpressRunDeps[`rows`] = [], commitError?: Error) {
  const log: string[] = []
  const commits: { writes: CommitWrite[]; writeId: string }[] = []
  const effects: UiEffect[] = []
  const failures: string[] = []
  const deps: ExpressRunDeps = {
    engine,
    rows,
    commit: async (writes, writeId) => {
      log.push(`commit`)
      if (commitError) throw commitError
      commits.push({ writes, writeId })
    },
    ui: (effect) => {
      log.push(`ui:${effect.op}`)
      effects.push(effect)
    },
    failed: (message) => {
      log.push(`failed`)
      failures.push(message)
    },
    device: `web-test`,
    now: () => new Date(`2026-12-02T10:00:00.000Z`),
    rand: () => `ab`.repeat(32),
    writeId: () => `11111111-2222-4333-8444-555555555555`,
  }
  return { deps, log, commits, effects, failures }
}

describe(`expressApp`, () => {
  test(`the time tracker projects to a marked view with its actions`, () => {
    expect(app.id).toBe(`exponential-time-tracker`)
    expect(app.packageRef).toBe(`exponential-time-tracker@${envelope.hash}`)
    expect(app.actions).toEqual([`addProject`, `edit`, `log`, `log_hours`, `remove`, `setTarget`])
    expect(app.view.express).toEqual({ actions: app.actions })
    expect(Object.keys(app.view.records as object).sort()).toEqual([`Entry`, `Project`, `Settings`])
  })

  test(`no envelope, or a refused one, is no app (never the format 6 package)`, () => {
    expect(expressApp(null)).toBeNull()
    expect(expressApp({ formatVersion: 6, id: `x`, templates: {} })).toBeNull()
    expect(expressApp({ ...envelope, version: 6 })).toBeNull()
  })
})

describe(`commitWrites`, () => {
  test(`insert → upsert newId, update → upsert id, delete → delete id`, () => {
    expect(
      commitWrites([
        { op: `insert`, kind: `Entry`, id: `a`, data: { hours: 1 } },
        { op: `update`, kind: `Entry`, id: `b`, data: { hours: 2 } },
        { op: `delete`, kind: `Entry`, id: `c` },
      ])
    ).toEqual([
      { op: `upsert`, kind: `Entry`, data: { hours: 1 }, newId: `a` },
      { op: `upsert`, kind: `Entry`, id: `b`, data: { hours: 2 } },
      { op: `delete`, id: `c` },
    ])
  })
})

describe(`runExpressAction`, () => {
  test(`log: the engine commits one Entry, ONE batch, then the ui effects`, async () => {
    const h = harness()
    const result = await runExpressAction(app, APP, `log`, { date: `2026-12-01`, hours: 7.5, note: `Planning`, project: `` }, h.deps)
    expect(`ok` in result).toBe(true)
    expect(h.commits).toHaveLength(1)
    expect(h.commits[0]!.writeId).toBe(`11111111-2222-4333-8444-555555555555`)
    const [write] = h.commits[0]!.writes
    expect(h.commits[0]!.writes).toHaveLength(1)
    expect(write).toMatchObject({ op: `upsert`, kind: `Entry`, data: { date: `2026-12-01`, hours: 7.5, note: `Planning` } })
    // An unpicked Select's "" is no value (format 6's VAPP-206 rule): never a stored "".
    expect(`project` in (write as { data: object }).data).toBe(false)
    expect((write as { newId: string }).newId).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/)
    // The ui port's effects apply after the commit, in step order.
    expect(h.log).toEqual([`commit`, `ui:setSurface`, `ui:toast`])
    expect(h.effects[0]).toEqual({ op: `setSurface`, args: { path: `/draft/open`, value: false } })
    expect(String(h.effects[1]!.args.message)).toBe(`Logged 7:30 on 2026-12-01`)
    expect(h.failures).toEqual([])
  })

  test(`edit and remove write the stored row by its uuid (stored lowercase kind)`, async () => {
    const rows = [{ id: ENTRY, kind: `entry`, data: { date: `2026-12-01`, hours: 2, note: null, project: null } }]
    const edit = harness(rows)
    await runExpressAction(app, APP, `edit`, { entry: ENTRY, date: `2026-12-01`, hours: 3, note: ``, project: `` }, edit.deps)
    expect(edit.failures).toEqual([])
    expect(edit.commits[0]!.writes).toEqual([{ op: `upsert`, kind: `Entry`, id: ENTRY, data: { hours: 3 } }])
    // An emptied optional field clears a stored value to null, as format 6 did.
    const clear = harness([{ id: ENTRY, kind: `entry`, data: { date: `2026-12-01`, hours: 2, note: `Old`, project: `web` } }])
    await runExpressAction(app, APP, `edit`, { entry: ENTRY, date: `2026-12-01`, hours: 2, note: ``, project: `` }, clear.deps)
    expect(clear.commits[0]!.writes).toEqual([{ op: `upsert`, kind: `Entry`, id: ENTRY, data: { note: null, project: null } }])
    const remove = harness(rows)
    await runExpressAction(app, APP, `remove`, { entry: ENTRY }, remove.deps)
    expect(remove.commits[0]!.writes).toEqual([{ op: `delete`, id: ENTRY }])
  })

  test(`#VAPP-334: the dialog's one Save (log) patches the open entry and creates when none is open`, async () => {
    const rows = [{ id: ENTRY, kind: `entry`, data: { date: `2026-12-01`, hours: 2, note: null, project: null } }]
    const save = harness(rows)
    await runExpressAction(app, APP, `log`, { entry: ENTRY, date: `2026-12-01`, hours: 3, note: ``, project: `` }, save.deps)
    expect(save.failures).toEqual([])
    expect(save.commits[0]!.writes).toEqual([{ op: `upsert`, kind: `Entry`, id: ENTRY, data: { hours: 3 } }])
    const fresh = harness(rows)
    await runExpressAction(app, APP, `log`, { entry: ``, date: `2026-12-02`, hours: 1, note: ``, project: `` }, fresh.deps)
    expect(fresh.commits[0]!.writes.map((w) => [w.op, `id` in w && w.id === ENTRY])).toEqual([[`upsert`, false]])
  })

  test(`a rollback is the failed-action toast with the package's message: nothing commits, no ui`, async () => {
    const h = harness()
    const result = await runExpressAction(app, APP, `log`, { date: `2026-12-01`, hours: 0, note: ``, project: `` }, h.deps)
    expect(result).toEqual({ error: `Log more than 0 hours` })
    expect(h.failures).toEqual([`Log more than 0 hours`])
    expect(h.log).toEqual([`failed`])
  })

  test(`a refused commit toasts its message and applies no ui effect`, async () => {
    const h = harness([], new Error(`write 0: over the quota`))
    const result = await runExpressAction(app, APP, `log`, { date: `2026-12-01`, hours: 1, note: ``, project: `` }, h.deps)
    expect(result).toEqual({ error: `write 0: over the quota` })
    expect(h.log).toEqual([`commit`, `failed`])
  })
})

// #VAPP-328: the converted standup's `post` reads this month's updates (a
// named month query) and each row's author (the host-filled `authorId`), and
// takes the host's inputs (`_today`, `me`): one update per member and day.
describe(`standup's post (inputs + authorId)`, async () => {
  const standupEnvelope = (await import(`../../../../../samples/apps/v7/standup/package.json`)).default
  const standup = expressApp(standupEnvelope)!
  const ME = `user-me`
  const mine = { id: `7d2b8f3e-1a4c-4e6b-8f9a-0c1d2e3f4a5b`, kind: `update`, data: { date: `2026-12-02`, yesterday: `a`, today: `b` }, authorId: ME, createdBy: ME }
  const theirs = { ...mine, id: `8d2b8f3e-1a4c-4e6b-8f9a-0c1d2e3f4a5b`, authorId: `user-other`, createdBy: `user-other` }
  const press = { yesterday: `Shipped`, today: `Ship more` }
  const run = (rows: ExpressRunDeps[`rows`]) => {
    const h = harness(rows)
    h.deps.inputs = () => ({ today: `2026-12-02`, me: ME })
    return h
  }

  test(`another member's update today: posted`, async () => {
    const h = run([theirs])
    expect(await runExpressAction(standup, APP, `post`, press, h.deps)).toMatchObject({ ok: true })
    expect(h.commits[0]!.writes).toEqual([expect.objectContaining({ op: `upsert`, kind: `Update`, data: expect.objectContaining({ date: `2026-12-02`, today: `Ship more` }) })])
    // The author is the records service's: never written back.
    expect(JSON.stringify(h.commits[0]!.writes)).not.toContain(`authorId`)
  })

  test(`my own update today: refused with the package's message`, async () => {
    const h = run([theirs, mine])
    expect(await runExpressAction(standup, APP, `post`, press, h.deps)).toEqual({ error: `You already posted for this day: edit that update` })
    expect(h.commits).toEqual([])
  })
})

// #VAPP-337: the host maps a Text only where it names a stored row, and the
// screens get the stored forms. A member id that is a uuid (some Better Auth
// ids are) stays text; a Table's `select` (stored uuids in a List<Text>)
// finds its row; a Dec reaches the screen as a number.
describe(`ids and screen forms (VAPP-337)`, () => {
  const MEMBER = `7c9e6679-7425-40de-944b-e07fc1f90ae7`
  const SHIFT = `3a1f2e4d-5c6b-4a79-8e1d-2c3b4a5f6e7d`
  const shifts = expressApp({
    format: `exponential-app`,
    version: 7,
    kind: `app`,
    id: `shift-check`,
    hash: `blake3:${`0`.repeat(64)}`,
    body: {
      records: { Shift: { fields: { userId: { type: `Text` }, hours: { type: `Dec` } } } },
      ports: { ui: { kind: `ui`, ops: [`setSurface`], scope: {} } },
      actions: {
        log: {
          params: [
            { name: `userId`, type: `Text` },
            { name: `hours`, type: `Dec` },
          ],
          uses: [`ui`],
          steps: [
            { op: `let`, name: `mine`, query: { kind: `Shift`, where: `self.userId == userId`, limit: 10 } },
            { op: `require`, expr: `size(mine) == 0`, else: `"Already logged"` },
            { op: `insert`, kind: `Shift`, fields: { userId: `userId`, hours: `hours` } },
            { op: `port`, port: `ui`, call: `setSurface`, args: { path: `"/last"`, value: `hours` } },
          ],
        },
        pick: {
          params: [{ name: `ids`, type: `List<Text>` }],
          uses: [`ui`],
          steps: [
            { op: `let`, name: `hit`, query: { kind: `Shift`, where: `self.id == ids[0]`, limit: 1 } },
            { op: `require`, expr: `size(hit) == 1`, else: `"No such shift"` },
            { op: `port`, port: `ui`, call: `setSurface`, args: { path: `"/picked"`, value: `{"hours": hit[0].hours, "shift": hit[0], "id": ids[0]}` } },
          ],
        },
      },
    },
  })!
  const stored = [{ id: SHIFT, kind: `shift`, data: { userId: MEMBER, hours: 2.5 } }]

  test(`a member's uuid in a Text param stays text: stored as is, and it finds the member's rows`, async () => {
    const fresh = harness([])
    expect(await runExpressAction(shifts, APP, `log`, { userId: MEMBER, hours: 7.25 }, fresh.deps)).toMatchObject({ ok: true })
    expect(fresh.commits[0]!.writes).toEqual([expect.objectContaining({ op: `upsert`, kind: `Shift`, data: { userId: MEMBER, hours: 7.25 } })])
    // The screen gets the Dec as a number, as format 6 set it.
    expect(fresh.effects).toEqual([{ op: `setSurface`, args: { path: `/last`, value: 7.25 } }])
    const again = harness(stored)
    expect(await runExpressAction(shifts, APP, `log`, { userId: MEMBER, hours: 1 }, again.deps)).toEqual({ error: `Already logged` })
  })

  test(`a Table's select (stored uuids in a List<Text>) finds its row; the screen gets the stored uuid back (Ref or Text)`, async () => {
    const h = harness(stored)
    expect(await runExpressAction(shifts, APP, `pick`, { ids: [SHIFT] }, h.deps)).toMatchObject({ ok: true })
    expect(h.effects).toEqual([{ op: `setSurface`, args: { path: `/picked`, value: { hours: 2.5, shift: SHIFT, id: SHIFT } } }])
  })

  test(`a port other than ui: portUnavailable on the web; a check's stub runs it and records the effect after the commit`, async () => {
    const mail = expressApp({
      format: `exponential-app`,
      version: 7,
      kind: `app`,
      id: `kv-check`,
      hash: `blake3:${`1`.repeat(64)}`,
      body: {
        records: { Shift: { fields: { userId: { type: `Text` }, hours: { type: `Dec` } } } },
        ports: { out: { kind: `test.mail`, ops: [`send`], scope: { account: `Versand` } } },
        actions: { send: { params: [{ name: `ids`, type: `List<Text>` }], uses: [`out`], steps: [{ op: `port`, port: `out`, call: `send`, args: { to: `"a@example.org"`, subject: `ids[0]` } }] } },
      },
    })!
    const portKinds = { "test.mail": (await import(`@exp/eengine/fixtures/express-check.json`)).default.portKinds[`test.mail`] }
    const web = harness(stored)
    expect(`error` in (await runExpressAction(mail, APP, `send`, { ids: [SHIFT] }, web.deps))).toBe(true)
    const check = harness(stored)
    const sent: unknown[] = []
    check.deps.portKinds = portKinds
    check.deps.effect = (e) => sent.push(e)
    expect(await runExpressAction(mail, APP, `send`, { ids: [SHIFT] }, check.deps)).toMatchObject({ ok: true })
    expect(sent).toEqual([{ port: `out`, op: `send`, args: expect.objectContaining({ to: `a@example.org` }) }])
  })

  test(`a drawn seq number lands nothing and says so (express-host.json seqRefused)`, async () => {
    const numbered = expressApp({
      format: `exponential-app`,
      version: 7,
      kind: `app`,
      id: `seq-check`,
      hash: `blake3:${`2`.repeat(64)}`,
      body: {
        records: { Bill: { fields: { no: { type: `Text` } } } },
        ports: { seq: { kind: `seq`, ops: [`next`], scope: {} } },
        actions: { draw: { params: [], uses: [`seq`], steps: [{ op: `port`, port: `seq`, call: `next`, args: { name: `"invoice"` }, let: `no` }, { op: `insert`, kind: `Bill`, fields: { no: `no` } }] } },
      },
    })!
    const h = harness([])
    expect(await runExpressAction(numbered, APP, `draw`, {}, h.deps)).toEqual({ error: (await import(`@exp/eengine/fixtures/express-host.json`)).default.seqRefused })
    expect(h.effects).toEqual([])
  })
})
