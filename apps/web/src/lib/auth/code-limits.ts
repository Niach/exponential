// How often codes go out and how often one can be tried, per person and not
// only per network address (Better Auth's limiter, lib/auth/index.ts).
//
// - Codes to one mailbox and tries at them count per network that asks: what
//   one network uses up is not missing on another. All networks together have
//   a wide allowance of codes per mailbox.
// - A mailbox with many wrong tries in a day gets longer codes, and so does
//   everyone while the whole server sees many. Nobody is refused for it.
// - A refusal sends nothing and leaves the last code as it is; the message
//   says so. An address without an account counts and reads the same.
// - "Confirm it's you" (lib/auth/step-up.ts): codes and password tries count
//   per sign-in and per account.
//
// In process memory, like every limiter here (lib/widget/rate-limit.ts).
import { randomInt } from "node:crypto"
import type { BetterAuthPlugin } from "better-auth"
import { APIError, createAuthMiddleware } from "better-auth/api"
import * as z from "zod"
import { LONG_CODE_MARK, signInOtpIdentifier, type AskNameAdapter } from "@/lib/auth/ask-name"
import { signInOfHook } from "@/lib/auth/fresh-sign-in"
import { TOO_MANY_CODES_CODE } from "@/lib/auth/sign-up-copy"
import { proxyAttestedClientIp, rateLimitIpAddress, TokenBucketLimiter } from "@/lib/widget/rate-limit"

/** Wrong tries that end a code, from all networks together: a longer one, a
 *  usual one, and a usual one while the server gives out longer ones. */
export const EMAIL_CODE_TRIES = 200
const SHORT_CODE_TRIES = 50
const SHORT_CODE_TRIES_LATE = 5
export const LONG_CODE_DIGITS = 8
const DAY_MS = 86_400_000
/** Wrong tries in a day after which codes get longer. */
export const WRONG_TRIES = { mailbox: 20, server: 2000 }

const LIMITS = {
  /** Codes to one mailbox: asked for from one network, and from all. */
  codes: { capacity: 5, refillPerHour: 6 },
  mailbox: { capacity: 40, refillPerHour: 60 },
  /** Codes to new addresses, per account. */
  changeEmail: { capacity: 5, refillPerHour: 6 },
  /** Those codes to one address, from all accounts. */
  changeTarget: { capacity: 8, refillPerHour: 6 },
  /** Tries at one mailbox's codes, or one account's change, from one network. */
  tries: { capacity: 6, refillPerHour: 12 },
  /** The same two for a provider's block of IPv6 networks. */
  codesBlock: { capacity: 15, refillPerHour: 18 },
  triesBlock: { capacity: 24, refillPerHour: 48 },
  confirmSignIn: { capacity: 5, refillPerHour: 2 },
  confirmAccount: { capacity: 8, refillPerHour: 3 },
  passwordSignIn: { capacity: 10, refillPerHour: 20 },
  passwordAccount: { capacity: 20, refillPerHour: 40 },
} as const

type Limits = Record<keyof typeof LIMITS, TokenBucketLimiter>
type Wrong = { count: number; since: number }

const freshBuckets = () =>
  Object.fromEntries(Object.entries(LIMITS).map(([name, limit]) => [name, new TokenBucketLimiter(limit)])) as Limits
let buckets = freshBuckets()
let wrongTries = new Map<string, Wrong>()
let wrongOnServer: Wrong = { count: 0, since: 0 }
/** Tries at the code a mailbox has now, counted as they come in. */
let triesNow = new Map<string, Wrong>()
const CODE_MS = 600_000

export function resetCodeLimitsForTest(): void {
  buckets = freshBuckets()
  wrongTries = new Map()
  triesNow = new Map()
  wrongOnServer = { count: 0, since: 0 }
}

/** Seconds to wait, or null = go ahead. The first refusal ends the round. */
function take(...asked: [keyof typeof LIMITS, string][]): number | null {
  for (const [name, key] of asked) {
    const result = buckets[name].tryTake(key)
    if (!result.ok) return result.retryAfterSeconds
  }
  return null
}

const within = (wrong: Wrong | undefined, now: number, span = DAY_MS) => (wrong && now - wrong.since < span ? wrong.count : 0)
/** Entries stay in the order they began, so the old ones are in front. */
function dropOld(from: Map<string, Wrong>, now: number, span: number): void {
  for (const [key, wrong] of from) {
    if (within(wrong, now, span)) return
    from.delete(key)
  }
}

const serverIsLong = (now: number) => within(wrongOnServer, now) >= WRONG_TRIES.server

export function noteWrongTry(email: string, now = Date.now()): void {
  const plus = (wrong: Wrong | undefined): Wrong =>
    within(wrong, now) ? { count: wrong!.count + 1, since: wrong!.since } : { count: 1, since: now }
  dropOld(wrongTries, now, DAY_MS)
  // While every code is longer, single mailboxes don't matter.
  if (!serverIsLong(now)) wrongTries.set(email, plus(wrongTries.get(email)))
  wrongOnServer = plus(wrongOnServer)
  if (wrongOnServer.count === WRONG_TRIES.server) {
    console.warn(`[sign-in] ${WRONG_TRIES.server} wrong codes within a day: codes are longer until it is over`)
  }
}

/** A sign-in code, or undefined = the usual one. The apps' sign-in fields take
 *  any length; the other fields hold six digits. */
export function longerCode(email: string, type: string, now = Date.now()): string | undefined {
  if (type !== `sign-in`) return undefined
  const long = within(wrongTries.get(email), now) >= WRONG_TRIES.mailbox || serverIsLong(now)
  return long ? String(randomInt(0, 10 ** LONG_CODE_DIGITS)).padStart(LONG_CODE_DIGITS, `0`) : undefined
}

const minutesOf = (seconds: number) => {
  const minutes = Math.max(1, Math.ceil(seconds / 60))
  return `${minutes} ${minutes === 1 ? `minute` : `minutes`}`
}

export function tooManyCodesMessage(seconds: number): string {
  return `We already sent several codes to this address. Use the latest one, or try again in ${minutesOf(seconds)}.`
}

function tooMany(code: string, message: string, seconds: number): APIError {
  return new APIError(`TOO_MANY_REQUESTS`, { code, message }, { "retry-after": String(seconds) })
}
/** Not TOO_MANY_ATTEMPTS, which the clients read as "Request a new code". */
const tooManyTries = (seconds: number) =>
  tooMany(`TOO_MANY_TRIES`, `Too many attempts. Try again in ${minutesOf(seconds)}.`, seconds)

/** The address as the endpoints read it; what is none is refused uncounted. */
function mailbox(address: unknown): string {
  const email = typeof address === `string` && address.length <= 254 ? address.toLowerCase() : ``
  if (z.email().safeParse(email).success) return email
  throw new APIError(`BAD_REQUEST`, { code: `INVALID_EMAIL`, message: `Invalid email` })
}

/** Pure: the network an address belongs to: an IPv4 address, or the /56 one
 *  IPv6 line may hold with the /48 it lies in. */
export function networkOf(ip: string): { line: string; block?: string } {
  const line = rateLimitIpAddress(ip)
  if (!line.endsWith(`::`)) return { line }
  const groups = line.slice(0, -2).split(`:`)
  const block = groups.slice(0, 3).join(`:`)
  return { line: `${block}:${(parseInt(groups[3] ?? `0`, 16) >> 8).toString(16)}/56`, block: `${block}/48` }
}

/** What a request to this mailbox takes from its network's allowances. Without
 *  an address (a server with no proxy in front) nobody can be told apart, and
 *  only the mailbox itself counts. */
function fromNetwork(name: `codes` | `tries`, email: string, headers: Headers | undefined): [keyof typeof LIMITS, string][] {
  const ip = headers ? proxyAttestedClientIp({ headers } as Request) : null
  if (!ip) return []
  const { line, block } = networkOf(ip)
  return [[name, `${email} ${line}`], ...(block ? [[`${name}Block`, `${email} ${block}`] as [keyof typeof LIMITS, string]] : [])]
}

/** A try at a sign-in code. */
export async function countCodeTry(
  body: unknown,
  headers: Headers | undefined,
  adapter: AskNameAdapter,
  signUpDisabled: boolean
): Promise<void> {
  const email = mailbox((body as { email?: unknown } | null | undefined)?.email)
  const wait = take(...fromNetwork(`tries`, email, headers))
  if (wait !== null) throw tooManyTries(wait)
  // Counted before anything is awaited: tries sent together count one by one.
  const now = Date.now()
  dropOld(triesNow, now, CODE_MS)
  const current = triesNow.get(email) ?? { count: 0, since: now }
  triesNow.set(email, current)
  const before = current.count++
  const row = await adapter.findVerificationValue(signInOtpIdentifier(email))
  const stored = row?.value
  // The answer Better Auth gives, letter for letter.
  const wrong = () => new APIError(`BAD_REQUEST`, { message: `Invalid OTP`, code: `INVALID_OTP` })
  if (!row || !stored) {
    noteWrongTry(email, now)
    throw wrong()
  }
  // This read clears it away, so the endpoint can't say it any more.
  if (new Date(row.expiresAt).getTime() < now) {
    throw signUpDisabled ? wrong() : new APIError(`BAD_REQUEST`, { message: `OTP expired`, code: `OTP_EXPIRED` })
  }
  const tried = Math.max(before, Number(stored.slice(stored.lastIndexOf(`:`) + 1)) || 0)
  const allowed = stored.startsWith(LONG_CODE_MARK) ? EMAIL_CODE_TRIES : serverIsLong(now) ? SHORT_CODE_TRIES_LATE : SHORT_CODE_TRIES
  if (tried < allowed) return
  // Where nobody new signs up, only an account has a code: say nothing of it.
  if (signUpDisabled) throw wrong()
  throw new APIError(`FORBIDDEN`, { message: `Too many attempts. Request a new code.`, code: `TOO_MANY_ATTEMPTS` })
}

const SEND_CODE = `/email-otp/send-verification-otp`
const SIGN_IN = `/sign-in/email-otp`
const CHANGE_REQUEST = `/email-otp/request-email-change`
const CHANGE_EMAIL = `/email-otp/change-email`
const CONFIRM_CODE = `/step-up/email/send`
const PASSWORD_PATHS = new Set([`/step-up/password`, `/change-password`])
const ACCOUNT_PATHS = new Set([CHANGE_REQUEST, CHANGE_EMAIL, CONFIRM_CODE, ...PASSWORD_PATHS])

export function codeLimitsPlugin(): BetterAuthPlugin {
  return {
    id: `exp-code-limits`,
    hooks: {
      before: [
        {
          matcher: (ctx) => ctx.path === SEND_CODE,
          handler: createAuthMiddleware(async (ctx) => {
            const body = (ctx.body ?? {}) as { email?: unknown; type?: unknown }
            // The product mails sign-in codes here and nothing else.
            if (body.type !== `sign-in`) {
              throw new APIError(`BAD_REQUEST`, { message: `Invalid OTP type` })
            }
            const email = mailbox(body.email)
            const wait = take(...fromNetwork(`codes`, email, ctx.headers), [`mailbox`, email])
            if (wait !== null) throw tooMany(TOO_MANY_CODES_CODE, tooManyCodesMessage(wait), wait)
          }),
        },
        {
          matcher: (ctx) => ACCOUNT_PATHS.has(ctx.path ?? ``),
          handler: createAuthMiddleware(async (ctx) => {
            const current = await signInOfHook(ctx)
            if (!current?.user) return // the endpoint answers 401
            const [signIn, account] = [current.session.id, current.user.id]
            if (ctx.path === CHANGE_REQUEST) {
              const wait = take([`changeEmail`, account])
              if (wait !== null) throw tooMany(TOO_MANY_CODES_CODE, `Too many codes. Try again in ${minutesOf(wait)}.`, wait)
              // The answer of an address that has an account: no mail.
              const target = mailbox((ctx.body as { newEmail?: unknown } | undefined)?.newEmail)
              if (take([`changeTarget`, target]) !== null) return ctx.json({ success: true })
              return
            }
            const wait =
              ctx.path === CHANGE_EMAIL
                ? take([`tries`, account])
                : ctx.path === CONFIRM_CODE
                  ? take([`confirmSignIn`, signIn], [`confirmAccount`, account])
                  : take([`passwordSignIn`, signIn], [`passwordAccount`, account])
            if (wait !== null) throw tooManyTries(wait)
          }),
        },
      ],
      after: [
        {
          // A new code starts at nought.
          matcher: (ctx) => ctx.path === SEND_CODE,
          handler: createAuthMiddleware(async (ctx) => {
            if (ctx.context.returned instanceof APIError) return
            triesNow.delete(mailbox((ctx.body as { email?: unknown } | undefined)?.email))
          }),
        },
        {
          matcher: (ctx) => ctx.path === SIGN_IN,
          handler: createAuthMiddleware(async (ctx) => {
            const { returned } = ctx.context
            if (!(returned instanceof APIError) || returned.body?.code !== `INVALID_OTP`) return
            noteWrongTry(mailbox((ctx.body as { email?: unknown } | undefined)?.email))
          }),
        },
      ],
    },
  }
}
