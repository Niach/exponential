// #VAPP-324: writes fixtures/express-host.json's `expect`s from its cases'
// inputs through src/express-host.ts. Run after editing a case, then REVIEW
// the diff: the fixture is the spec the Rust twin (crate eengine-express)
// replays; `bun test src/express-host.test.ts` fails on any drift.
//   bun packages/eengine/scripts/generate-express-host.ts
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { hostArgs, hostChanges, hostState, hostView, decText, storedKind } from "../src/express-host"

const path = join(import.meta.dir, `../fixtures/express-host.json`)
const fx = JSON.parse(readFileSync(path, `utf8`))
for (const c of fx.viewCases) c.expect = hostView(c.envelope)
for (const c of fx.stateCases) c.expect = hostState({ body: fx.body, rows: c.rows })
for (const c of fx.changeCases) if (c.post === null) c.post = hostState({ body: fx.body, rows: c.rows })
for (const c of fx.changeCases) c.expect = hostChanges({ app: fx.app, body: fx.body, rows: c.rows, post: c.post })
for (const c of fx.argsCases) c.expect = hostArgs({ body: fx.body, action: c.action, args: c.args, ...(c.inputs ? { inputs: c.inputs } : {}), ...(c.rows ? { rows: c.rows } : {}) })
for (const c of fx.decCases) c.expect = decText(c.number)
for (const c of fx.storedKindCases) c.expect = storedKind(c.kind, c.stored)
writeFileSync(path, `${JSON.stringify(fx, null, 2)}\n`)
