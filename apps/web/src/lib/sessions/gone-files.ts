import { and, eq, inArray } from "drizzle-orm"
import { goneUploads } from "@/db/schema"
import type { Db } from "@/lib/sessions/tx"

// A composer can stay open longer than its uploaded file is kept
// (composer-draft.json RETENTION). What a person then sends still goes out,
// with a line that says so in place of the file. An encrypted text the server
// cannot add to: that send is refused and names the reason. Only the sender's own
// uploads that the sweep deleted count; any other id, there or not, gets the
// one refusal every unknown file gets.

/** The ids of `ids` that were uploads of `uploaderId` the sweep deleted. */
export async function goneFileIds(
  tx: Pick<Db, `select`>,
  ids: readonly string[],
  uploaderId: string
): Promise<Set<string>> {
  if (ids.length === 0) return new Set()
  const rows = await tx
    .select({ id: goneUploads.attachmentId })
    .from(goneUploads)
    .where(and(inArray(goneUploads.attachmentId, [...ids]), eq(goneUploads.uploaderId, uploaderId)))
  return new Set(rows.map((row) => row.id))
}

/** The refusal of an encrypted send. */
export function goneFilesRefusal(count: number): string {
  return count === 1
    ? `An attached file is no longer available. Remove it and send again.`
    : `${count} attached files are no longer available. Remove them and send again.`
}

export function goneFilesLine(count: number): string {
  return count === 1 ? `(1 attached file is no longer available.)` : `(${count} attached files are no longer available.)`
}

/** `text` with the line under it. */
export function withGoneFilesLine(text: string | null | undefined, count: number): string {
  return [text?.trimEnd(), goneFilesLine(count)].filter(Boolean).join(`\n\n`)
}
