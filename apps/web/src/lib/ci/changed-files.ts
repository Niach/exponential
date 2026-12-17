// #EXP-2787: a job of our CI sees the paths its run changes. The runner
// fetches ONLY the commit it tests, so a step cannot diff against the base
// itself (a base sha alone would name a commit the job's checkout lacks).
// The server knows the diff (the forge's `files`, the same read as the PR's
// diff view) and hands it to every job of a `pull_request` or `merge_train`
// run as one env var: newline-separated repo paths, a rename's old path too.
// Set (maybe empty) = known; unset = unknown (too big, the read failed, a
// push): a step then falls back to what it can see (scripts/ci/changed-files.sh).

import type { ForgeFile } from "@/lib/ecode/forge"

export const CHANGED_FILES_ENV = `EXP_CI_CHANGED_FILES`
/** Kept well under Linux's 128 KiB per env string; a bigger diff = unknown. */
export const CHANGED_FILES_MAX_BYTES = 32 * 1024
/** A forge read slower than this plans the run without the list. */
export const CHANGED_FILES_READ_MS = 20_000

/** The paths a diff touches: each file's path and a rename's source, unique, sorted. */
export function changedPaths(files: ReadonlyArray<Pick<ForgeFile, `path` | `previousPath`>>): string[] {
  const paths = new Set<string>()
  for (const file of files) {
    if (file.path) paths.add(file.path)
    if (file.previousPath) paths.add(file.previousPath)
  }
  return [...paths].sort()
}

/** The env a run's jobs get for its changed paths ({} = unknown). */
export function changedFilesEnv(paths: readonly string[] | null): Record<string, string> {
  if (!paths) return {}
  const value = paths.join(`\n`)
  if (Buffer.byteLength(value, `utf8`) > CHANGED_FILES_MAX_BYTES) return {}
  return { [CHANGED_FILES_ENV]: value }
}

/** `read` within `ms`, else null; a failed read is null too (never fails a plan). */
export async function readWithin<T>(read: () => Promise<T | null>, ms = CHANGED_FILES_READ_MS): Promise<T | null> {
  let timer: ReturnType<typeof setTimeout> | undefined
  try {
    return await Promise.race([
      read().catch(() => null),
      new Promise<null>((resolve) => {
        timer = setTimeout(() => resolve(null), ms)
      }),
    ])
  } finally {
    if (timer) clearTimeout(timer)
  }
}
