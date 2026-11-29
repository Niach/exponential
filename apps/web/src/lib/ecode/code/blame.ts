// #EXP-2226: blame of an `ecode` file, computed by the server, lazily (the
// first open) and kept (`repo_blames`, by blob, the last commit touching
// the path, and the path). The walk (`computeBlame`, pure over an object
// reader and the path's history): the file's lines at the newest commit
// that touched it; per step a line diff against the version in that
// commit's (first) parent; lines added there belong to that commit, the
// rest move to the parent's line numbers and the walk goes on to the
// commit that last touched the path before, until every line has its
// commit or the file did not exist yet (its creation owns the rest).
import { entryAtCommit, type ObjectReader } from "@/lib/ecode/code/object-reader"
import { lineMatches } from "@/lib/ecode/code/line-diff"

/** [startLine, endLine (both 1-based, inclusive), commit sha]. */
export type BlameRanges = Array<[number, number, string]>

export const splitLines = (text: string) => {
  if (text.length === 0) return []
  const lines = text.split(`\n`)
  if (lines[lines.length - 1] === ``) lines.pop()
  return lines
}

async function blobLines(reader: ObjectReader, commit: string, path: string): Promise<{ sha: string; lines: string[] } | null> {
  const entry = await entryAtCommit(reader, commit, path)
  if (!entry || entry.mode === `040000` || entry.mode === `160000`) return null
  const object = await reader.read(entry.sha)
  if (!object || object.type !== `blob`) return null
  return { sha: entry.sha, lines: splitLines(Buffer.from(object.data).toString(`utf8`)) }
}

export interface BlameHistory {
  /** The commits touching the path, newest first, at the blamed commit. */
  initial: Array<{ sha: string; parents: string[] }>
  /** The last commit touching the path at `commit` (a fallback when the
   *  time order of `initial` does not match the ancestry). */
  lastAt(commit: string): Promise<{ sha: string; parents: string[] } | null>
}

/** The walk (see the header). `history.initial[0]` = the newest commit. */
export async function computeBlame(reader: ObjectReader, path: string, history: BlameHistory, opts: { maxSteps?: number } = {}): Promise<BlameRanges> {
  const first = history.initial[0]
  if (!first) return []
  const start = await blobLines(reader, first.sha, path)
  if (!start) return []
  const owner: Array<string | null> = new Array(start.lines.length).fill(null)
  let left = start.lines.length
  let lines = start.lines
  let blobSha = start.sha
  // map[j] = the final line that line j of the current version is.
  let map = Int32Array.from(start.lines.keys())
  let at = first
  let k = 0
  const maxSteps = opts.maxSteps ?? 5000
  for (let step = 0; left > 0; step++) {
    const parent = at.parents[0]
    const prev = parent && step < maxSteps ? await blobLines(reader, parent, path) : null
    if (!prev) {
      for (let j = 0; j < map.length; j++) if (map[j]! >= 0 && owner[map[j]!] === null) owner[map[j]!] = at.sha
      break
    }
    if (prev.sha !== blobSha) {
      const matches = lineMatches(prev.lines, lines)
      const next = new Int32Array(prev.lines.length).fill(-1)
      for (let j = 0; j < lines.length; j++) {
        const final = map[j]!
        if (final < 0) continue
        if (matches[j]! >= 0) next[matches[j]!] = final
        else if (owner[final] === null) {
          owner[final] = at.sha
          left--
        }
      }
      map = next
      lines = prev.lines
      blobSha = prev.sha
    }
    // The commit that last touched the path before: the next one in time
    // order when it holds exactly this version, else asked at the parent.
    const candidate = history.initial[k + 1]
    let nextAt: { sha: string; parents: string[] } | null = null
    if (candidate && (await blobLines(reader, candidate.sha, path))?.sha === blobSha) {
      nextAt = candidate
      k++
    } else {
      nextAt = await history.lastAt(parent!)
      k = history.initial.findIndex((c) => c.sha === nextAt?.sha)
      if (k < 0) k = history.initial.length
    }
    if (!nextAt) {
      for (let j = 0; j < map.length; j++) if (map[j]! >= 0 && owner[map[j]!] === null) owner[map[j]!] = at.sha
      break
    }
    at = nextAt
  }
  const ranges: BlameRanges = []
  for (let i = 0; i < owner.length; i++) {
    const sha = owner[i] ?? first.sha
    const lastRange = ranges[ranges.length - 1]
    if (lastRange && lastRange[2] === sha && lastRange[1] === i) lastRange[1] = i + 1
    else ranges.push([i + 1, i + 1, sha])
  }
  return ranges
}
