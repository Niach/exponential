import crypto from "node:crypto"

// #EXP-1616: the short-lived, repo-scoped credential of eCode's own git.
// `repositories.credentials` hands one to a member's device (git-remote-exp
// sends it as the bearer of `/api/ecode/git/*`); a device job carries one
// minted with scope `job` (the merge, backup, repack and restore jobs: the
// only callers that may record a bundle, swap packs or replace every ref).
// The token IS the authorization at the routes, re-checked against the
// member's CURRENT membership on every call (`git-routes.ts`), so a token
// outliving a removal is refused. Same HMAC family as the app's other
// BETTER_AUTH_SECRET tokens, with its own domain-separation context.
const CONTEXT = `exp-ecode-git:v1:`

export const REPO_TOKEN_TTL_MS = 60 * 60 * 1000
export const JOB_TOKEN_TTL_MS = 20 * 60 * 1000

export type RepoTokenScope = `member` | `job`

export interface RepoTokenPayload {
  /** The repository. */
  r: string
  /** The member it was minted for (a job: the device's owner). */
  u: string
  s: RepoTokenScope
  /** Unix ms expiry. */
  exp: number
  /** Unix ms it was minted. */
  iat: number
  /** #EXP-2860: the job a `job` token belongs to (its `device_commands` row
   *  and op): good for that op only, and only while the row is pending. */
  c?: string
  j?: string
}

function secret(): string {
  const key = process.env.BETTER_AUTH_SECRET
  if (!key) throw new Error(`BETTER_AUTH_SECRET is not set`)
  return key
}

function sign(body: string, key: string): string {
  return crypto.createHmac(`sha256`, key).update(CONTEXT + body).digest(`base64url`)
}

/** `expg_<payload>.<mac>`: the prefix lets log redaction and the helper spot it. */
export function mintRepoToken(input: {
  repositoryId: string
  userId: string
  scope?: RepoTokenScope
  now?: number
  /** #EXP-2860: the job (scope `job`). */
  job?: { commandId: string; op: string }
  /** #EXP-2176: a longer job (an import, a first mirror push). */
  ttlMs?: number
}): { token: string; expiresAt: Date } {
  const scope = input.scope ?? `member`
  const iat = input.now ?? Date.now()
  const exp = iat + (input.ttlMs ?? (scope === `job` ? JOB_TOKEN_TTL_MS : REPO_TOKEN_TTL_MS))
  const payload: RepoTokenPayload = { r: input.repositoryId, u: input.userId, s: scope, exp, iat, ...(input.job ? { c: input.job.commandId, j: input.job.op } : {}) }
  const body = Buffer.from(JSON.stringify(payload)).toString(`base64url`)
  return { token: `expg_${body}.${sign(body, secret())}`, expiresAt: new Date(exp) }
}

/** The payload of a valid, unexpired token; null otherwise (never throws). */
export function verifyRepoToken(token: string, now = Date.now()): RepoTokenPayload | null {
  const key = process.env.BETTER_AUTH_SECRET
  if (!key || !token.startsWith(`expg_`)) return null
  const [body, mac] = token.slice(5).split(`.`)
  if (!body || !mac) return null
  const expected = Buffer.from(sign(body, key))
  const given = Buffer.from(mac)
  if (expected.length !== given.length || !crypto.timingSafeEqual(expected, given)) return null
  try {
    const payload = JSON.parse(Buffer.from(body, `base64url`).toString(`utf8`)) as RepoTokenPayload
    if (typeof payload.r !== `string` || typeof payload.u !== `string` || typeof payload.exp !== `number`) return null
    if (payload.s !== `member` && payload.s !== `job`) return null
    if (payload.exp <= now) return null
    // Minted before tokens said when: never newer than this (a job may run longer).
    return { ...payload, iat: typeof payload.iat === `number` ? payload.iat : payload.s === `job` ? 0 : payload.exp - REPO_TOKEN_TTL_MS }
  } catch {
    return null
  }
}
