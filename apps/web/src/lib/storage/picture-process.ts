// Every picture is opened in a short-lived process of its own
// (apps/web/pictures/worker.mjs), one at a time: it has its own memory limit,
// gets none of the server's environment but the PATH, and hands its memory back
// when it ends.

import { spawn } from "node:child_process"
import { existsSync } from "node:fs"
import { join, resolve } from "node:path"
import { MAX_PICTURE_PIXELS, MAX_SVG_PIXELS, openPicture, PictureRefused, pictureTimeout } from "@/lib/storage/open-picture"
import { isProductionBuild } from "@/lib/production-build"

/** What Bun's engine reserves at its start, which counts towards the limit
 *  below. Left alone it takes as much as the limit lets it, a different share on
 *  amd64 and arm64, and the picture gets the rest. */
const ENGINE = {
  BUN_JSC_structureHeapSizeInKB: String(64 * 1024),
  BUN_JSC_jitMemoryReservationSize: String(32 * 1024 * 1024),
}
/** Its data segment, ~240 MB of it Bun's own in the image; another Bun on a
 *  developer's machine may take more. */
const MAX_DATA_KB = (isProductionBuild ? 768 : 1024) * 1024
/** Start, picture and answer together. */
const MAX_LIFE_MS = 15_000
const MAX_CPU_SECONDS = 30
/** No picture we make comes near this. */
const MAX_ANSWER_BYTES = 32 * 1024 * 1024

/** In the image the server is root; this process is the image's `bun` user. */
const USER = isProductionBuild && process.getuid?.() === 0 ? { uid: 1000, gid: 1000 } : {}

export type PictureJob =
  | { do: `inline`; edge: number; maxBytes: number; qualities: readonly number[] }
  | { do: `square`; side: number; svg?: { density: number; baseDensity: number } }

export interface OpenedPicture {
  width?: number
  height?: number
  /** The picture is small enough: take it as it is, `data` is empty. */
  same?: boolean
  data: Uint8Array
}

/** `sharp` can't be loaded on this computer. */
export class PicturesUnavailable extends Error {}

/** The worker is in `apps/web` in a checkout and in the image; the server's cwd
 *  is `apps/web` (dev, tests, scripts) or the image's `/app`. */
function workerPath(): string {
  for (const base of [`pictures`, join(`apps`, `web`, `pictures`)]) {
    const path = resolve(process.cwd(), base, `worker.mjs`)
    if (existsSync(path)) return path
  }
  throw new PicturesUnavailable(`apps/web/pictures/worker.mjs is missing`)
}

// The kernel ends this process first when the computer runs out of memory. What
// a system doesn't know (macOS) is skipped; Linux knows all of it.
const START = `ulimit -c 0; ulimit -t ${MAX_CPU_SECONDS}; ulimit -d "$1"; echo 1000 >/proc/self/oom_score_adj; shift; exec "$@"`

/** Waits for its turn, then opens the picture. Throws {@link PictureRefused},
 *  {@link PicturesUnavailable} or `sharp`'s own message. */
export function openInOwnProcess(bytes: Uint8Array, job: PictureJob, maxDataKb = MAX_DATA_KB): Promise<OpenedPicture> {
  const limitInputPixels = job.do === `square` && job.svg ? MAX_SVG_PIXELS : MAX_PICTURE_PIXELS
  const order = JSON.stringify({ ...job, input: { limitInputPixels }, timeout: pictureTimeout })
  return openPicture(() => run(bytes, order, maxDataKb))
}

function run(bytes: Uint8Array, order: string, maxDataKb: number): Promise<OpenedPicture> {
  const worker = workerPath()
  return new Promise((done, failed) => {
    const child = spawn(`/bin/sh`, [`-c`, `{ ${START}; } 2>/dev/null`, `sh`, String(maxDataKb), process.execPath, worker, order], {
      env: { PATH: process.env.PATH ?? ``, ...ENGINE },
      ...USER,
      stdio: [`pipe`, `pipe`, `ignore`],
    })
    const parts: Buffer[] = []
    let size = 0
    let late = false
    const timer = setTimeout(() => {
      late = true
      child.kill(`SIGKILL`)
    }, MAX_LIFE_MS)
    child.on(`error`, (error) => {
      clearTimeout(timer)
      failed(new PicturesUnavailable(error.message))
    })
    child.stdout.on(`data`, (part: Buffer) => {
      size += part.byteLength
      if (size > MAX_ANSWER_BYTES) child.kill(`SIGKILL`)
      else parts.push(part)
    })
    // It may end before it has read everything.
    child.stdin.on(`error`, () => {})
    child.stdin.end(bytes)
    child.on(`close`, (code, signal) => {
      clearTimeout(timer)
      if (late) return failed(new PictureRefused(`busy`))
      const all = Buffer.concat(parts)
      const end = all.indexOf(10)
      // Ended without an answer: it ran into its memory limit.
      if (code !== 0 || end < 0) {
        console.warn(`[pictures] the process ended without an answer (${signal ?? code})`)
        return failed(new PictureRefused(`too-large`))
      }
      try {
        done(answerOf(all, end))
      } catch (error) {
        failed(error)
      }
    })
  })
}

/** The worker's line of JSON up to `end`, and the bytes after it. */
export function answerOf(all: Buffer, end: number): OpenedPicture {
  let head: Omit<OpenedPicture, `data`> & { unavailable?: string; error?: string }
  try {
    head = JSON.parse(all.toString(`utf8`, 0, end))
    if (typeof head !== `object` || head === null) throw new Error(`no object`)
  } catch {
    console.warn(`[pictures] the process gave an answer that can't be read`)
    throw new PictureRefused(`unreadable`)
  }
  const { unavailable, error, ...rest } = head
  if (unavailable) throw new PicturesUnavailable(unavailable)
  if (error) throw new Error(error)
  return { ...rest, data: new Uint8Array(all.subarray(end + 1)) }
}
