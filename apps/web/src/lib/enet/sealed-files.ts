// #EXP-2969 (fixtures/sealed-file.json): the files of encrypted messages in
// this tab. sealed-open.ts names the files of every message it opens; an
// element that shows one asks here (`AttachmentSource`, @exp/ui): the stored
// bytes are fetched, opened block by block in the shared Rust code and, once
// the WHOLE file verified, handed out as a `blob:` address. It lives while a
// view holds it. Nothing opened is written anywhere; the browser's cache
// holds the encrypted bytes. A sign-out stops what runs, then drops the rest;
// `forgetSealedFiles` drops it while the person stays signed in.

import type { AttachmentInfo, AttachmentSource } from "@exp/ui"
import type { ChatFile } from "@exp/domain-contract/session-tree"
import { emitKeyChange } from "./current-key-holder"
import { sealedFilesWasm, type SealedFilesWasm, type WireFile } from "./sealed-files-wasm"

/** How many files open side by side. */
const PARALLEL = 3
/** How long a saved file's address stays for the browser to read it. */
const SAVE_MS = 60_000
const CHANNEL = `exp-sealed-files`
const ATTACHMENT_SRC = /\/api\/attachments\/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})(?:[?#]|$)/

type Entry = {
  file: WireFile
  /** What a Blob of it is typed as (`displayTypes`, else a download). */
  type: string
  info: AttachmentInfo
  holds: number
  opening?: { abort: AbortController; blob: Promise<Blob> }
  blob?: Blob
  url?: string
}

/** A file that cannot be opened; `gone` = it is no longer stored. */
export class SealedFileError extends Error {
  constructor(readonly code: string) {
    // The sentence the app shows for an attachment that is gone.
    super(code === `gone` ? `This file is no longer available.` : ``)
  }
}

let entries = new Map<string, Entry>()
/** Every open under way, so a sign-out can wait for its end. */
const running = new Set<Promise<unknown>>()
const saves = new Map<string, ReturnType<typeof setTimeout>>()
const listeners = new Set<() => void>()
/** Whose files may open. */
let account: string | undefined
/** The last person named on this page (stays over a close). */
let person: string | undefined
let closed = false
let notifying = false
let channel: BroadcastChannel | undefined

/** After the current task: files are named while a list renders. */
function changed() {
  if (notifying) return
  notifying = true
  queueMicrotask(() => {
    notifying = false
    for (const listener of [...listeners]) listener()
  })
}

const idOf = (src: string): string | null => ATTACHMENT_SRC.exec(src)?.[1] ?? null

type Named = { file: WireFile; type: string; info: AttachmentInfo; gone: boolean }

const MAX_NAMED = 2000
/** A list derives its messages on every change: read each one's files once. */
const named = new Map<string, Named[]>()

function readFiles(wasm: SealedFilesWasm, filesJson: string, attachmentIds: readonly string[] | null | undefined): Named[] {
  const key = `${attachmentIds?.join(` `) ?? ``}\n${filesJson}`
  let list = named.get(key)
  if (!list) {
    const files = JSON.parse(filesJson) as WireFile[]
    const shown = files.length > 0 ? wasm.shownFiles(filesJson, attachmentIds ? [...attachmentIds] : undefined) : []
    list = files.map((file, index) => {
      const { display, type } = wasm.fileDisplay(file.type)
      const size = file.width && file.height ? { width: file.width, height: file.height } : {}
      return { file, type, info: { name: wasm.cleanFileName(file.name), display, ...size }, gone: shown[index]!.gone }
    })
    if (named.size >= MAX_NAMED) named.clear()
    named.set(key, list)
  }
  return list
}

/** The files of an opened message as a chat shows them. With `attachmentIds`
 *  (the row's) the ones still stored can be opened from now on; without (a
 *  chat list's copy of a message) no file is registered. Nor is one of a
 *  message another account's keys opened (`userId` = whose they are). */
export function nameSealedFiles(
  wasm: SealedFilesWasm,
  filesJson: string,
  attachmentIds: readonly string[] | null | undefined,
  userId: string
): ChatFile[] {
  const may = !closed && userId === account
  return readFiles(wasm, filesJson, attachmentIds).map(({ file, type, info, gone }) => {
    if (!gone && may && !entries.has(file.attachmentId)) {
      entries.set(file.attachmentId, { file, type, info, holds: 0 })
      changed()
    }
    return { id: file.attachmentId, gone, ...info }
  })
}

// ── opening ─────────────────────────────────────────────────────────────────

let free = PARALLEL
const waiting: (() => void)[] = []

async function slot(signal: AbortSignal): Promise<() => void> {
  if (free > 0) free--
  else await new Promise<void>((resolve) => waiting.push(resolve))
  const release = () => {
    const next = waiting.shift()
    if (next) next()
    else free++
  }
  if (signal.aborted) {
    release()
    throw new SealedFileError(`stopped`)
  }
  return release
}

/** The Rust code's refusal without its wording, which is no copy of the app. */
function verified<T>(step: () => T): T {
  try {
    return step()
  } catch (error) {
    throw new SealedFileError((error as { code?: string }).code ?? `refused`)
  }
}

/** The whole file, verified; throws and keeps nothing otherwise. */
async function openStored(entry: Entry, signal: AbortSignal): Promise<Blob> {
  const wasm = sealedFilesWasm()
  if (!wasm) throw new SealedFileError(`unavailable`)
  const { attachmentId, fileId, key, size } = entry.file
  const release = await slot(signal)
  try {
    const response = await fetch(`/api/attachments/${attachmentId}?sealed=1`, { signal, credentials: `same-origin` })
    if (!response.ok || !response.body) {
      void response.body?.cancel().catch(() => {})
      throw new SealedFileError(response.status === 404 ? `gone` : `load`)
    }
    // The length the message's size gives: any other one is refused.
    const opener = new wasm.FileOpener(fileId, key, size, wasm.sealedFileBytes(size))
    const reader = response.body.getReader()
    try {
      for (;;) {
        const { done, value } = await reader.read()
        if (signal.aborted) throw new SealedFileError(`stopped`)
        if (done) break
        verified(() => opener.update(value))
      }
      return new Blob(verified(() => opener.finish()), { type: entry.type })
    } catch (error) {
      void reader.cancel().catch(() => {})
      throw error
    } finally {
      opener.free()
    }
  } catch (error) {
    throw signal.aborted ? new SealedFileError(`stopped`) : error
  } finally {
    release()
  }
}

/** The entry's opened bytes, shared by all who ask while it is held. */
function opened(entry: Entry): Promise<Blob> {
  if (entry.blob) return Promise.resolve(entry.blob)
  if (entry.opening) return entry.opening.blob
  const abort = new AbortController()
  const blob = openStored(entry, abort.signal).then(
    (done) => {
      if (abort.signal.aborted) throw new SealedFileError(`stopped`)
      entry.blob = done
      return done
    },
    (error: unknown) => {
      if (entry.opening?.abort === abort) entry.opening = undefined
      throw error
    }
  )
  entry.opening = { abort, blob }
  const run = blob.then(
    () => {},
    () => {}
  )
  running.add(run)
  void run.finally(() => running.delete(run))
  return blob
}

function drop(entry: Entry) {
  entry.opening?.abort.abort()
  entry.opening = undefined
  entry.blob = undefined
  if (entry.url) URL.revokeObjectURL(entry.url)
  entry.url = undefined
}

/** One holder of an entry's bytes. */
function hold(entry: Entry): () => void {
  entry.holds++
  let held = true
  return () => {
    if (!held) return
    held = false
    entry.holds--
    // A view that comes straight back (a re-render, the lightbox) keeps it.
    if (entry.holds === 0) setTimeout(() => entry.holds === 0 && drop(entry), 0)
  }
}

const entryOf = (src: string): Entry | undefined => {
  const id = idOf(src)
  return id ? entries.get(id) : undefined
}

// ── a file known only by its id ─────────────────────────────────────────────

/** Names the files of the message that carries `id` (sealed-open.ts). */
type Finder = (id: string) => Promise<void>
let finder: Finder | undefined
const looked = new Map<string, Promise<boolean>>()

export function setSealedFileFinder(next: Finder | undefined): void {
  finder = next
}

function lookup(src: string): Promise<boolean> | null {
  const id = idOf(src)
  if (!id || !finder || closed) return null
  if (entries.has(id)) return Promise.resolve(true)
  let asked = looked.get(id)
  if (!asked) {
    asked = finder(id).then(
      () => entries.has(id),
      () => false
    )
    looked.set(id, asked)
  }
  return asked
}

// ── the app's side ──────────────────────────────────────────────────────────

/** Saves opened bytes under `name`: always a download, never a page. */
function save(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob)
  const link = document.createElement(`a`)
  link.href = url
  link.download = name
  link.rel = `noopener`
  link.style.display = `none`
  document.body.append(link)
  link.click()
  link.remove()
  saves.set(
    url,
    setTimeout(() => {
      saves.delete(url)
      URL.revokeObjectURL(url)
    }, SAVE_MS)
  )
}

/** `failed` = the app's toast for an open somebody pressed. */
export function sealedAttachmentSource(failed: (error: unknown) => void): AttachmentSource {
  return {
    subscribe: (listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    info: (src) => entryOf(src)?.info ?? null,
    open: (src) => {
      const entry = entryOf(src)
      if (!entry || entry.info.display === `download`) {
        return { url: Promise.reject(new SealedFileError(`unavailable`)), release: () => {} }
      }
      const release = hold(entry)
      const url = opened(entry).then((blob) => {
        if (entry.blob !== blob) throw new SealedFileError(`stopped`)
        return (entry.url ??= URL.createObjectURL(blob))
      })
      return { url, release }
    },
    blob: (src) => {
      const entry = src.startsWith(`blob:`) ? [...entries.values()].find((candidate) => candidate.url === src) : entryOf(src)
      if (!entry) return null
      const release = hold(entry)
      return opened(entry)
        .then((blob) => {
          if (entry.blob !== blob) throw new SealedFileError(`stopped`)
          return blob
        })
        .finally(release)
    },
    download: async (src) => {
      const entry = entryOf(src)
      if (!entry) throw new SealedFileError(`unavailable`)
      const release = hold(entry)
      try {
        const blob = await opened(entry)
        if (entry.blob !== blob) throw new SealedFileError(`stopped`)
        save(blob, entry.info.name)
      } finally {
        release()
      }
    },
    lookup,
    failed: (error) => {
      if (!(error instanceof SealedFileError && error.code === `stopped`)) failed(error)
    },
  }
}

/** The other tabs' sign-out closes this one. */
function listen() {
  if (channel || typeof BroadcastChannel === `undefined`) return
  channel = new BroadcastChannel(CHANNEL)
  channel.onmessage = () => void closeSealedFiles()
}

/** A cold load: whose keys open messages, before the server answered. It
 *  neither reopens after a close nor changes the account. */
export function nameSealedAccount(userId: string): void {
  if (closed || account !== undefined) return
  account = person = userId
  listen()
}

/** The server's word on who is signed in: messages their keys open may name
 *  files. True = this page belonged to somebody else until now. */
export function startSealedFiles(userId: string): boolean {
  const other = person !== undefined && person !== userId
  if (account !== undefined && account !== userId) void closeSealedFiles()
  account = person = userId
  // A page that stayed open over a sign-out reads its messages again.
  if (closed) queueMicrotask(emitKeyChange)
  closed = false
  listen()
  return other
}

/** Empties the memory and stops every open. Returns what it held. */
function takeAll(): Entry[] {
  const old = [...entries.values()]
  entries = new Map()
  looked.clear()
  named.clear()
  for (const entry of old) entry.opening?.abort.abort()
  changed()
  return old
}

function dropSaves() {
  for (const [url, timer] of saves) {
    clearTimeout(timer)
    URL.revokeObjectURL(url)
  }
  saves.clear()
}

/** Forgets every file of this tab while the person stays signed in: what
 *  opens them, the opens under way (they hand out nothing any more), the
 *  opened bytes and their addresses. Then the messages are read again, and a
 *  file whose message still opens is there again.
 *
 *  Change the keys FIRST, then call this in the same task: a message read in
 *  between would name its files with the old ones. Each tab calls it for
 *  itself, once its own keys changed. */
export function forgetSealedFiles(): void {
  for (const entry of takeAll()) drop(entry)
  dropSaves()
  emitKeyChange()
}

/** Sign-out: stops every open, waits for its end, then drops what was
 *  opened, with every address and key. Nothing opens until the next sign-in. */
export async function closeSealedFiles(): Promise<void> {
  closed = true
  account = undefined
  const old = takeAll()
  await Promise.all([...running])
  for (const entry of old) drop(entry)
  dropSaves()
}

/** `closeSealedFiles` in every tab of this browser. */
export async function signOutSealedFiles(): Promise<void> {
  channel?.postMessage(`signed-out`)
  await closeSealedFiles()
}

/** A key that arrives may open what a lookup could not. */
export function retryLookups(): void {
  for (const [id, asked] of looked) void asked.then((found) => found || looked.delete(id))
}
