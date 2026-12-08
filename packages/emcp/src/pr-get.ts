// #EXP-2579: `exponential_pr {op: "get"}`: a PR, its checks and its failing
// jobs' log excerpts. Pure (no node: modules) and locked by
// `fixtures/pr-get.json` (its `$comment` is the spec).

import fixture from "../fixtures/pr-get.json" with { type: "json" }

export const PR_GET_KEYS = fixture.prKeys as readonly string[]
export const PR_GET_MAX_JOBS: number = fixture.maxJobs

const JOB_URL = new RegExp(fixture.jobUrlPattern)

/** The GitHub Actions job id a check's details URL names, or null. */
export function jobIdFromUrl(url: string | null | undefined): string | null {
  return (url && JOB_URL.exec(url)?.[1]) || null
}

export interface ExcerptOptions {
  maxChars?: number
  tailLines?: number
  contextBefore?: number
}

/** The failing part of a job log: the error lines with context, else the tail; cut to maxChars from the end. */
export function logExcerpt(log: string, opts: ExcerptOptions = {}): string {
  const maxChars = opts.maxChars ?? fixture.maxChars
  const tailLines = opts.tailLines ?? fixture.tailLines
  const before = opts.contextBefore ?? fixture.contextBefore
  const lines = log.replace(/\s+$/, ``).split(/\r?\n/)
  const hits = lines.flatMap((line, i) => (fixture.errorMarkers.some((marker) => line.includes(marker)) ? [i] : []))
  let text: string
  if (hits.length === 0) {
    text = lines.slice(-tailLines).join(`\n`)
  } else {
    const windows: [number, number][] = []
    for (const hit of hits) {
      const start = Math.max(0, hit - before)
      const last = windows[windows.length - 1]
      if (last && start <= last[1] + 1) last[1] = hit
      else windows.push([start, hit])
    }
    text = windows.map(([start, end]) => lines.slice(start, end + 1).join(`\n`)).join(`\n…\n`)
  }
  return text.length <= maxChars ? text : `…${text.slice(text.length - (maxChars - 1))}`
}
