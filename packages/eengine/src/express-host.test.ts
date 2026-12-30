// #VAPP-324: src/express-host.ts replays every case of fixtures/express-host.json.
import devicePorts from "../fixtures/device-ports.json" with { type: "json" }
import { cancelled, deviceKinds } from "./tools"
import { describe, expect, test } from "bun:test"
import fx from "../fixtures/express-host.json" with { type: "json" }
import { HOST_PORT_KINDS, HOST_SERVED_KINDS, hostFunctions, screenCalls, decText, exponentialFunction, exponentialOp, hostArgs, hostChanges, hostOutbox, hostPortCall, hostState, hostView, kindName7, refOf, replayPorts, storedKind, uuidOf } from "./express-host"

const f = fx as any

describe(`express-host.json`, () => {
  for (const c of f.viewCases) test(`view ${c.id}`, () => expect(hostView(c.envelope) as unknown).toEqual(c.expect))
  for (const c of f.stateCases) test(`state ${c.id}`, () => expect(hostState({ body: f.body, rows: c.rows })).toEqual(c.expect))
  for (const c of f.changeCases) test(`changes ${c.id}`, () => expect(hostChanges({ app: f.app, body: f.body, rows: c.rows, post: c.post }) as unknown).toEqual(c.expect))
  for (const c of f.argsCases) test(`args ${c.id}`, () => expect(hostArgs({ body: f.body, action: c.action, args: c.args, ...(c.inputs ? { inputs: c.inputs } : {}), ...(c.rows ? { rows: c.rows } : {}) })).toEqual(c.expect))
  for (const c of f.decCases) test(`decText ${c.number}`, () => expect(decText(c.number)).toBe(c.expect))
  for (const c of f.storedKindCases) test(`storedKind ${c.kind}`, () => expect(storedKind(c.kind, c.stored)).toBe(c.expect))
})

test(`kindName7 is idempotent on PascalCase`, () => {
  for (const k of [`entry`, `time_entry`, `a1b`, `a__b`]) expect(kindName7(kindName7(k))).toBe(kindName7(k))
})

test(`ids round-trip`, () => {
  const u = `0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0`
  expect(uuidOf(refOf(u))).toBe(u)
  expect(refOf(`singleton`)).toBe(`singleton`)
})

// #VAPP-316: the Invoices sample: an app that pins its `invoice` catalog
// (kind catalog, delivered in body.catalogs) renders its screens' package
// clean, with the catalog's macros expanding into core components only.
test(`the Invoices sample's catalog rides in its view and expands to core`, async () => {
  const { validatePackage } = await import(`@exponential_app/eui/host`)
  const { reduceSurface, coreCatalog } = await import(`@exponential_app/eui`)
  const env = await Bun.file(new URL(`../../../samples/apps/v7/invoices/package.json`, import.meta.url)).json()
  const view = hostView(env)
  if (!(`ok` in view)) throw new Error(`refused: ${view.refused}`)
  expect(validatePackage(view.view)).toEqual([])
  const catalogs = view.view.catalogs as { id: string }[]
  expect(catalogs.map((c) => c.id)).toEqual([`https://ui.exponential.at/catalogs/packages/invoice/v1`])
  expect((view.view.theme as { id: string }).id).toBe(`paper`)
  expect(Object.keys(view.engineBody)).not.toContain(`catalogs`)
  const template = (view.view.templates as Record<string, { components: never[] }>).invoice!
  const reduced = reduceSurface(template.components, { catalogId: view.view.catalogId as string, extensions: catalogs as never, available: [view.view.catalogId as string, catalogs[0]!.id] })
  expect(reduced.issues).toEqual([])
  const names = new Set<string>()
  const walk = (n: { component: string; children: unknown[]; slots?: Record<string, unknown> }) => {
    names.add(n.component)
    for (const c of n.children) walk(c as never)
    for (const s of Object.values(n.slots ?? {})) walk(s as never)
  }
  walk(reduced.root as never)
  for (const name of names) expect(coreCatalog.components[name]?.kind === `native` || name === `TreeGuides`).toBe(true)
})

// #VAPP-340: the ports a synced format 7 host serves.
describe(`express-host.json ports`, () => {
  for (const c of f.portCallCases) test(`portCall ${c.id}`, () => expect(hostPortCall({ body: f.portBody, port: c.port, op: c.op, args: c.args }) as unknown).toEqual(c.expect))
  for (const c of f.outboxCases) test(`outbox ${c.id}`, () => expect(hostOutbox({ body: f.portBody, outbox: c.outbox }) as unknown).toEqual(c.expect))
  test(`servedKinds`, () => expect([...HOST_SERVED_KINDS].sort()).toEqual(f.servedKinds))
  test(`every op of the exponential kind names its function back`, () => {
    for (const op of Object.keys(HOST_PORT_KINDS.exponential!.ops)) expect(exponentialOp(exponentialFunction(op))).toBe(op)
  })
  test(`replayPorts answers known reads, then records the first pending call`, () => {
    const r = replayPorts(f.portBody, [{ result: [] }])
    expect(r.ports(`exponential`, `issues.list`, { limit: 1 }, `p`)).toEqual({ result: [] })
    expect(r.ports(`exponential`, `issues.list`, { limit: 2 }, `p`)).toEqual({ error: `pending` })
    expect(r.ports(`exponential`, `issues.list`, { limit: 3 }, `p`)).toEqual({ error: `pending` })
    expect(r.pending()).toEqual({ function: `exponential_issues_list`, args: { limit: 2 } })
    expect(replayPorts(f.portBody, []).ports(`http`, `https.get`, {}, `p`)).toEqual({ error: `portUnavailable` })
  })
})

// #AOS-3: the device ports of a host that provides capabilities.
describe(`device-ports.json`, () => {
  const { body } = devicePorts
  const devices = deviceKinds(devicePorts.served)
  for (const c of devicePorts.callCases) test(`portCall ${c.id}`, () => expect(hostPortCall({ body, devices, port: c.port, op: c.op, args: c.args }) as unknown).toEqual(c.expect))
  for (const c of devicePorts.outboxCases) test(`outbox ${c.id}`, () => expect(hostOutbox({ body, devices, outbox: c.outbox }) as unknown).toEqual(c.expect))
  for (const c of devicePorts.functionCases) test(`hostFunctions ${c.id}`, () => expect(hostFunctions(body, deviceKinds(c.served))).toEqual(c.expect))
  for (const c of devicePorts.cancelCases) test(`cancelled ${c.function} ${JSON.stringify(c.answer)}`, () => expect(cancelled(c.function, c.answer)).toBe(c.expect))
  test(`an exported app's kinds`, () => expect(Object.keys(deviceKinds()).sort()).toEqual(devicePorts.exported))
})

// #VAPP-340: the screens' direct host calls.
describe(`express-host.json screen calls`, () => {
  for (const c of f.functionCases) test(`hostFunctions ${c.id}`, () => expect(hostFunctions(c.body)).toEqual(c.expect))
  for (const c of f.screenCallCases) test(`screenCalls ${c.id}`, () => expect(screenCalls(c.body)).toEqual(c.expect))
})
