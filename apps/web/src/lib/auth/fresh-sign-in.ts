// "Confirm it's you" (fixtures/step-up.json, lib/auth/step-up.ts): changing a
// way into the account asks for a fresh sign-in, one where the person proved
// who they are within the last day: by signing in, or in the step-up sheet.
//
// A sign-in made from another sign-in (a device code approved in the browser,
// an install link) proves nothing by itself: it is not fresh until the sheet
// has been answered. Its note is a verification row that lasts as long as a
// sign-in counts as fresh, so no other place needs to know about it.
import { APIError, getSessionFromCtx } from "better-auth/api"
import { bearer } from "better-auth/plugins"
import type { AuthConfig } from "@/lib/auth/config"
import { STEP_UP_COPY, STEP_UP_NOT_FRESH } from "@exp/domain-contract/step-up"

/** Better Auth's own `session.freshAge` default, set in lib/auth/index.ts. */
export const FRESH_SIGN_IN_SECONDS = 60 * 60 * 24

type Where = { field: string; value: string; operator?: `starts_with` }

/** The parts of Better Auth's context used here (`ctx.context`, `auth.$context`). */
export interface SignInStore {
  adapter: {
    findOne: <T>(query: { model: string; where: Where[] }) => Promise<T | null>
    deleteMany: (query: { model: string; where: Where[] }) => Promise<number>
  }
  internalAdapter: {
    findVerificationValue: (identifier: string) => Promise<{ value: string; expiresAt: Date | string } | null | undefined>
    createVerificationValue: (row: { identifier: string; value: string; expiresAt: Date }) => Promise<unknown>
    deleteVerificationByIdentifier: (identifier: string) => Promise<unknown>
  }
}

const madeFrom = (signInId: string) => `made-from-sign-in:${signInId}`

/** This sign-in was made from another one. */
export async function noteDerivedSignIn(store: SignInStore, signInId: string, now = Date.now()): Promise<void> {
  await store.internalAdapter.createVerificationValue({
    identifier: madeFrom(signInId),
    value: `1`,
    expiresAt: new Date(now + FRESH_SIGN_IN_SECONDS * 1000),
  })
}

/** The person proved it on this sign-in. */
export async function noteProvenSignIn(store: SignInStore, signInId: string): Promise<void> {
  await store.internalAdapter.deleteVerificationByIdentifier(madeFrom(signInId))
}

/** Read from the sign-in's row, never from a cached cookie. */
export async function isFreshSignIn(store: SignInStore, signInId: string, now = Date.now()): Promise<boolean> {
  const row = await store.adapter.findOne<{ createdAt: Date | string }>({
    model: `session`,
    where: [{ field: `id`, value: signInId }],
  })
  if (!row) return false
  const age = now - new Date(row.createdAt).getTime()
  if (!(age < FRESH_SIGN_IN_SECONDS * 1000)) return false
  const note = await store.internalAdapter.findVerificationValue(madeFrom(signInId))
  return !note || new Date(note.expiresAt).getTime() <= now
}

type HookContext = Parameters<typeof getSessionFromCtx>[0]
const readBearer = bearer().hooks.before[0]!.handler

/** The sign-in a request comes with, inside a `before` hook. The bearer
 *  plugin's cookie reaches the endpoint but no other hook, so it is made here
 *  too: a token counts before a cookie, as it does for the endpoint. Read from
 *  its row, and left on the context for the endpoint. */
export async function signInOfHook(ctx: HookContext): ReturnType<typeof getSessionFromCtx> {
  const read = (await readBearer({ ...ctx, returnHeaders: false } as never)) as { context?: { headers?: Headers } } | undefined
  const headers = read?.context?.headers ?? ctx.headers
  ctx.context.session = null
  return getSessionFromCtx({ ...ctx, headers } as HookContext, { disableCookieCache: true })
}

const FRESH_PATHS = new Set([
  `/unlink-account`,
  `/email-otp/request-email-change`,
  `/email-otp/change-email`,
  `/passkey/generate-register-options`,
  `/passkey/verify-registration`,
])

/** Pure: linking this provider adds a way in. GitHub without its login is
 *  only a connection to repositories. */
export function linkNeedsFreshSignIn(provider: unknown, config: Pick<AuthConfig, `githubLoginEnabled`>): boolean {
  return provider !== `github` || config.githubLoginEnabled
}

/** Pure: does this endpoint ask for a fresh sign-in? */
export function needsFreshSignIn(
  path: string | undefined,
  body: unknown,
  config: Pick<AuthConfig, `githubLoginEnabled`>
): boolean {
  if (!path) return false
  if (path === `/link-social`) return linkNeedsFreshSignIn((body as { provider?: unknown } | null | undefined)?.provider, config)
  return FRESH_PATHS.has(path)
}

/** The provider a sign-in or link was started with, kept in its state. */
export const STARTED_WITH = `exp_provider`

/** What the state of a provider's callback says about how it was started;
 *  null = no such state, which the endpoint refuses. */
export async function startedFlow(store: SignInStore, state: unknown): Promise<{ provider: unknown; link: boolean } | null> {
  if (typeof state !== `string`) return null
  const row = await store.internalAdapter.findVerificationValue(`auth-state:${state}`)
  if (!row) return null
  const { link, serverContext } = JSON.parse(row.value) as { link?: unknown; serverContext?: Record<string, unknown> }
  return { provider: serverContext?.[STARTED_WITH], link: Boolean(link) }
}

/** Clients without the sheet at this place show the message. */
export const NOT_FRESH_MESSAGE: string = STEP_UP_COPY.notFresh

export function notFreshError(): APIError {
  return new APIError(`FORBIDDEN`, { code: STEP_UP_NOT_FRESH, message: NOT_FRESH_MESSAGE })
}

/** A reset link mailed to the address an account had before ends with it. */
export async function endResetLinks(store: SignInStore, userId: string): Promise<void> {
  await store.adapter.deleteMany({
    model: `verification`,
    where: [
      { field: `value`, value: userId },
      { field: `identifier`, value: `reset-password:`, operator: `starts_with` },
    ],
  })
}
