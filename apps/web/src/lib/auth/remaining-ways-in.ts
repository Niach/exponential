// After a password reset: the email that lists the passkeys and linked logins
// that can still sign in (Settings › Account shows and removes them). None =
// no email.
import { eq } from "drizzle-orm"
import type { db as Database } from "@/db/connection"
import { accessEnds } from "@/db/schema"
import { recordEmailDelivery, sendPasswordChangedEmail } from "@/lib/email"
import { appBaseUrl } from "@/lib/notification-email-policy"
import { loadSignInMethods, type SignInMethods } from "@/lib/auth/sign-in-methods"

const day = new Intl.DateTimeFormat(`en-GB`, { day: `numeric`, month: `long`, year: `numeric`, timeZone: `UTC` })
const since = (verb: string, at: string | null) => (at ? `, ${verb} ${day.format(new Date(at))}` : ``)

/** A passkey's name is free text in a mail from us: no line breaks, nothing a
 *  mail app turns into a link, not longer than a name. */
function plainName(name: string | null): string {
  const plain = (name ?? ``).replace(/[\p{C}\s]+/gu, ` `).trim()
  return !plain || plain.length > 60 || /:\/\/|@|[^\s.]\.[^\s.]/u.test(plain) ? `` : ` "${plain}"`
}

/** Pure: one line per way in that a password reset leaves. */
export function remainingWaysIn(methods: Pick<SignInMethods, `passkeyEnabled` | `passkeys` | `providers`>): string[] {
  return [
    ...(methods.passkeyEnabled ? methods.passkeys : []).map((key) => `Passkey${plainName(key.name)}${since(`added`, key.createdAt)}`),
    ...methods.providers
      .filter((provider) => provider.linked && provider.available && provider.kind !== `password`)
      .map((provider) => `${provider.name}${since(`linked`, provider.linkedAt)}`),
  ]
}

/** The mail says that everything was signed out: an end that is still due
 *  (end-access-retry.ts, every minute) goes first, for up to ten minutes. */
async function allEnded(db: typeof Database, userId: string, everyMs: number): Promise<boolean> {
  for (let look = 0; look < 40; look++) {
    if (look) await new Promise((done) => setTimeout(done, everyMs))
    const [row] = await db.select({ dueAt: accessEnds.dueAt }).from(accessEnds).where(eq(accessEnds.userId, userId)).limit(1)
    if (!row?.dueAt) return true
  }
  return false
}

/** Never throws: the reset is done. */
export async function sendRemainingWaysIn(db: typeof Database, userId: string, everyMs = 15_000): Promise<void> {
  try {
    if (!(await allEnded(db, userId, everyMs))) throw new Error(`not everything has ended`)
    const methods = await loadSignInMethods(db, userId)
    const ways = methods ? remainingWaysIn(methods) : []
    if (!methods || ways.length === 0) return
    const result = await sendPasswordChangedEmail({ to: methods.email, ways, url: `${appBaseUrl()}/settings/account` })
    await recordEmailDelivery({ userId, toEmail: methods.email, kind: `password_changed`, result })
  } catch (err) {
    console.error(`[auth] password-changed email failed:`, err)
  }
}
