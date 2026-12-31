import fixture from "../fixtures-runtime/ci-run.json" with { type: "json" }
import runnerFixture from "../fixtures-runtime/runner-settings.json" with { type: "json" }
import pageFixture from "../fixtures-runtime/ci-page.json" with { type: "json" }
import { checkDuration, checkGlyph, checksFirstText, formatCheckDuration, isFailingCheck, type CheckGlyph, type CheckTone } from "./pr-checks"

// #EXP-1617 / #EXP-1804 (fixtures/ci-run.json, fixtures/runner-settings.json):
// the pure half of the CI run page and of a device's CI runner section. The
// TS reference; the desktop (crates/domain ci_run.rs), iOS (ExpCore) and
// Android replay the same fixtures.

export const CI_RUN_COPY = fixture.copy
export const CI_RUN_TEST_IDS = fixture.testIds
export const CI_RUN_LIVE_TAIL_MS: number = fixture.liveTailMs
export const CI_RUN_LOG_MAX_LINES = fixture.logMaxLines
/** #EXP-2439: the jobs filter shows above this many jobs. */
export const CI_RUN_JOB_FILTER_ABOVE: number = fixture.jobFilterAbove

export type CiRunStatus = `queued` | `running` | `passed` | `failed` | `cancelled`
/** #EXP-2172: THE status tones (ci-page.json `statusTones`): running is
 *  the only blue (`info`) mark. */
export type CiTone = `neutral` | `info` | `success` | `danger`
export type CiTraceStatus = `pending` | `running` | `done` | `skipped` | `error`

export interface CiJobLike {
  status: string
  conclusion: string | null
}

export const CI_STATUS_TONES = pageFixture.statusTones as Record<CiRunStatus, { glyph: CheckGlyph; tone: CiTone }>
const STATUS_TONE = (status: CiRunStatus): CiTone => CI_STATUS_TONES[status].tone

/** A red or cancelled job (#FEED-315: `cancelled` left the PR checks'
 *  failing conclusions; a run's page still counts it here). */
const stopped = (job: CiJobLike): boolean => isFailingCheck(job) || (job.status === `completed` && job.conclusion === `cancelled`)

/** #EXP-2724: `ci_runs.conclusion`, what the server stores beside `state`
 *  (null while pending): failure unless every stopped job was cancelled. */
export type CiRunConclusion = `success` | `failure` | `cancelled`

/** #EXP-2724: the conclusion the server writes for a run's rollup `state`
 *  over its jobs (the same rule `ciRunStatus` derives from the jobs). */
export function ciRunConclusion(state: string, jobs: readonly CiJobLike[]): CiRunConclusion | null {
  if (state === `pending`) return null
  if (state === `success`) return `success`
  const failing = jobs.filter(stopped)
  return failing.length > 0 && failing.every((job) => job.conclusion === `cancelled`) ? `cancelled` : `failure`
}

const CONCLUSION_STATUS: Record<CiRunConclusion, CiRunStatus> = { success: `passed`, failure: `failed`, cancelled: `cancelled` }

/** The run's status for its first tile. #EXP-2724: a finished run's stored
 *  `conclusion` decides (its jobs may not be synced); null = the jobs. */
export function ciRunStatus(state: string, jobs: readonly CiJobLike[], conclusion?: string | null): { status: CiRunStatus; tone: CiTone } {
  let status: CiRunStatus
  if (state === `pending`) status = jobs.some((job) => job.status === `in_progress`) ? `running` : `queued`
  else if (conclusion && conclusion in CONCLUSION_STATUS) status = CONCLUSION_STATUS[conclusion as CiRunConclusion]
  else status = CONCLUSION_STATUS[ciRunConclusion(state, jobs)!]
  return { status, tone: STATUS_TONE(status) }
}

const msOf = (value: string | null | undefined): number | null => {
  if (!value) return null
  const ms = Date.parse(value)
  return Number.isNaN(ms) ? null : ms
}

export interface CiJobRowInput extends CiJobLike {
  id: string
  check: string
  position: number
  reason: string | null
  startedAt: string | null
  completedAt: string | null
}

export interface CiJobRow {
  id: string
  title: string
  subtitle: string | null
  glyph: CheckGlyph
  tone: CheckTone
  duration: string | null
  /** #EXP-2172: the run page's status (and its tone, `statusTones`). */
  status: CiRunStatus
  statusTone: CiTone
}

/** A job's status in the run page's terms. */
export function ciJobStatus(job: CiJobLike): CiRunStatus {
  if (job.status === `queued`) return `queued`
  if (job.status !== `completed`) return `running`
  if (isFailingCheck(job)) return `failed`
  if (job.conclusion === `success`) return `passed`
  return `cancelled`
}

const reasonText = (reason: string | null): string | null =>
  reason ? ((CI_RUN_COPY.reasons as Record<string, string>)[reason] ?? null) : null

const byPosition = <T extends { position: number }>(jobs: readonly T[]): T[] => [...jobs].sort((a, b) => a.position - b.position)

/** The jobs in planner order. */
export function ciJobRows(jobs: readonly CiJobRowInput[], now: Date | string): CiJobRow[] {
  return byPosition(jobs).map((job) => ({
    id: job.id,
    title: job.check,
    subtitle: job.status === `completed` ? reasonText(job.reason) : null,
    ...checkGlyph(job),
    duration: checkDuration({ name: job.check, status: job.status, conclusion: job.conclusion, startedAt: job.startedAt, completedAt: job.completedAt }, now),
    status: ciJobStatus(job),
    statusTone: CI_STATUS_TONES[ciJobStatus(job)].tone,
  }))
}

/** The Jobs section's caption: `1 failed · 3 passed · 1 skipped` (the
 *  counts that are not zero, in this order). */
export function ciJobsCaption(jobs: readonly CiJobLike[]): string {
  const counts: Record<CiRunStatus, number> = { failed: 0, running: 0, queued: 0, passed: 0, cancelled: 0 }
  for (const job of jobs) counts[ciJobStatus(job)]++
  const parts = CI_RUN_COPY.jobsCaption as Record<CiRunStatus, string>
  return ([`failed`, `running`, `queued`, `passed`, `cancelled`] as const)
    .filter((status) => counts[status] > 0)
    .map((status) => parts[status].replace(`{count}`, String(counts[status])))
    .join(` · `)
}

/** The selected job's card line: `Failed after 8m 25s on mint`. */
export function ciJobSummary(job: CiJobRowInput & { runnerLabel: string | null }, now: Date | string): string {
  const copy = CI_RUN_COPY.jobSummary
  const status = ciJobStatus(job)
  const duration = checkDuration({ name: job.check, status: job.status, conclusion: job.conclusion, startedAt: job.startedAt, completedAt: job.completedAt }, now)
  if (status === `queued`) return copy.queued
  if (status === `cancelled`) return reasonText(job.reason) ?? copy.skipped
  const head = (copy as Record<string, string>)[status]!.replace(`{duration}`, duration ?? CI_RUN_COPY.none)
  return job.runnerLabel ? `${head}${copy.on.replace(`{runner}`, job.runnerLabel)}` : head
}

/** The selected job: the requested one, else the first failing, running, any. */
export function ciDefaultJob(
  jobs: ReadonlyArray<CiJobLike & { id: string; position: number }>,
  requested: string | null | undefined
): string | null {
  const ordered = byPosition(jobs)
  if (requested && ordered.some((job) => job.id === requested)) return requested
  return (ordered.find(stopped) ?? ordered.find((job) => job.status === `in_progress`) ?? ordered[0])?.id ?? null
}

export interface CiStepLike {
  name: string
  status: string
  conclusion: string | null
  startedAt: number | null
  completedAt: number | null
}

export interface CiTraceItem {
  title: string
  status: CiTraceStatus
  description: string | null
}

function traceStatus(step: CiStepLike): CiTraceStatus {
  if (step.status === `queued`) return `pending`
  if (step.status !== `completed`) return `running`
  if (step.conclusion === `success`) return `done`
  if (step.conclusion === `skipped` || step.conclusion === `neutral`) return `skipped`
  return `error`
}

/** A job's steps as trace items. */
export function ciSteps(steps: readonly CiStepLike[], now: Date | string): CiTraceItem[] {
  const at = typeof now === `string` ? Date.parse(now) : now.getTime()
  return steps.map((step) => {
    const end = step.status === `completed` ? step.completedAt : step.status === `in_progress` ? at : null
    return {
      title: step.name,
      status: traceStatus(step),
      description: step.startedAt !== null && end !== null ? formatCheckDuration(end - step.startedAt) : null,
    }
  })
}

/** The log as shown: the runner's markers become plain lines; error lines
 *  are highlighted (1-based, displayed lines). */
export function ciLogView(text: string): { code: string; highlight: number[] } {
  const lines = text.split(`\n`)
  if (lines.length > 0 && lines[lines.length - 1] === ``) lines.pop()
  const out: string[] = []
  const highlight: number[] = []
  for (const line of lines) {
    if (line.startsWith(`##[endgroup]`)) continue
    if (line.startsWith(`##[group]`)) out.push(`▸ ${line.slice(`##[group]`.length)}`)
    else if (line.startsWith(`##[error]`)) {
      out.push(`Error: ${line.slice(`##[error]`.length)}`)
      highlight.push(out.length)
    } else if (line.startsWith(`##[warning]`)) out.push(`Warning: ${line.slice(`##[warning]`.length)}`)
    else out.push(line)
  }
  return { code: out.join(`\n`), highlight }
}

export type CiRunAction = `rerunFailed` | `rerunAll` | `cancel` | `openExternal`

export interface CiRunActions {
  /** THE one default button: Cancel while it runs or waits, Re-run failed
   *  after a failure, Re-run all after a pass; null when the run is not
   *  ours to change (a GitHub run without Actions: write). */
  primary: `rerunFailed` | `rerunAll` | `cancel` | null
  /** The ⋯ menu, in order: Re-run all jobs (when it is not the primary),
   *  Open on GitHub. Empty = no menu. */
  menu: Array<`runFirst` | `stopFirst` | `rerunAll` | `openExternal`>
}

/** Which actions the run offers (#EXP-2172, the approved redesign; a
 *  GitHub run re-runs and cancels only once its installation accepted
 *  Actions: write). */
export function ciRunActions(run: {
  state: string
  error: string | null
  provider?: string | null
  externalAccess?: string | null
  externalUrl?: string | null
  /** #EXP-2994 (pr-checks.json FIRST): whether its pull request goes first,
   *  for a team owner; null = nobody may change that here. */
  first?: boolean | null
}): CiRunActions {
  const github = run.provider === `github`
  const writable = !github || run.externalAccess === `write`
  const primary = !writable ? null : run.state === `pending` ? `cancel` : run.state === `failure` ? `rerunFailed` : `rerunAll`
  const menu: CiRunActions[`menu`] = []
  if (!github && run.first != null) menu.push(run.first ? `stopFirst` : `runFirst`)
  if (writable && primary !== `rerunAll`) menu.push(`rerunAll`)
  if (github && run.externalUrl) menu.push(`openExternal`)
  return { primary, menu }
}

export interface CiRunChip {
  id: `status` | `first` | `ref` | `sha` | `pr` | `author` | `duration` | `runner`
  label: string
  icon: string | null
  /** The status chip's dot (a colour token), else null. */
  dot: string | null
}

const DOT: Record<CiTone, string> = {
  success: `$color.success`,
  danger: `$color.destructive`,
  info: `$color.info`,
  neutral: `$color.mutedForeground`,
}

/** The chip strip under the title: status (with its dot) · ref → base ·
 *  sha · #PR · author · duration · runners; a chip without data is left out. */
export function ciRunChips(input: {
  run: { state: string; conclusion?: string | null; sha: string; ref: string | null; startedAt: string | null; completedAt: string | null }
  jobs: ReadonlyArray<CiJobLike & { runnerLabel: string | null }>
  pullRequest: { number: number; base: string } | null
  author: string | null
  /** #EXP-2994: its pull request goes first; `by` = who chose it. */
  first?: { by: string | null } | null
  now: Date | string
}): CiRunChip[] {
  const { status, tone } = ciRunStatus(input.run.state, input.jobs, input.run.conclusion)
  const started = msOf(input.run.startedAt)
  const end = msOf(input.run.completedAt) ?? (typeof input.now === `string` ? Date.parse(input.now) : input.now.getTime())
  const runners = [...new Set(input.jobs.flatMap((job) => (job.runnerLabel ? [job.runnerLabel] : [])))]
  const chips: CiRunChip[] = [{ id: `status`, label: CI_RUN_COPY.status[status], icon: null, dot: DOT[tone] }]
  if (input.first) chips.push({ id: `first`, label: checksFirstText(input.first.by), icon: `arrow-up`, dot: null })
  if (input.run.ref) {
    chips.push({ id: `ref`, label: input.pullRequest ? `${input.run.ref} → ${input.pullRequest.base}` : input.run.ref, icon: `git-branch`, dot: null })
  }
  chips.push({ id: `sha`, label: input.run.sha.slice(0, 7), icon: `hash`, dot: null })
  if (input.pullRequest) chips.push({ id: `pr`, label: `#${input.pullRequest.number}`, icon: `git-pull-request`, dot: null })
  if (input.author) chips.push({ id: `author`, label: input.author, icon: `user`, dot: null })
  if (started !== null) chips.push({ id: `duration`, label: formatCheckDuration(end - started), icon: `clock`, dot: null })
  if (runners.length > 0) chips.push({ id: `runner`, label: runners.join(`, `), icon: `server`, dot: null })
  return chips
}

// ── #EXP-2997 THE DIAGNOSTIC OF A FAILED JOB ─────────────────────────────
// ci-run.json `diagnostics` holds the patterns (one source for this file and
// the Rust mirror the phones call); the engine below only applies them.

interface DiagnosticRule {
  pattern: RegExp
  file?: number
  test?: number
  message?: number
  needsMarker?: boolean
  nextLine?: boolean
  location?: boolean
  closed?: boolean
}
const DIAGNOSTICS = fixture.diagnostics
/** The most lines the message takes on the page. */
export const CI_RUN_FAILURE_LINES: number = DIAGNOSTICS.messageLines
const compiled = (rules: readonly (Omit<DiagnosticRule, `pattern`> & { pattern: string })[]): DiagnosticRule[] =>
  rules.map((rule) => ({ ...rule, pattern: new RegExp(rule.pattern, `u`) }))
const FILE_HEAD = new RegExp(DIAGNOSTICS.fileHead, `u`)
const LOCATION = new RegExp(DIAGNOSTICS.location, `u`)
const CLOSING = new RegExp(DIAGNOSTICS.closing, `u`)
const EXIT_CODE = new RegExp(DIAGNOSTICS.exitCode, `u`)
const MARKERS = compiled(DIAGNOSTICS.markers)
const MESSAGES = compiled(DIAGNOSTICS.messages)

const LOG_STAMP = /^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]+)?(?:Z|[+-][0-9]{2}:[0-9]{2}) /
// eslint-disable-next-line no-control-regex
const ANSI = /\u001b\[[0-?]*[ -/]*[@-~]/g

interface PlainLogLine {
  text: string
  error: boolean
  /** The `##[group]` it is in, -1 outside. */
  section: number
}

/** The log's content lines, numbered as LogView numbers them (index + 1:
 *  the group markers get no number), escapes and timestamps removed. */
function plainLogLines(text: string): { lines: PlainLogLine[]; titles: string[] } {
  const lines: PlainLogLine[] = []
  const titles: string[] = []
  let section = -1
  for (const raw of ciLogLines(text)) {
    let line = raw.replace(LOG_STAMP, ``)
    if (line.includes(`\u001b`)) line = line.replace(ANSI, ``)
    if (line.startsWith(`##[group]`)) {
      section = titles.length
      titles.push(line.slice(`##[group]`.length).trim())
    } else if (line.startsWith(`##[endgroup]`)) section = -1
    else {
      const error = line.startsWith(`##[error]`)
      lines.push({ text: (error ? line.slice(`##[error]`.length) : line).replace(/[ \t\r]+$/, ``), error, section })
    }
  }
  return { lines, titles }
}

export interface CiFailureSummary {
  title: string
  message: string
  /** The rest only with a recognised diagnostic (`line` !== null). */
  file: string | null
  test: string | null
  /** The message's line, numbered as LogView numbers it. */
  line: number | null
  exitCode: string | null
}

interface Diagnostic {
  message: string
  file: string | null
  test: string | null
  line: number
}

/** The first line of `scope` a rule recognises; null = none (never a guess). */
function findDiagnostic(lines: readonly PlainLogLine[], from: number, to: number): Diagnostic | null {
  let fileHead: string | null = null
  let marker: { file: string | null; test: string | null; at: number } | null = null
  const at = (m: RegExpExecArray, group: number | undefined): string | null => (group === undefined ? null : (m[group] ?? null))
  for (let i = from; i <= to; i++) {
    const { text } = lines[i]!
    if (text === ``) continue
    const head = FILE_HEAD.exec(text)
    if (head) {
      fileHead = head[1]!
      continue
    }
    let marked = false
    for (const rule of MARKERS) {
      const m = rule.pattern.exec(text)
      if (!m) continue
      marker = { file: at(m, rule.file) ?? fileHead, test: at(m, rule.test), at: i }
      marked = true
      break
    }
    if (marked) continue
    for (const rule of MESSAGES) {
      const m = rule.pattern.exec(text)
      if (!m) continue
      const near = marker && i - marker.at <= DIAGNOSTICS.markerReach ? marker : null
      if (rule.needsMarker && !near) continue
      let file = at(m, rule.file) ?? near?.file ?? null
      let test = near?.test ?? null
      let line = i
      let message = at(m, rule.message)
      if (rule.nextLine) {
        line = i + 1
        while (line <= to && lines[line]!.text === ``) line++
        if (line > to) continue
        message = lines[line]!.text
      }
      if (rule.location) {
        let found: string | null = null
        for (let k = i + 1; k <= Math.min(to, i + DIAGNOSTICS.locationReach) && !found; k++) found = LOCATION.exec(lines[k]!.text)?.[1] ?? null
        if (!found) continue
        file = found
      }
      if (rule.closed) {
        let found: string | null = null
        for (let k = i + 1; k <= Math.min(to, i + DIAGNOSTICS.closingReach) && !found; k++) found = CLOSING.exec(lines[k]!.text)?.[1] ?? null
        if (!found) continue
        test = found
        file = fileHead
      }
      if (message === null) continue
      const chars = Array.from(message.trim())
      const shown = chars.length > DIAGNOSTICS.messageMax ? `${chars.slice(0, DIAGNOSTICS.messageMax).join(``)}…` : chars.join(``)
      return { message: shown, file, test, line: line + 1 }
    }
  }
  return null
}

/** The failure summary above the jobs, from the failed job's log as read.
 *  #EXP-2997: the first assertion or compiler diagnostic of the step that
 *  failed (`{job} · {step}`, its file, test and LogView line); without a
 *  recognised one `Failed in {job}` and the first error line. Null until an
 *  error line is read (logs are read on demand; no test counting). */
export function ciFailureSummary(job: { check: string } | null, log: string | null): CiFailureSummary | null {
  if (!job || !log) return null
  const { lines, titles } = plainLogLines(log)
  const first = lines.findIndex((line) => line.error)
  if (first < 0) return null
  // The step that failed: the lines of the first error's group up to it
  // (GitHub writes a step's output after its group: the lines since then).
  const { section } = lines[first]!
  let from = first
  while (from > 0 && lines[from - 1]!.section === section) from--
  const exit = lines.slice(first).find((line) => line.error && EXIT_CODE.test(line.text))
  const exitCode = exit ? EXIT_CODE.exec(exit.text)![1]! : null
  const found = findDiagnostic(lines, from, first)
  if (!found) {
    return { title: CI_RUN_COPY.failure.title.replace(`{job}`, job.check), message: lines[first]!.text, file: null, test: null, line: null, exitCode }
  }
  const step = section >= 0 ? titles[section]! : ``
  const title = step
    ? CI_RUN_COPY.failure.step.replace(`{job}`, () => job.check).replace(`{step}`, () => step)
    : CI_RUN_COPY.failure.title.replace(`{job}`, () => job.check)
  return { title, ...found, exitCode }
}

/** `Go to line {line}` as LogView's `selection`. The same line again is
 *  spelled `L6-L6`, so LogView sees a new selection and shows it again. */
export function ciLineAnchor(line: number, current: string | null): string {
  return current === `L${line}` ? `L${line}-L${line}` : `L${line}`
}

/** The specimen every platform's shot renders. */
export const CI_RUN_SPECIMEN = fixture.specimen

// ── the device's CI runner section (runner-settings.json) ────────────────

export const RUNNER_SETTINGS_COPY = runnerFixture.copy
export const RUNNER_SETTINGS_TEST_IDS = runnerFixture.testIds
export const RUNNER_DEFAULTS = runnerFixture.defaults
export const RUNNER_LIMITS = runnerFixture.limits
export const RUNNER_TIMEOUT_OPTIONS = runnerFixture.timeoutOptions
export const RUNNER_MEMORY_OPTIONS = runnerFixture.memoryOptions
export const RUNNER_SETTINGS_SPECIMEN = runnerFixture.specimen

const LABEL = /^[a-z0-9][a-z0-9._-]{0,31}$/

/** A typed label as stored, null = refused. */
export function normalizeRunnerLabel(input: string): string | null {
  const label = input.trim().toLowerCase()
  return LABEL.test(label) ? label : null
}

export type RunnerClient = `web` | `web-mobile` | `desktop` | `ios` | `android`
const PHONES = new Set<RunnerClient>([`ios`, `android`, `web-mobile`])

/** #EXP-2193: the desktop app on macOS or Windows gets no runner yet (a job
 *  could read the app's data there); a server daemon on any OS keeps it. */
export function runnerUnsupported(kind: string | null | undefined, platform: string | null | undefined): boolean {
  return kind === `desktop` && (platform === `macos` || platform === `darwin` || platform === `windows`)
}

/** The section's notice: an unsupported desktop, phones never run jobs, an
 *  old app cannot. */
export function runnerNotice(
  client: RunnerClient,
  caps: readonly string[],
  kind: string | null | undefined,
  platform: string | null | undefined
): `unsupported` | `phone` | `update` | null {
  if (runnerUnsupported(kind, platform)) return `unsupported`
  if (PHONES.has(client)) return `phone`
  if (!caps.includes(`ci-runner`)) return `update`
  return null
}

/** #EXP-2175 (runner-settings.json `onboarding`): a device as the
 *  device-setup block's runner switch reads it. */
export interface RunnerOnboardingDevice {
  id: string
  label: string
  kind: string | null | undefined
  platform: string | null | undefined
  caps: readonly string[] | null | undefined
  runner: { enabled?: boolean } | null | undefined
}

export interface RunnerOnboardingRow {
  deviceId: string
  title: string
  notice: `unsupported` | `update` | null
  checked: boolean
  disabled: boolean
}

export const RUNNER_ONBOARDING_LABEL = runnerFixture.onboarding.label

/** One switch per own desktop or server device, in the given order. */
export function runnerOnboardingRows(devices: readonly RunnerOnboardingDevice[]): RunnerOnboardingRow[] {
  return devices
    .filter((device) => device.kind === `desktop` || device.kind === `server`)
    .map((device) => {
      const notice = runnerUnsupported(device.kind, device.platform)
        ? (`unsupported` as const)
        : (device.caps ?? []).includes(`ci-runner`)
          ? null
          : (`update` as const)
      const checked = device.runner?.enabled === true
      return { deviceId: device.id, title: device.label, notice, checked, disabled: notice !== null && !checked }
    })
}

/** The OS label a runner always has. */
export function runnerOsLabel(platform: string | null | undefined): string | null {
  if (platform === `linux`) return `linux`
  if (platform === `macos` || platform === `darwin`) return `mac`
  if (platform === `windows`) return `windows`
  return null
}


// ── #EXP-2665 THE JOB GRAPH AND THE LOG VIEW ─────────────────────────────
// Danny 2026-12-09 ("detail view ... just like in github"): the run page
// draws its jobs as the catalogue's JobGraph (stages by `needs`) and the
// selected job's log as ONE LogView whose folding sections are the steps.

/** The catalogue's `ciStatus` (JobGraph nodes, LogView sections). */
export type CiCatalogStatus = `passed` | `failed` | `running` | `queued` | `cancelled` | `skipped`

export interface CiGraphJobInput extends CiJobLike {
  id: string
  /** The job's key in the pipeline file (what `needs` names). */
  key?: string | null
  check: string
  position: number
  needs?: readonly string[] | null
  reason: string | null
  startedAt: string | null
  completedAt: string | null
}

/** ci-run.json `jobGraphCases`: the run's jobs as JobGraph jobs, planner
 *  order; `needs` = the ids of the jobs whose keys it names (unknown keys
 *  dropped); a planned skip is `skipped`, a cancel `cancelled`. */
export function ciJobGraph(
  jobs: readonly CiGraphJobInput[],
  now: Date | string
): Array<{ id: string; name: string; status: CiCatalogStatus; duration?: string; needs: string[] }> {
  const byKey = new Map<string, string[]>()
  for (const job of jobs) {
    if (!job.key) continue
    const ids = byKey.get(job.key)
    if (ids) ids.push(job.id)
    else byKey.set(job.key, [job.id])
  }
  const rows = new Map(ciJobRows(jobs, now).map((row) => [row.id, row]))
  return byPosition(jobs).map((job) => {
    const row = rows.get(job.id)!
    const base = ciJobStatus(job)
    const status: CiCatalogStatus = base === `cancelled` && job.conclusion === `skipped` ? `skipped` : base
    const needs = (job.needs ?? []).flatMap((key) => byKey.get(key) ?? []).filter((id) => id !== job.id)
    return { id: job.id, name: job.check, status, ...(row.duration ? { duration: row.duration } : {}), needs }
  })
}

/** The log's lines as LogView takes them (a trailing newline adds none). */
export function ciLogLines(text: string): string[] {
  if (text === ``) return []
  const lines = text.split(`\n`)
  if (lines[lines.length - 1] === ``) lines.pop()
  return lines
}

const STEP_STATUS: Record<CiTraceStatus, CiCatalogStatus> = { pending: `queued`, running: `running`, done: `passed`, skipped: `skipped`, error: `failed` }

/** ci-run.json `logSectionsCases`: one `{status, duration}` per
 *  `##[group]` of the log, in order: the step of that name (else the step
 *  whose name starts the title, `Checkout 8f3c2a9`); a group without a step
 *  is `failed` when it holds an `##[error]` line, `running` when it is the
 *  last group of a job still running, else `passed`. */
export function ciLogSections(
  text: string,
  steps: readonly CiStepLike[],
  jobRunning: boolean,
  now: Date | string
): Array<{ status: CiCatalogStatus; duration: string | null }> {
  const items = ciSteps(steps, now)
  const groups: Array<{ title: string; error: boolean }> = []
  for (const line of ciLogLines(text)) {
    if (line.startsWith(`##[group]`)) groups.push({ title: line.slice(`##[group]`.length).trim(), error: false })
    else if (line.startsWith(`##[error]`) && groups.length > 0) groups[groups.length - 1]!.error = true
  }
  const used = new Set<number>()
  return groups.map((group, i) => {
    let at = items.findIndex((item, k) => !used.has(k) && item.title === group.title)
    if (at < 0) at = items.findIndex((item, k) => !used.has(k) && group.title.startsWith(`${item.title} `))
    if (at >= 0) {
      used.add(at)
      return { status: STEP_STATUS[items[at]!.status], duration: items[at]!.description }
    }
    const status: CiCatalogStatus = group.error ? `failed` : jobRunning && i === groups.length - 1 ? `running` : `passed`
    return { status, duration: null }
  })
}
