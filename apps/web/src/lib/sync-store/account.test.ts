// @vitest-environment node
// #EXP-2245: whose synced rows are on disk (account.ts). One database per
// account under `exp-sync/<account dir>/` (#EXP-2266: `storeDirOf`); a page life is bound to the account
// it opened; another account anywhere on the browser starts the page over;
// a sign-out deletes every account's files, a session expiry none; a browser
// that cannot keep a store plans none and remembers a failed open.

import { beforeEach, describe, expect, it, vi } from "vitest"
import {
  deleteSyncStores,
  IN_MEMORY,
  noteSessionElsewhere,
  recoverSyncStore,
  reportSyncStoreGrowth,
  resetSyncStoreForTest,
  schemaVersionOf,
  sealSyncStore,
  setSyncStoreAccount,
  signOutSyncStore,
  STORED_KEY,
  storeDirOf,
  syncStoreDatabase,
  syncStorePlanned,
  syncStoreStats,
  UNAVAILABLE_KEY,
  UNAVAILABLE_RETRY_MS,
  validStoreAccount,
  watchPageRestore,
  whenSyncStoreAccount,
  type StoreDir,
  type SyncStoreEnv,
} from "./account"

/** One OPFS: directory path → entry names; `held` paths refuse removal. */
function memoryOpfs(files: string[] = []) {
  const dirs = new Map<string, Set<string>>([[``, new Set()]])
  const sizes = new Map<string, number>()
  const held = new Set<string>()
  const addFile = (path: string, size = 10) => {
    const parts = path.split(`/`)
    for (let i = 0; i < parts.length; i++) {
      const parent = parts.slice(0, i).join(`/`)
      if (!dirs.has(parent)) dirs.set(parent, new Set())
      dirs.get(parent)!.add(parts[i]!)
    }
    sizes.set(path, size)
  }
  files.forEach((file) => addFile(file))
  const dir = (path: string): StoreDir => ({
    async getDirectoryHandle(name, options) {
      const child = path ? `${path}/${name}` : name
      if (!dirs.has(child)) {
        if (!options?.create) throw Object.assign(new Error(`missing`), { name: `NotFoundError` })
        dirs.set(child, new Set())
        dirs.get(path)!.add(name)
      }
      return dir(child)
    },
    async removeEntry(name) {
      const child = path ? `${path}/${name}` : name
      if (!dirs.get(path)?.has(name)) throw Object.assign(new Error(`missing`), { name: `NotFoundError` })
      if ([...held].some((path) => path === child || path.startsWith(`${child}/`))) {
        throw Object.assign(new Error(`in use`), { name: `NoModificationAllowedError` })
      }
      for (const key of [...dirs.keys()]) if (key === child || key.startsWith(`${child}/`)) dirs.delete(key)
      for (const key of [...sizes.keys()]) if (key.startsWith(`${child}/`)) sizes.delete(key)
      dirs.get(path)!.delete(name)
    },
    async *entries() {
      for (const name of dirs.get(path) ?? []) {
        const child = path ? `${path}/${name}` : name
        const isDir = dirs.has(child)
        yield [name, isDir ? { kind: `directory` } : { kind: `file`, getFile: async () => ({ size: sizes.get(child) ?? 0 }) }] as [string, { kind: string }]
      }
    },
  })
  return { root: () => Promise.resolve(dir(``)), dirs, held, addFile, accounts: () => [...(dirs.get(`exp-sync`) ?? [])].sort() }
}

function keyValue(initial: Record<string, string> = {}) {
  const values = new Map(Object.entries(initial))
  return {
    values,
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value),
    removeItem: (key: string) => void values.delete(key),
  }
}

function setup(options: { files?: string[]; openFails?: boolean; local?: Record<string, string>; locks?: Set<string> } = {}) {
  const opfs = memoryOpfs(options.files)
  const local = keyValue(options.local)
  const session = keyValue()
  const database = { execute: vi.fn(async () => [{ ok: 1 }]), close: vi.fn(async () => undefined) }
  const open = vi.fn(async (path: string) => {
    if (options.openFails) throw new Error(`no sync access handles`)
    opfs.addFile(path, 4096)
    return database
  })
  const hide: (() => void)[] = []
  const locks = options.locks ?? new Set<string>()
  const env: SyncStoreEnv = {
    root: opfs.root,
    capable: true,
    open: open as unknown as SyncStoreEnv[`open`],
    onHide: (listener) => void hide.push(listener),
    own: async (name) => {
      if (locks.has(name)) return false
      locks.add(name)
      return true
    },
    reload: vi.fn(),
    local,
    session,
    now: () => 1_000_000_000_000,
    tries: 2,
    backoffMs: 0,
    accountWaitMs: 5,
    sealRetryMs: 0,
  }
  resetSyncStoreForTest(env)
  return { opfs, local, session, database, open, env, locks, hide: () => hide.forEach((listener) => listener()), reload: env.reload as ReturnType<typeof vi.fn> }
}

/** #EXP-2266: each account's directory. */
const ALICE = storeDirOf(`alice`)
const BOB = storeDirOf(`bob`)
const CAROL = storeDirOf(`carol`)

beforeEach(() => vi.restoreAllMocks())

describe(`the plan (OPFS unavailable = today's in-memory collections)`, () => {
  it(`plans a store where the browser has what it needs`, () => {
    const { env } = setup()
    expect(syncStorePlanned(env)).toBe(true)
  })

  it.each([
    [`no OPFS`, { root: undefined }],
    [`no workers, locks or secure context`, { capable: false }],
    [`localStorage blocked`, { local: null }],
    [`sessionStorage blocked`, { session: null }],
  ] as const)(`plans none: %s`, (_name, missing) => {
    const { env } = setup()
    expect(syncStorePlanned({ ...env, ...missing })).toBe(false)
  })

  it(`a failed open (a private window) is remembered, the page starts over once, and the next load plans none`, async () => {
    const { env, local, reload } = setup({ openFails: true })
    vi.spyOn(console, `warn`).mockImplementation(() => {})
    setSyncStoreAccount(`alice`)
    await expect(syncStoreDatabase.execute(`SELECT 1`)).rejects.toThrow(`no sync access handles`)
    expect(local.values.get(UNAVAILABLE_KEY)).toBe(`1000000000000`)
    expect(reload).toHaveBeenCalledTimes(1)
    expect(syncStorePlanned(env)).toBe(false)
    // The crash that follows under the collections does not reload again.
    await recoverSyncStore()
    expect(reload).toHaveBeenCalledTimes(1)
  })

  it(`tries a failed browser again after a week`, () => {
    const { env } = setup({ local: { [UNAVAILABLE_KEY]: String(1_000_000_000_000 - UNAVAILABLE_RETRY_MS - 1) } })
    expect(syncStorePlanned(env)).toBe(true)
    expect(env.local!.getItem(UNAVAILABLE_KEY)).toBeNull()
  })
})

describe(`one store per account`, () => {
  it(`opens the signed-in account's own file once, at sign-in`, async () => {
    const { open, database } = setup()
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`, [1])
    await syncStoreDatabase.execute(`SELECT 2`)
    expect(open).toHaveBeenCalledTimes(1)
    expect(open).toHaveBeenCalledWith(`exp-sync/${ALICE}/rows.sqlite`)
    expect(database.execute).toHaveBeenCalledWith(`SELECT 1`, [1])
  })

  // #EXP-2266: wa-sqlite's OPFS VFS (mxPathname 64) opens a database name of
  // at most 56 characters; `exp-sync/<36-character uuid>/rows.sqlite` is 57,
  // so a placeholder member's store never opened. Every id gets a short,
  // fixed-length directory.
  it(`any account id opens a database name the OPFS VFS accepts`, async () => {
    for (const id of [`ptobS12jrytMAoSNc7Jzi33t3aS8ucan`, `6f4f865b-aff9-49f0-af91-dbb5c6f1c269`, `x`.repeat(255)]) {
      const { open } = setup()
      setSyncStoreAccount(id)
      await syncStoreDatabase.execute(`SELECT 1`)
      const path = open.mock.calls[0]![0] as string
      expect(path.length).toBeLessThanOrEqual(56)
      expect(path).toBe(`exp-sync/${storeDirOf(id)}/rows.sqlite`)
    }
    expect(storeDirOf(`alice`)).not.toBe(storeDirOf(`alicf`))
    expect(storeDirOf(`alice`)).toBe(storeDirOf(`alice`))
  })

  it(`a statement waits to learn who is signed in`, async () => {
    const { open } = setup()
    const pending = syncStoreDatabase.execute(`SELECT 1`)
    expect(open).not.toHaveBeenCalled()
    setSyncStoreAccount(`alice`)
    await pending
    expect(open).toHaveBeenCalledWith(`exp-sync/${ALICE}/rows.sqlite`)
  })

  it(`a page nobody signs in on keeps nobody's (empty) store`, async () => {
    const { open } = setup()
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(open).toHaveBeenCalledWith(`exp-sync/_nobody/rows.sqlite`)
  })

  it(`an account id that could leave its directory gets no store of its own`, async () => {
    expect(validStoreAccount(`ptobS12jrytMAoSNc7Jzi33t3aS8ucan`)).toBe(true)
    for (const bad of [`..`, `.`, `a/b`, `a\\b`, ``, `_nobody`]) expect(validStoreAccount(bad)).toBe(false)
    const { open } = setup()
    setSyncStoreAccount(`../bob`)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(open).toHaveBeenCalledWith(`exp-sync/_nobody/rows.sqlite`)
  })

  it(`ACCOUNT SWITCH: opening one account's store deletes every other account's files`, async () => {
    const { opfs } = setup({ files: [`exp-sync/${ALICE}/rows.sqlite`, `exp-sync/${ALICE}/rows.sqlite-journal`, `exp-sync/${CAROL}/rows.sqlite`, `chat-store/alice/x`] })
    setSyncStoreAccount(`bob`)
    await syncStoreDatabase.execute(`SELECT 1`)
    await vi.waitFor(() => expect(opfs.accounts()).toEqual([BOB]))
    // Nothing outside the store's own directory is touched.
    expect(opfs.dirs.has(`chat-store/alice`)).toBe(true)
  })

  it(`ACCOUNT SWITCH in one page life: another person on a page bound to someone's store starts it over`, async () => {
    const { reload } = setup()
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    // A session expiry: nothing is deleted, nothing reloads.
    setSyncStoreAccount(null)
    expect(reload).not.toHaveBeenCalled()
    // The same person again: the page goes on.
    setSyncStoreAccount(`alice`)
    expect(reload).not.toHaveBeenCalled()
    setSyncStoreAccount(`bob`)
    expect(reload).toHaveBeenCalledTimes(1)
  })

  it(`SEVERAL TABS: a sign-out or another sign-in in any tab starts this page over`, async () => {
    const { reload } = setup()
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    noteSessionElsewhere(`alice`)
    expect(reload).not.toHaveBeenCalled()
    noteSessionElsewhere(null)
    expect(reload).toHaveBeenCalledTimes(1)
    // Once is enough.
    noteSessionElsewhere(`bob`)
    expect(reload).toHaveBeenCalledTimes(1)
  })

  it(`SEVERAL TABS: one tab owns the account's file, every other tab's store is in memory`, async () => {
    const locks = new Set<string>()
    const first = setup({ locks })
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(first.open).toHaveBeenCalledWith(`exp-sync/${ALICE}/rows.sqlite`)
    expect(locks.has(`exp-sync-store:alice`)).toBe(true)
    // A second tab of the same browser (the lock is taken).
    const second = setup({ locks, files: [`exp-sync/${ALICE}/rows.sqlite`, `exp-sync/${CAROL}/rows.sqlite`] })
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(second.open).toHaveBeenCalledTimes(1)
    expect(second.open).toHaveBeenCalledWith(IN_MEMORY)
    // It deletes nobody's files and has nothing on disk to report or wipe.
    expect(second.opfs.accounts()).toEqual([ALICE, CAROL].sort())
    expect(await syncStoreStats(second.env)).toBeNull()
    await recoverSyncStore()
    expect(second.opfs.accounts()).toEqual([ALICE, CAROL].sort())
    expect(second.reload).toHaveBeenCalledTimes(1)
    // The owner is gone: the next page load owns the file.
    locks.clear()
    const third = setup({ locks })
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(third.open).toHaveBeenCalledWith(`exp-sync/${ALICE}/rows.sqlite`)
  })

  it(`a page that opened no store ignores the other tabs`, () => {
    const { reload } = setup()
    noteSessionElsewhere(`bob`)
    expect(reload).not.toHaveBeenCalled()
  })

  it(`tells its listeners the moment somebody is known to be signed in`, () => {
    setup()
    const early = vi.fn()
    whenSyncStoreAccount(early)
    expect(early).not.toHaveBeenCalled()
    setSyncStoreAccount(null)
    expect(early).not.toHaveBeenCalled()
    setSyncStoreAccount(`alice`)
    expect(early).toHaveBeenCalledWith(`alice`)
    const late = vi.fn()
    whenSyncStoreAccount(late)
    expect(late).toHaveBeenCalledWith(`alice`)
  })
})

describe(`the first fill (a file nobody vouches for)`, () => {
  it(`starts empty and unflushed, and is vouched for once sealed`, async () => {
    const { open, database, local, opfs } = setup({ files: [`exp-sync/${ALICE}/rows.sqlite`, `exp-sync/${ALICE}/rows.sqlite-journal`] })
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    // What was there (a fill that never finished) is gone before the open.
    expect([...(opfs.dirs.get(`exp-sync/${ALICE}`) ?? [])]).toEqual([`rows.sqlite`])
    expect(open).toHaveBeenCalledWith(`exp-sync/${ALICE}/rows.sqlite`)
    expect(database.execute.mock.calls[0]).toEqual([`PRAGMA synchronous=OFF`])
    expect(local.getItem(STORED_KEY)).toBeNull()
    expect(await sealSyncStore()).toBe(true)
    const sent = database.execute.mock.calls.map((call) => (call as unknown[])[0] as string)
    expect(sent.slice(-2)).toEqual([`PRAGMA synchronous=FULL`, `INSERT OR REPLACE INTO exp_sync_seal (id, sealed_at) VALUES (1, ?)`])
    expect(local.getItem(STORED_KEY)).toBe(`alice`)
    // Once.
    expect(await sealSyncStore()).toBe(false)
  })

  it(`a vouched-for file opens as it is, flushed`, async () => {
    const { database, opfs } = setup({ files: [`exp-sync/${ALICE}/rows.sqlite`, `exp-sync/${ALICE}/kept`], local: { [STORED_KEY]: `alice` } })
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect([...(opfs.dirs.get(`exp-sync/${ALICE}`) ?? [])].sort()).toEqual([`kept`, `rows.sqlite`])
    expect(database.execute.mock.calls).toEqual([[`SELECT 1`, undefined]])
    expect(await sealSyncStore()).toBe(false)
  })

  it(`someone else's voucher is no voucher`, async () => {
    const { database, local } = setup({ files: [`exp-sync/${BOB}/rows.sqlite`], local: { [STORED_KEY]: `alice` } })
    setSyncStoreAccount(`bob`)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(database.execute.mock.calls[0]).toEqual([`PRAGMA synchronous=OFF`])
    expect(local.getItem(STORED_KEY)).toBeNull()
  })

  it(`the seal waits for the library to be between transactions`, async () => {
    const { database, local } = setup()
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`BEGIN IMMEDIATE`)
    const sealed = sealSyncStore()
    await new Promise((resolve) => setTimeout(resolve, 5))
    expect(database.execute).not.toHaveBeenCalledWith(`PRAGMA synchronous=FULL`)
    // A savepoint's rollback is not the transaction's end.
    await syncStoreDatabase.execute(`ROLLBACK TO SAVEPOINT tsdb_sp_1`)
    await new Promise((resolve) => setTimeout(resolve, 5))
    expect(database.execute).not.toHaveBeenCalledWith(`PRAGMA synchronous=FULL`)
    await syncStoreDatabase.execute(`COMMIT`)
    expect(await sealed).toBe(true)
    expect(local.getItem(STORED_KEY)).toBe(`alice`)
  })

  it(`a seal the database refuses is tried again`, async () => {
    const { database, local } = setup()
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    database.execute.mockRejectedValueOnce(new Error(`Safety level may not be changed inside a transaction`))
    expect(await sealSyncStore()).toBe(true)
    expect(local.getItem(STORED_KEY)).toBe(`alice`)
  })

  it(`a tab whose store is in memory and a page nobody signed in on fill nothing`, async () => {
    const locks = new Set([`exp-sync-store:alice`])
    const second = setup({ locks })
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(second.database.execute.mock.calls).toEqual([[`SELECT 1`, undefined]])
    expect(await sealSyncStore()).toBe(false)
    const nobody = setup()
    setSyncStoreAccount(null)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(nobody.database.execute.mock.calls).toEqual([[`SELECT 1`, undefined]])
  })

  it(`a file that would not go is opened as it is and never vouched for by this page`, async () => {
    const { database, opfs } = setup({ files: [`exp-sync/${ALICE}/rows.sqlite`] })
    opfs.held.add(`exp-sync/${ALICE}`)
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(database.execute.mock.calls).toEqual([[`SELECT 1`, undefined]])
    expect(await sealSyncStore()).toBe(false)
  })

  it(`a sign-out and a broken store take the voucher with them`, async () => {
    const first = setup({ local: { [STORED_KEY]: `alice` }, files: [`exp-sync/${ALICE}/rows.sqlite`] })
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    await signOutSyncStore()
    expect(first.local.getItem(STORED_KEY)).toBeNull()
    const second = setup({ local: { [STORED_KEY]: `alice` }, files: [`exp-sync/${ALICE}/rows.sqlite`] })
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    await recoverSyncStore(`issues`, new Error(`disk full`))
    expect(second.local.getItem(STORED_KEY)).toBeNull()
  })
})

describe(`leaving`, () => {
  it(`SIGN-OUT: the store closes and every account's files go`, async () => {
    const { opfs, database, reload } = setup({ files: [`exp-sync/${CAROL}/rows.sqlite`] })
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(opfs.accounts()).toContain(ALICE)
    await signOutSyncStore()
    expect(database.close).toHaveBeenCalledTimes(1)
    expect(opfs.accounts()).toEqual([])
    // The caller leaves by a full page load; nothing here reloads, and the
    // collections breaking under the closed store recover nothing.
    await recoverSyncStore()
    noteSessionElsewhere(null)
    expect(reload).not.toHaveBeenCalled()
  })

  it(`SIGN-OUT with the files still held by another tab: tried again, then left for the next sign-in to delete`, async () => {
    const { opfs } = setup()
    vi.spyOn(console, `warn`).mockImplementation(() => {})
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    opfs.held.add(`exp-sync/${ALICE}/rows.sqlite`)
    await signOutSyncStore()
    expect(opfs.accounts()).toEqual([ALICE])
    // Bob signs in on the next page life (the other tab is gone by then).
    opfs.held.clear()
    const { env } = { env: { ...setupEnvOver(opfs) } }
    resetSyncStoreForTest(env)
    setSyncStoreAccount(`bob`)
    await syncStoreDatabase.execute(`SELECT 1`)
    await vi.waitFor(() => expect(opfs.accounts()).toEqual([BOB]))
  })

  it(`SESSION EXPIRY: the files stay for the same person's next sign-in`, async () => {
    const { opfs } = setup()
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    setSyncStoreAccount(null)
    expect(opfs.accounts()).toEqual([ALICE])
  })

  it(`deleteSyncStores keeps one account and reports what would not go`, async () => {
    const { opfs, env } = setup({ files: [`exp-sync/${ALICE}/rows.sqlite`, `exp-sync/${BOB}/rows.sqlite`, `exp-sync/${CAROL}/rows.sqlite`] })
    opfs.held.add(`exp-sync/${CAROL}/rows.sqlite`)
    expect(await deleteSyncStores(ALICE, env)).toEqual([CAROL])
    expect(opfs.accounts()).toEqual([ALICE, CAROL].sort())
  })
})

describe(`a store that breaks`, () => {
  it(`a crashed collection deletes this page's files and starts over once; a second crash gives the store up`, async () => {
    const { opfs, env, reload, local, locks } = setup()
    vi.spyOn(console, `warn`).mockImplementation(() => {})
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    await recoverSyncStore(`issues`, new Error(`disk I/O error`))
    expect(opfs.accounts()).toEqual([])
    expect(reload).toHaveBeenCalledTimes(1)
    expect(syncStorePlanned(env)).toBe(true)
    // The reloaded page (same tab: its sessionStorage remembers) breaks again.
    locks.clear()
    resetSyncStoreForTest(env)
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    await recoverSyncStore()
    expect(reload).toHaveBeenCalledTimes(2)
    expect(local.values.has(UNAVAILABLE_KEY)).toBe(true)
    expect(syncStorePlanned(env)).toBe(false)
  })

  it(`a page being left breaks its store by design: nothing is deleted, nothing reloads`, async () => {
    const { opfs, reload, session, hide } = setup()
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    hide()
    await recoverSyncStore()
    expect(opfs.accounts()).toEqual([ALICE])
    expect(reload).not.toHaveBeenCalled()
    expect(session.values.size).toBe(0)
  })

  it(`a page restored from the back/forward cache starts over (its worker is gone)`, async () => {
    const { reload } = setup()
    let pageshow: ((event: { persisted: boolean }) => void) | undefined
    watchPageRestore({ addEventListener: ((_type: string, listener: never) => (pageshow = listener)) as never })
    pageshow!({ persisted: true })
    expect(reload).not.toHaveBeenCalled()
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    pageshow!({ persisted: false })
    expect(reload).not.toHaveBeenCalled()
    pageshow!({ persisted: true })
    expect(reload).toHaveBeenCalledTimes(1)
  })
})

describe(`growth`, () => {
  it(`reports the account's bytes against the origin's quota, and says so past half of it`, async () => {
    const { env } = setup()
    setSyncStoreAccount(`alice`)
    await syncStoreDatabase.execute(`SELECT 1`)
    expect(await syncStoreStats(env, async () => ({ usage: 9000, quota: 100_000 }))).toEqual({
      account: `alice`,
      storeBytes: 4096,
      usageBytes: 9000,
      quotaBytes: 100_000,
    })
    const warn = vi.spyOn(console, `warn`).mockImplementation(() => {})
    await reportSyncStoreGrowth(env, async () => ({ usage: 9000, quota: 100_000 }))
    expect(warn).not.toHaveBeenCalled()
    await reportSyncStoreGrowth(env, async () => ({ usage: 5000, quota: 6000 }))
    expect(warn).toHaveBeenCalledTimes(1)
  })

  it(`nothing to report before a store opened`, async () => {
    const { env } = setup()
    expect(await syncStoreStats(env)).toBeNull()
  })
})

describe(`schemaVersionOf`, () => {
  it(`is stable for the same columns and differs when one is added, dropped or renamed`, () => {
    const base = schemaVersionOf(`1:createdAt,id,title`)
    expect(schemaVersionOf(`1:createdAt,id,title`)).toBe(base)
    expect(Number.isInteger(base) && base > 0).toBe(true)
    for (const other of [`1:createdAt,id,title,priority`, `1:createdAt,id`, `1:createdAt,id,name`, `2:createdAt,id,title`]) {
      expect(schemaVersionOf(other)).not.toBe(base)
    }
  })
})

/** A fresh page life over the same OPFS (a reload). */
function setupEnvOver(opfs: ReturnType<typeof memoryOpfs>): SyncStoreEnv {
  return {
    root: opfs.root,
    capable: true,
    open: async (path) => {
      opfs.addFile(path, 4096)
      return { execute: async () => [], close: async () => undefined }
    },
    onHide: () => undefined,
    own: async () => true,
    reload: vi.fn(),
    local: keyValue(),
    session: keyValue(),
    now: () => 1_000_000_000_000,
    tries: 2,
    backoffMs: 0,
    accountWaitMs: 5,
  }
}
