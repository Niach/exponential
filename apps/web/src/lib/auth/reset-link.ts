import { and, eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { users, verifications } from "@/db/schema"

/** Whether a password link made for `user` still goes to their address. The
 * read waits for an address change under way (it holds the row and ends the
 * links there are); a link made after that is ended here. */
export async function resetLinkStands(user: { id: string; email: string }, token: string): Promise<boolean> {
  return db.transaction(async (tx) => {
    const [now] = await tx.select({ email: users.email }).from(users).where(eq(users.id, user.id)).for(`key share`)
    if (now?.email === user.email) return true
    await tx
      .delete(verifications)
      .where(and(eq(verifications.identifier, `reset-password:${token}`), eq(verifications.value, user.id)))
    return false
  })
}
