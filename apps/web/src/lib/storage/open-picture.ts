// The one way the server opens a stored or uploaded picture with `sharp`: of a
// kind we accept, up to a size, and one at a time, each in a process of its own
// (./picture-process.ts).

/** More than this is not opened here; the original stays a download. The
 *  process's memory limit can refuse a smaller one. */
export const MAX_PICTURE_PIXELS = 120_000_000
export const MAX_SVG_PIXELS = 40_000_000

/** How many wait for the one that is open, and for how long. */
const MAX_WAITING = 8
const MAX_WAIT_MS = 5_000
/** One `sharp` pipeline's own deadline. */
const MAX_OPEN_SECONDS = 10

export type PictureRefusal = `busy` | `too-large` | `unreadable` | `nested`

export class PictureRefused extends Error {
  constructor(readonly reason: PictureRefusal) {
    super(`picture not opened: ${reason}`)
    this.name = `PictureRefused`
  }
}

/** What every pipeline on a foreign picture is ended by. */
export const pictureTimeout = { seconds: MAX_OPEN_SECONDS } as const

/** `sharp`'s own error as a refusal. */
export function asRefusal(error: unknown): PictureRefused {
  if (error instanceof PictureRefused) return error
  const message = error instanceof Error ? error.message : ``
  if (/pixel limit|out of memory|insufficient memory/i.test(message)) return new PictureRefused(`too-large`)
  if (message.startsWith(`timeout`)) return new PictureRefused(`busy`)
  return new PictureRefused(`unreadable`)
}

export interface PictureQueueLimits {
  waiting: number
  waitMs: number
}

/** Runs one job at a time; refuses at once when full, and after `waitMs`. */
export function pictureQueue({ waiting, waitMs }: PictureQueueLimits) {
  let open = false
  const queue: (() => void)[] = []

  const turn = () =>
    new Promise<void>((resolve, reject) => {
      if (!open) {
        open = true
        resolve()
        return
      }
      if (queue.length >= waiting) {
        reject(new PictureRefused(`busy`))
        return
      }
      const start = () => {
        clearTimeout(timer)
        resolve()
      }
      const timer = setTimeout(() => {
        queue.splice(queue.indexOf(start), 1)
        reject(new PictureRefused(`busy`))
      }, waitMs)
      queue.push(start)
    })

  return async <T>(job: () => Promise<T>): Promise<T> => {
    await turn()
    try {
      return await job()
    } finally {
      // `open` passes straight to the next one, so nobody slips in between.
      const next = queue.shift()
      if (next) next()
      else open = false
    }
  }
}

/** This process's queue. */
export const openPicture = pictureQueue({
  waiting: MAX_WAITING,
  waitMs: MAX_WAIT_MS,
})

/** What the bytes are; `null` = no kind we accept. */
export function pictureKind(bytes: Uint8Array): `raster` | `svg` | null {
  const head = Buffer.from(bytes.buffer, bytes.byteOffset, Math.min(bytes.byteLength, 32))
  const latin = head.toString(`latin1`)
  if (
    latin.startsWith(`\x89PNG\r\n\x1a\n`) ||
    latin.startsWith(`\xff\xd8\xff`) ||
    latin.startsWith(`GIF8`) ||
    (latin.startsWith(`RIFF`) && latin.slice(8, 12) === `WEBP`) ||
    (latin.slice(4, 8) === `ftyp` && /avi[fs]/.test(latin.slice(8)))
  ) {
    return `raster`
  }
  return /^(?:\xef\xbb\xbf)?\s*</.test(latin) ? `svg` : null
}

const PLAIN_ENCODING = /^(?:utf-?8|us-ascii|iso-8859-\d+|windows-125\d)$/i

/** A style element in full: its text is one piece, with nothing in between. */
const STYLE = /<(?:[^\0-\x20<>:\/="'&]+:)?style(?:\s+[\w.:-]+\s*=\s*(?:"[^"<>]*"|'[^'<>]*'))*\s*(?:\/>|>(?:\s*<!\[CDATA\[)?[^<]*<\/(?:[^\0-\x20<>:\/="'&]+:)?style\s*>)/gi

/** Whether an SVG is drawings and text only, without embedded files. */
export function svgIsPlain(bytes: Uint8Array): boolean {
  const text = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString(`latin1`)
  const encoding = /^(?:\xef\xbb\xbf)?\s*<\?xml[^>]*?\sencoding\s*=\s*["']([^"']*)["']/i.exec(text)
  if (text.includes(`\0`) || (encoding && !PLAIN_ENCODING.test(encoding[1]!))) return false
  const count = (pattern: RegExp) => text.match(pattern)?.length ?? 0
  // Drawing programs declare their namespaces as entities: web addresses only.
  if (count(/<!ENTITY/gi) !== count(/<!ENTITY\s+[\w.:-]+\s+(?:"https?:[^"<&%]*"|'https?:[^'<&%]*')\s*>/gi)) return false
  if (count(/<(?:[^\0-\x20<>:\/="'&]+:)?style(?![\w.:-])/gi) !== count(STYLE)) return false
  const read = unescaped(text)
  return !read.includes(`\\`) && !/(?<![a-z0-9+.-])data:/i.test(read.replace(/[\0-\x20]+/g, ``))
}

/** XML character references as what they stand for. */
function unescaped(text: string): string {
  const char = (code: number) => (code > 0 && code < 0x80 ? String.fromCharCode(code) : `?`)
  return text
    .replace(/&#(?:x([0-9a-f]+)|(\d+));/gi, (_, hex: string | undefined, dec: string) => char(hex ? parseInt(hex, 16) : Number(dec)))
    .replace(/&(?:amp|lt|gt|quot|apos);/g, `"`)
}
