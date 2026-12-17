// #EXP-2864: one log line per sign-in a device link makes (an install token or
// a device code), per install token made and per refused API key. Time, kind and internal ids; NEVER a
// token, a key, a cookie, an address or an email.
import { createHash } from "node:crypto"
import { eq } from "drizzle-orm"
import { apikeys } from "@/db/auth-schema"
import type { db as Database } from "@/db/connection"

export type SignInLogEvent =
  | { kind: `install-token-created`; userId: string; bySessionId: string | null }
  | { kind: `sign-in`; via: `install-token` | `device-code`; userId: string; sessionId: string; cloudDeviceId?: string }
  | { kind: `key-refused`; where: string; userId: string; keyId: string }

export function logSignInEvent(event: SignInLogEvent): void {
  console.info(`[sign-in] ${JSON.stringify({ at: new Date().toISOString(), ...event })}`)
}

// One line per key, place and minute: a client that keeps asking must not
// fill the log or cost a lookup each time.
const REPEAT_MS = 60_000
const MAX_TRACKED = 2_000
const logged = new Map<string, number>()

/** The refusal of a presented key, by its row (an unknown or deleted key has
 *  none and logs nothing). Fire-and-forget: never awaited, never throws. */
export async function logRefusedKey(db: Pick<typeof Database, `select`>, rawKey: string, where: string): Promise<void> {
  try {
    // The api-key plugin's own stored form (`defaultKeyHasher`).
    const hash = createHash(`sha256`).update(rawKey).digest(`base64url`)
    const now = Date.now()
    const slot = `${where}\0${hash}`
    if (now - (logged.get(slot) ?? -Infinity) < REPEAT_MS) return
    if (logged.size >= MAX_TRACKED) logged.clear()
    logged.set(slot, now)
    const [row] = await db
      .select({ id: apikeys.id, userId: apikeys.referenceId })
      .from(apikeys)
      .where(eq(apikeys.key, hash))
      .limit(1)
    if (row) logSignInEvent({ kind: `key-refused`, where, userId: row.userId, keyId: row.id })
  } catch {
    // The refusal stands without its line.
  }
}
