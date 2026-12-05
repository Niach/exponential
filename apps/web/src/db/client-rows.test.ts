import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { createSchemaFactory } from "drizzle-zod"
import { z } from "zod"
import type { Table } from "drizzle-orm"
import * as schema from "@exp/db-schema/schema"
import * as generated from "../../../../packages/db-schema/src/rows.gen"
import {
  generateRows,
  rowTables,
} from "../../../../packages/db-schema/scripts/rows-codegen"

// #EXP-2467: the browser's row schemas (`@exp/db-schema/rows`) are built on
// `rows.gen.ts`, generated from the Drizzle tables so the client bundle never
// carries drizzle-orm. These keep the generated file fresh and equal to what
// drizzle-zod builds; the build itself refuses drizzle in a client chunk
// (`scripts/lib/client-bundle-guard.ts`).

const dbSchemaSrc = join(__dirname, `../../../../packages/db-schema/src`)
const createSelectSchema = createSchemaFactory({ zodInstance: z }).createSelectSchema as unknown as (
  table: Table
) => z.ZodObject

type Def = Record<string, unknown> & { type: string }
/** A zod schema as comparable data: kind, checks and inner schemas. */
function describeZod(schema: unknown): unknown {
  const def = (schema as { _zod: { def: Def } })._zod.def
  const out: Record<string, unknown> = { type: def.type }
  for (const [key, value] of Object.entries(def)) {
    if (key === `type`) continue
    if (key === `checks`) {
      out.checks = (value as { _zod: { def: Record<string, unknown> } }[]).map((check) =>
        Object.fromEntries(
          Object.entries(check._zod.def).map(([k, v]) => [k, v instanceof RegExp ? v.source : v])
        )
      )
    } else if (Array.isArray(value)) {
      out[key] = value.map((item) => (item && typeof item === `object` && `_zod` in item ? describeZod(item) : item))
    } else if (value && typeof value === `object` && `_zod` in value) {
      out[key] = describeZod(value)
    } else if (typeof value !== `function`) {
      out[key] = value
    }
  }
  return out
}

describe(`client row schemas (#EXP-2467)`, () => {
  it(`rows.gen.ts is what the generator writes (run \`bun run --filter @exp/db-schema generate\`)`, () => {
    expect(readFileSync(join(dbSchemaSrc, `rows.gen.ts`), `utf8`)).toBe(generateRows())
  })

  it.each(rowTables)(`%s: every generated column equals drizzle-zod's`, (name) => {
    const drizzle = createSelectSchema(schema[name] as Table).shape as Record<string, unknown>
    const columns = (generated as Record<string, Record<string, unknown>>)[`${name}Columns`]!
    expect(Object.keys(columns)).toEqual(Object.keys(drizzle))
    for (const key of Object.keys(drizzle)) {
      expect([key, describeZod(columns[key])]).toEqual([key, describeZod(drizzle[key])])
    }
  })

  it(`the client modules import no drizzle and no schema.ts at runtime`, () => {
    for (const file of [`rows.ts`, `rows.gen.ts`, `device-json.ts`, `domain.ts`]) {
      const code = readFileSync(join(dbSchemaSrc, file), `utf8`)
      const valueImports = [...code.matchAll(/^import\s+(?!type\b)[^;]*?from\s+"([^"]+)"/gm)].map((m) => m[1])
      expect([file, valueImports.filter((spec) => /drizzle|^\.\/(schema|auth-schema)$/.test(spec!))]).toEqual([file, []])
    }
  })
})
