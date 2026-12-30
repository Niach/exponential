// EXP-1111: `POST /api/cli/install-token/redeem` — body `{"token":"expi_…"}`
// → 200 `{"access_token","token_type":"Bearer"}`, the SAME credential the
// device-code flow's `/api/auth/device/token` returns on approval: a Better
// Auth session minted through `internalAdapter.createSession` (so the session
// hooks — placeholder claim included — run as for any sign-in) and accepted
// everywhere via the bearer plugin. Every failure is ONE shape, 400
// `{"error":"invalid_token"}` (never 404 — the nitro dev bridge mangles
// 404-status responses), bar the per-IP ceiling's 429.
import { db } from "@/db/connection"
import { auth } from "@/lib/auth"
import { APIError } from "better-auth/api"
import { assertSignInStands } from "@/lib/auth/end-access-plugin"
import { noteDerivedSignIn, type SignInStore } from "@/lib/auth/fresh-sign-in"
import { logSignInEvent } from "@/lib/auth/sign-in-log"
import { clientIpFromRequest } from "@/lib/widget/rate-limit"
import {
  bindCloudSession,
  claimInstallToken,
  installTokenRedeemLimiter,
  type InstallTokenClaim,
} from "@/lib/auth/cli-install-token"

const NO_STORE = { "Cache-Control": `no-store`, Pragma: `no-cache` }

export interface RedeemDeps {
  claim: (token: unknown) => Promise<InstallTokenClaim | null>
  createSession: (
    userId: string,
    meta: { ipAddress: string; userAgent: string; signedInWith: string | null },
    startedAt: number
  ) => Promise<{ token: string; id: string } | null>
  /** #EXP-2363: a cloud device's token binds the new session to the device. */
  bindCloud: (cloudDeviceId: string, sessionId: string) => Promise<void>
  allow: (ip: string) => boolean
}

const defaultDeps: RedeemDeps = {
  claim: (token) => claimInstallToken(db, token),
  createSession: async (userId, meta, startedAt) => {
    const ctx = await auth.$context
    const session = await ctx.internalAdapter.createSession(userId, false, meta)
    if (session) await assertSignInStands(db, session, startedAt)
    if (session) await noteDerivedSignIn(ctx as unknown as SignInStore, session.id)
    return session
  },
  bindCloud: (cloudDeviceId, sessionId) => bindCloudSession(db, cloudDeviceId, sessionId),
  allow: (ip) => installTokenRedeemLimiter.tryTake(ip).ok,
}

function invalidToken(): Response {
  return Response.json(
    { error: `invalid_token` },
    { status: 400, headers: NO_STORE }
  )
}

export async function redeemInstallTokenRequest(
  request: Request,
  deps: RedeemDeps = defaultDeps
): Promise<Response> {
  const startedAt = Date.now()
  const ip = clientIpFromRequest(request)
  if (!deps.allow(ip)) {
    return Response.json(
      { error: `slow_down` },
      { status: 429, headers: NO_STORE }
    )
  }
  let body: unknown
  try {
    body = await request.json()
  } catch {
    return invalidToken()
  }
  const token = (body as { token?: unknown } | null)?.token
  const claim = await deps.claim(token)
  if (!claim) return invalidToken()
  const meta = { ipAddress: ip === `unknown` ? `` : ip, userAgent: request.headers.get(`user-agent`) ?? ``, signedInWith: claim.signedInWith }
  let session: Awaited<ReturnType<RedeemDeps[`createSession`]>>
  try {
    session = await deps.createSession(claim.userId, meta, startedAt)
  } catch (err) {
    if (err instanceof APIError) return invalidToken()
    throw err
  }
  if (!session) {
    return Response.json(
      { error: `server_error` },
      { status: 500, headers: NO_STORE }
    )
  }
  logSignInEvent({
    kind: `sign-in`,
    via: `install-token`,
    userId: claim.userId,
    sessionId: session.id,
    ...(claim.cloudDeviceId ? { cloudDeviceId: claim.cloudDeviceId } : {}),
  })
  if (claim.cloudDeviceId) await deps.bindCloud(claim.cloudDeviceId, session.id)
  return Response.json(
    { access_token: session.token, token_type: `Bearer` },
    { headers: NO_STORE }
  )
}
