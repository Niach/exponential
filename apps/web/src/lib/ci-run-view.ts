import type { NestedNode } from "@exponential_app/eui"
import { CI_PAGE_COPY, type CiRunContext } from "@exp/domain-contract/ci-page"
import {
  CI_RUN_COPY,
  CI_RUN_LOG_MAX_LINES,
  CI_RUN_JOB_FILTER_ABOVE,
  CI_RUN_TEST_IDS,
  RUNNER_DEFAULTS,
  RUNNER_LIMITS,
  RUNNER_SETTINGS_COPY,
  RUNNER_SETTINGS_TEST_IDS,
  RUNNER_MEMORY_OPTIONS,
  RUNNER_TIMEOUT_OPTIONS,
  ciDefaultJob,
  ciFailureSummary,
  ciJobRows,
  ciJobsCaption,
  ciJobSummary,
  ciJobGraph,
  ciLogLines,
  ciLogView,
  ciSteps,
  ciLogSections,
  ciRunActions,
  ciRunChips,
  normalizeRunnerLabel,
  runnerNotice,
  RUNNER_ONBOARDING_LABEL,
  runnerOsLabel,
  runnerUnsupported,
  type CiJobRow,
  type RunnerOnboardingRow,
  type CiStepLike,
  type RunnerClient,
} from "@exp/domain-contract/ci-run"

// #EXP-1617 / #EXP-1804 (fixtures/ci-run.json, fixtures/runner-settings.json),
// redesigned by #EXP-2172 (session 64abb994): the CI run page and a device's
// CI runner section as genUI trees (the core catalog's Breadcrumb, Heading,
// Chip, Toolbar, Button, Menu, Alert, Section, Row, Card, Trace, CodeBlock;
// SettingsRow, Switch, ChipInput, NumberField, Select), painted by
// `<ExponentialSurface>` so the web draws exactly what the catalogue draws
// ×4. Every rule comes from `@exp/domain-contract/ci-run`; this file only
// lays the fixture's LAYOUT out. Node ids = the fixtures' `testIds`
// (`data-xui-id`); a per-job part appends `.<jobId>`.

/** The run page's input: the synced rows, already plain (ISO strings). */
export interface CiRunModel {
  run: {
    id: string
    number: number
    name: string
    state: string
    error: string | null
    sha: string
    startedAt: string | null
    completedAt: string | null
    createdAt: string
    /** #EXP-2172: what the run is about (else the pipeline's name). */
    title: string | null
    ref: string | null
    provider: string
    externalUrl: string | null
    externalAccess: string | null
  }
  /** The repository's full name (null while its row has not synced). */
  repository: string | null
  /** The run's pull request, when known. */
  pullRequest: { number: number; base: string } | null
  /** The author's name (the users row of createdByUserId), when known. */
  author: string | null
  /** #EXP-2214 (ci-page.json `ciRunContext`): why the run exists: its kind
   *  (a Chip first in the strip), a merge queue run's batch title and What
   *  happened to each of its PRs. Absent = none drawn. */
  context?: CiRunContext | null
  jobs: Array<{
    id: string
    /** #EXP-2665: the job's key in the pipeline file and the keys it
     *  needs (the JobGraph's columns). */
    key?: string | null
    needs?: string[] | null
    check: string
    position: number
    status: string
    conclusion: string | null
    reason: string | null
    runnerLabel: string | null
    startedAt: string | null
    completedAt: string | null
    steps: CiStepLike[]
  }>
}

/** Events the page's tree fires (`onAction` names). */
export const CI_RUN_EVENTS = {
  select: `ci-select-job`,
  rerun: `ci-rerun`,
  rerunAll: `ci-rerun-all`,
  cancel: `ci-cancel`,
  fix: `ci-fix`,
  openExternal: `ci-open-external`,
  menu: `ci-run-menu`,
  /** #EXP-2214: a What happened row opens its pull request. */
  openPr: `ci-open-pr`,
  /** #EXP-2439: the jobs filter field's text changed (payload `value`). */
  filter: `ci-filter-jobs`,
  /** #EXP-2665: a JobGraph node was picked (payload `id`). */
  graph: `ci-graph-select`,
} as const

/** A busy action (its button spins, the others wait). */
export type CiRunBusy = `rerun` | `rerunAll` | `cancel` | null

/** The run's title (ci-page.json's row rule, without the train batch). */
export function ciRunTitle(model: CiRunModel): string {
  return model.run.title ?? model.context?.title ?? model.run.name
}

/** The platform header on phones: `name #n` over the repository. */
export function ciRunHeader(model: CiRunModel): { title: string; subtitle: string | null } {
  return { title: `${model.run.name} #${model.run.number}`, subtitle: model.repository }
}

/** One job: its head (check name, summary line), then the steps with the
 *  open step holding the log (or the log alone when the job reported no
 *  steps). #EXP-2439: no Card (the log's CodeBlock is the one box). */
function jobCard(model: CiRunModel, jobId: string, log: string | null, now: Date | string, phone: boolean): NestedNode {
  const job = model.jobs.find((j) => j.id === jobId)!
  const running = job.status !== `completed`
  const text = log ?? ``
  // #EXP-2665: ONE LogView, its folding sections the job's steps (the
  // runner writes a `##[group]` per step), GitHub's job log.
  const logNode: NestedNode =
    text === `` && job.status !== `in_progress`
      ? { id: `${CI_RUN_TEST_IDS.log}.${job.id}`, component: `Text`, props: { text: CI_RUN_COPY.emptyLog, variant: `muted` } }
      : {
          id: `${CI_RUN_TEST_IDS.log}.${job.id}`,
          component: `LogView`,
          props: {
            lines: ciLogLines(text),
            sections: ciLogSections(text, job.steps, running, now),
            follow: running,
            maxLines: phone ? CI_RUN_LOG_MAX_LINES.phone : CI_RUN_LOG_MAX_LINES.wide,
          },
        }
  // #EXP-2439: no card around the job: its head over the log.
  const head: NestedNode = {
    id: `${CI_RUN_TEST_IDS.jobCard}.${job.id}.head`,
    component: `Stack`,
    props: { direction: `vertical`, gap: `xs`, align: `stretch` },
    children: [
      { id: `${CI_RUN_TEST_IDS.jobCard}.${job.id}.title`, component: `Text`, props: { text: job.check, variant: `title` } },
      { id: `${CI_RUN_TEST_IDS.jobCard}.${job.id}.summary`, component: `Text`, props: { text: ciJobSummary(job, now), variant: `muted` } },
    ],
  }
  return {
    id: `${CI_RUN_TEST_IDS.jobCard}.${job.id}`,
    component: `Stack`,
    props: { direction: `vertical`, gap: `md`, align: `stretch` },
    children: [head, logNode],
  }
}

/** The pre-#EXP-2665 job (Trace of steps, the open one holding a
 *  CodeBlock log): only the `ciRun` cases the natives still replay draw it
 *  (`legacy: true`); gone once every platform draws the LogView. One job: its head (check name, summary line), then the steps with the
 *  open step holding the log (or the log alone when the job reported no
 *  steps). #EXP-2439: no Card (the log's CodeBlock is the one box). */
function legacyJobCard(model: CiRunModel, jobId: string, log: string | null, now: Date | string, phone: boolean): NestedNode {
  const job = model.jobs.find((j) => j.id === jobId)!
  const steps = ciSteps(job.steps, now)
  const view = ciLogView(log ?? ``)
  const running = job.status !== `completed`
  const logNode: NestedNode =
    view.code === `` && job.status !== `in_progress`
      ? { id: `${CI_RUN_TEST_IDS.log}.${job.id}`, component: `Text`, props: { text: CI_RUN_COPY.emptyLog, variant: `muted` } }
      : {
          id: `${CI_RUN_TEST_IDS.log}.${job.id}`,
          component: `CodeBlock`,
          props: {
            code: view.code,
            title: CI_RUN_COPY.log,
            language: `ansi`,
            lineNumbers: true,
            wrap: false,
            copyable: true,
            maxLines: phone ? CI_RUN_LOG_MAX_LINES.phone : CI_RUN_LOG_MAX_LINES.wide,
            highlight: view.highlight,
            follow: running,
          },
        }
  const open = steps.findIndex((step) => step.status === `error`)
  const openAt = open >= 0 ? open : steps.findIndex((step) => step.status === `running`) >= 0 ? steps.findIndex((step) => step.status === `running`) : steps.length - 1
  const children: NestedNode[] =
    steps.length === 0
      ? [logNode]
      : [
          {
            id: `${CI_RUN_TEST_IDS.steps}.${job.id}`,
            component: `Trace`,
            props: { size: `sm` },
            children: steps.map((step, i) => ({
              id: `${CI_RUN_TEST_IDS.steps}.${job.id}.${i}`,
              component: `TraceItem`,
              props: {
                title: step.title,
                status: step.status,
                ...(step.description ? { description: step.description } : {}),
                collapsible: true,
                open: i === openAt,
              },
              ...(i === openAt ? { children: [logNode] } : {}),
            })),
          },
        ]
  // #EXP-2439: no card around the job: its head over the steps, so the log
  // (a CodeBlock, the one box) never sits in a second box.
  const head: NestedNode = {
    id: `${CI_RUN_TEST_IDS.jobCard}.${job.id}.head`,
    component: `Stack`,
    props: { direction: `vertical`, gap: `xs`, align: `stretch` },
    children: [
      { id: `${CI_RUN_TEST_IDS.jobCard}.${job.id}.title`, component: `Text`, props: { text: job.check, variant: `title` } },
      { id: `${CI_RUN_TEST_IDS.jobCard}.${job.id}.summary`, component: `Text`, props: { text: ciJobSummary(job, now), variant: `muted` } },
    ],
  }
  return {
    id: `${CI_RUN_TEST_IDS.jobCard}.${job.id}`,
    component: `Stack`,
    props: { direction: `vertical`, gap: `md`, align: `stretch` },
    children: [head, ...children],
  }
}

/** #EXP-2439: where the jobs filter field keeps its text (renderer data). */
export const CI_RUN_JOB_FILTER_PATH = `/jobFilter`
/** #EXP-2439: the wide job list's own scroll height. */
export const CI_RUN_JOBS_MAX_HEIGHT = 560

/** #EXP-2439: a job row shows while the filter's text (trimmed, any case)
 *  is in its title; an empty filter keeps every row. */
export function ciJobMatches(title: string, filter: string | null | undefined): boolean {
  const query = (filter ?? ``).trim().toLowerCase()
  return query === `` || title.toLowerCase().includes(query)
}

/** The run page (ci-run.json LAYOUT). `log` = the SELECTED job's log as read
 *  so far (null = not read yet). Phones: `jobOpen` = drilled into the
 *  selected job (the tree is its Card alone). */
export function ciRunTree(
  model: CiRunModel,
  options: { selected: string | null; log: string | null; now: Date | string; phone: boolean; busy?: CiRunBusy; jobOpen?: boolean; filter?: string | null; legacy?: boolean }
): NestedNode {
  const { log, now, phone } = options
  const card = options.legacy ? legacyJobCard : jobCard
  const { run } = model
  const selected = options.selected ?? ciDefaultJob(model.jobs, null)
  if (phone && options.jobOpen && selected) {
    return { id: CI_RUN_TEST_IDS.page, component: `Stack`, props: { direction: `vertical`, gap: `lg`, align: `stretch` }, children: [card(model, selected, log, now, phone)] }
  }
  const head: NestedNode[] = []
  head.push({ id: `ci-run-heading`, component: `Heading`, props: { text: ciRunTitle(model), level: phone ? `h3` : `h2` } })
  if (!phone) {
    const age = { "@call": `formatRelativeTime`, args: { value: run.startedAt ?? run.createdAt } }
    head.push({
      id: `ci-run-name`,
      component: `Text`,
      props: {
        text: { "@call": `fill`, args: { template: `{workflow} · {repository}{age}`, params: { workflow: `${run.name} #${run.number}`, repository: model.repository ?? ``, age: { "@call": `fill`, args: { template: ` · {t}`, params: { t: age } } } } } },
        variant: `muted`,
      },
    })
  }
  const chips: NestedNode = {
    id: CI_RUN_TEST_IDS.chips,
    component: `Stack`,
    props: { direction: `horizontal`, gap: `xs`, align: `center`, wrap: true },
    children: [
      ...(model.context ? [{ id: `${CI_RUN_TEST_IDS.chips}.kind`, component: `Badge`, props: { text: model.context.badge, variant: `outline` } } satisfies NestedNode] : []),
      ...ciRunChips({ run, jobs: model.jobs, pullRequest: model.pullRequest, author: model.author, now }).map((chip) => ({
        id: `${CI_RUN_TEST_IDS.chips}.${chip.id}`,
        component: `Chip`,
        props: { label: chip.label, ...(chip.icon ? { icon: chip.icon } : {}), ...(chip.dot ? { dot: chip.dot } : {}) },
      })),
    ],
  }
  const actions = ciRunActions(run)
  const button = (id: string, label: string, event: string, busy: CiRunBusy, extra: Record<string, unknown> = {}): NestedNode => ({
    id,
    component: `Button`,
    props: { label, size: `sm`, ...extra, ...(busy ? { loading: options.busy === busy } : {}), disabled: Boolean(options.busy) },
    on: { press: { event: { name: event } } },
  })
  const buttons: NestedNode[] = []
  if (actions.primary === `cancel`) buttons.push(button(CI_RUN_TEST_IDS.cancel, CI_RUN_COPY.cancel, CI_RUN_EVENTS.cancel, `cancel`, { icon: `circle-stop` }))
  if (actions.primary === `rerunFailed`) buttons.push(button(CI_RUN_TEST_IDS.rerun, CI_RUN_COPY.rerunFailed, CI_RUN_EVENTS.rerun, `rerun`, { icon: `refresh-cw` }))
  if (actions.primary === `rerunAll`) buttons.push(button(CI_RUN_TEST_IDS.rerunAll, CI_RUN_COPY.rerunAll, CI_RUN_EVENTS.rerunAll, `rerunAll`, { icon: `refresh-cw` }))
  // #EXP-2665 (Danny: "Remove it"): the run page asks nobody to act; only
  // the pre-#EXP-2665 trees the natives still replay draw Fix.
  if (actions.fix && options.legacy) buttons.push(button(CI_RUN_TEST_IDS.fix, CI_RUN_COPY.fix, CI_RUN_EVENTS.fix, null, { variant: `outline`, icon: `bot` }))
  if (actions.menu.length > 0) {
    buttons.push({
      id: CI_RUN_TEST_IDS.more,
      component: `Menu`,
      props: {
        label: CI_RUN_COPY.more,
        align: `end`,
        items: actions.menu.map((item) => ({ label: item === `rerunAll` ? CI_RUN_COPY.rerunAll : CI_RUN_COPY.openExternal, value: item })),
      },
      on: { select: { event: { name: CI_RUN_EVENTS.menu } } },
      children: [
        { id: `${CI_RUN_TEST_IDS.more}.button`, component: `Button`, props: { icon: `ellipsis`, variant: `ghost`, size: `icon`, label: CI_RUN_COPY.more, disabled: Boolean(options.busy) } },
      ],
    })
  }
  const actionsNode: NestedNode = { id: `ci-run-actions`, component: `Stack`, props: { direction: `horizontal`, gap: `sm`, align: `center` }, children: buttons }
  const children: NestedNode[] = [
    { id: `ci-run-title`, component: `Stack`, props: { direction: `vertical`, gap: `xs`, align: `stretch` }, children: head },
    phone
      ? { id: `ci-run-bar`, component: `Stack`, props: { direction: `vertical`, gap: `sm`, align: `stretch` }, children: [chips, ...(buttons.length > 0 ? [actionsNode] : [])] }
      : { id: `ci-run-bar`, component: `Toolbar`, children: [chips], ...(buttons.length > 0 ? { slots: { trailing: actionsNode } } : {}) },
  ]
  const outcome = model.context?.outcome ?? []
  if (outcome.length > 0) {
    children.push({
      id: `ci-run-outcome`,
      component: `Section`,
      props: { title: CI_PAGE_COPY.queue.whatHappened, ...(model.context?.caption ? { caption: model.context.caption } : {}) },
      children: outcome.map((row) => ({
        id: `ci-run-outcome.${row.pullRequestId}`,
        component: `Row`,
        props: { identifier: row.identifier, title: row.title, subtitle: row.text, pressable: true },
        slots: {
          leading: { id: `ci-run-outcome.${row.pullRequestId}.glyph`, component: `Icon`, props: { name: row.glyph, tone: row.tone, size: `sm` } },
          ...(row.jobId
            ? {
                trailing: {
                  id: `ci-run-outcome.${row.pullRequestId}.log`,
                  component: `Button`,
                  props: { label: CI_PAGE_COPY.queue.openLog, icon: `file-text`, variant: `outline`, size: `sm` },
                  on: { press: { event: { name: CI_RUN_EVENTS.select, context: { job: row.jobId } } } },
                },
              }
            : {}),
        },
        on: { press: { event: { name: CI_RUN_EVENTS.openPr, context: { pr: row.pullRequestId } } } },
      })),
    })
  }
  if (run.error) {
    children.push({ id: `ci-run-error`, component: `Alert`, props: { type: `error`, title: CI_RUN_COPY.pipelineError, message: run.error } })
    return { id: CI_RUN_TEST_IDS.page, component: `Stack`, props: { direction: `vertical`, gap: `lg`, align: `stretch` }, children }
  }
  const failedJob = model.jobs.find((job) => job.id === selected && ciJobRows([job], now)[0]?.status === `failed`) ?? null
  const failure = ciFailureSummary(failedJob, failedJob ? log : null)
  if (failure) children.push({ id: CI_RUN_TEST_IDS.failure, component: `Alert`, props: { type: `error`, title: failure.title, message: failure.message } })
  if (model.jobs.length === 0) return { id: CI_RUN_TEST_IDS.page, component: `Stack`, props: { direction: `vertical`, gap: `lg`, align: `stretch` }, children }
  const rows = ciJobRows(model.jobs, now)
  // #EXP-2439: the list's head (its counts wrap in full), a filter field
  // the renderer applies by itself (each row hides when `filter` finds
  // nothing in its title; `/jobFilter` unset = every row) and, wide, the
  // rows in a scroll of their own.
  const jobsHead: NestedNode = {
    id: `ci-run-jobs-head`,
    component: `Stack`,
    props: { direction: `vertical`, gap: `xs`, align: `stretch` },
    children: [
      { id: `ci-run-jobs-title`, component: `Text`, props: { text: CI_RUN_COPY.jobs, variant: `label` } },
      { id: `ci-run-jobs-caption`, component: `Text`, props: { text: ciJobsCaption(model.jobs), variant: `caption` } },
    ],
  }
  const filter: NestedNode = {
    id: `ci-run-jobs-filter`,
    component: `Input`,
    props: { label: CI_RUN_COPY.filterJobs, name: `jobFilter`, type: `search`, placeholder: CI_RUN_COPY.filterJobs, variant: `box`, size: `sm`, value: { "@path": CI_RUN_JOB_FILTER_PATH } },
    on: { change: { event: { name: CI_RUN_EVENTS.filter } } },
  }
  // Only a list that can overflow gets the field (a filter over a few jobs
  // is noise); a hidden field filters nothing.
  const filterable = rows.length > CI_RUN_JOB_FILTER_ABOVE
  const shown = filterable ? rows.filter((row) => ciJobMatches(row.title, options.filter)) : rows
  const section: NestedNode = {
    id: `ci-run-jobs-section`,
    component: `Section`,
    children: shown.map((row: CiJobRow) => ({
      id: `${CI_RUN_TEST_IDS.jobRow}.${row.id}`,
      component: `Row`,
      props: {
        title: row.title,
        ...(row.subtitle && !phone ? { subtitle: row.subtitle } : {}),
        ...(row.duration ? { meta: row.duration } : row.subtitle && phone ? { meta: row.subtitle } : {}),
        selected: row.id === selected,
        pressable: true,
        ...(phone ? { chevron: `right` } : {}),
      },
      slots: { leading: { id: `${CI_RUN_TEST_IDS.jobRow}.${row.id}.glyph`, component: `Icon`, props: { name: row.glyph, tone: row.statusTone, size: `sm` } } },
      on: { press: { event: { name: CI_RUN_EVENTS.select, context: { job: row.id } } } },
    })),
  }
  // Nothing matches: a muted line instead of the rows.
  const list: NestedNode = shown.length > 0 ? section : { id: `ci-run-jobs-none`, component: `Text`, props: { text: CI_RUN_COPY.noJobMatches, variant: `muted` } }
  if (phone) {
    children.push({ id: `ci-run-jobs-list`, component: `Stack`, props: { direction: `vertical`, gap: `sm`, align: `stretch` }, children: [jobsHead, ...(filterable ? [filter] : []), list] })
  } else {
    // #EXP-2665: the jobs as GitHub's graph (stages by `needs`) over the
    // list and the selected job; a node picks the job.
    if (model.jobs.length > 1 && !options.legacy) {
      children.push({
        id: `ci-run-graph`,
        component: `JobGraph`,
        props: { jobs: ciJobGraph(model.jobs, now), ...(selected ? { value: selected } : {}) },
        on: { select: { event: { name: CI_RUN_EVENTS.graph } } },
      })
    }
    children.push({
      id: `ci-run-jobs`,
      component: `Box`,
      style: { display: `grid`, gridTemplateColumns: `300px minmax(0, 1fr)`, gap: `$spacing.lg`, alignItems: `start` },
      children: [
        {
          id: `ci-run-jobs-list`,
          component: `Box`,
          style: { flexDirection: `column`, gap: `$spacing.sm` },
          children: [jobsHead, ...(filterable ? [filter] : []), { id: `ci-run-jobs-scroll`, component: `ScrollArea`, props: { maxHeight: CI_RUN_JOBS_MAX_HEIGHT }, children: [list] }],
        },
        ...(selected
          ? [{ id: `ci-run-detail`, component: `Box`, style: { minWidth: 0, flexDirection: `column` }, children: [card(model, selected, log, now, phone)] } satisfies NestedNode]
          : []),
      ],
    })
  }
  return { id: CI_RUN_TEST_IDS.page, component: `Stack`, props: { direction: `vertical`, gap: `lg`, align: `stretch` }, children }
}

// ── the CI runner section (runner-settings.json) ─────────────────────────

export interface RunnerSettings {
  enabled: boolean
  labels: string[]
  slots: number
  timeoutMin: number
  /** #EXP-2193: the job's memory cap; pause jobs while a game runs. */
  memoryMaxMb: number
  pauseWhenBusy: boolean
}

/** The row's settings, `defaults` filling a null `runner` (and the fields an older row lacks). */
export function runnerSettingsOf(runner: Partial<RunnerSettings> | null | undefined): RunnerSettings {
  return {
    enabled: runner?.enabled ?? RUNNER_DEFAULTS.enabled,
    labels: runner?.labels ?? [...RUNNER_DEFAULTS.labels],
    slots: runner?.slots ?? RUNNER_DEFAULTS.slots,
    timeoutMin: runner?.timeoutMin ?? RUNNER_DEFAULTS.timeoutMin,
    memoryMaxMb: runner?.memoryMaxMb ?? RUNNER_DEFAULTS.memoryMaxMb,
    pauseWhenBusy: runner?.pauseWhenBusy ?? RUNNER_DEFAULTS.pauseWhenBusy,
  }
}

/** A ChipInput's entries as stored: each through `normalizeRunnerLabel`,
 *  duplicates dropped, at most `limits.labels`; `refused` = an entry the
 *  rule turned down (shown inline). */
export function runnerLabelsFrom(entries: readonly string[]): { labels: string[]; refused: boolean } {
  const labels: string[] = []
  let refused = false
  for (const entry of entries) {
    const label = normalizeRunnerLabel(entry)
    if (label === null) refused = true
    else if (!labels.includes(label) && labels.length < RUNNER_LIMITS.labels) labels.push(label)
  }
  return { labels, refused }
}

/** The pointer the ChipInput's `values` is bound to (the host writes the
 *  normalized list back, so a refused entry leaves the field). */
export const RUNNER_LABELS_PATH = `/labels`

export const RUNNER_EVENTS = {
  enabled: `runner-enabled`,
  labels: `runner-labels`,
  slots: `runner-slots`,
  timeout: `runner-timeout`,
  memory: `runner-memory`,
  pause: `runner-pause`,
} as const

/** The enabled row: the section's, and (#EXP-2175) the device-setup
 *  block's per device. Its change event carries `{checked}`. */
function runnerSwitchRow(
  rowId: string,
  switchId: string,
  label: string,
  description: string | undefined,
  checked: boolean,
  disabled: boolean,
  event: { name: string; context?: Record<string, unknown> } = { name: RUNNER_EVENTS.enabled }
): NestedNode {
  return {
    id: rowId,
    component: `SettingsRow`,
    props: description === undefined ? { label } : { label, description },
    children: [
      {
        id: switchId,
        component: `Switch`,
        props: { label: ``, name: switchId, checked, disabled },
        on: { change: { event } },
      },
    ],
  }
}

/** #EXP-2511 (one card level): the onboarding notice is an inline row of
 *  the card that hosts the block (the type's glyph and tone, the title over
 *  the muted message), never a framed Alert. */
export function runnerInlineNotice(
  id: string,
  n: { type: string; title: string; message: string }
): NestedNode {
  const warning = n.type === `warning`
  return {
    id,
    component: `Box`,
    // The SettingsRow's inset, so the glyph lines up with the label under it.
    style: { display: `flex`, flexDirection: `row`, alignItems: `flex-start`, gap: `$spacing.sm`, paddingHorizontal: `$spacing.md`, paddingVertical: `$spacing.md` },
    children: [
      { id: `${id}-icon`, component: `Icon`, props: { name: warning ? `ui-warning` : `ui-info`, size: `sm`, tone: warning ? `warning` : `info` } },
      {
        id: `${id}-body`,
        component: `Box`,
        style: { display: `flex`, flexDirection: `column`, gap: `$spacing.xxs`, flexGrow: 1, minWidth: 0 },
        children: [
          { id: `${id}-title`, component: `Text`, props: { text: n.title, variant: `label` } },
          { id: `${id}-message`, component: `Text`, props: { text: n.message, variant: `muted` } },
        ],
      },
    ],
  }
}

/** #EXP-2175 (runner-settings.json `onboarding`): the device-setup block's
 *  runner switches, a Section per own device. The change event's context
 *  names the device (`deviceId`). */
export function runnerOnboardingTree(rows: readonly RunnerOnboardingRow[]): NestedNode {
  const copy = RUNNER_SETTINGS_COPY
  return {
    id: `runner-onboarding`,
    component: `Stack`,
    props: { gap: `md` },
    children: rows.map((row, index) => {
      const children: NestedNode[] = []
      if (row.notice) {
        const n = copy.notice[row.notice]
        children.push(runnerInlineNotice(`runner-onboarding-notice-${index}`, n))
      }
      const switchRow = runnerSwitchRow(
        `runner-onboarding-row-${index}`,
        `runner-onboarding-switch-${index}`,
        RUNNER_ONBOARDING_LABEL,
        undefined,
        row.checked,
        row.disabled,
        { name: RUNNER_EVENTS.enabled, context: { deviceId: row.deviceId } }
      )
      // The switch trails its label on every width (never a line of its own).
      switchRow.props = { ...switchRow.props, stackBelow: `never` }
      children.push(switchRow)
      return { id: `runner-onboarding-${index}`, component: `Section`, props: { title: row.title }, children }
    }),
  }
}

/** The section (runner-settings.json LAYOUT). */
export function runnerSectionTree(input: {
  client: RunnerClient
  caps: readonly string[]
  kind: string | null | undefined
  platform: string | null | undefined
  settings: RunnerSettings
  owner: boolean
  refused: boolean
}): NestedNode {
  const copy = RUNNER_SETTINGS_COPY
  const ids = RUNNER_SETTINGS_TEST_IDS
  const disabled = !input.owner
  const notice = runnerNotice(input.client, input.caps, input.kind, input.platform)
  const switchDisabled = disabled || (runnerUnsupported(input.kind, input.platform) && !input.settings.enabled)
  const os = runnerOsLabel(input.platform)
  const children: NestedNode[] = []
  if (notice) children.push(runnerInlineNotice(`runner-notice`, copy.notice[notice]))
  children.push(
    runnerSwitchRow(`runner-enabled-row`, ids.switch, copy.enabled.label, copy.enabled.description, input.settings.enabled, switchDisabled)
  )
  if (input.settings.enabled) {
    // #EXP-2519: every field is a SettingsRow (the row is the label; the
    // control shows none of its own), the compact control trailing.
    const fieldRow = (id: string, label: string, stackBelow: string, control: NestedNode[]): NestedNode => ({
      id,
      component: `SettingsRow`,
      props: { label, stackBelow },
      children: control,
    })
    const labels: NestedNode[] = [
      {
        id: ids.labels,
        component: `ChipInput`,
        props: {
          name: ids.labels,
          values: { "@path": RUNNER_LABELS_PATH },
          placeholder: copy.labels.placeholder,
          max: RUNNER_LIMITS.labels,
          suggestions: os ? [{ label: os, value: os }] : [],
          disabled,
        },
        on: { change: { event: { name: RUNNER_EVENTS.labels } } },
      },
    ]
    if (input.refused) {
      labels.push({ id: `runner-labels-invalid`, component: `Text`, props: { text: copy.labels.invalid, variant: `caption`, tone: `danger` } })
    }
    children.push(
      fieldRow(`runner-labels-row`, copy.labels.label, `sm`, labels),
      fieldRow(`runner-slots-row`, copy.slots, `never`, [
        {
          id: ids.slots,
          component: `NumberField`,
          props: {
            label: ``,
            name: ids.slots,
            value: input.settings.slots,
            min: RUNNER_LIMITS.slots.min,
            max: RUNNER_LIMITS.slots.max,
            step: 1,
            disabled,
          },
          on: { change: { event: { name: RUNNER_EVENTS.slots } } },
        },
      ]),
      fieldRow(`runner-timeout-row`, copy.timeout, `never`, [
        {
          id: ids.timeout,
          component: `Select`,
          props: { name: ids.timeout, options: RUNNER_TIMEOUT_OPTIONS, value: String(input.settings.timeoutMin), disabled },
          on: { change: { event: { name: RUNNER_EVENTS.timeout } } },
        },
      ]),
      fieldRow(`runner-memory-row`, copy.memory, `never`, [
        {
          id: ids.memory,
          component: `Select`,
          props: { name: ids.memory, options: RUNNER_MEMORY_OPTIONS, value: String(input.settings.memoryMaxMb), disabled },
          on: { change: { event: { name: RUNNER_EVENTS.memory } } },
        },
      ]),
      {
        id: `runner-pause-row`,
        component: `SettingsRow`,
        props: { label: copy.pause },
        children: [
          {
            id: ids.pause,
            component: `Switch`,
            props: { label: ``, name: ids.pause, checked: input.settings.pauseWhenBusy, disabled },
            on: { change: { event: { name: RUNNER_EVENTS.pause } } },
          },
        ],
      }
    )
  }
  return { id: ids.section, component: `Section`, props: { title: copy.section }, children }
}

/** The settings a change event writes (null = nothing changed / refused). */
export function runnerSettingsAfter(
  current: RunnerSettings,
  event: string,
  payload: Record<string, unknown> | undefined
): { settings: RunnerSettings | null; refused: boolean } {
  const p = payload ?? {}
  if (event === RUNNER_EVENTS.enabled && typeof p.checked === `boolean`) {
    return { settings: p.checked === current.enabled ? null : { ...current, enabled: p.checked }, refused: false }
  }
  if (event === RUNNER_EVENTS.labels && Array.isArray(p.values)) {
    const { labels, refused } = runnerLabelsFrom(p.values.map(String))
    const same = labels.length === current.labels.length && labels.every((l, i) => l === current.labels[i])
    return { settings: same ? null : { ...current, labels }, refused }
  }
  if (event === RUNNER_EVENTS.slots && typeof p.value === `number` && Number.isFinite(p.value)) {
    const slots = Math.min(RUNNER_LIMITS.slots.max, Math.max(RUNNER_LIMITS.slots.min, Math.round(p.value)))
    return { settings: slots === current.slots ? null : { ...current, slots }, refused: false }
  }
  if (event === RUNNER_EVENTS.timeout && typeof p.value === `string`) {
    const timeoutMin = Number(p.value)
    const known = RUNNER_TIMEOUT_OPTIONS.some((o) => o.value === p.value)
    return { settings: !known || timeoutMin === current.timeoutMin ? null : { ...current, timeoutMin }, refused: false }
  }
  if (event === RUNNER_EVENTS.memory && typeof p.value === `string`) {
    const memoryMaxMb = Number(p.value)
    const known = RUNNER_MEMORY_OPTIONS.some((o) => o.value === p.value)
    return { settings: !known || memoryMaxMb === current.memoryMaxMb ? null : { ...current, memoryMaxMb }, refused: false }
  }
  if (event === RUNNER_EVENTS.pause && typeof p.checked === `boolean`) {
    return { settings: p.checked === current.pauseWhenBusy ? null : { ...current, pauseWhenBusy: p.checked }, refused: false }
  }
  return { settings: null, refused: false }
}

// ── the live log tail (ci-run.json: read from 0, then from nextOffset) ───

export interface CiLogState {
  jobId: string | null
  text: string
  offset: number
  complete: boolean
  loaded: boolean
}

export const EMPTY_LOG: CiLogState = { jobId: null, text: ``, offset: 0, complete: false, loaded: false }

/** One `ci.log` read appended; a chunk for another job or an older offset
 *  (a late reply) is dropped. */
export function appendLogChunk(
  state: CiLogState,
  jobId: string,
  readFrom: number,
  chunk: { text: string; nextOffset: number; complete: boolean }
): CiLogState {
  if (state.jobId !== jobId || readFrom !== state.offset) return state
  return { jobId, text: state.text + chunk.text, offset: chunk.nextOffset, complete: chunk.complete, loaded: true }
}
