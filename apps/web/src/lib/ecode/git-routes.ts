// #EXP-1616: `/api/ecode/git/<op>`, the wire of eCode's own git. Its
// clients are `git-remote-exp` (a member's `git clone/fetch/push
// exp://<team>/<repo>`) and the device jobs; the bearer is a repo token
// (`repo-token.ts`), re-checked against the member's CURRENT membership on
// every call. The server moves no object bytes: it hands out presigned URLs
// (device ↔ bucket), records packs and moves refs by CAS.
//
//   GET  refs                → {head, refs}                         member
//   GET  packs?after=<seq>   → {packs: [{id, seq, bytes, url}]}     member
//   POST upload {kind, bytes}→ {key, url} (a presigned PUT)         member (bundle: job)
//   POST push {pack, updates}→ {ok} | 409 {rejected}                member
//   GET  object?key=         → {url} (a presigned GET)              job
//   POST bundle {key, refs}  → {ok} (a backup landed)               job
//   POST repack {pack, replaces} → {ok}                             job
//   POST restore {pack, refs}→ {ok} (replaces every pack and ref)   job
//
// #EXP-2860: a push never changes a protected default branch
// (protected-branch.ts); a job's token is good for its own op while its
// command is pending, and only an import's moves refs by push.
import { TRPCError } from "@trpc/server"
import { eq } from "drizzle-orm"
import { z } from "zod"
import { db } from "@/db/connection"
import { repositories } from "@/db/schema"
import { hasEndedSince } from "@/lib/auth/access-ends"
import { resolveTeamAccess } from "@/lib/auth/access"
import {
  HEADS,
  WIP,
  livePacks,
  listRefs,
  pruneSuperseded,
  recordBundle,
  recordPush,
  recordUpload,
  replaceRepository,
  repoObjectPrefix,
  swapPacks,
  validRef,
  validSha,
  JobOver,
  type RefUpdate,
} from "@/lib/ecode/git-store"
import type { EcodeMaintenanceJob, TokenJob } from "@/lib/ecode/jobs"
import { PROTECTED_BRANCH_MESSAGE } from "@/lib/ecode/protected-branch"
import { verifyRepoToken, type RepoTokenPayload } from "@/lib/ecode/repo-token"

/** The largest object one upload may be (a repo's first push included). */
export const MAX_UPLOAD_BYTES = 2 * 1024 * 1024 * 1024
/** Past this many live packs a push queues a repack (fetches stay cheap). */
export const REPACK_AT = 48

interface Caller {
  token: RepoTokenPayload
  repo: { id: string; teamId: string; fullName: string; defaultBranch: string }
}

function fail(code: TRPCError[`code`], message: string): never {
  throw new TRPCError({ code, message })
}

async function authorize(request: Request): Promise<Caller> {
  const header = request.headers.get(`authorization`) ?? ``
  const token = verifyRepoToken(header.replace(/^Bearer\s+/i, ``))
  if (!token) fail(`UNAUTHORIZED`, `Unauthorized`)
  const [repo] = await db
    .select({
      id: repositories.id,
      teamId: repositories.teamId,
      fullName: repositories.fullName,
      defaultBranch: repositories.defaultBranch,
      override: repositories.defaultBranchOverride,
      provider: repositories.provider,
      archivedAt: repositories.archivedAt,
    })
    .from(repositories)
    .where(eq(repositories.id, token.r))
    .limit(1)
  if (!repo || repo.provider !== `ecode` || repo.archivedAt) fail(`NOT_FOUND`, `Repository not found`)
  // #EXP-2860: a job's token ends with its job.
  if (token.s === `job`) {
    const { jobRuns } = await import(`@/lib/ecode/jobs`)
    const job = tokenJob(token)
    if (!job || !(await jobRuns(job))) fail(`UNAUTHORIZED`, `This job is over`)
  }
  // Everything of the member's ended after it was minted (lib/auth/end-access.ts).
  if (await hasEndedSince(db, token.u, token.iat)) fail(`UNAUTHORIZED`, `Unauthorized`)
  // Members push (#EXP-1616 access); a removed member's token stops here.
  await resolveTeamAccess(token.u, repo.teamId)
  return {
    token,
    repo: { id: repo.id, teamId: repo.teamId, fullName: repo.fullName, defaultBranch: repo.override ?? repo.defaultBranch },
  }
}

/** The job a token was minted for (#EXP-2860). */
function tokenJob(token: RepoTokenPayload): TokenJob | undefined {
  return token.s === `job` && token.c && token.j ? { commandId: token.c, op: token.j, repositoryId: token.r, userId: token.u } : undefined
}

/** Only the device job of `op` (#EXP-2860). */
function requireJob(caller: Caller, op: EcodeMaintenanceJob[`op`]) {
  if (caller.token.s !== `job` || caller.token.j !== op) fail(`FORBIDDEN`, `Only a ${op} job may do this`)
}

/** A key this repo owns (an upload it was handed). */
function ownedKey(caller: Caller, key: string, kind: `pack` | `bundle`): string {
  const prefix = `${repoObjectPrefix(caller.repo.teamId, caller.repo.id)}${kind}s/`
  if (!key.startsWith(prefix) || key.includes(`..`)) fail(`BAD_REQUEST`, `Not an object of this repository`)
  return key
}

/** The stored size of an uploaded object (never what the client claims). */
async function storedBytes(key: string): Promise<number> {
  const { headObject } = await import(`@/lib/storage`)
  const head = await headObject(key)
  if (!head) fail(`PRECONDITION_FAILED`, `The upload ${key} is not in the bucket`)
  return head.sizeBytes
}

const sha = z.string().refine(validSha, `not a sha`)
const updateSchema = z.object({
  ref: z.string().refine(validRef, `not a valid ref`),
  old: sha.nullable(),
  new: sha.nullable(),
})
const refsSchema = z.record(z.string().refine(validRef), sha)

async function body<T>(request: Request, schema: z.ZodType<T>): Promise<T> {
  const parsed = schema.safeParse(await request.json().catch(() => null))
  if (!parsed.success) fail(`BAD_REQUEST`, parsed.error.issues.map((i) => i.message).join(`; `))
  return parsed.data
}

type Handler = (caller: Caller, request: Request, url: URL) => Promise<unknown>

const routes: Record<string, Partial<Record<`GET` | `POST`, Handler>>> = {
  refs: {
    GET: async (caller) => ({ head: `${HEADS}${caller.repo.defaultBranch}`, refs: await listRefs(caller.repo.id) }),
  },

  packs: {
    GET: async (caller, _request, url) => {
      const after = Number(url.searchParams.get(`after`) ?? 0) || 0
      const { presignGet } = await import(`@/lib/storage`)
      const packs = await livePacks(caller.repo.id, after)
      return { packs: await Promise.all(packs.map(async (p) => ({ id: p.id, seq: p.seq, bytes: p.bytes, url: await presignGet(p.key) }))) }
    },
  },

  upload: {
    POST: async (caller, request) => {
      const input = await body(request, z.object({ kind: z.enum([`pack`, `bundle`]), bytes: z.number().int().positive().max(MAX_UPLOAD_BYTES) }))
      if (input.kind === `bundle`) requireJob(caller, `backup`)
      const { assertWithinStorageLimit } = await import(`@/lib/billing`)
      await assertWithinStorageLimit(caller.repo.teamId, input.bytes)
      const key = `${repoObjectPrefix(caller.repo.teamId, caller.repo.id)}${input.kind}s/${crypto.randomUUID()}.${input.kind}`
      // Counted from the grant on; an upload never committed is swept.
      await recordUpload({ teamId: caller.repo.teamId, repositoryId: caller.repo.id, key, bytes: input.bytes })
      const { presignPut } = await import(`@/lib/storage`)
      return { key, url: await presignPut(key, input.bytes) }
    },
  },

  push: {
    POST: async (caller, request) => {
      const input = await body(request, z.object({ pack: z.string().nullable().optional(), updates: z.array(updateSchema).max(500) }))
      const updates: RefUpdate[] = input.updates
      const isJob = caller.token.s === `job`
      // #EXP-2860: the other jobs only send objects.
      if (isJob && updates.length > 0) requireJob(caller, `import`)
      for (const u of updates) {
        // #EXP-2393: plus the desktop's work-in-progress snapshots.
        if (!u.ref.startsWith(HEADS) && !u.ref.startsWith(`refs/tags/`) && !u.ref.startsWith(WIP)) {
          fail(`BAD_REQUEST`, `Only branches, tags and work-in-progress snapshots are pushed: ${u.ref}`)
        }
        // The default branch never goes (`git push --delete main`).
        if (u.new === null && u.ref === `${HEADS}${caller.repo.defaultBranch}`) fail(`FORBIDDEN`, `The default branch cannot be deleted`)
      }
      const pack = input.pack ? { key: ownedKey(caller, input.pack, `pack`), bytes: 0 } : null
      if (pack) pack.bytes = await storedBytes(pack.key)
      const pushed = await recordPush({ teamId: caller.repo.teamId, repositoryId: caller.repo.id, pack, updates, importJob: updates.length > 0 ? tokenJob(caller.token) : undefined })
      if (`protected` in pushed) fail(`FORBIDDEN`, PROTECTED_BRANCH_MESSAGE)
      if (!pushed.ok) return { status: 409, body: { ok: false, rejected: pushed.rejected } }
      await afterPush(caller, updates)
      return { ok: true }
    },
  },

  object: {
    GET: async (caller, _request, url) => {
      requireJob(caller, `restore`)
      const key = url.searchParams.get(`key`) ?? ``
      const owned = key.includes(`/bundles/`) ? ownedKey(caller, key, `bundle`) : ownedKey(caller, key, `pack`)
      const { presignGet } = await import(`@/lib/storage`)
      return { url: await presignGet(owned) }
    },
  },

  bundle: {
    POST: async (caller, request) => {
      requireJob(caller, `backup`)
      const input = await body(request, z.object({ key: z.string(), refs: refsSchema }))
      const key = ownedKey(caller, input.key, `bundle`)
      await recordBundle({ teamId: caller.repo.teamId, repositoryId: caller.repo.id, key, bytes: await storedBytes(key), refs: input.refs })
      return { ok: true }
    },
  },

  repack: {
    POST: async (caller, request) => {
      requireJob(caller, `repack`)
      const input = await body(request, z.object({ pack: z.string(), replaces: z.array(z.string().uuid()).max(10_000) }))
      const key = ownedKey(caller, input.pack, `pack`)
      await swapPacks({ teamId: caller.repo.teamId, repositoryId: caller.repo.id, pack: { key, bytes: await storedBytes(key) }, replaces: input.replaces })
      await pruneSuperseded(caller.repo.id)
      return { ok: true }
    },
  },

  restore: {
    POST: async (caller, request) => {
      requireJob(caller, `restore`)
      const input = await body(request, z.object({ pack: z.string(), refs: refsSchema }))
      const key = ownedKey(caller, input.pack, `pack`)
      await replaceRepository({ teamId: caller.repo.teamId, repositoryId: caller.repo.id, pack: { key, bytes: await storedBytes(key) }, refs: input.refs, job: tokenJob(caller.token) })
      // #EXP-2176: a restore moves every ref; the mirror follows.
      const { noteRefChangeLater } = await import(`@/lib/ecode/sync`)
      noteRefChangeLater(caller.repo.id, `all`)
      return { ok: true }
    },
  },
}

/** What GitHub's `push` webhook does, plus the repack once packs pile up. */
async function afterPush(caller: Caller, pushed: RefUpdate[]): Promise<void> {
  // #EXP-2393: a snapshot (refs/exp-wip/*) moves nothing else: no push event
  // (PR sync, CI, merge train), no mirror, no code index.
  const updates = pushed.filter((u) => !u.ref.startsWith(WIP))
  if (updates.length > 0) await announcePush(caller, updates)
  const { queueMaintenance } = await import(`@/lib/ecode/jobs`)
  // #EXP-2377: a push that moves the default branch is backed up like a
  // landing (an import, a mirror source or a repo that never lands a PR had
  // no bundle at all); a pending backup coalesces the next ones.
  if (updates.some((u) => u.ref === `${HEADS}${caller.repo.defaultBranch}` && u.new !== null)) {
    await queueMaintenance(caller.repo, { op: `backup` }).catch(() => null)
  }
  if ((await livePacks(caller.repo.id)).length >= REPACK_AT) {
    await queueMaintenance(caller.repo, { op: `repack` }).catch(() => null)
  }
}

async function announcePush(caller: Caller, updates: RefUpdate[]): Promise<void> {
  const { pgEcodeHost } = await import(`@/lib/ecode/ecode-host`)
  const repo = { id: caller.repo.id, fullName: caller.repo.fullName, provider: `ecode` as const }
  const events = updates
    .filter((u) => u.ref.startsWith(HEADS))
    .map((u) =>
      u.new === null
        ? { kind: `branch_deleted` as const, branch: u.ref.slice(HEADS.length) }
        : { kind: `pushed` as const, branch: u.ref.slice(HEADS.length), sha: u.new }
    )
  await pgEcodeHost.publish(repo, events).catch((err: unknown) => console.error(`[ecode] push events failed`, err))
  // #EXP-2176: every pushed branch or tag reaches the mirror.
  const { noteRefChangeLater } = await import(`@/lib/ecode/sync`)
  noteRefChangeLater(caller.repo.id, updates.map((u) => u.ref))
  // #EXP-2226: the code reads' pack index and `repo_commits`, off the push's path.
  void import(`@/lib/ecode/code/object-store`)
    .then(({ indexAfterPush }) => indexAfterPush(caller.repo.id))
    .catch((err: unknown) => console.error(`[ecode] indexing the push failed`, err))
}

/** The route's one handler: `/api/ecode/git/<op>`. */
export async function handleGitRequest(request: Request, op: string): Promise<Response> {
  const { errorToResponse } = await import(`@/lib/http-errors`)
  try {
    const handler = routes[op]?.[request.method as `GET` | `POST`]
    if (!handler) return Response.json({ error: `Not found` }, { status: 404 })
    const caller = await authorize(request)
    const out = (await handler(caller, request, new URL(request.url))) as { status?: number; body?: unknown }
    if (out && typeof out.status === `number` && `body` in out) return Response.json(out.body, { status: out.status })
    return Response.json(out)
  } catch (err) {
    if (err instanceof JobOver) return errorToResponse(new TRPCError({ code: `UNAUTHORIZED`, message: err.message }))
    return errorToResponse(err)
  }
}
