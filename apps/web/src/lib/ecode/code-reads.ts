// #EXP-2225 (#EXP-2173 Phase 3): the Code tab's reads, provider-neutral.
// tRPC `repositories.refs / tree / blob / readme / lastCommits / log /
// blame / files` and the raw endpoint (`/api/repos/:id/raw/:ref/*path`)
// call ONLY this; it calls the forge (`forgeFor`: GitHub via the App,
// eCode's packs, #EXP-2226).
//
// - Access: member-only (`resolveTeamAccess`, read) on every call, cached
//   or not.
// - Caches: a ref → commit sha for 30 s; everything after it is keyed by
//   an object sha (or a commit sha + path) and never changes: trees, blobs
//   (by blob sha), last commits (by the folder's TREE sha), blame, history,
//   and a path's commit count (by commit sha + path, shared by lastCommits
//   and log, #EXP-2233).
// - Per-member rate limit on what reaches the forge (cache hits are free).
import { TRPCError } from "@trpc/server"
import { resolveTeamAccess } from "@/lib/auth/access"
import { isGithubRateLimited } from "@/lib/integrations/github-client"
import { TokenBucketLimiter } from "@/lib/widget/rate-limit"
import { CodeCache, jsonBytes } from "@/lib/ecode/code-cache"
import { classifyBlob, normalizeCodePath, rawUrlOf, safeImageType } from "@/lib/ecode/code-blob"
import {
  CODE_TEXT_MAX_BYTES,
  type CodeBlame,
  type CodeBlob,
  type CodeFiles,
  type CodeLastCommits,
  type CodeLog,
  type CodeRef,
  type CodeRefs,
  type CodeSplat,
  type CodeTree,
  type ForgeBlob,
  type ObjectSha,
} from "@/lib/ecode/code-types"
import { forgeFor, ForgeError, type Forge, type ForgeRepo } from "@/lib/ecode/forge"
import { codeSplatCandidates, parseCodeSplat } from "@/lib/code-view"

/** The repository row a code read needs. */
export interface CodeRepoRow {
  id: string
  teamId: string
  provider: string | null
  fullName: string
  installationId: number | null
  githubId: number | null
}

interface Deps {
  loadRepo(repositoryId: string): Promise<CodeRepoRow>
  assertMember(userId: string, teamId: string): Promise<void>
  token(repo: CodeRepoRow): Promise<string | null>
}

const defaultDeps: Deps = {
  async loadRepo(repositoryId) {
    const { loadRepository } = await import(`@/lib/trpc/repositories`)
    return loadRepository(repositoryId)
  },
  async assertMember(userId, teamId) {
    await resolveTeamAccess(userId, teamId, `read`)
  },
  async token(repo) {
    const { resolveGatedRepoToken } = await import(`@/lib/trpc/repositories`)
    return resolveGatedRepoToken(repo)
  },
}
let deps: Deps = defaultDeps

export const REF_TTL_MS = 30_000
const SHA_RE = /^[0-9a-f]{40}([0-9a-f]{24})?$/

// Forge calls per member: a burst of 600, 1 per second sustained.
let limiter = new TokenBucketLimiter({ capacity: 600, refillPerHour: 3_600, maxEntries: 10_000 })

const refShas = new CodeCache<ObjectSha | null>({ maxBytes: 2 * 1024 * 1024, size: () => 120 })
const refLists = new CodeCache<CodeRefs>({ maxBytes: 8 * 1024 * 1024, size: jsonBytes })
/** #EXP-2236: a name as a branch or tag (null = neither), 30 s. */
const refNames = new CodeCache<CodeRef | null>({ maxBytes: 2 * 1024 * 1024, size: () => 160 })
const trees = new CodeCache<CodeTree | null>({ maxBytes: 64 * 1024 * 1024, size: (t) => (t ? jsonBytes(t) : 64) })
const fileLists = new CodeCache<CodeFiles>({ maxBytes: 64 * 1024 * 1024, size: jsonBytes })
const blobs = new CodeCache<ForgeBlob>({
  maxBytes: 128 * 1024 * 1024,
  maxEntryBytes: 8 * 1024 * 1024,
  size: (b) => b.bytes.length + 64,
})
const lastCommitsByTree = new CodeCache<CodeLastCommits>({ maxBytes: 32 * 1024 * 1024, size: jsonBytes })
const blames = new CodeCache<CodeBlame | null>({ maxBytes: 32 * 1024 * 1024, size: (b) => (b ? jsonBytes(b) : 64) })
const logs = new CodeCache<CodeLog>({ maxBytes: 16 * 1024 * 1024, size: jsonBytes })
const commitCounts = new CodeCache<number>({ maxBytes: 2 * 1024 * 1024, size: () => 160 })

/** Tests: stub the repo row, the membership gate and the token. */
export function setCodeReadsDepsForTests(next: Partial<Deps> | null): void {
  deps = next ? { ...defaultDeps, ...next } : defaultDeps
}

/** Tests: forget every cache and rate-limit bucket. */
export function resetCodeReadsForTests(): void {
  for (const cache of [refShas, refNames, refLists, trees, fileLists, blobs, lastCommitsByTree, blames, logs, commitCounts]) cache.clear()
  limiter = new TokenBucketLimiter({ capacity: 600, refillPerHour: 3_600, maxEntries: 10_000 })
}

/** Tests: the limiter (a smaller burst). */
export function setCodeReadsLimiterForTests(next: TokenBucketLimiter | null): void {
  limiter = next ?? new TokenBucketLimiter({ capacity: 600, refillPerHour: 3_600, maxEntries: 10_000 })
}

/** A forge refusal as the API's error. */
export function codeReadError(err: unknown): unknown {
  if (err instanceof TRPCError) return err
  if (isGithubRateLimited(err)) return new TRPCError({ code: `TOO_MANY_REQUESTS`, message: err.message })
  if (err instanceof ForgeError) {
    const code: TRPCError[`code`] =
      err.status === 404
        ? `NOT_FOUND`
        : err.status === 403 || err.status === 401
          ? `FORBIDDEN`
          : err.status === 413
            ? `PAYLOAD_TOO_LARGE`
            : err.status === 501 || err.reason === `unsupported`
              ? `NOT_IMPLEMENTED`
              : err.status === 429
                ? `TOO_MANY_REQUESTS`
                : `BAD_GATEWAY`
    return new TRPCError({ code, message: err.message })
  }
  return err
}

/** One member's view of one repo: gated, with the forge behind it. */
interface Ctx {
  row: CodeRepoRow
  userId: string
  /** The forge and its repo (token resolved once, on the first miss). */
  forge(): Promise<{ forge: Forge; repo: ForgeRepo }>
}

async function open(userId: string, repositoryId: string): Promise<Ctx> {
  const row = await deps.loadRepo(repositoryId)
  await deps.assertMember(userId, row.teamId)
  let resolved: Promise<{ forge: Forge; repo: ForgeRepo }> | null = null
  return {
    row,
    userId,
    forge() {
      const take = limiter.tryTake(userId)
      if (!take.ok) {
        throw new TRPCError({ code: `TOO_MANY_REQUESTS`, message: `Too many code reads. Retry in ${take.retryAfterSeconds}s.` })
      }
      resolved ??= (async () => {
        const repo: ForgeRepo = {
          id: row.id,
          fullName: row.fullName,
          provider: (row.provider ?? `github`) as ForgeRepo[`provider`],
          installationId: row.installationId,
          githubId: row.githubId,
          token: row.provider === `ecode` ? undefined : await deps.token(row),
        }
        return { forge: await forgeFor(repo), repo }
      })()
      return resolved
    },
  }
}

async function guarded<T>(run: () => Promise<T>): Promise<T> {
  try {
    return await run()
  } catch (err) {
    throw codeReadError(err)
  }
}

function pathOf(raw: string): string {
  const path = normalizeCodePath(raw)
  if (path === null) throw new TRPCError({ code: `BAD_REQUEST`, message: `Invalid path` })
  return path
}

/** A ref (branch, tag, sha) → its commit; NOT_FOUND when none. */
async function commitOf(ctx: Ctx, ref: string): Promise<ObjectSha> {
  const wanted = ref.trim()
  if (!wanted || wanted.length > 255) throw new TRPCError({ code: `BAD_REQUEST`, message: `Invalid ref` })
  if (SHA_RE.test(wanted)) return wanted
  const key = `${ctx.row.id}|${wanted}`
  let sha = refShas.get(key)
  if (sha === undefined) {
    const { forge, repo } = await ctx.forge()
    sha = await forge.resolveRef(repo, wanted)
    refShas.set(key, sha, REF_TTL_MS)
  }
  if (!sha) throw new TRPCError({ code: `NOT_FOUND`, message: `No branch, tag or commit ${wanted}` })
  return sha
}

/** Folder reads in flight: the Code tab asks for the tree, its last
 *  commits and the README at once (#EXP-2236: one forge call, not three). */
const treesInFlight = new Map<string, Promise<CodeTree | null>>()

async function treeAt(ctx: Ctx, commit: ObjectSha, path: string): Promise<CodeTree | null> {
  const key = `${ctx.row.id}|${commit}|${path}`
  const cached = trees.get(key)
  if (cached !== undefined) return cached
  const flying = treesInFlight.get(key)
  if (flying) return flying
  const read = (async () => {
    const { forge, repo } = await ctx.forge()
    const tree = await forge.tree(repo, { commit, path })
    trees.set(key, tree)
    return tree
  })().finally(() => treesInFlight.delete(key))
  treesInFlight.set(key, read)
  return read
}

function parentOf(path: string): { dir: string; name: string } {
  const at = path.lastIndexOf(`/`)
  return at < 0 ? { dir: ``, name: path } : { dir: path.slice(0, at), name: path.slice(at + 1) }
}

/** The tree entry of a file, null = no such file (or a folder). */
async function fileEntry(ctx: Ctx, commit: ObjectSha, path: string) {
  if (!path) return null
  const { dir, name } = parentOf(path)
  const parent = await treeAt(ctx, commit, dir)
  const entry = parent?.entries.find((e) => e.name === name)
  return entry && (entry.kind === `file` || entry.kind === `symlink`) ? entry : null
}

async function bytesOf(ctx: Ctx, commit: ObjectSha, path: string, entry: { sha: string; size: number | null }): Promise<ForgeBlob | null> {
  const key = `${ctx.row.id}|${entry.sha}`
  const cached = blobs.get(key)
  if (cached) return cached
  const { forge, repo } = await ctx.forge()
  const blob = await forge.blob(repo, { commit, path, sha: entry.sha, size: entry.size })
  if (blob) blobs.set(key, { ...blob, sha: blob.sha || entry.sha })
  return blob
}

async function viewOf(ctx: Ctx, commit: ObjectSha, path: string): Promise<CodeBlob | null> {
  const entry = await fileEntry(ctx, commit, path)
  if (!entry) return null
  const base = {
    commit,
    path,
    sha: entry.sha,
    size: entry.size ?? 0,
    rawUrl: rawUrlOf(ctx.row.id, commit, path),
    downloadUrl: rawUrlOf(ctx.row.id, commit, path, true),
  }
  // Above 1 MB nothing is shown inline but a safe image: no fetch needed.
  if (entry.size != null && entry.size > CODE_TEXT_MAX_BYTES) {
    const image = safeImageType(path)
    return image ? { ...base, kind: `image`, mime: image } : { ...base, kind: `too_large`, lines: null }
  }
  const blob = await bytesOf(ctx, commit, path, entry)
  if (!blob) return null
  return classifyBlob({ ...base, size: entry.size ?? blob.size }, blob)
}

// ── the reads ─────────────────────────────────────────────────────────────

type At = { repositoryId: string; ref: string; path?: string }

/** #EXP-2236: ONE page of refs with the repo's counts (the first page, or
 *  the matches of the ref picker's `query`), 30 s per repo and query. The
 *  Code tab never waits for every ref. */
export function codeRefs(userId: string, input: { repositoryId: string; query?: string | null }): Promise<CodeRefs> {
  return guarded(async () => {
    const ctx = await open(userId, input.repositoryId)
    const query = (input.query ?? ``).trim().slice(0, 100)
    const key = `${ctx.row.id}|${query}`
    const cached = refLists.get(key)
    if (cached) return cached
    const { forge, repo } = await ctx.forge()
    const refs = await forge.refs(repo, query ? { query } : undefined)
    refLists.set(key, refs, REF_TTL_MS)
    // The page's names are real: splat resolution and reads skip the forge.
    for (const ref of refs.refs) {
      refNames.set(`${ctx.row.id}|${ref.name}`, ref, REF_TTL_MS)
      refShas.set(`${ctx.row.id}|${ref.name}`, ref.sha, REF_TTL_MS)
    }
    return refs
  })
}

/**
 * #EXP-2236: a URL splat's ref and path without the full ref list: the
 * LONGEST prefix of the splat that is a real branch or tag wins
 * (`codeSplatCandidates`, `parseCodeSplat`; code-view.json `splitCases`),
 * else the first segment (a sha or an unknown name). The candidates go to
 * the forge in ONE call; each answer is cached 30 s, its commit too (the
 * reads that follow hit the cache).
 */
export function codeResolveSplat(userId: string, input: { repositoryId: string; splat: string }): Promise<CodeSplat> {
  return guarded(async () => {
    const ctx = await open(userId, input.repositoryId)
    const candidates = codeSplatCandidates(input.splat).filter((name) => name.length <= 255 && !SHA_RE.test(name))
    const known = new Map<string, CodeRef | null>()
    const missing: string[] = []
    for (const name of candidates) {
      const hit = refNames.get(`${ctx.row.id}|${name}`)
      if (hit === undefined) missing.push(name)
      else known.set(name, hit)
    }
    if (missing.length) {
      const { forge, repo } = await ctx.forge()
      const found = await forge.lookupRefs(repo, missing)
      missing.forEach((name, i) => {
        const ref = found[i] ?? null
        known.set(name, ref)
        refNames.set(`${ctx.row.id}|${name}`, ref, REF_TTL_MS)
        if (ref) refShas.set(`${ctx.row.id}|${name}`, ref.sha, REF_TTL_MS)
      })
    }
    const real = candidates.filter((name) => known.get(name))
    const { ref, path } = parseCodeSplat(input.splat, real)
    if (!ref) return { ref, path, commit: null }
    const named = known.get(ref)
    if (named) return { ref, path, commit: named.sha }
    // The first segment, not a branch or tag: a sha or nothing.
    const commit = await commitOf(ctx, ref).catch((err: unknown) => {
      if (err instanceof TRPCError && err.code === `NOT_FOUND`) return null
      throw err
    })
    return { ref, path, commit }
  })
}

export function codeTree(userId: string, input: At): Promise<CodeTree | null> {
  return guarded(async () => {
    const ctx = await open(userId, input.repositoryId)
    return treeAt(ctx, await commitOf(ctx, input.ref), pathOf(input.path ?? ``))
  })
}

export function codeBlob(userId: string, input: At): Promise<CodeBlob | null> {
  return guarded(async () => {
    const ctx = await open(userId, input.repositoryId)
    return viewOf(ctx, await commitOf(ctx, input.ref), pathOf(input.path ?? ``))
  })
}

const README_RE = /^readme(\.(md|markdown|mdx|txt|rst|adoc|org))?$/i
const readmeRank = (name: string) => (/\.(md|markdown|mdx)$/i.test(name) ? 0 : /^readme$/i.test(name) ? 1 : 2)

/** The folder's README (GitHub's pick: Markdown first), null = none. */
export function codeReadme(userId: string, input: At): Promise<CodeBlob | null> {
  return guarded(async () => {
    const ctx = await open(userId, input.repositoryId)
    const commit = await commitOf(ctx, input.ref)
    const dir = pathOf(input.path ?? ``)
    const tree = await treeAt(ctx, commit, dir)
    const readme = tree?.entries
      .filter((e) => e.kind === `file` && README_RE.test(e.name))
      .sort((a, b) => readmeRank(a.name) - readmeRank(b.name))[0]
    return readme ? viewOf(ctx, commit, readme.path) : null
  })
}

/** A path's commit count at `commit`: the forge's answer, kept by commit
 *  sha + path (it never changes); a forge answering null (a later log page)
 *  reads it back. */
function countOf(repositoryId: string, commit: ObjectSha, path: string, found: number | null | undefined): number | null {
  const key = `${repositoryId}|${commit}|${path}`
  if (typeof found === `number`) {
    commitCounts.set(key, found)
    return found
  }
  return commitCounts.get(key) ?? null
}

/**
 * The last commit per entry of one folder: cached by the folder's tree sha
 * AND the commit viewed. The same tree on two branches can have different
 * histories (#EXP-2228), so the tree sha alone would show stale commits.
 */
export function codeLastCommits(userId: string, input: At): Promise<CodeLastCommits | null> {
  return guarded(async () => {
    const ctx = await open(userId, input.repositoryId)
    const commit = await commitOf(ctx, input.ref)
    const path = pathOf(input.path ?? ``)
    const tree = await treeAt(ctx, commit, path)
    if (!tree) return null
    const key = `${ctx.row.id}|${commit}|${path}|${tree.sha}`
    const cached = lastCommitsByTree.get(key)
    if (cached) return cached
    const { forge, repo } = await ctx.forge()
    const found = await forge.lastCommits(repo, { commit, path, entries: tree.entries.map((e) => e.name) })
    const answer = { ...found, count: countOf(ctx.row.id, commit, path, found.count) }
    lastCommitsByTree.set(key, answer)
    return answer
  })
}

export function codeLog(userId: string, input: At & { cursor?: string | null; limit?: number }): Promise<CodeLog> {
  return guarded(async () => {
    const ctx = await open(userId, input.repositoryId)
    const commit = await commitOf(ctx, input.ref)
    const path = pathOf(input.path ?? ``)
    const limit = Math.max(1, Math.min(100, input.limit ?? 30))
    const key = `${ctx.row.id}|${commit}|${path}|${input.cursor ?? ``}|${limit}`
    const cached = logs.get(key)
    if (cached) return cached
    const { forge, repo } = await ctx.forge()
    const page = await forge.log(repo, { commit, path, cursor: input.cursor ?? null, limit })
    const log = { ...page, count: countOf(ctx.row.id, commit, path, page.count) }
    logs.set(key, log)
    return log
  })
}

export function codeBlame(userId: string, input: At): Promise<CodeBlame | null> {
  return guarded(async () => {
    const ctx = await open(userId, input.repositoryId)
    const commit = await commitOf(ctx, input.ref)
    const path = pathOf(input.path ?? ``)
    if (!path) return null
    const key = `${ctx.row.id}|${commit}|${path}`
    const cached = blames.get(key)
    if (cached !== undefined) return cached
    const { forge, repo } = await ctx.forge()
    const blame = await forge.blame(repo, { commit, path })
    blames.set(key, blame)
    return blame
  })
}

export function codeFiles(userId: string, input: { repositoryId: string; ref: string }): Promise<CodeFiles> {
  return guarded(async () => {
    const ctx = await open(userId, input.repositoryId)
    const commit = await commitOf(ctx, input.ref)
    const key = `${ctx.row.id}|${commit}`
    const cached = fileLists.get(key)
    if (cached) return cached
    const { forge, repo } = await ctx.forge()
    const files = await forge.listPaths(repo, { commit })
    fileLists.set(key, files)
    return files
  })
}

/** The raw endpoint's bytes, null = no such file. `immutable` = the ref
 *  named a commit sha. */
export function codeRaw(
  userId: string,
  input: { repositoryId: string; ref: string; path: string }
): Promise<{ path: string; commit: ObjectSha; bytes: Uint8Array; immutable: boolean } | null> {
  return guarded(async () => {
    const ctx = await open(userId, input.repositoryId)
    const commit = await commitOf(ctx, input.ref)
    const path = pathOf(input.path)
    const entry = await fileEntry(ctx, commit, path)
    if (!entry) return null
    const blob = await bytesOf(ctx, commit, path, entry)
    if (!blob) return null
    return { path, commit, bytes: blob.bytes, immutable: SHA_RE.test(input.ref.trim()) }
  })
}
