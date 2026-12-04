// #EXP-2412 (domain core P1): rows-hydration.json covers every column type of
// the generated rows manifest, and its cases only probe real synced columns.
// The decoders replay it on desktop (crates/domain/tests/rows_hydration.rs),
// Android (RowsHydrationTest.kt) and iOS (RowsHydrationTests.swift).
import { describe, expect, test } from "bun:test"
import manifest from "../fixtures/rows.json" with { type: "json" }
import fixture from "../fixtures/rows-hydration.json" with { type: "json" }

type Column = { type: string; nullable: boolean; enum?: string }
type Case = { name: string; table: string; column: string; kind: string; wire?: unknown; expect: Record<string, unknown>; platforms?: Record<string, { expect: Record<string, unknown>; reason: string }> }

const tables = manifest.tables as Record<string, { pk: string[]; columns: Record<string, Column> }>
const families = fixture.families as { family: string; types: string[]; native: string; cases: Case[] }[]
const bases = fixture.baseRows as Record<string, Record<string, unknown>>
const extras = fixture.extraColumns as Case[]

/** The family key of a manifest column: every varchar length is one type, every pg enum one type. */
const typeKey = (column: Column) => (column.enum ? `pg enum` : column.type.replace(/^varchar\(\d+\)$/, `varchar(n)`))

const manifestTypes = new Set(Object.values(tables).flatMap((table) => Object.values(table.columns).map(typeKey)))

const familyOf = (column: Column) => families.find((family) => family.types.includes(typeKey(column)))

describe(`rows-hydration.json`, () => {
  test(`every rows.json type belongs to exactly one family, and every family type is still in rows.json`, () => {
    const listed = families.flatMap((family) => family.types)
    expect(new Set(listed).size).toBe(listed.length)
    expect([...manifestTypes].filter((type) => !listed.includes(type)).sort()).toEqual([])
    expect(listed.filter((type) => !manifestTypes.has(type)).sort()).toEqual([])
  })

  test(`every family has a wire, a null and a missing case; the enum family an unknown value`, () => {
    for (const family of families) {
      const kinds = new Set(family.cases.map((c) => c.kind))
      for (const kind of [`wire`, `null`, `missing`]) expect(`${family.family}:${kinds.has(kind)}`).toBe(`${family.family}:true`)
    }
    expect(families.find((family) => family.types.includes(`pg enum`))!.cases.some((c) => c.kind === `unknownEnum`)).toBe(true)
    expect(extras.length).toBeGreaterThan(0)
  })

  test(`each base row is a full shape row: exactly the columns rows.json sends`, () => {
    for (const [table, row] of Object.entries(bases)) {
      expect(`${table}: ${Object.keys(row).sort().join(`,`)}`).toBe(`${table}: ${Object.keys(tables[table]!.columns).sort().join(`,`)}`)
      // Electric's wire form: every non-null value is the Postgres TEXT form in a string.
      for (const [column, value] of Object.entries(row)) expect(`${table}.${column}:${value === null || typeof value === `string`}`).toBe(`${table}.${column}:true`)
    }
  })

  test(`every case probes a column of its family's type on a base-row table`, () => {
    for (const family of families) {
      for (const c of family.cases) {
        expect(bases[c.table]).toBeDefined()
        const column = tables[c.table]!.columns[c.column]
        expect(`${c.name}: ${column ? familyOf(column)?.family : `no such column`}`).toBe(`${c.name}: ${family.family}`)
        expect(`${c.name}: ${`wire` in c}`).toBe(`${c.name}: ${c.kind !== `missing`}`)
        if (c.kind === `null`) expect(c.wire).toBeNull()
      }
    }
    for (const c of extras) {
      expect(c.kind).toBe(`extraColumn`)
      expect(tables[c.table]!.columns[c.column]).toBeUndefined()
      expect(c.expect).toEqual({ decoded: true })
    }
  })

  test(`an outcome is one of value, unknownEnum, dropped, decoded; a platform override says why and differs`, () => {
    const outcome = (expectation: Record<string, unknown>) => {
      const keys = Object.keys(expectation)
      expect(keys.length).toBe(1)
      expect([`value`, `unknownEnum`, `dropped`, `decoded`]).toContain(keys[0]!)
    }
    for (const c of [...families.flatMap((family) => family.cases), ...extras]) {
      outcome(c.expect)
      for (const [platform, override] of Object.entries(c.platforms ?? {})) {
        expect([`rust`, `android`, `ios`]).toContain(platform)
        outcome(override.expect)
        expect(override.reason.length).toBeGreaterThan(10)
        expect(JSON.stringify(override.expect)).not.toBe(JSON.stringify(c.expect))
      }
    }
    const names = [...families.flatMap((family) => family.cases), ...extras].map((c) => c.name)
    expect(new Set(names).size).toBe(names.length)
  })
})
