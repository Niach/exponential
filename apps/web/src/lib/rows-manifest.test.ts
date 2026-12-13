// #EXP-2409: the rows manifest is current, and every shape proxy takes its
// column allowlist from the one registry the manifest is built from.

import { readdirSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import * as registry from "@/lib/shape-columns"
import { SHAPE_COLUMNS } from "@/lib/shape-columns"
import { buildRowsManifest, renderRowsManifest, ROWS_MANIFEST_PATH } from "@/lib/rows-manifest"

const repoRoot = join(import.meta.dirname, `..`, `..`, `..`, `..`)
const shapesDir = join(import.meta.dirname, `..`, `routes`, `api`, `shapes`)

// `$` answers retired shapes with an empty `teams` shape; it syncs nothing.
const proxyFiles = readdirSync(shapesDir).filter(
  (file) => file.endsWith(`.ts`) && !file.endsWith(`.test.ts`) && file !== `$.ts`
)

describe(`rows manifest`, () => {
  it(`the committed ${ROWS_MANIFEST_PATH} is current`, () => {
    expect(
      readFileSync(join(repoRoot, ROWS_MANIFEST_PATH), `utf8`),
      `${ROWS_MANIFEST_PATH} is stale — run \`bun run --filter @exp/web rows:generate\``
    ).toBe(renderRowsManifest())
  })

  it(`lists every column of every shape and the table's primary key`, () => {
    const manifest = buildRowsManifest()
    for (const [table, columns] of Object.entries(SHAPE_COLUMNS)) {
      expect(Object.keys(manifest[table].columns)).toEqual([...columns])
      expect(manifest[table].pk.length, table).toBeGreaterThan(0)
      for (const pk of manifest[table].pk) expect(columns, `${table} syncs its pk ${pk}`).toContain(pk)
    }
    expect(manifest.issue_labels.pk).toEqual([`issue_id`, `label_id`])
    expect(manifest.issues.columns.status).toEqual({ type: `issue_status`, nullable: false, enum: `issue_status` })
  })
})

describe(`shape column registry`, () => {
  it(`has one entry per shape proxy`, () => {
    const tables = proxyFiles.map((file) => {
      const source = readFileSync(join(shapesDir, file), `utf8`)
      return source.match(/table: `(\w+)`/)?.[1]
    })
    expect([...new Set(tables)].sort()).toEqual(Object.keys(SHAPE_COLUMNS).sort())
  })

  it.each(proxyFiles)(`%s sends the registry's list for its table`, (file) => {
    const source = readFileSync(join(shapesDir, file), `utf8`)
    const table = source.match(/table: `(\w+)`/)?.[1] ?? ``
    const name = source.match(/import \{ (\w+_COLUMNS) \} from "@\/lib\/shape-columns"/)?.[1] ?? ``
    // The proxy names the imported list, never an inline copy.
    expect(source).toMatch(new RegExp(`columns: (\\[\\.\\.\\.)?${name}\\b`))
    expect(source).not.toMatch(/columns: \[\s*`/)
    expect(registry[name as keyof typeof registry]).toBe(SHAPE_COLUMNS[table])
  })
})
