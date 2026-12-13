// #EXP-2245: whose synced rows are on disk. The store is ONE SQLite database
// per signed-in account in the browser's private file system (OPFS):
// `exp-sync/<account dir>/rows.sqlite` (`storeDirOf`), written by TanStack DB's persisted
// collections (`@tanstack/browser-db-sqlite-persistence`: wa-sqlite in a
// worker). It holds every eager synced collection's rows exactly as their
// shape delivered them (a sealed column stays the ciphertext it arrived as;
// nothing here opens one) and each shape's cursor, so a cold load paints
// from disk and the shape resumes.
//
// The collections are module-level and exist before anyone is signed in, so
// what they are given is ONE lazy database handle (`syncStoreDatabase`): its
// first statement waits until the tab knows who is signed in, then opens
// that account's file. A page life is bound to the ONE account it opened:
//
// * another account turns up in this tab, or in any other tab of the browser
//   (the tabs share the session cookie; `noteSessionElsewhere`): the page
//   starts over, so no row crosses from one person's store to another's;
// * every OTHER account's files are deleted when an account's store opens
//   (an account switch on a shared browser);
// * a DELIBERATE sign-out (`signOutSyncStore`) closes the store and deletes
//   every account's files; the caller then leaves by a full page load;
// * a session expiry deletes nothing: the files stay for the same person's
//   next sign-in, and go when anyone else signs in.
//
// SEVERAL TABS: ONE tab at a time owns an account's file (the Web Lock
// `exp-sync-store:<user id>`, held for the page life); it alone reads and
// writes it. Every other tab of the browser runs the same collections over
// a private IN-MEMORY database: it syncs from the server as before, keeps
// nothing, and can neither see nor disturb the owner's file. A page loaded
// once the owner is gone becomes the owner and resumes from what is stored.
// (The library's own multi-tab coordinator shares one file between tabs; a
// tab that closed took the other tabs' collections down with it, so no file
// is shared here.)
//
// THE FIRST FILL: a file nobody vouches for yet (`exp.sync.stored` names no
// one, or someone else: a first sign-in on this browser, the load after a
// sign-out) holds nothing worth keeping, and creating its tables with every
// statement flushed to disk made the first sync wait for the store, one
// collection after the other (~140 ms each, 37 of them). So such a file is
// deleted and opened afresh with `PRAGMA synchronous=OFF`: its setup and the
// first rows cost no flush and the network sync runs beside it. Once the
// collections have synced (`sealSyncStore`) the file goes back to
// `synchronous=FULL`, one flushed write makes everything before it durable,
// and only then is the account named in `exp.sync.stored`. A page that went
// away before that (or a crash, a power cut) leaves an unvouched file: the
// next load deletes it and fills a new one, so a file written without
// flushes is never read back.
//
// NO STORE: `syncStorePlanned()` answers false where the browser cannot keep
// one (no OPFS, no workers, an insecure context, or an open that failed
// before: private windows of some browsers), and the collections are then
// created without persistence at all: they sync in memory, as before.

/** The OPFS directory of every account's store. */
export const SYNC_STORE_DIR = `exp-sync`
const DB_FILE = `rows.sqlite`
/** What a tab that does not own the account's file opens instead. */
export const IN_MEMORY = `:memory:`
/** How long a page waits for the file's lock (a reload: the page before
 *  this one is still letting go of it). */
const OWNER_WAIT_MS = 250
/** The directory of a page nobody is signed in on (its shapes are empty). */
const NOBODY = `_nobody`
/** An open that takes longer is a failed open. */
const OPEN_TIMEOUT_MS = 15_000
/** How long a statement waits to learn who is signed in. */
const ACCOUNT_WAIT_MS = 5_000
/** localStorage: this browser failed to open a store at this epoch ms. */
export const UNAVAILABLE_KEY = `exp.sync.unavailable`
/** A failed browser is tried again after this long. */
export const UNAVAILABLE_RETRY_MS = 7 * 24 * 3_600_000
/** localStorage: the account whose file was filled and flushed
 *  (`sealSyncStore`); any other file is filled afresh. */
export const STORED_KEY = `exp.sync.stored`
/** The seal's one row: written flushed, after the first fill. */
const SEAL_TABLE = `CREATE TABLE IF NOT EXISTS exp_sync_seal (id INTEGER PRIMARY KEY, sealed_at INTEGER NOT NULL)`
const SEAL_ROW = `INSERT OR REPLACE INTO exp_sync_seal (id, sealed_at) VALUES (1, ?)`
/** How often the seal waits for the library to be between transactions. */
const SEAL_TRIES = 200
const SEAL_RETRY_MS = 25
/** sessionStorage: this tab already started over for the store once. */
const RECOVERED_KEY = `exp.sync.recovered`

export interface SyncStoreDatabase {
  execute: <TRow = unknown>(sql: string, params?: ReadonlyArray<unknown>) => Promise<ReadonlyArray<TRow>>
  close?: () => Promise<void> | void
}

/** The slice of an OPFS directory handle the store's file rules use. */
export type StoreDir = {
  getDirectoryHandle(name: string, options?: { create?: boolean }): Promise<StoreDir>
  removeEntry(name: string, options?: { recursive?: boolean }): Promise<void>
  entries(): AsyncIterable<[string, { kind: string }]>
}

type KeyValue = Pick<Storage, `getItem` | `setItem` | `removeItem`>

export interface SyncStoreEnv {
  /** The OPFS root, or undefined where the browser has none. */
  root: (() => Promise<StoreDir>) | undefined
  /** Whether the browser has what the library's worker needs. */
  capable: boolean
  /** Opens the database file at `path` (the library, loaded on demand). */
  open: (path: string) => Promise<SyncStoreDatabase>
  /** Calls `listener` when the page is being left (`pagehide`). */
  onHide: (listener: () => void) => void
  /** Takes the Web Lock `name` for the page life; false if another tab
   *  still holds it after `waitMs`. */
  own: (name: string, waitMs: number) => Promise<boolean>
  reload: () => void
  local: KeyValue | null
  session: KeyValue | null
  now: () => number
  tries?: number
  backoffMs?: number
  accountWaitMs?: number
  sealRetryMs?: number
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

/** A point on the page's timeline (the cold-load probe reads these). */
export function mark(name: string): void {
  try {
    performance.mark(name)
  } catch {
    // no timeline here
  }
}

/** A stable positive integer for `text` (a persisted `schemaVersion`). */
export function schemaVersionOf(text: string): number {
  let hash = 0x811c9dc5
  for (let index = 0; index < text.length; index++) {
    hash ^= text.charCodeAt(index)
    hash = Math.imul(hash, 0x01000193)
  }
  return (hash >>> 0) || 1
}

/** #EXP-2266: an account's directory: a fixed 17 characters whatever the id.
 *  wa-sqlite's OPFS VFS (mxPathname 64) opens a database name of at most 56
 *  characters, and `exp-sync/<36-character uuid>/rows.sqlite` is 57: a
 *  placeholder member's store never opened. Two FNV-1a hashes (64 bits); a
 *  collision still finds the file unvouched (`exp.sync.stored` names the
 *  account, not the directory) and fills it afresh. */
export function storeDirOf(account: string): string {
  if (account === NOBODY) return NOBODY
  const fnv = (seed: number) => {
    let hash = seed
    for (let index = 0; index < account.length; index++) {
      hash ^= account.charCodeAt(index)
      hash = Math.imul(hash, 0x01000193)
    }
    return (hash >>> 0).toString(16).padStart(8, `0`)
  }
  return `u${fnv(0x811c9dc5)}${fnv(0x050c5d1f)}`
}

/** An account id is a directory name here: nothing that could leave it. */
export function validStoreAccount(account: string): boolean {
  return /^(?!\.+$)[A-Za-z0-9._-]{1,255}$/.test(account) && account !== NOBODY
}

function storage(pick: () => Storage): KeyValue | null {
  try {
    const found = pick()
    // A storage that cannot be written (blocked, full) is no storage.
    found.setItem(`exp.sync.probe`, `1`)
    found.removeItem(`exp.sync.probe`)
    return found
  } catch {
    return null
  }
}

function browserEnv(): SyncStoreEnv {
  const inBrowser = typeof window !== `undefined` && typeof navigator !== `undefined`
  const opfs = inBrowser ? navigator.storage : undefined
  return {
    root: opfs?.getDirectory ? () => opfs.getDirectory() as unknown as Promise<StoreDir> : undefined,
    capable:
      inBrowser &&
      window.isSecureContext === true &&
      typeof Worker === `function` &&
      typeof BroadcastChannel === `function` &&
      typeof navigator.locks?.request === `function`,
    open: async (path) => {
      const { openBrowserWASQLiteOPFSDatabase } = await import(`@tanstack/browser-db-sqlite-persistence`)
      return openBrowserWASQLiteOPFSDatabase({ databaseName: path, timeoutMs: OPEN_TIMEOUT_MS })
    },
    onHide: (listener) => window.addEventListener(`pagehide`, listener),
    own: (name, waitMs) =>
      new Promise((resolve) => {
        const giveUp = new AbortController()
        const timer = setTimeout(() => giveUp.abort(), waitMs)
        navigator.locks
          .request(name, { signal: giveUp.signal }, () => {
            clearTimeout(timer)
            resolve(true)
            // Held until the page goes away.
            return new Promise(() => {})
          })
          .catch(() => resolve(false))
      }),
    reload: () => window.location.reload(),
    local: inBrowser ? storage(() => window.localStorage) : null,
    session: inBrowser ? storage(() => window.sessionStorage) : null,
    now: () => Date.now(),
  }
}

let env: SyncStoreEnv | undefined
const current = () => (env ??= browserEnv())

/** undefined = not known yet; null = nobody is signed in. */
let account: string | null | undefined
let accountWaiters: (() => void)[] = []
/** The directory this page life opened (its collections hold it). */
let bound: string | null = null
/** This tab owns the account's file (else its store is in memory). */
let owner = false
let opened: Promise<SyncStoreDatabase> | null = null
let leaving = false
/** The page is being left: its store's worker is gone, by design. */
let hidden = false
let whenKnown: ((userId: string) => void)[] = []
/** The file being filled without flushes (not vouched for yet). */
let filling: { database: SyncStoreDatabase; name: string } | null = null
let sealing = false
/** The library's statements are inside a transaction (as sent: the worker
 *  runs them in that order). */
let inTransaction = false

/** #EXP-2422: whether `userId`'s file was filled and flushed before (false =
 *  this load is THE FIRST FILL: everything comes over the network). */
export function syncStoreVouchedFor(userId: string, using: SyncStoreEnv = current()): boolean {
  return using.local?.getItem(STORED_KEY) === userId
}

/** Runs `listener` once somebody is known to be signed in on this page (at
 *  once if they already are): the moment the store starts to open. */
export function whenSyncStoreAccount(listener: (userId: string) => void): void {
  if (typeof account === `string`) listener(account)
  else whenKnown.push(listener)
}

/**
 * Whether this page keeps its synced rows on disk. Decided ONCE, before the
 * collections are created: false = they are plain in-memory collections.
 */
export function syncStorePlanned(using: SyncStoreEnv = current()): boolean {
  if (!using.capable || !using.root || !using.local || !using.session) return false
  const failedAt = Number(using.local.getItem(UNAVAILABLE_KEY))
  if (Number.isFinite(failedAt) && failedAt > 0) {
    if (using.now() - failedAt < UNAVAILABLE_RETRY_MS) return false
    using.local.removeItem(UNAVAILABLE_KEY)
  }
  return true
}

/** Start the page over, at most once per tab for the store's sake. */
function startOver(using: SyncStoreEnv): boolean {
  if (!using.session || using.session.getItem(RECOVERED_KEY)) return false
  using.session.setItem(RECOVERED_KEY, `1`)
  using.reload()
  return true
}

/** Deletes every account's files but `keep`'s; the directories that would
 *  not go (a tab still holds them open). */
export async function deleteSyncStores(keep: string | null, using: SyncStoreEnv = current()): Promise<string[]> {
  if (!using.root) return []
  let dir: StoreDir
  try {
    dir = await (await using.root()).getDirectoryHandle(SYNC_STORE_DIR)
  } catch {
    return []
  }
  const names: string[] = []
  for await (const [name, handle] of dir.entries()) {
    if (handle.kind === `directory` && name !== keep) names.push(name)
  }
  const left: string[] = []
  for (const name of names) {
    const tries = using.tries ?? 5
    for (let attempt = 1; ; attempt++) {
      try {
        await dir.removeEntry(name, { recursive: true })
        break
      } catch (error) {
        if ((error as { name?: string }).name === `NotFoundError`) break
        if (attempt >= tries) {
          left.push(name)
          break
        }
        await sleep((using.backoffMs ?? 200) * attempt)
      }
    }
  }
  return left
}

function whoIsSignedIn(using: SyncStoreEnv): Promise<string | null> {
  if (account !== undefined) return Promise.resolve(account)
  return new Promise((resolve) => {
    const settle = () => resolve(account ?? null)
    accountWaiters.push(settle)
    // A page that never asks for the session (a public one) is nobody's.
    setTimeout(settle, using.accountWaitMs ?? ACCOUNT_WAIT_MS)
  })
}

function openStore(using: SyncStoreEnv): Promise<SyncStoreDatabase> {
  opened ??= (async () => {
    const user = await whoIsSignedIn(using)
    const name = user !== null && validStoreAccount(user) ? user : NOBODY
    const dir = storeDirOf(name)
    bound = name
    // Before the library's own listener (it ends its worker when the page
    // is left): what breaks from then on is no crash to recover from.
    using.onHide(() => {
      hidden = true
    })
    try {
      // The directory first: a browser that refuses the private file system
      // (a private window) says so here, before any worker starts.
      const root = await using.root!()
      const stores = await root.getDirectoryHandle(SYNC_STORE_DIR, { create: true })
      await stores.getDirectoryHandle(dir, { create: true })
      owner = await using.own(`exp-sync-store:${name}`, OWNER_WAIT_MS)
      // The last person's rows must not outlive them on this browser.
      if (owner) void deleteSyncStores(dir, using).catch(() => undefined)
      // THE FIRST FILL: a file nobody vouches for starts empty.
      let fresh = owner && name !== NOBODY && using.local?.getItem(STORED_KEY) !== name
      if (fresh) {
        using.local?.removeItem(STORED_KEY)
        try {
          await stores.removeEntry(dir, { recursive: true })
          await stores.getDirectoryHandle(dir, { create: true })
        } catch {
          // It would not go: opened as it is, flushed as ever, and filled
          // afresh by a later load.
          fresh = false
        }
      }
      const database = await using.open(owner ? `${SYNC_STORE_DIR}/${dir}/${DB_FILE}` : IN_MEMORY)
      if (fresh) {
        await database.execute(`PRAGMA synchronous=OFF`)
        await database.execute(SEAL_TABLE)
        filling = { database, name }
      }
      mark(owner ? (fresh ? `exp-sync-store:open-fresh` : `exp-sync-store:open`) : `exp-sync-store:open-in-memory`)
      return database
    } catch (error) {
      // No store on this browser after all: remember it and start the page
      // over; its collections are then plain in-memory ones.
      console.warn(`sync store: not available, syncing in memory from the next load`, error)
      using.local?.setItem(UNAVAILABLE_KEY, String(using.now()))
      leaving = true
      startOver(using)
      throw error
    }
  })()
  return opened
}

/** THE database handle of every persisted collection of this page life. */
export const syncStoreDatabase: SyncStoreDatabase = {
  execute: async (sql, params) => {
    const database = await openStore(current())
    // The library's outermost transactions are BEGIN … COMMIT | ROLLBACK
    // (its nested ones are savepoints: `ROLLBACK TO`).
    const head = sql.trimStart().slice(0, 12).toUpperCase()
    if (head.startsWith(`BEGIN`)) inTransaction = true
    else if (head.startsWith(`COMMIT`) || (head.startsWith(`ROLLBACK`) && !head.startsWith(`ROLLBACK TO`))) inTransaction = false
    return database.execute(sql, params)
  },
}

/**
 * THE FIRST FILL is done: the file is flushed from here on, and one flushed
 * write later this account's file is vouched for (`exp.sync.stored`). True =
 * sealed now. Nothing to do for a file that was opened vouched for, for a
 * tab whose store is in memory, or on a page being left.
 */
export async function sealSyncStore(using: SyncStoreEnv = current()): Promise<boolean> {
  if (!filling || sealing || leaving || hidden) return false
  sealing = true
  const { database, name } = filling
  const wait = () => sleep(using.sealRetryMs ?? SEAL_RETRY_MS)
  try {
    let flushed = false
    for (let attempt = 0; attempt < SEAL_TRIES; attempt++) {
      if (leaving || hidden) return false
      // Both statements only between the library's transactions: SQLite
      // refuses the pragma inside one, and the row must commit on its own.
      if (inTransaction) {
        await wait()
        continue
      }
      try {
        if (!flushed) {
          await database.execute(`PRAGMA synchronous=FULL`)
          flushed = true
          if (inTransaction) continue
        }
        await database.execute(SEAL_ROW, [using.now()])
      } catch {
        await wait()
        continue
      }
      using.local?.setItem(STORED_KEY, name)
      filling = null
      mark(`exp-sync-store:sealed`)
      return true
    }
    return false
  } finally {
    sealing = false
  }
}

/** Who this tab is signed in as (null = nobody). The first answer lets the
 *  store open; a later, different one starts the page over. */
export function setSyncStoreAccount(userId: string | null): void {
  const using = current()
  const first = account === undefined
  account = userId
  if (first) {
    for (const settle of accountWaiters.splice(0)) settle()
    // Open now, beside the app's own start, not at the first read.
    if (userId !== null && syncStorePlanned(using)) void openStore(using).catch(() => undefined)
    if (userId !== null) for (const listener of whenKnown.splice(0)) listener(userId)
    return
  }
  if (userId !== null) for (const listener of whenKnown.splice(0)) listener(userId)
  // Another person on a page whose collections hold someone else's store.
  if (userId !== null && bound !== null && bound !== userId && !leaving) {
    leaving = true
    using.reload()
  }
}

/** Another tab changed who is signed in on this browser (`userId` null =
 *  signed out there): a page bound to someone else's store starts over. */
export function noteSessionElsewhere(userId: string | null): void {
  if (bound === null || bound === userId || leaving) return
  if (userId === null && bound === NOBODY) return
  leaving = true
  current().reload()
}

/** A deliberate sign-out: the store closes and every account's files go.
 *  Best-effort and bounded. The caller leaves by a FULL page load: this
 *  page's collections are bound to a store that no longer exists. */
export async function signOutSyncStore(): Promise<void> {
  leaving = true
  account = null
  current().local?.removeItem(STORED_KEY)
  const closing = opened
  if (closing) await closing.then((database) => database.close?.()).catch(() => undefined)
  const left = await deleteSyncStores(null).catch(() => [] as string[])
  if (left.length > 0) console.warn(`sync store: ${left.length} account(s) still held after sign-out`)
}

/** A store that broke under a collection (a damaged file, a full disk):
 *  delete this page's files and start over, once per tab. */
export async function recoverSyncStore(collection?: string, cause?: unknown): Promise<void> {
  const using = current()
  if (leaving || hidden || bound === null) return
  leaving = true
  console.warn(`sync store: ${collection ?? `a collection`} crashed, starting over`, cause)
  const name = bound
  if (!owner) {
    // Nothing on disk is this tab's: just start over.
    if (!startOver(using)) console.warn(`sync store: this tab's in-memory store broke twice`)
    return
  }
  using.local?.removeItem(STORED_KEY)
  if (opened) await opened.then((database) => database.close?.()).catch(() => undefined)
  try {
    await (await (await using.root!()).getDirectoryHandle(SYNC_STORE_DIR)).removeEntry(storeDirOf(name), { recursive: true })
  } catch {
    // still held or already gone: the next load opens what is there
  }
  if (!startOver(using)) {
    // It broke again right after starting over: this browser keeps no store.
    using.local?.setItem(UNAVAILABLE_KEY, String(using.now()))
    using.reload()
  }
}

export interface SyncStoreStats {
  account: string
  /** Bytes of this account's files. */
  storeBytes: number
  /** The origin's whole usage and quota (the browser's estimate), if known. */
  usageBytes: number | null
  quotaBytes: number | null
}

/** A store past this share of the origin's quota is reported. */
export const STORE_QUOTA_WARN = 0.5

/** #EXP-2245: how much the store holds. Its size is bounded by the shapes
 *  (it mirrors them: a deleted row leaves, a refetch replaces); this is the
 *  report, read on `window.__expSyncStore()` while the timing probe is on. */
export async function syncStoreStats(
  using: SyncStoreEnv = current(),
  estimate: () => Promise<{ usage?: number; quota?: number } | undefined> = () =>
    typeof navigator !== `undefined` && navigator.storage?.estimate ? navigator.storage.estimate() : Promise.resolve(undefined)
): Promise<SyncStoreStats | null> {
  if (bound === null || !owner || !using.root) return null
  let storeBytes = 0
  try {
    const dir = await (await (await using.root()).getDirectoryHandle(SYNC_STORE_DIR)).getDirectoryHandle(storeDirOf(bound))
    for await (const [, handle] of dir.entries()) {
      if (handle.kind === `file`) storeBytes += (await (handle as unknown as FileSystemFileHandle).getFile()).size
    }
  } catch {
    return null
  }
  const origin = await estimate().catch(() => undefined)
  return { account: bound, storeBytes, usageBytes: origin?.usage ?? null, quotaBytes: origin?.quota ?? null }
}

/** Says so when the store is a large share of the quota. */
export async function reportSyncStoreGrowth(...args: Parameters<typeof syncStoreStats>): Promise<SyncStoreStats | null> {
  const stats = await syncStoreStats(...args)
  if (stats && stats.quotaBytes && stats.storeBytes / stats.quotaBytes > STORE_QUOTA_WARN) {
    console.warn(`sync store: ${Math.round(stats.storeBytes / 1_048_576)} MiB, over half of this browser's quota`)
  }
  return stats
}

/** A page restored from the back/forward cache lost its store's worker (the
 *  library ends it when the page is hidden for good): start over. */
export function watchPageRestore(target: Pick<Window, `addEventListener`>): void {
  target.addEventListener(`pageshow`, (event) => {
    if (!(event as PageTransitionEvent).persisted || bound === null || leaving) return
    hidden = false
    leaving = true
    current().reload()
  })
}

/** Test seam: fresh state over `using`. */
export function resetSyncStoreForTest(using?: SyncStoreEnv): void {
  env = using
  account = undefined
  accountWaiters = []
  bound = null
  owner = false
  opened = null
  leaving = false
  hidden = false
  whenKnown = []
  filling = null
  sealing = false
  inTransaction = false
}
