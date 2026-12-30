// EXP-1026: an email-code sign-up asks for a name. Better Auth's
// `POST /sign-in/email-otp` takes an optional `name`, used only when it
// CREATES the user — but it consumes the code before it creates anyone, so a
// client cannot learn "this is a new account" and then resubmit. This gate
// runs in `hooks.before` on that path, ahead of the plugin:
//
//   header `X-Exp-Ask-Name: 1` + no users row for the address + blank `name`
//   + a VALID live code → 400 `{ code: "NAME_REQUIRED" }`, code left intact.
//
// The code is only READ here (never consumed, never counted): an invalid,
// expired or exhausted code falls through to the plugin, which answers and
// counts it exactly as it always has. Existing accounts — unclaimed EXP-630
// placeholders included, they HAVE a users row — never see the step. A
// request without the header keeps today's behaviour, including the
// mailbox-local-part name default (`fallbackUserName`) for API-driven and old
// clients.
import { createHash, timingSafeEqual } from "node:crypto"
import { APIError, createAuthMiddleware } from "better-auth/api"
import { noteStart } from "./access-ends"
import { ASK_NAME_HEADER, NAME_REQUIRED_CODE } from "./sign-up-copy"

export const EMAIL_OTP_SIGN_IN_PATH = `/sign-in/email-otp`

export interface AskNameAdapter {
  findUserByEmail: (email: string) => Promise<unknown>
  findVerificationValue: (
    identifier: string
  ) => Promise<{ value: string; expiresAt: Date } | null | undefined>
}

/** The plugin's identifier for a sign-in code (`toOTPIdentifier`). */
export function signInOtpIdentifier(email: string): string {
  return `sign-in-otp-${email}`
}

/** What is stored of a code (the plugin's `storeOTP.hash`): sha256, base64url,
 *  unpadded, and whether it is one of the longer ones (code-limits.ts). */
export function hashOtp(otp: string): string {
  const digest = createHash(`sha256`).update(otp).digest(`base64url`)
  return otp.length > SHORT_CODE_DIGITS ? `${LONG_CODE_MARK}${digest}` : digest
}
export const SHORT_CODE_DIGITS = 6
export const LONG_CODE_MARK = `long.`

function sameString(a: string, b: string): boolean {
  const left = Buffer.from(a)
  const right = Buffer.from(b)
  return left.length === right.length && timingSafeEqual(left, right)
}

function hasText(value: unknown): boolean {
  return typeof value === `string` && value.trim().length > 0
}

/**
 * True when this sign-in must pause on the name step. Every "no" lets the
 * request through to the plugin untouched.
 */
export async function nameRequiredForOtpSignIn(
  request: {
    headers: Headers | null | undefined
    body: unknown
    /** The plugin's `disableSignUp`: a closed instance creates nobody, so
     *  there is no name to ask for (the plugin answers INVALID_OTP). */
    signUpDisabled: boolean
    allowedAttempts: number
  },
  adapter: AskNameAdapter
): Promise<boolean> {
  if (request.headers?.get(ASK_NAME_HEADER) !== `1`) return false
  if (request.signUpDisabled) return false
  const body = (request.body ?? {}) as {
    email?: unknown
    otp?: unknown
    name?: unknown
  }
  if (typeof body.email !== `string` || typeof body.otp !== `string`) {
    return false
  }
  if (hasText(body.name)) return false
  const email = body.email.toLowerCase()
  if (await adapter.findUserByEmail(email)) return false

  const stored = await adapter.findVerificationValue(signInOtpIdentifier(email))
  if (!stored || stored.expiresAt < new Date()) return false
  const colon = stored.value.lastIndexOf(`:`)
  const digest = colon === -1 ? stored.value : stored.value.slice(0, colon)
  const attempts = colon === -1 ? `` : stored.value.slice(colon + 1)
  if (attempts && Number.parseInt(attempts, 10) >= request.allowedAttempts) {
    return false
  }
  return sameString(hashOtp(body.otp), digest)
}

/** The cap on a sign-up name, in characters (code points). */
export const SIGN_UP_NAME_MAX = 100

/** The `name` the plugin gets: trimmed and capped. An all-whitespace name
 *  comes out as `` (no name), which the plugin stores as the empty string
 *  and `fallbackUserName` then defaults, exactly as for a blank one. */
export function normalizeSignUpName(name: string): string {
  return Array.from(name.trim()).slice(0, SIGN_UP_NAME_MAX).join(``).trimEnd()
}

/** The `hooks.before` middleware (`lib/auth/index.ts`): throws the plugin's
 *  own error shape, `{ code, message }`, as a 400. Otherwise it hands the
 *  plugin a trimmed, capped `name`; a body without a string `name` passes
 *  untouched. */
export function askNameBeforeHook(options: {
  signUpDisabled: boolean
  allowedAttempts: number
  /** Counts the try (lib/auth/code-limits.ts), before the code is looked at. */
  countTry?: (body: unknown, headers: Headers | undefined, adapter: AskNameAdapter, signUpDisabled: boolean) => Promise<void>
}) {
  return createAuthMiddleware(async (ctx) => {
    // This hook runs before every plugin's: here a request has just begun.
    noteStart(ctx)
    if (ctx.path !== EMAIL_OTP_SIGN_IN_PATH) return
    await options.countTry?.(ctx.body, ctx.headers ?? ctx.request?.headers, ctx.context.internalAdapter, options.signUpDisabled)
    const required = await nameRequiredForOtpSignIn(
      {
        headers: ctx.headers ?? ctx.request?.headers,
        body: ctx.body,
        signUpDisabled: options.signUpDisabled,
        allowedAttempts: options.allowedAttempts,
      },
      ctx.context.internalAdapter
    )
    if (!required) {
      const body = ctx.body as { name?: unknown } | undefined
      if (typeof body?.name !== `string`) return
      const name = normalizeSignUpName(body.name)
      if (name === body.name) return
      return { context: { body: { ...body, name } } }
    }
    throw new APIError(`BAD_REQUEST`, {
      code: NAME_REQUIRED_CODE,
      message: `A name is required to create this account.`,
    })
  })
}

/** EXP-857's default: an account created without a name (a code sign-in
 *  from a client that never asks) takes its mailbox's local part, so the
 *  chrome never shows an empty identity. Null = keep the given name. */
export function fallbackUserName(user: {
  name?: string | null
  email?: string | null
}): string | null {
  if (hasText(user.name)) return null
  const local = user.email?.split(`@`)[0] ?? ``
  return local || user.email || ``
}
