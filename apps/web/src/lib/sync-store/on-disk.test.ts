// @vitest-environment node
// #EXP-2245: a collection on disk, END TO END through the real libraries
// (TanStack DB's persisted collection + the Electric adapter + the Electric
// client) over a real SQLite (wa-sqlite, in memory here; OPFS in a browser)
// against a stand-in Electric server. One database handle = one account's
// file; each `page()` is a page load over it.
//
// What it locks: a cold load is ready from disk before (and without) the
// server and resumes the shape from its stored cursor; an empty collection
// too; a must-refetch (409: a rotated shape, a changed `where` or column
// allowlist, a lost team) replaces the rows atomically, in memory and on
// disk; another `schemaVersion` drops the stored rows; a sealed column is
// stored as the ciphertext it arrived as; a deleted row leaves the disk.

import { readFileSync } from "node:fs"
import { createRequire } from "node:module"
import { afterEach, describe, expect, it } from "vitest"
import { createCollection } from "@tanstack/react-db"
import { electricCollectionOptions } from "@tanstack/electric-db-collection"
import { createBrowserWASQLitePersistence } from "@tanstack/browser-db-sqlite-persistence"
import SQLiteESMFactory from "@journeyapps/wa-sqlite/dist/wa-sqlite.mjs"
import * as SQLite from "@journeyapps/wa-sqlite"
import { onDiskOptions } from "./on-disk"

type Issue = { id: string; title: string; team: string }

// ── One account's database (what the OPFS worker is in a browser) ─────────

async function openDatabase() {
  const require = createRequire(import.meta.url)
  const wasmBinary = readFileSync(require.resolve(`@journeyapps/wa-sqlite/dist/wa-sqlite.wasm`))
  const sqlite3 = SQLite.Factory(await SQLiteESMFactory({ wasmBinary }))
  const db = await sqlite3.open_v2(`:memory:`)
  const statements: string[] = []
  const bindable = (value: unknown) =>
    value === undefined || value === null ? null : typeof value === `boolean` ? (value ? 1 : 0) : value instanceof Date ? value.toISOString() : value
  const execute = async <TRow = unknown>(sql: string, params: ReadonlyArray<unknown> = []): Promise<ReadonlyArray<TRow>> => {
    statements.push(sql)
    const rows: Record<string, unknown>[] = []
    for await (const statement of sqlite3.statements(db, sql)) {
      if (params.length > 0) sqlite3.bind_collection(statement, params.map(bindable) as never)
      const columns = sqlite3.column_names(statement)
      while ((await sqlite3.step(statement)) === SQLite.SQLITE_ROW) {
        const values = sqlite3.row(statement)
        rows.push(Object.fromEntries(columns.map((column, index) => [column, values[index]])))
      }
    }
    return rows as TRow[]
  }
  /** Every stored value of every collection table, as text. */
  const dump = async () => {
    const tables = await execute<{ name: string }>(`SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'c\\_%' ESCAPE '\\'`)
    const out: string[] = []
    for (const { name } of tables) for (const row of await execute<{ value: string }>(`SELECT value FROM "${name}"`)) out.push(String(row.value))
    return out
  }
  return { execute, statements, dump }
}

// ── The stand-in Electric server (the shape proxy + Electric) ─────────────

function electricServer(initial: Issue[]) {
  let handle = `h1`
  let rows = new Map(initial.map((row) => [row.id, row]))
  /** The shape log after the snapshot: one transaction per change. */
  let log: { offset: string; message: unknown }[] = []
  let reachable = true
  const requests: { offset: string | null; handle: string | null; live: boolean }[] = []
  const waiters = new Set<() => void>()
  const wake = () => {
    for (const waiter of [...waiters]) waiter()
  }
  const lastOffset = () => log.at(-1)?.offset ?? `0_0`
  const upToDate = { headers: { control: `up-to-date` } }
  const respond = (messages: unknown[], offset: string, extra: Record<string, string> = {}) =>
    new Response(JSON.stringify(messages), {
      status: 200,
      headers: {
        "content-type": `application/json`,
        "electric-handle": handle,
        "electric-offset": offset,
        "electric-schema": JSON.stringify({ id: { type: `text` }, title: { type: `text` }, team: { type: `text` } }),
        "electric-up-to-date": ``,
        ...extra,
      },
    })
  const fetchClient = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const url = new URL(String(input instanceof Request ? input.url : input))
    const offset = url.searchParams.get(`offset`)
    const asked = url.searchParams.get(`handle`)
    const live = url.searchParams.get(`live`) === `true`
    requests.push({ offset, handle: asked, live })
    if (!reachable) throw new TypeError(`Failed to fetch`)
    if (asked !== null && asked !== handle) {
      return new Response(JSON.stringify([{ headers: { control: `must-refetch` } }]), {
        status: 409,
        headers: { "content-type": `application/json`, "electric-handle": handle },
      })
    }
    if (offset === `-1`) {
      const snapshot = [...rows.values()].map((row) => ({ key: `"public"."issues"/"${row.id}"`, value: row, headers: { operation: `insert` } }))
      return respond([...snapshot, upToDate], lastOffset())
    }
    const after = () => log.filter((entry) => compare(entry.offset, offset ?? `0_0`) > 0)
    if (live && after().length === 0) {
      // A long-poll: until a change, the request's abort, or a short while.
      await new Promise<void>((resolve) => {
        const done = () => {
          waiters.delete(done)
          clearTimeout(timer)
          resolve()
        }
        const timer = setTimeout(done, 40)
        waiters.add(done)
        init?.signal?.addEventListener(`abort`, done, { once: true })
      })
      if (init?.signal?.aborted) throw Object.assign(new Error(`aborted`), { name: `AbortError` })
      if (!reachable) throw new TypeError(`Failed to fetch`)
    }
    return respond([...after().map((entry) => entry.message), upToDate], lastOffset(), { "electric-cursor": String(Date.now()) })
  }
  const change = (operation: `insert` | `update` | `delete`, row: Issue) => {
    if (operation === `delete`) rows.delete(row.id)
    else rows.set(row.id, row)
    const offset = `${log.length + 1}_0`
    log.push({ offset, message: { key: `"public"."issues"/"${row.id}"`, value: row, headers: { operation } } })
    wake()
  }
  return {
    fetchClient: fetchClient as typeof fetch,
    requests,
    change,
    /** The shape was rotated (its `where` or columns changed): new rows under a new handle. */
    rotate: (next: Issue[]) => {
      handle = `h${Number(handle.slice(1)) + 1}`
      rows = new Map(next.map((row) => [row.id, row]))
      log = []
      wake()
    },
    setReachable: (value: boolean) => {
      reachable = value
      wake()
    },
  }
}

function compare(a: string, b: string): number {
  const [aTx = 0, aOp = 0] = a.split(`_`).map(Number)
  const [bTx = 0, bOp = 0] = b.split(`_`).map(Number)
  return aTx - bTx || aOp - bOp
}

// ── A page load ───────────────────────────────────────────────────────────

const open: { cleanup: () => Promise<unknown> }[] = []
afterEach(async () => {
  await Promise.allSettled(open.splice(0).map((collection) => collection.cleanup()))
})

function page(database: Awaited<ReturnType<typeof openDatabase>>, server: ReturnType<typeof electricServer>, schemaVersion = 1) {
  const persistence = createBrowserWASQLitePersistence({ database: { execute: database.execute } })
  const collection = createCollection(
    onDiskOptions(
      electricCollectionOptions<Issue>({
        id: `issues`,
        gcTime: 0,
        shapeOptions: { url: `http://electric.test/api/shapes/issues`, fetchClient: server.fetchClient },
        getKey: (item) => item.id,
      }),
      persistence,
      schemaVersion
    )
  )
  open.push(collection)
  const titles = () => [...collection.values()].map((row) => row.title).sort()
  return { collection, titles }
}

const until = async (check: () => boolean, ms = 3000) => {
  const deadline = Date.now() + ms
  while (!check()) {
    if (Date.now() > deadline) throw new Error(`timed out`)
    await new Promise((resolve) => setTimeout(resolve, 10))
  }
}
const settled = (ms = 150) => new Promise((resolve) => setTimeout(resolve, ms))

const seed: Issue[] = [
  { id: `1`, title: `One`, team: `a` },
  { id: `2`, title: `Two`, team: `a` },
  { id: `3`, title: `Three of team B`, team: `b` },
]

describe(`a collection on disk`, () => {
  it(`COLD LOAD: ready from disk with the server unreachable, then resumes from the stored cursor`, async () => {
    const database = await openDatabase()
    const server = electricServer(seed)
    const first = page(database, server)
    await first.collection.preload()
    expect(first.titles()).toEqual([`One`, `Three of team B`, `Two`])
    server.change(`update`, { id: `1`, title: `One, edited`, team: `a` })
    await until(() => first.titles().includes(`One, edited`))
    await settled()
    await first.collection.cleanup()

    // The next page load, offline.
    server.setReachable(false)
    server.requests.length = 0
    const second = page(database, server)
    await second.collection.preload()
    expect(second.collection.status).toBe(`ready`)
    expect(second.titles()).toEqual([`One, edited`, `Three of team B`, `Two`])
    // It asked from where the stored rows end, never for a new snapshot.
    await until(() => server.requests.length > 0)
    expect(server.requests.every((request) => request.offset === `1_0` && request.handle === `h1`)).toBe(true)

    // Back online: what changed meanwhile arrives over the stored rows.
    server.change(`insert`, { id: `4`, title: `Four`, team: `a` })
    server.setReachable(true)
    await until(() => second.titles().includes(`Four`), 15_000)
    expect(server.requests.some((request) => request.offset === `-1`)).toBe(false)
  }, 30_000)

  it(`an EMPTY collection is ready from disk too (its cursor vouches for it)`, async () => {
    const database = await openDatabase()
    const server = electricServer([])
    const first = page(database, server)
    await first.collection.preload()
    await settled()
    await first.collection.cleanup()

    server.setReachable(false)
    const second = page(database, server)
    await second.collection.preload()
    expect(second.collection.status).toBe(`ready`)
    expect(second.titles()).toEqual([])
  })

  it(`a collection never synced is NOT ready offline (nothing vouches for "empty")`, async () => {
    const database = await openDatabase()
    const server = electricServer(seed)
    server.setReachable(false)
    const only = page(database, server)
    void only.collection.preload().catch(() => undefined)
    await settled(300)
    expect(only.collection.status).not.toBe(`ready`)
  })

  it(`MUST-REFETCH (a lost team, a changed allowlist): the rows are replaced atomically, in memory and on disk`, async () => {
    const database = await openDatabase()
    const server = electricServer(seed)
    const first = page(database, server)
    await first.collection.preload()
    await settled()
    await first.collection.cleanup()

    // The person lost team B while away: the shape's `where` changed, the
    // stored cursor names a handle that is gone.
    server.rotate(seed.filter((row) => row.team === `a`))
    server.requests.length = 0
    const second = page(database, server)
    const sizes: number[] = []
    second.collection.subscribeChanges(() => void sizes.push(second.collection.size))
    await second.collection.preload()
    // Painted from disk first (the lost team's row still there)...
    expect(second.titles()).toEqual([`One`, `Three of team B`, `Two`])
    // ...the stored cursor is answered with 409, and the new snapshot replaces the rows.
    await until(() => !second.titles().includes(`Three of team B`))
    expect(second.titles()).toEqual([`One`, `Two`])
    expect(server.requests[0]).toMatchObject({ offset: `0_0`, handle: `h1` })
    // Never an empty or half-replaced collection in between.
    expect(sizes.every((size) => size >= 2)).toBe(true)
    await settled()
    await second.collection.cleanup()

    // On disk too: the next offline load has no row of the lost team.
    server.setReachable(false)
    const third = page(database, server)
    await third.collection.preload()
    expect(third.titles()).toEqual([`One`, `Two`])
    expect((await database.dump()).join(`\n`)).not.toContain(`Three of team B`)
  }, 30_000)

  it(`SCHEMA CHANGE: another schemaVersion drops the stored rows and syncs afresh`, async () => {
    const database = await openDatabase()
    const server = electricServer(seed)
    const first = page(database, server, 1)
    await first.collection.preload()
    await settled()
    await first.collection.cleanup()

    // The build reads other columns now. Offline: nothing stale is served.
    server.setReachable(false)
    const offline = page(database, server, 2)
    void offline.collection.preload().catch(() => undefined)
    await settled(300)
    expect(offline.titles()).toEqual([])
    expect(offline.collection.status).not.toBe(`ready`)
    await offline.collection.cleanup()

    // Online: a new snapshot (offset -1), not the stored cursor.
    server.setReachable(true)
    server.requests.length = 0
    const online = page(database, server, 2)
    await online.collection.preload()
    expect(online.titles()).toEqual([`One`, `Three of team B`, `Two`])
    expect(server.requests[0]).toMatchObject({ offset: `-1`, handle: null })
  }, 30_000)

  it(`SEALED columns stay sealed on disk: a row is stored as it was delivered`, async () => {
    const sealed = `exp-sealed:v1:8f3a9c0d:Zm9vYmFyYmF6cXV4`
    const database = await openDatabase()
    const server = electricServer([{ id: `1`, title: sealed, team: `a` }])
    const first = page(database, server)
    await first.collection.preload()
    await settled()
    const stored = (await database.dump()).join(`\n`)
    expect(stored).toContain(sealed)
    expect(first.collection.get(`1`)?.title).toBe(sealed)
    await first.collection.cleanup()

    server.setReachable(false)
    const second = page(database, server)
    await second.collection.preload()
    expect(second.collection.get(`1`)?.title).toBe(sealed)
  })

  it(`GROWTH: the disk mirrors the shape (a deleted row leaves it too)`, async () => {
    const database = await openDatabase()
    const server = electricServer(seed)
    const only = page(database, server)
    await only.collection.preload()
    await settled()
    expect((await database.dump()).join(`\n`)).toContain(`Three of team B`)
    server.change(`delete`, seed[2]!)
    await until(() => !only.titles().includes(`Three of team B`))
    await settled()
    const stored = await database.dump()
    expect(stored.join(`\n`)).not.toContain(`Three of team B`)
    expect(stored).toHaveLength(2)
  }, 30_000)
})
