// #EXP-2952: how a generator writes a committed output that tests import.
// `codegen-drift.test.ts` runs the generators beside the rest of the web
// suite, so a reader must never find the file missing or half written.

import { randomUUID } from "node:crypto"
import { readFileSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { basename, dirname, join } from "node:path"

/** Writes `text` to `path` only when it differs, through a temporary file
 *  beside it and a rename. True when the file changed. */
export function writeGenerated(path: string, text: string): boolean {
  try {
    if (readFileSync(path, `utf8`) === text) return false
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== `ENOENT`) throw error
  }
  const temp = join(dirname(path), `.${basename(path)}.${randomUUID()}.tmp`)
  try {
    writeFileSync(temp, text)
    renameSync(temp, path)
  } catch (error) {
    rmSync(temp, { force: true })
    throw error
  }
  return true
}
