import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { appExportText, buildAppExport } from "@exp/domain-contract/app-export"
import { checkAppImport } from "@/lib/trpc/apps"
import { exportPackage } from "@/lib/apps/export-package"

// #VAPP-327: app export and import handle format 7 envelope files: the web
// exports the head envelope, and an import takes a bare envelope or an app
// file holding one, checked as an `apps upsert` of it (the engine's checker
// included), its records against the envelope's kinds in either spelling.
const ROOT = join(__dirname, `..`, `..`, `..`, `..`, `..`)
const v7 = (id: string) => JSON.parse(readFileSync(join(ROOT, `samples/apps/v7/${id}/package.json`), `utf8`))

describe(`app files with a format 7 envelope`, () => {
  const env = v7(`time-tracker`)
  const kind = Object.keys(env.body.records)[0] as string
  const fields = env.body.records[kind].fields as Record<string, { type: string }>
  const required = Object.entries(fields).filter(([, f]) => !f.type.endsWith(`?`) && !(`computed` in f) && !(`default` in f))

  it(`exports the head envelope, else the published one, else format 6`, () => {
    expect(exportPackage({ expressDraft: { v: 2 }, express: { v: 1 }, draftPackage: { v: 0 }, package: { v: -1 } })).toEqual({ v: 2 })
    expect(exportPackage({ expressDraft: null, express: { v: 1 }, package: { v: -1 } })).toEqual({ v: 1 })
    expect(exportPackage({ express: null, draftPackage: null, package: { v: -1 } })).toEqual({ v: -1 })
    expect(exportPackage({})).toBeNull()
  })

  it(`imports a bare envelope, named by its name`, async () => {
    const out = await checkAppImport(JSON.stringify(env))
    expect(out.issues).toEqual([])
    expect(out.file?.app.name).toBe(env.name)
    expect(out.file?.package).toEqual(env)
  })

  it(`imports an exported file of a format 7 app with its records (stored or PascalCase kinds)`, async () => {
    const data = Object.fromEntries(required.map(([name, f]) => [name, f.type.startsWith(`Dec`) || f.type.startsWith(`Int`) ? 1 : f.type.startsWith(`Date`) ? `2026-12-01` : f.type.startsWith(`Bool`) ? true : `x`]))
    const stored = kind.replace(/([a-z0-9])([A-Z])/g, `$1_$2`).toLowerCase()
    const file = buildAppExport({
      app: { name: `Hours` },
      package: env,
      records: [
        { id: `a`, kind: stored, data, createdAt: `2026-12-01T00:00:00Z` },
        { id: `b`, kind, data, createdAt: `2026-12-02T00:00:00Z` },
      ],
      includeRecords: true,
    })
    const out = await checkAppImport(appExportText(file))
    expect(out.issues).toEqual([])
    expect(out.file?.records.map((r) => r.kind)).toEqual([stored, kind])
  })

  it(`refuses an envelope the checker refuses, and a record of no declared kind`, async () => {
    const { hash: _h, signature: _s, ...rest } = env
    const bad = { ...rest, body: { ...rest.body, actions: { ...rest.body.actions, broken: { params: [], uses: [], steps: [{ op: `insert`, kind: `Nope`, fields: {} }] } } } }
    const refused = await checkAppImport(JSON.stringify(bad))
    expect(refused.file).toBeNull()
    expect(refused.issues[0]?.message).toMatch(/refused by the checker/)
    const file = buildAppExport({ app: { name: `Hours` }, package: env, records: [{ id: `a`, kind: `Ghost`, data: {}, createdAt: `2026-12-01T00:00:00Z` }], includeRecords: true })
    expect((await checkAppImport(appExportText(file))).issues).toEqual([{ path: `/records/0/kind`, message: `the package declares no record kind "Ghost"` }])
  })
})
