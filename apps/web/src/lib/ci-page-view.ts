import type { NestedNode } from "@exponential_app/eui"
import {
  CI_KIND_FILTERS,
  CI_PAGE_COPY,
  CI_PAGE_TEST_IDS,
  ciRuns,
  ciRunsBranchOptions,
  ciRunsRepoOptions,
  CI_RUNS_STATUSES,
  type CiRunsFilter,
  type CiRunsRow,
  type CiPageInput,
} from "@exp/domain-contract/ci-page"

// #EXP-2172 (fixtures/ci-page.json, pinned by fixtures/ci-page-view.json):
// THE CI page as ONE genUI tree, painted by `<ExponentialSurface>` here and
// by the desktop, iOS and Android renderers from the same builder (each
// mirrors this file node for node). Every rule comes from
// `@exp/domain-contract/ci-page`; this file only lays the page out. The
// platform adds its own page chrome (title, back).

/** Events the page's tree fires: the pickers carry the control's own
 *  `value` (`all` = none), a row its `run`. */
export const CI_PAGE_EVENTS = {
  status: `ci-filter-status`,
  repository: `ci-filter-repo`,
  /** #EXP-2665: the runs list's Branch and Event pickers. */
  branch: `ci-filter-branch`,
  event: `ci-filter-event`,
  openRun: `ci-open-run`,
} as const

const vstack = (id: string, children: NestedNode[], gap = `md`): NestedNode => ({
  id,
  component: `Stack`,
  props: { direction: `vertical`, gap, align: `stretch` },
  children,
})
const relative = (value: string) => ({ "@call": `formatRelativeTime`, args: { value } })
const openRun = (run: string) => ({ press: { event: { name: CI_PAGE_EVENTS.openRun, context: { run } } } })
const glyph = (id: string, name: string, tone: string): NestedNode => ({ id, component: `Icon`, props: { name, tone, size: `sm` } })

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
