// #EXP-2225: what a file IS (text, image, binary, LFS pointer, too large)
// and how the raw endpoint may serve it. Pure, shared by every provider.
//
// Security (#EXP-2173): repository bytes are untrusted. The raw endpoint
// never lets a browser render HTML or SVG from our origin: everything is
// `text/plain; charset=utf-8` or an attachment, except the safe raster
// images, chosen by EXTENSION (never by sniffing the bytes), and every
// answer carries `nosniff` and a sandboxing CSP.
import { buildContentDispositionHeader } from "@/lib/storage/issue-attachments"
import {
  CODE_BINARY_SNIFF_BYTES,
  CODE_TEXT_MAX_BYTES,
  CODE_TEXT_MAX_LINES,
  type CodeBlob,
  type CodeBlobBase,
  type ForgeBlob,
} from "@/lib/ecode/code-types"

/** The raster images shown inline (by extension only). Never SVG. */
export const SAFE_IMAGE_TYPES: Readonly<Record<string, string>> = {
  png: `image/png`,
  jpg: `image/jpeg`,
  jpeg: `image/jpeg`,
  gif: `image/gif`,
  webp: `image/webp`,
  avif: `image/avif`,
  bmp: `image/bmp`,
  ico: `image/x-icon`,
}

function extensionOf(path: string): string {
  const name = path.split(`/`).pop() ?? ``
  const dot = name.lastIndexOf(`.`)
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : ``
}

/** The inline image type of `path`, null = not a safe raster image. */
export function safeImageType(path: string): string | null {
  return SAFE_IMAGE_TYPES[extensionOf(path)] ?? null
}

/** A NUL in the first 8 KB = binary (git's own heuristic). */
export function looksBinary(bytes: Uint8Array): boolean {
  const end = Math.min(bytes.length, CODE_BINARY_SNIFF_BYTES)
  for (let i = 0; i < end; i++) if (bytes[i] === 0) return true
  return false
}

const LFS_HEADER = `version https://git-lfs.github.com/spec/v1`

/** A Git LFS pointer file's object, null = not a pointer. */
export function lfsPointer(bytes: Uint8Array): { oid: string; size: number } | null {
  if (bytes.length > 1024) return null
  const text = new TextDecoder().decode(bytes)
  if (!text.startsWith(LFS_HEADER)) return null
  const oid = /^oid sha256:([0-9a-f]{64})$/m.exec(text)?.[1]
  const size = /^size (\d+)$/m.exec(text)?.[1]
  return oid && size ? { oid: `sha256:${oid}`, size: Number(size) } : null
}

function countLines(text: string): number {
  if (!text) return 0
  let lines = 1
  for (let i = 0; i < text.length; i++) if (text.charCodeAt(i) === 10) lines++
  // a trailing newline ends the last line, it does not start one
  return text.endsWith(`\n`) ? lines - 1 : lines
}

/** A blob as the file view shows it. `size` may exceed the bytes held
 *  (a forge that only fetched the head of a huge file). */
export function classifyBlob(base: CodeBlobBase, blob: Pick<ForgeBlob, `bytes`>): CodeBlob {
  const lfs = lfsPointer(blob.bytes)
  if (lfs) return { ...base, kind: `lfs`, oid: lfs.oid, lfsSize: lfs.size }
  const image = safeImageType(base.path)
  if (image) return { ...base, kind: `image`, mime: image }
  if (looksBinary(blob.bytes)) return { ...base, kind: `binary` }
  if (base.size > CODE_TEXT_MAX_BYTES) return { ...base, kind: `too_large`, lines: null }
  const text = new TextDecoder(`utf-8`, { fatal: false }).decode(blob.bytes)
  const lines = countLines(text)
  if (lines > CODE_TEXT_MAX_LINES) return { ...base, kind: `too_large`, lines }
  return { ...base, kind: `text`, text, lines }
}

/** The sandbox every raw answer carries: no script, no fetch, no frame. */
export const RAW_CSP = `sandbox; default-src 'none'; img-src 'self'`

/** The raw endpoint's headers for `path` holding `bytes`. `download` =
 *  the Download button: always an attachment. `immutable` = the URL names
 *  a commit sha (its bytes never change). */
export function rawHeaders(
  path: string,
  bytes: Uint8Array,
  opts: { download: boolean; immutable: boolean }
): Record<string, string> {
  const name = path.split(`/`).pop() || `file`
  const image = safeImageType(path)
  const headers: Record<string, string> = {
    "x-content-type-options": `nosniff`,
    "content-security-policy": RAW_CSP,
    "cross-origin-resource-policy": `same-origin`,
    "referrer-policy": `no-referrer`,
    "cache-control": opts.immutable ? `private, max-age=31536000, immutable` : `private, max-age=30`,
    "content-length": String(bytes.length),
  }
  if (opts.download) {
    headers[`content-type`] = `application/octet-stream`
    headers[`content-disposition`] = buildContentDispositionHeader(`attachment`, name)
  } else if (image && !lfsPointer(bytes)) {
    headers[`content-type`] = image
    headers[`content-disposition`] = buildContentDispositionHeader(`inline`, name)
  } else if (looksBinary(bytes)) {
    // Not text and not a safe image: never inline.
    headers[`content-type`] = `application/octet-stream`
    headers[`content-disposition`] = buildContentDispositionHeader(`attachment`, name)
  } else {
    // Text, including HTML and SVG: shown as source, never rendered.
    headers[`content-type`] = `text/plain; charset=utf-8`
    headers[`content-disposition`] = buildContentDispositionHeader(`inline`, name)
  }
  return headers
}

/** A repo path as the reads take it ('' = root), null = refused (`..`,
 *  `.`, empty segments in the middle, NUL, backslashes). */
export function normalizeCodePath(raw: string): string | null {
  const trimmed = raw.replace(/^\/+|\/+$/g, ``)
  if (!trimmed) return ``
  if (/[\0\\]/.test(trimmed)) return null
  const segments = trimmed.split(`/`)
  if (segments.some((s) => s === `` || s === `.` || s === `..`)) return null
  return segments.join(`/`)
}

/** The raw endpoint's URL for a file at a commit. */
export function rawUrlOf(repositoryId: string, commit: string, path: string, download = false): string {
  const encoded = path.split(`/`).map(encodeURIComponent).join(`/`)
  return `/api/repos/${repositoryId}/raw/${encodeURIComponent(commit)}/${encoded}${download ? `?download=1` : ``}`
}
