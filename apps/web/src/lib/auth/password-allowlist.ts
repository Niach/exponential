import type { BetterAuthPlugin } from "better-auth"
import { APIError, createAuthMiddleware } from "better-auth/api"

// #EXP-1153: password sign-in for a few listed accounts on an instance whose
// password sign-in is otherwise off. The account it exists for is the one
// OpenAI's plugin reviewers sign in with: their login must not need a second
// step (no mailed code, no social login), and nobody else may gain a password
// login through it.
//
//   AUTH_PASSWORD_ENABLED unset or not `false`: password sign-in for everyone,
//     as before; the list is ignored.
//   AUTH_PASSWORD_ENABLED=false + AUTH_PASSWORD_ALLOWLIST empty or unset:
//     password sign-in off, exactly as before.
//   AUTH_PASSWORD_ENABLED=false + AUTH_PASSWORD_ALLOWLIST=a@x.test,b@y.test:
//     `/sign-in/email` takes a listed address; every other address gets the
//     answer an instance without password sign-in gives, before any lookup.
//     That answer (400, at once) differs from a listed address's wrong
//     password (401, after a hash), so whether an address is listed CAN be
//     told: accepted, because the list holds only the review account, whose
//     defence is its random password. Password sign-UP stays closed for every
//     address, listed ones included. The login page offers the password form
//     only behind `/auth/login?password`. A reset link goes to a listed address
//     only; a change keeps its own proof (the current password).
//
// Addresses compare after trimming and lower-casing ASCII letters only: no
// plus- or dot-folding, and no Unicode case mapping (`toLowerCase` folds the
// Kelvin sign into `k`), so a look-alike is a different address.

export type PasswordSignIn = `all` | `allowlist` | `off`

export const PASSWORD_DISABLED_CODE = `EMAIL_PASSWORD_DISABLED`
export const PASSWORD_DISABLED_MESSAGE = `Email and password is not enabled`

/** Pure: trimmed, ASCII letters lower-cased, nothing else changed. */
export function normalizeListedEmail(email: string): string {
  return email.trim().replace(/[A-Z]/g, (c) => c.toLowerCase())
}

/** Pure: the addresses of `AUTH_PASSWORD_ALLOWLIST` (comma or whitespace
 *  separated). An entry without exactly one `@` or with any non-ASCII
 *  character is dropped: it fails closed rather than compare differently
 *  from Better Auth's own lower-casing. */
export function parsePasswordAllowlist(raw: string | undefined): ReadonlySet<string> {
  return new Set(
    (raw ?? ``)
      .split(/[\s,]+/)
      .map(normalizeListedEmail)
      .filter((entry) => /^[\x21-\x7E]+$/.test(entry) && entry.split(`@`).length === 2 && !entry.startsWith(`@`) && !entry.endsWith(`@`))
  )
}

/** Pure: which password sign-in the instance runs. */
export function passwordSignInFrom(env: Record<string, string | undefined>): PasswordSignIn {
  if (env.AUTH_PASSWORD_ENABLED !== `false`) return `all`
  return parsePasswordAllowlist(env.AUTH_PASSWORD_ALLOWLIST).size > 0 ? `allowlist` : `off`
}

export function passwordSignIn(): PasswordSignIn {
  return passwordSignInFrom(process.env)
}

/** Pure: may `/sign-in/email` go on with this body? Only in allowlist mode
 *  can the answer be no. */
export function isPasswordSignInAllowed(body: unknown, env: Record<string, string | undefined>): boolean {
  const mode = passwordSignInFrom(env)
  if (mode !== `allowlist`) return true
  const email = (body as { email?: unknown } | null | undefined)?.email
  return typeof email === `string` && parsePasswordAllowlist(env.AUTH_PASSWORD_ALLOWLIST).has(normalizeListedEmail(email))
}

/** Pure: may this address be mailed a reset link? Not where it has no password
 *  to sign in with. */
export function isPasswordResetAllowed(body: unknown, env: Record<string, string | undefined>): boolean {
  return passwordSignInFrom(env) !== `off` && isPasswordSignInAllowed(body, env)
}

/** Refuses an unlisted address on `/sign-in/email` with the same status,
 *  code and message Better Auth answers when password sign-in is off. */
export function passwordAllowlistPlugin(): BetterAuthPlugin {
  return {
    id: `exp-password-allowlist`,
    hooks: {
      before: [
        {
          matcher: (ctx) => ctx.path === `/sign-in/email`,
          handler: createAuthMiddleware(async (ctx) => {
            if (isPasswordSignInAllowed(ctx.body, process.env)) return
            throw new APIError(`BAD_REQUEST`, { code: PASSWORD_DISABLED_CODE, message: PASSWORD_DISABLED_MESSAGE })
          }),
        },
        {
          // Nobody else has a password to reset: no link goes out. The answer
          // is the one every address gets.
          matcher: (ctx) => ctx.path === `/request-password-reset`,
          handler: createAuthMiddleware(async (ctx) => {
            if (isPasswordResetAllowed(ctx.body, process.env)) return
            return ctx.json({ status: true, message: `If this email exists in our system, check your email for the reset link` })
          }),
        },
      ],
    },
  }
}
