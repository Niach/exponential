// #EXP-2579: `exponential_pr {op: "get"}`: a PR, its checks and its failing
// jobs' log excerpts. Pure (no node: modules) and locked by
// `fixtures/pr-get.json` (its `$comment` is the spec).

import fixture from "../fixtures/pr-get.json" with { type: "json" }

export const PR_GET_KEYS = fixture.prKeys as readonly string[]
export const PR_GET_MAX_JOBS: number = fixture.maxJobs
/** #FEED-407: how much of an own-CI job's log `pr get` reads (its end). */
export const PR_GET_OWN_LOG_TAIL_BYTES: number = fixture.ownLogTailBytes

const JOB_URL = new RegExp(fixture.jobUrlPattern)
const OWN_JOB_URL = new RegExp(fixture.ownJobUrlPattern)
const NOISE_LINE = new RegExp(fixture.noiseLinePattern)
/** ANSI escape sequences (CSI and OSC), removed whole. */
const ANSI = /\u001b(?:\[[0-?]*[ -/]*[@-~]|\][^\u0007\u001b]*(?:\u0007|\u001b\\)|[@-Z\\-_])/gu
/** #FEED-407: the character class of domain-contract `checkNameAsData`
 *  (#EXP-2857/#EXP-2875: controls, format chars incl. bidi, zero-width and
 *  tag characters, line/paragraph separators, private-use, unassigned,
 *  variation selectors), multi-line: a newline and a tab stay. */
const INVISIBLE = /(?![\n\t])[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Co}\p{Cn}\p{Variation_Selector}]/gu

/** A CI log as data: ANSI escapes and invisible or reordering characters removed. */
export function cleanLogText(log: string): string {
  return log.replace(/\r\n/g, `\n`).replace(ANSI, ``).replace(INVISIBLE, ``)
}

/** The GitHub Actions job id a check's details URL names, or null. */
export function jobIdFromUrl(url: string | null | undefined): string | null {
  return (url && JOB_URL.exec(url)?.[1]) || null
}

/** #FEED-407: the ci_jobs id our own CI's run-page URL names, or null. */
export function ownJobIdFromUrl(url: string | null | undefined): string | null {
  return (url && OWN_JOB_URL.exec(url)?.[1]) || null
}

export interface ExcerptOptions {
  maxChars?: number
  tailLines?: number
  contextBefore?: number
  contextAfter?: number
}

/** The failing part of a job log, cleaned (`cleanLogText`): backtrace frames dropped, the error lines with context, else the tail; cut to maxChars from the end. */
export function logExcerpt(log: string, opts: ExcerptOptions = {}): string {
  const maxChars = opts.maxChars ?? fixture.maxChars
  const tailLines = opts.tailLines ?? fixture.tailLines
  const before = opts.contextBefore ?? fixture.contextBefore
  const after = opts.contextAfter ?? fixture.contextAfter
  const lines = cleanLogText(log)
    .replace(/\s+$/, ``)
    .split(/\r?\n/)
    .filter((line) => !NOISE_LINE.test(line))
  const hits = lines.flatMap((line, i) => (fixture.errorMarkers.some((marker) => line.includes(marker)) ? [i] : []))
  let text: string
  if (hits.length === 0) {
    text = lines.slice(-tailLines).join(`\n`)
  } else {
    const windows: [number, number][] = []
    for (const hit of hits) {
      const start = Math.max(0, hit - before)
      const end = Math.min(lines.length - 1, hit + after)
      const last = windows[windows.length - 1]
      if (last && start <= last[1] + 1) last[1] = Math.max(last[1], end)
      else windows.push([start, end])
    }
    text = windows.map(([start, end]) => lines.slice(start, end + 1).join(`\n`)).join(`\n…\n`)
  }
  return text.length <= maxChars ? text : `…${text.slice(text.length - (maxChars - 1))}`
}
