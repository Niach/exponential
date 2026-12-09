import type { NestedNode } from "@exponential_app/eui"
import {
  CI_KIND_FILTERS,
  CI_PAGE_COPY,
  CI_PAGE_TEST_IDS,
  ciFlakeRows,
  ciNeedsYou,
  ciRuns,
  ciRunsBranchOptions,
  ciRunsRepoOptions,
  CI_RUNS_STATUSES,
  type CiRunsFilter,
  type CiRunsRow,
  ciQueue,
  ciRepoOptions,
  ciRunGroups,
  ciRunningNow,
  ciRunnerChip,
  ciRunnerRows,
  type CiKindFilter,
  type CiLiveRow,
  type CiNeedsRow,
  type CiPageInput,
  type CiQueueAction,
  type CiQueueNow,
  type CiQueueRepo,
  type CiQueueRow,
  type CiRunFilter,
  type CiRunListRow,
  type CiTab,
} from "@exp/domain-contract/ci-page"

// #EXP-2172 (fixtures/ci-page.json, pinned by fixtures/ci-page-view.json):
// THE CI page as ONE genUI tree, painted by `<ExponentialSurface>` here and
// by the desktop, iOS and Android renderers from the same builder (each
// mirrors this file node for node). #EXP-2247: three tabs: OVERVIEW (Needs
// you, Running now, one filter bar, the finished runs by day), MERGE QUEUE
// (a Section per busy repository, the quiet ones folded), RUNNERS. Every
// rule comes from
// `@exp/domain-contract/ci-page`; this file only lays the page out. The
// platform adds its own page chrome (title, back) and the tab switcher.

/** Events the page's tree fires. Context keys: `run`, `job`, `pr`,
 *  `device`, `url`; the pickers, tabs and menus carry the control's own
 *  `value`. */
export const CI_PAGE_EVENTS = {
  tab: `ci-tab`,
  /** #EXP-2247: the Kind picker (`value` = all | pull_request | train |
   *  release | branch). */
  kind: `ci-filter-kind`,
  status: `ci-filter-status`,
  repository: `ci-filter-repo`,
  source: `ci-filter-source`,
  openRun: `ci-open-run`,
  openJob: `ci-open-job`,
  openUrl: `ci-open-url`,
  openPr: `ci-open-pr`,
  openRunner: `ci-open-runner`,
  runners: `ci-open-runners`,
  /** #EXP-2665: the runs list's Branch and Event pickers (`value`, `all` =
   *  none). */
  branch: `ci-filter-branch`,
  event: `ci-filter-event`,
  /** The Up next ⋯ menu: `value` = merge-now | hold, context `pr`. */
  queueMenu: `ci-queue-menu`,
  resume: `ci-resume`,
} as const

export interface CiPageState {
  tab: CiTab
  filter: CiRunFilter
  /** #EXP-2247: the overview's Kind picker. */
  kind: CiKindFilter
  phone: boolean
}

const vstack = (id: string, children: NestedNode[], gap = `md`): NestedNode => ({
  id,
  component: `Stack`,
  props: { direction: `vertical`, gap, align: `stretch` },
  children,
})
const hstack = (id: string, children: NestedNode[]): NestedNode => ({
  id,
  component: `Stack`,
  props: { direction: `horizontal`, gap: `sm`, align: `center` },
  children,
})
const relative = (value: string) => ({ "@call": `formatRelativeTime`, args: { value } })

/** The filter bar (#EXP-2169 "one look"): ONE Toolbar of `Select{button}`
 *  pickers. #EXP-2247: Kind (copy.kindFilters), status (Any status, Failed,
 *  Mine: the live runs are Running now) and, wide, repository; wide adds the
 *  runner Chip at its end. */
function filters(input: CiPageInput, state: CiPageState): NestedNode {
  const copy = CI_PAGE_COPY
  const picker = (id: string, label: string, value: string, options: Array<{ label: string; value: string }>, event: string): NestedNode => ({
    id,
    component: `Select`,
    props: { name: id, label, triggerVariant: `button`, value, options },
    on: { change: { event: { name: event } } },
  })
  const kind = picker(
    CI_PAGE_TEST_IDS.kindFilter,
    copy.filterLabels.kind,
    state.kind,
    CI_KIND_FILTERS.map((value) => ({ label: copy.kindFilters[value], value })),
    CI_PAGE_EVENTS.kind
  )
  const status = picker(
    CI_PAGE_TEST_IDS.statusFilter,
    copy.filterLabels.status,
    state.filter.status,
    ([`all`, `failed`, `mine`] as const).map((value) => ({ label: copy.filters[value], value })),
    CI_PAGE_EVENTS.status
  )
  const repository = picker(CI_PAGE_TEST_IDS.repoFilter, copy.filterLabels.repository, state.filter.repositoryId ?? `all`, ciRepoOptions(input), CI_PAGE_EVENTS.repository)
  const chip = state.phone ? null : ciRunnerChip(input)
  const runners: NestedNode | null = chip
    ? {
        id: CI_PAGE_TEST_IDS.runnerChip,
        component: `Chip`,
        props: { label: chip.label, dot: chip.online ? `$color.success` : `$color.mutedForeground`, pressable: true },
        on: { press: { event: { name: CI_PAGE_EVENTS.runners } } },
      }
    : null
  return {
    id: CI_PAGE_TEST_IDS.filters,
    component: `Toolbar`,
    children: state.phone ? [kind, status] : [kind, status, repository],
    ...(runners ? { slots: { trailing: runners } } : {}),
  }
}

const openRun = (run: string) => ({ press: { event: { name: CI_PAGE_EVENTS.openRun, context: { run } } } })
const openPr = (pr: string) => ({ press: { event: { name: CI_PAGE_EVENTS.openPr, context: { pr } } } })

const glyph = (id: string, name: string, tone: string): NestedNode => ({ id, component: `Icon`, props: { name, tone, size: `sm` } })

/** #EXP-2247: one finished run's row: title, `#n · repo · kind · workflow`
 *  and, wide, `duration · age` trailing; phones fold the duration into the
 *  subtitle and draw no trailing text. */
function runRow(row: CiRunListRow, phone: boolean): NestedNode {
  const id = `${CI_PAGE_TEST_IDS.runRow}.${row.id}`
  const leading = glyph(`${id}.glyph`, row.glyph, row.tone)
  if (phone) return { id, component: `Row`, props: { title: row.title, subtitle: row.phoneSubtitle, pressable: true }, slots: { leading }, on: openRun(row.id) }
  const age = relative(row.at)
  const meta = row.duration
    ? { "@call": `fill`, args: { template: `{duration} · {age}`, params: { duration: row.duration, age } } }
    : { "@call": `fill`, args: { template: `{queued} · {age}`, params: { queued: CI_PAGE_COPY.waitingForRunner, age } } }
  return {
    id,
    component: `Row`,
    props: { title: row.title, subtitle: row.subtitle, pressable: true },
    slots: { leading, trailing: { id: `${id}.meta`, component: `Text`, props: { text: meta, variant: `muted` } } },
    on: openRun(row.id),
  }
}

/** The finished runs as day Sections, or the EmptyState. */
function runSections(id: string, input: CiPageInput, filter: CiRunFilter, kind: CiKindFilter, phone: boolean, empty: string): NestedNode {
  const groups = ciRunGroups(input, filter, kind === `all` ? null : [kind])
  if (groups.length === 0) return { id, component: `EmptyState`, props: { icon: `nav-ci`, title: empty, size: `list` } }
  return vstack(
    id,
    groups.map((group) => ({
      id: `${id}.${group.id}`,
      component: `Section`,
      props: { title: group.title, count: group.rows.length },
      children: group.rows.map((row) => runRow(row, phone)),
    }))
  )
}

const filtered = (state: CiPageState) => state.filter.status !== `all` || state.filter.repositoryId !== null || state.kind !== `all`

/** A row's action button: Open log (our job, else the forge's page) or
 *  Resume; phones draw Open log as its icon alone. */
function actionButton(id: string, action: CiQueueAction, ctx: { runId: string | null; jobId: string | null; url: string | null; pullRequestId: string | null }, phone: boolean): NestedNode | null {
  const copy = CI_PAGE_COPY.queue
  if (action === `open-log`) {
    const press = ctx.jobId
      ? { event: { name: CI_PAGE_EVENTS.openJob, context: { run: ctx.runId, job: ctx.jobId } } }
      : { event: { name: CI_PAGE_EVENTS.openUrl, context: { url: ctx.url } } }
    return {
      id: `${id}.log`,
      component: `Button`,
      props: phone ? { label: copy.openLog, icon: `file-text`, variant: `outline`, size: `icon-xs` } : { label: copy.openLog, icon: `file-text`, variant: `outline`, size: `sm` },
      on: { press },
    }
  }
  if (action === `resume`) {
    return {
      id: `${id}.resume`,
      component: `Button`,
      props: { label: copy.resume, variant: `outline`, size: `sm` },
      on: { press: { event: { name: CI_PAGE_EVENTS.resume, context: { pr: ctx.pullRequestId } } } },
    }
  }
  return null
}

// ── Overview ──────────────────────────────────────────────────────────────

/** A Needs you row: glyph, title, `#n · repo · what`, its one action; a
 *  press opens the run, else the PR. */
function needsRow(row: CiNeedsRow, phone: boolean): NestedNode {
  const id = `${CI_PAGE_TEST_IDS.needsRow}.${row.id}`
  const action = actionButton(id, row.action, row, phone)
  return {
    id,
    component: `Row`,
    props: { title: row.title, subtitle: phone ? row.phoneSubtitle : row.subtitle, pressable: true },
    slots: { leading: glyph(`${id}.glyph`, row.glyph, row.tone), ...(action ? { trailing: action } : {}) },
    on: row.runId ? openRun(row.runId) : openPr(row.pullRequestId ?? ``),
  }
}

/** A Running now row: a merge queue batch (wide: its progress Ring and the
 *  ETA) or a live run (wide: its duration). */
function liveRow(row: CiLiveRow, phone: boolean): NestedNode {
  const id = `${CI_PAGE_TEST_IDS.liveRow}.${row.id}`
  const ring: NestedNode | null = row.progress === null ? null : { id: `${id}.ring`, component: `Ring`, props: { value: row.progress / 100, size: `sm`, tone: `info` } }
  const text: NestedNode = { id: `${id}.meta`, component: `Text`, props: { text: row.meta, variant: `muted` } }
  const trailing: NestedNode | null = phone ? ring : ring ? hstack(`${id}.trailing`, [ring, text]) : text
  return {
    id,
    component: `Row`,
    props: { title: row.title, subtitle: phone ? row.phoneSubtitle : row.subtitle, pressable: true },
    slots: { leading: glyph(`${id}.glyph`, row.glyph, row.tone), ...(trailing ? { trailing } : {}) },
    ...(row.runId ? { on: openRun(row.runId) } : {}),
  }
}

/** Needs you (danger tint) and Running now, each only when it has rows. */
function nowSections(input: CiPageInput, repositoryId: string | null, phone: boolean): NestedNode[] {
  const needs = ciNeedsYou(input).filter((row) => repositoryId === null || needsRepo(input, row) === repositoryId)
  const live = ciRunningNow(input, repositoryId)
  const out: NestedNode[] = []
  if (needs.length > 0) {
    out.push({
      id: CI_PAGE_TEST_IDS.needs,
      component: `Section`,
      props: { title: CI_PAGE_COPY.needsYou, count: needs.length, tint: `danger` },
      children: needs.map((row) => needsRow(row, phone)),
    })
  }
  if (live.length > 0) {
    out.push({
      id: CI_PAGE_TEST_IDS.running,
      component: `Section`,
      props: { title: CI_PAGE_COPY.runningNow, count: live.length },
      children: live.map((row) => liveRow(row, phone)),
    })
  }
  return out
}

/** The repository a Needs you row belongs to (its PR's, else its run's). */
function needsRepo(input: CiPageInput, row: CiNeedsRow): string | null {
  if (row.pullRequestId) return input.pullRequests.find((pr) => pr.id === row.pullRequestId)?.repositoryId ?? null
  return input.runs.find((run) => run.id === row.runId)?.repositoryId ?? null
}

/** THE OVERVIEW: Needs you, Running now, the filter bar, the finished runs
 *  by day (the filters apply to these only). */
function overviewPanel(input: CiPageInput, state: CiPageState): NestedNode {
  const copy = CI_PAGE_COPY
  return vstack(
    CI_PAGE_TEST_IDS.overview,
    [
      ...nowSections(input, null, state.phone),
      filters(input, state),
      runSections(CI_PAGE_TEST_IDS.runs, input, state.filter, state.kind, state.phone, filtered(state) ? copy.empty.filtered : copy.empty.runs),
    ],
    `lg`
  )
}

// ── Merge queue ───────────────────────────────────────────────────────────

/** #EXP-2247: the batch testing now, ONE foldable Row (no Card): glyph,
 *  title, `base @ sha …` (phones: the ETA, else the elapsed time), wide
 *  trailing the progress Ring, the ETA (else elapsed) and Open run; its PRs
 *  fold under it (compact rows, a press opens the PR). */
function nowRow(now: CiQueueNow, id: string, phone: boolean): NestedNode {
  const copy = CI_PAGE_COPY.queue
  const tones = { glyph: now.status === `failed` ? `ci-failed` : now.status === `queued` ? `ci-queued` : `ci-running`, tone: now.status === `failed` ? `danger` : now.status === `queued` ? `neutral` : `info` }
  const ring: NestedNode | null = now.progress === null ? null : { id: `${id}.ring`, component: `Ring`, props: { value: now.progress / 100, size: `sm`, tone: `info` } }
  const trailing: NestedNode[] = []
  if (ring) trailing.push(ring)
  if (!phone) {
    trailing.push({ id: `${id}.meta`, component: `Text`, props: { text: now.eta ?? now.elapsed, variant: `muted` } })
    if (now.runId) {
      trailing.push({ id: `${id}.open`, component: `Button`, props: { label: copy.openRun, icon: `external-link`, variant: `ghost`, size: `sm` }, on: openRun(now.runId) })
    }
  }
  return {
    id,
    component: `Row`,
    props: { title: now.title, subtitle: phone ? (now.eta ?? now.elapsed) : now.subtitle, pressable: true, open: false },
    slots: {
      leading: glyph(`${id}.glyph`, tones.glyph, tones.tone),
      ...(trailing.length > 0 ? { trailing: trailing.length === 1 ? trailing[0]! : hstack(`${id}.trailing`, trailing) } : {}),
    },
    children: now.members.map((m) => ({
      id: `${id}.member.${m.pullRequestId}`,
      component: `Row`,
      props: { title: m.title, subtitle: m.identifier, density: `compact`, pressable: true },
      on: openPr(m.pullRequestId),
    })),
    ...(now.runId ? { on: openRun(now.runId) } : {}),
  }
}

function queueRow(row: CiQueueRow, id: string, phone: boolean): NestedNode {
  const copy = CI_PAGE_COPY.queue
  const trailing: NestedNode[] = []
  if (row.at && !phone) trailing.push({ id: `${id}.at`, component: `Text`, props: { text: relative(row.at), variant: `muted` } })
  const action = actionButton(id, row.action, row, phone)
  if (action) trailing.push(action)
  if (row.menu) {
    trailing.push({
      id: `${id}.menu`,
      component: `Menu`,
      props: {
        label: copy.more,
        items: [
          { label: copy.menu.mergeNow, value: `merge-now` },
          { label: copy.menu.hold, value: `hold` },
        ],
      },
      children: [{ id: `${id}.menu.button`, component: `Button`, props: { icon: `ellipsis`, variant: `ghost`, size: `icon-xs`, label: copy.more } }],
      on: { select: { event: { name: CI_PAGE_EVENTS.queueMenu, context: { pr: row.pullRequestId } } } },
    })
  }
  return {
    id,
    component: `Row`,
    props: { title: row.title, subtitle: row.subtitle, pressable: true },
    slots: {
      leading: glyph(`${id}.glyph`, row.glyph, row.tone),
      ...(trailing.length > 0 ? { trailing: trailing.length === 1 ? trailing[0]! : hstack(`${id}.trailing`, trailing) } : {}),
    },
    on: openPr(row.pullRequestId),
  }
}

function queueSection(id: string, title: string, rows: CiQueueRow[], phone: boolean, fold: `no` | `open` | `closed` = `no`): NestedNode | null {
  if (rows.length === 0) return null
  return {
    id,
    component: `Section`,
    props: { title, count: rows.length, ...(fold === `no` ? {} : { collapsible: true, open: fold === `open` && rows.length <= 5 }) },
    children: rows.map((row) => queueRow(row, `${CI_PAGE_TEST_IDS.queueRow}.${row.id}`, phone)),
  }
}

/** One busy repository: its Section (title = the repository, caption `into
 *  main · n landed today · typical run …`, phones `main · n landed today`)
 *  over the batch testing now and Up next; then Not ready yet (folded past
 *  5), Sent back and Landed (folded). The repo page draws no repository
 *  Section title. */
function queueRepo(repo: CiQueueRepo, phone: boolean, header: boolean): NestedNode {
  const copy = CI_PAGE_COPY.queue
  const id = `${CI_PAGE_TEST_IDS.queueRepo}.${repo.repositoryId}`
  const head: NestedNode[] = [
    ...repo.testing.map((now) => nowRow(now, `${CI_PAGE_TEST_IDS.queueNow}.${now.trainId}`, phone)),
    ...repo.upNext.map((row) => queueRow(row, `${CI_PAGE_TEST_IDS.queueRow}.${row.id}`, phone)),
  ]
  const caption = phone ? repo.phoneCaption : repo.caption
  const children: NestedNode[] = []
  if (header || head.length > 0) {
    children.push({
      id: `${id}.head`,
      component: `Section`,
      props: { title: header ? repo.title : copy.upNext, caption },
      children: head,
    })
  }
  const present = (nodes: Array<NestedNode | null>) => nodes.filter((n): n is NestedNode => n !== null)
  children.push(
    ...present([
      queueSection(`${id}.waiting`, copy.notReady, repo.waiting, phone, `open`),
      queueSection(`${id}.sent`, copy.sentBack, repo.sentBack, phone),
      queueSection(`${id}.landed`, copy.landed, repo.landed, phone, `closed`),
    ])
  )
  return vstack(id, children, `md`)
}

/** The quiet repositories (nothing testing, up next, not ready or sent
 *  back): ONE Section, a foldable Row each (`Nothing queued · n landed
 *  today`), its Landed rows under it. */
function quietSection(repos: CiQueueRepo[], phone: boolean): NestedNode | null {
  if (repos.length === 0) return null
  const copy = CI_PAGE_COPY.queue
  return {
    id: CI_PAGE_TEST_IDS.queueQuiet,
    component: `Section`,
    props: { title: copy.quietTitle, count: repos.length },
    children: repos.map((repo) => {
      const id = `${CI_PAGE_TEST_IDS.queueQuiet}.${repo.repositoryId}`
      return {
        id,
        component: `Row`,
        props: { title: repo.title, subtitle: repo.quietCaption, ...(repo.landed.length > 0 ? { open: false } : {}) },
        ...(repo.landed.length > 0 ? { children: repo.landed.map((row) => queueRow(row, `${id}.${row.id}`, phone)) } : {}),
      } satisfies NestedNode
    }),
  }
}

/** #EXP-2580 (ci-page.json FLAKY CHECKS): the flake registry under the
 *  queue, compact rows (check, repository, last seen, the count's Badge);
 *  none = no Section. */
function flakesSection(input: CiPageInput, repositoryId: string | null): NestedNode | null {
  const rows = ciFlakeRows(input, repositoryId)
  if (rows.length === 0) return null
  return {
    id: CI_PAGE_TEST_IDS.queueFlakes,
    component: `Section`,
    props: { title: CI_PAGE_COPY.flakes.title, count: rows.length },
    children: rows.map((row) => {
      const id = `${CI_PAGE_TEST_IDS.flakeRow}.${row.id}`
      return {
        id,
        component: `Row`,
        props: { title: row.title, ...(row.repo ? { subtitle: row.repo } : {}), meta: relative(row.lastSeenAt), density: `compact` },
        slots: { trailing: { id: `${id}.count`, component: `Badge`, props: { text: row.badge, variant: `outline` } } },
      } satisfies NestedNode
    }),
  }
}

function queuePanel(input: CiPageInput, phone: boolean, repositoryId: string | null): NestedNode {
  const repos = ciQueue(input).filter((repo) => repositoryId === null || repo.repositoryId === repositoryId)
  const flakes = flakesSection(input, repositoryId)
  const withFlakes = (panel: NestedNode): NestedNode => (flakes ? vstack(`${CI_PAGE_TEST_IDS.queue}.flaky`, [panel, flakes], `xl`) : panel)
  if (repos.length === 0) {
    return withFlakes({ id: CI_PAGE_TEST_IDS.queue, component: `EmptyState`, props: { icon: `pr-batch`, title: CI_PAGE_COPY.empty.train, size: `list` } })
  }
  if (repositoryId !== null) return withFlakes(vstack(CI_PAGE_TEST_IDS.queue, repos.map((repo) => queueRepo(repo, phone, false)), `xl`))
  const quiet = quietSection(
    repos.filter((repo) => repo.quiet),
    phone
  )
  return withFlakes(
    vstack(
      CI_PAGE_TEST_IDS.queue,
      [...repos.filter((repo) => !repo.quiet).map((repo) => queueRepo(repo, phone, true)), ...(quiet ? [quiet] : [])],
      `xl`
    )
  )
}

// ── Runners ───────────────────────────────────────────────────────────────

function runnersPanel(input: CiPageInput): NestedNode {
  const copy = CI_PAGE_COPY.runners
  const rows = ciRunnerRows(input)
  if (rows.length === 0) {
    return { id: CI_PAGE_TEST_IDS.runners, component: `EmptyState`, props: { icon: `server`, title: CI_PAGE_COPY.empty.runners, size: `list` } }
  }
  return {
    id: CI_PAGE_TEST_IDS.runners,
    component: `Section`,
    props: {},
    children: rows.map((row) => {
      const meta = row.busy
        ? row.busy
        : row.offlineSince
          ? { "@call": `fill`, args: { template: copy.offlineSince, params: { time: relative(row.offlineSince) } } }
          : null
      return {
        id: `${CI_PAGE_TEST_IDS.runnerRow}.${row.id}`,
        component: `Row`,
        props: { icon: `server`, title: row.title, subtitle: row.subtitle, ...(meta ? { meta } : {}), pressable: true },
        ...(row.queue
          ? { slots: { trailing: { id: `${CI_PAGE_TEST_IDS.runnerRow}.${row.id}.queue`, component: `Badge`, props: { text: row.queue, variant: `outline` } } } }
          : {}),
        on: { press: { event: { name: CI_PAGE_EVENTS.openRunner, context: { device: row.id } } } },
      } satisfies NestedNode
    }),
  }
}

// ── The page ──────────────────────────────────────────────────────────────

/** The CI page's body (ci-page.json LAYOUT): the CURRENT tab's panel. The
 *  tab switcher is the platform's own segmented control (#EXP-2169 "one
 *  look"; labels copy.tabs, phones copy.phoneTabs; counts from
 *  `ciTabCounts`), drawn by the host above this tree. */
export function ciPageTree(input: CiPageInput, state: CiPageState): NestedNode {
  switch (state.tab) {
    case `overview`:
      return overviewPanel(input, state)
    case `train`:
      return queuePanel(input, state.phone, null)
    default:
      return runnersPanel(input)
  }
}

/** The repo page's Runs tab's own switch (#EXP-2247): Overview · Merge
 *  queue. */
export type CiRepoTab = Exclude<CiTab, `runners`>

/** THE REPO PAGE'S RUNS TAB (#EXP-2247): a `Segmented` of Overview · Merge
 *  queue (copy.tabs, phones copy.phoneTabs; `ci-tab` carries the value),
 *  then that panel for ONE repository: its Needs you, Running now and
 *  finished runs (no filter bar), or its merge queue (no repository title). */
export function ciRepoRunsTree(input: CiPageInput, repositoryId: string, tab: CiRepoTab, phone: boolean): NestedNode {
  const copy = CI_PAGE_COPY
  const labels = phone ? copy.phoneTabs : copy.tabs
  const filter: CiRunFilter = { status: `all`, repositoryId, source: null }
  const panel =
    tab === `train`
      ? queuePanel(input, phone, repositoryId)
      : vstack(CI_PAGE_TEST_IDS.overview, [...nowSections(input, repositoryId, phone), runSections(`${CI_PAGE_TEST_IDS.runs}.history`, input, filter, `all`, phone, copy.empty.runs)], `lg`)
  return vstack(CI_PAGE_TEST_IDS.runs, [
    {
      id: CI_PAGE_TEST_IDS.tabs,
      component: `Segmented`,
      props: { value: tab, size: `sm`, items: ([`overview`, `train`] as const).map((value) => ({ label: labels[value], value })) },
      on: { change: { event: { name: CI_PAGE_EVENTS.tab } } },
    },
    panel,
  ])
}

// ── #EXP-2665 THE RUNS LIST ───────────────────────────────────────────────
// Danny 2026-12-09 ("just like in github"): the whole page is ONE Toolbar of
// pickers over ONE windowed `List` of run rows (running, queued, finished
// newest first; ci-page.json `ciRuns`). No tabs, no Needs you, no buttons.

export interface CiRunsState {
  filter: CiRunsFilter
  phone: boolean
  /** The repo page: its one repository (no repository picker). */
  repositoryId?: string | null
}

/** One run: the status glyph, the title, `repo · ref · trigger · workflow`
 *  and `duration · age` trailing; phones `repo · ref · age` with the
 *  duration as the Row's meta. */
function runsRow(row: CiRunsRow, phone: boolean): NestedNode {
  const id = `${CI_PAGE_TEST_IDS.runsRow}.${row.id}`
  const leading = glyph(`${id}.glyph`, row.glyph, row.tone)
  const age = relative(row.at)
  if (phone) {
    return {
      id,
      component: `Row`,
      props: {
        title: row.title,
        subtitle: { "@call": `fill`, args: { template: `{detail} · {age}`, params: { detail: row.phoneDetail, age } } },
        meta: row.meta,
        pressable: true,
      },
      slots: { leading },
      on: openRun(row.id),
    }
  }
  return {
    id,
    component: `Row`,
    props: { title: row.title, subtitle: row.detail, pressable: true },
    slots: {
      leading,
      trailing: {
        id: `${id}.meta`,
        component: `Text`,
        props: { text: { "@call": `fill`, args: { template: `{meta} · {age}`, params: { meta: row.meta, age } } }, variant: `muted` },
      },
    },
    on: openRun(row.id),
  }
}

/** The pickers: Status, Repository (not on the repo page), Branch, Event. */
function runsFilters(input: CiPageInput, state: CiRunsState): NestedNode {
  const copy = CI_PAGE_COPY.runs
  const picker = (id: string, label: string, value: string, options: Array<{ label: string; value: string }>, event: string): NestedNode => ({
    id,
    component: `Select`,
    props: { name: id, label, triggerVariant: `button`, value, options },
    on: { change: { event: { name: event } } },
  })
  const fixed = state.repositoryId ?? null
  const children: NestedNode[] = [
    picker(CI_PAGE_TEST_IDS.statusFilter, copy.filterLabels.status, state.filter.status, CI_RUNS_STATUSES.map((value) => ({ label: copy.statuses[value], value })), CI_PAGE_EVENTS.status),
  ]
  if (!fixed) children.push(picker(CI_PAGE_TEST_IDS.repoFilter, copy.filterLabels.repository, state.filter.repositoryId ?? `all`, ciRunsRepoOptions(input), CI_PAGE_EVENTS.repository))
  children.push(
    picker(CI_PAGE_TEST_IDS.branchFilter, copy.filterLabels.branch, state.filter.branch ?? `all`, ciRunsBranchOptions(input, fixed ?? state.filter.repositoryId), CI_PAGE_EVENTS.branch),
    picker(
      CI_PAGE_TEST_IDS.eventFilter,
      copy.filterLabels.event,
      state.filter.event,
      CI_KIND_FILTERS.map((value) => ({ label: copy.events[value], value })),
      CI_PAGE_EVENTS.event
    )
  )
  return { id: CI_PAGE_TEST_IDS.runsFilters, component: `Toolbar`, children }
}

/** THE CI page (and the repo page's CI tab): the pickers over the runs. */
export function ciRunsTree(input: CiPageInput, state: CiRunsState): NestedNode {
  const fixed = state.repositoryId ?? null
  const filter = fixed ? { ...state.filter, repositoryId: fixed } : state.filter
  const rows = ciRuns(input, filter)
  const narrowed = state.filter.status !== `all` || state.filter.branch !== null || state.filter.event !== `all` || (!fixed && state.filter.repositoryId !== null)
  const list: NestedNode =
    rows.length === 0
      ? { id: CI_PAGE_TEST_IDS.runsList, component: `EmptyState`, props: { icon: `nav-ci`, title: narrowed ? CI_PAGE_COPY.runs.filtered : CI_PAGE_COPY.runs.empty, size: `list` } }
      : { id: CI_PAGE_TEST_IDS.runsList, component: `List`, props: { divided: true }, children: rows.map((row) => runsRow(row, state.phone)) }
  return vstack(CI_PAGE_TEST_IDS.page, [runsFilters(input, state), list], `md`)
}
