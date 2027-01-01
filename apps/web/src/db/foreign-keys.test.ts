// @vitest-environment node
import { PgDialect } from "drizzle-orm/pg-core"
import type { SQL } from "drizzle-orm"
import { describe, expect, it } from "vitest"
import { keysCheckedAtEnd, makeKeysDeferrable } from "./foreign-keys"

const text = (query: SQL) => new PgDialect().sqlToQuery(query).sql

/** A database with these keys; `locked` tables refuse that many ALTERs. */
function database(keys: Array<[table: string, key: string]>, locked: Record<string, number> = {}) {
  const left = new Map(keys.map(([table, key]) => [key, table]))
  const tried: string[] = []
  const db = {
    execute: async () => ({ rows: [...left].map(([key, table]) => ({ table, key })) }),
    transaction: async (run: (tx: unknown) => Promise<unknown>) =>
      run({
        execute: async (query: SQL) => {
          const alter = /^ALTER TABLE (\w+) ALTER CONSTRAINT (\w+) /.exec(text(query))
          if (!alter) return
          const [, table, key] = alter
          tried.push(key!)
          if ((locked[table!] ?? 0) > 0) {
            locked[table!]! -= 1
            throw new Error(`canceling statement due to lock timeout`)
          }
          left.delete(key!)
        },
      }),
  }
  return { db: db as never, left, tried }
}

describe(`makeKeysDeferrable`, () => {
  it(`after a timeout the table's other keys wait for the next round`, async () => {
    const { db, left, tried } = database([[`a`, `a1`], [`a`, `a2`], [`b`, `b1`]], { a: 1 })
    expect(await makeKeysDeferrable(db, 0)).toBe(3)
    expect(tried).toEqual([`a1`, `b1`, `a1`, `a2`])
    expect(left.size).toBe(0)
  })

  it(`gives up on a table that stays busy, and says so; the others are done`, async () => {
    const { db, left, tried } = database([[`a`, `a1`], [`a`, `a2`], [`b`, `b1`]], { a: 99 })
    await expect(makeKeysDeferrable(db, 0)).rejects.toThrow(`2 foreign keys are not deferrable yet`)
    expect(tried).toEqual([`a1`, `b1`, `a1`, `a1`, `a1`, `a1`])
    expect([...left.keys()]).toEqual([`a1`, `a2`])
  })

  it(`does nothing when every key is done`, async () => {
    const { db, tried } = database([])
    expect(await makeKeysDeferrable(db, 0)).toBe(0)
    expect(tried).toEqual([])
  })
})

it(`keysCheckedAtEnd checks right after the deletes`, async () => {
  const said: string[] = []
  const tx = { execute: async (query: SQL) => void said.push(text(query)) }
  expect(await keysCheckedAtEnd(tx as never, async () => said.push(`delete`))).toBe(2)
  expect(said).toEqual([`SET CONSTRAINTS ALL DEFERRED`, `delete`, `SET CONSTRAINTS ALL IMMEDIATE`])
})
