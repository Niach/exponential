// #EXP-2225: the raw / download endpoint `/api/repos/:id/raw/:ref/*path`
// (`routes/api/repos/$repositoryId/raw/$ref/$.ts` is its thin route).
// Member-only (a session; code-reads gates the team), never an existence
// oracle for anonymous callers; the answer's headers are `rawHeaders`
// (text/plain, nosniff, CSP sandbox, attachment for downloads and
// binaries; never inline HTML or SVG). `ref` is ONE url-encoded segment
// (`exp%2Fwork`), the path follows it.
import { TRPCError } from "@trpc/server"
import { resolveSessionOrSpace } from "@/lib/auth/resolve-bearer"
import { errorToResponse } from "@/lib/http-errors"
import { rawHeaders } from "@/lib/ecode/code-blob"
import { codeRaw } from "@/lib/ecode/code-reads"

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const PREFIX_RE = /^\/api\/repos\/([^/]+)\/raw\/([^/]+)\/(.+)$/

/** The id, ref and path a raw URL names, null = malformed. */
export function parseRawPath(pathname: string): { repositoryId: string; ref: string; path: string } | null {
  const match = PREFIX_RE.exec(pathname)
  if (!match) return null
  try {
    const repositoryId = decodeURIComponent(match[1]!)
    const ref = decodeURIComponent(match[2]!)
    const path = match[3]!.split(`/`).map(decodeURIComponent).join(`/`)
    if (!UUID_RE.test(repositoryId) || !ref) return null
    return { repositoryId, ref, path }
  } catch {
    return null
  }
}

export async function serveRaw(request: Request): Promise<Response> {
  try {
    const { session } = await resolveSessionOrSpace(request)
    // 401 before any lookup: anonymous probes learn nothing.
    if (!session?.user) throw new TRPCError({ code: `UNAUTHORIZED`, message: `Unauthorized` })
    const url = new URL(request.url)
    const at = parseRawPath(url.pathname)
    if (!at) throw new TRPCError({ code: `NOT_FOUND`, message: `Not found` })
    const file = await codeRaw(session.user.id, at)
    if (!file) throw new TRPCError({ code: `NOT_FOUND`, message: `No such file` })
    const download = url.searchParams.get(`download`) === `1`
    const headers = rawHeaders(file.path, file.bytes, { download, immutable: file.immutable })
    return new Response(request.method === `HEAD` ? null : (file.bytes as BodyInit), { status: 200, headers })
  } catch (error) {
    const res = errorToResponse(error, request)
    res.headers.set(`x-content-type-options`, `nosniff`)
    return res
  }
}
