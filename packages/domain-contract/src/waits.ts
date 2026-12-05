// #EXP-2443: THE "Waiting on" view ×4 (what a session waits on: the Dock's
// `watches` strip and its sheet). TS reference; desktop `domain::waits`, iOS
// ExpCore `Waits.swift`, Android `domain/Waits.kt` replay `fixtures/waits.json`
// (its `$comment` is the spec). Every row is resolved LIVE from the rows the
// host already syncs (the watch's stored `label` is only the fallback), so a
// session that got its name or issue after the watch was set reads right.

import fixture from "../fixtures-runtime/waits.json" with { type: "json" }

export const WAITS = {
  copy: fixture.copy,
  icons: fixture.icons,
  rules: fixture.rules,
  events: fixture.events,
}

export type WatchKind = `session` | `pr_checks` | `pr_closed` | `issue_status` | `at`
export type WaitSessionState = `needs_input` | `working` | `idle` | `ended`
export type WaitSectionKind = `sessions` | `pullRequests` | `issues` | `times`

export interface WaitsInput {
  /** `sessions.watching`, oldest first. */
  watches: readonly {
    id: string
    kind: WatchKind
    subjectId: string | null
    label: string
    status?: string | null
    at?: string | null
    createdAt?: string | null
  }[]
  /** The watched sessions the host can see: `title` = THE display title (session-title.json), `identifier` = its first linked issue's. */
  sessions: readonly { id: string; title: string; identifier: string | null; state: WaitSessionState; since: string | null }[]
  pullRequests: readonly {
    id: string
    number: number
    title: string
    state: `open` | `draft` | `merged` | `closed`
    checks: `pending` | `running` | `success` | `failure` | null
  }[]
  /** `category` = the status anchor (backlog, todo, in_progress, in_review, done, cancelled, duplicate); `status` = its display name. */
  issues: readonly { id: string; identifier: string; title: string; status: string; category: string }[]
  /** The sheet's search field (folded only). */
  query?: string
  /** Sections whose `Show N more` was pressed. */
  expanded?: readonly WaitSectionKind[]
  /** Epoch ms. */
  now: number
}

export interface WaitMenuItem {
  value: `open` | `stop`
  label: string
}

export interface WaitRow {
  /** The watch id (`sessions.unwatch`). */
  id: string
  kind: WatchKind
  icon: string
  identifier: string | null
  /** null for a time: the host prints `at` in local time. */
  title: string | null
  at: string | null
  subtitle: string
  /** How long ago the wait was set (`12m`). */
  meta: string | null
  target: { kind: `session` | `pr` | `issue`; id: string } | null
  menu: WaitMenuItem[]
}

export interface WaitBulk {
  label: string
  ids: string[]
}

export interface WaitSection {
  kind: WaitSectionKind
  title: string
  count: number
  open: boolean
  rows: WaitRow[]
  /** Rows behind `Show N more`. */
  more: number
  moreLabel: string | null
  /** Folded only: the Sessions band's action. */
  bulk: WaitBulk | null
}

export interface WaitsView {
  strip: { caption: string; title: string; meta: string | null }
  /** Every watch (the search placeholder, the sheet header's meta). */
  total: number
  folded: boolean
  sections: WaitSection[]
  /** Not folded: the sheet footer's ghost button. */
  bulk: WaitBulk | null
}

const MIN = 60_000
const HOUR = 60 * MIN

const ms = (iso: string | null | undefined): number | null => {
  if (!iso) return null
  const value = Date.parse(iso)
  return Number.isNaN(value) ? null : value
}

const fill = (template: string, values: Record<string, string | number>): string =>
  template.replace(/\{(\w+)\}/g, (_, key: string) => String(values[key] ?? ``))

/** `4 min`, `2 h`, `3 d` (at least 1 min). */
export function waitDuration(delta: number): string {
  const d = Math.max(0, delta)
  if (d < HOUR) return fill(WAITS.copy.minutes, { n: Math.max(1, Math.floor(d / MIN)) })
  if (d < 48 * HOUR) return fill(WAITS.copy.hours, { n: Math.floor(d / HOUR) })
  return fill(WAITS.copy.days, { n: Math.floor(d / (24 * HOUR)) })
}

/** `now`, `12m`, `2h`, `3d`. */
export function waitAge(delta: number): string {
  const d = Math.max(0, delta)
  if (d < MIN) return WAITS.copy.ageNow
  if (d < HOUR) return `${Math.floor(d / MIN)}m`
  if (d < 48 * HOUR) return `${Math.floor(d / HOUR)}h`
  return `${Math.floor(d / (24 * HOUR))}d`
}

const plural = (n: number, forms: { one: string; other: string }) => fill(n === 1 ? forms.one : forms.other, { n })

const SECTION_OF: Record<WatchKind, WaitSectionKind> = {
  session: `sessions`,
  pr_checks: `pullRequests`,
  pr_closed: `pullRequests`,
  issue_status: `issues`,
  at: `times`,
}
const SECTIONS: WaitSectionKind[] = [`sessions`, `pullRequests`, `issues`, `times`]
const STATE_RANK: Record<WaitSessionState | `unknown`, number> = { needs_input: 0, working: 1, idle: 2, ended: 3, unknown: 4 }

interface Built {
  row: WaitRow
  section: WaitSectionKind
  rank: number
  order: number
  state: WaitSessionState | null
  since: number | null
  search: string
}

/** A title derived from the linked issue (`#EXP-12 Title`) reads without the identifier the row already leads with. */
function bareTitle(title: string, identifier: string | null): string {
  if (!identifier) return title
  const prefix = `#${identifier} `
  return title.startsWith(prefix) ? title.slice(prefix.length) : title
}

function capitalize(text: string): string {
  return text.length === 0 ? text : text[0]!.toUpperCase() + text.slice(1).replace(/_/g, ` `)
}

function menu(target: WaitRow[`target`]): WaitMenuItem[] {
  const stop: WaitMenuItem = { value: `stop`, label: WAITS.copy.stop }
  return target ? [{ value: `open`, label: WAITS.copy.open[target.kind] }, stop] : [stop]
}

function build(watch: WaitsInput[`watches`][number], input: WaitsInput): Built {
  const { copy, icons } = WAITS
  const created = ms(watch.createdAt)
  const meta = created === null ? null : waitAge(input.now - created)
  const section = SECTION_OF[watch.kind]
  const base = { id: watch.id, kind: watch.kind, at: null as string | null, meta }
  const done = (row: Omit<WaitRow, `id` | `kind` | `meta` | `menu` | `at`> & { at?: string | null }, rank: number, order: number, state: WaitSessionState | null = null, since: number | null = null): Built => {
    const full: WaitRow = { ...base, ...row, at: row.at ?? null, menu: menu(row.target) }
    return { row: full, section, rank, order, state, since, search: `${full.identifier ?? ``} ${full.title ?? ``} ${watch.label}`.toLowerCase() }
  }
  if (watch.kind === `session`) {
    const session = input.sessions.find((s) => s.id === watch.subjectId)
    if (!session) {
      return done({ icon: icons.unknownSession, identifier: null, title: watch.label, subtitle: copy.session, target: null }, STATE_RANK.unknown, created ?? 0)
    }
    const since = ms(session.since)
    const forHow = since === null ? `` : ` · ${waitDuration(input.now - since)}`
    const subtitle =
      session.state === `needs_input` ? copy.needsInput : session.state === `working` ? `${copy.working}${forHow}` : session.state === `idle` ? `${copy.idle}${forHow}` : copy.ended
    return done(
      {
        icon: icons.session[session.state],
        identifier: session.identifier,
        title: bareTitle(session.title, session.identifier),
        subtitle,
        target: { kind: `session`, id: session.id },
      },
      STATE_RANK[session.state],
      created ?? 0,
      session.state,
      since
    )
  }
  if (watch.kind === `pr_checks` || watch.kind === `pr_closed`) {
    const pr = input.pullRequests.find((p) => p.id === watch.subjectId)
    if (!pr) return done({ icon: icons.pullRequest, identifier: null, title: watch.label, subtitle: copy.pullRequest, target: null }, 0, created ?? 0)
    const target = { kind: `pr` as const, id: pr.id }
    const identifier = `#${pr.number}`
    if (pr.state === `merged` || pr.state === `closed`) {
      return done({ icon: icons.pr[pr.state], identifier, title: pr.title, subtitle: copy.pr[pr.state], target }, 0, created ?? 0)
    }
    if (watch.kind === `pr_checks`) {
      const checks = pr.checks ?? `pending`
      return done({ icon: icons.checks[checks], identifier, title: pr.title, subtitle: `${copy.checks[checks]} · ${copy.wakesOnChecks}`, target }, 0, created ?? 0)
    }
    return done({ icon: icons.pr[pr.state], identifier, title: pr.title, subtitle: `${copy.pr[pr.state]} · ${copy.wakesOnClose}`, target }, 0, created ?? 0)
  }
  if (watch.kind === `issue_status`) {
    const issue = input.issues.find((i) => i.id === watch.subjectId)
    const wakes = watch.status ? fill(copy.wakesOnStatus, { status: capitalize(watch.status) }) : copy.wakesOnAnyMove
    if (!issue) return done({ icon: icons.issue, identifier: null, title: watch.label, subtitle: wakes, target: null }, 0, created ?? 0)
    return done(
      {
        icon: `status-${issue.category.replace(/_/g, `-`)}`,
        identifier: issue.identifier,
        title: issue.title,
        subtitle: `${issue.status} · ${wakes}`,
        target: { kind: `issue`, id: issue.id },
      },
      0,
      created ?? 0
    )
  }
  const at = ms(watch.at)
  const subtitle = at === null || at <= input.now ? copy.due : fill(copy.wakesIn, { duration: waitDuration(at - input.now) })
  return done({ icon: icons.time, identifier: null, title: null, at: watch.at ?? null, subtitle, target: null }, 0, at ?? 0)
}

/** The strip's name for a row: its identifier, else its title, else its subtitle (a time). */
const rowName = (row: WaitRow) => row.identifier ?? row.title ?? row.subtitle

/** The strip's last resort: the row's whole line (`#4005 Room entities`), else its subtitle (a time). */
const rowLine = (row: WaitRow) => [row.identifier, row.title].filter(Boolean).join(` `) || row.subtitle

/** THE view, or null when the session waits on nothing (no strip, the sheet closes). */
export function waitsView(input: WaitsInput): WaitsView | null {
  if (input.watches.length === 0) return null
  const { copy, rules } = WAITS
  const built = input.watches.map((watch) => build(watch, input))
  const byKind = new Map<WaitSectionKind, Built[]>()
  for (const entry of built) byKind.set(entry.section, [...(byKind.get(entry.section) ?? []), entry])
  for (const list of byKind.values()) list.sort((a, b) => a.rank - b.rank || a.order - b.order || (a.row.id < b.row.id ? -1 : a.row.id > b.row.id ? 1 : 0))

  // The strip (always over every watch, whatever the search).
  const count = (kind: WaitSectionKind) => byKind.get(kind)?.length ?? 0
  const caption = SECTIONS.filter((kind) => count(kind) > 0)
    .map((kind) => plural(count(kind), copy.counts[kind]))
    .join(` · `)
  const sessions = byKind.get(`sessions`) ?? []
  const needs = sessions.filter((entry) => entry.state === `needs_input`)
  const soon = (byKind.get(`times`) ?? []).find((entry) => {
    const at = ms(entry.row.at)
    return at !== null && at > input.now && at - input.now <= rules.soonMinutes * MIN
  })
  const working = sessions.find((entry) => entry.state === `working`)
  const first = SECTIONS.flatMap((kind) => byKind.get(kind) ?? [])[0]!
  const title =
    needs.length === 1
      ? fill(copy.strip.needsOne, { name: rowName(needs[0]!.row) })
      : needs.length > 1
        ? fill(copy.strip.needsMany, { n: needs.length, name: rowName(needs[0]!.row) })
        : soon
          ? soon.row.subtitle
          : working
            ? fill(copy.strip.working, { name: rowName(working.row) })
            : rowLine(first.row)
  const strip = { caption, title, meta: built.length > 1 ? String(built.length) : null }

  // Idle ≥ rules.idleMinutes: the bulk stop.
  const idle = sessions.filter((entry) => entry.state === `idle` && entry.since !== null && input.now - entry.since >= rules.idleMinutes * MIN).map((entry) => entry.row.id)
  const folded = built.length > rules.foldAbove
  const query = folded ? (input.query ?? ``).trim().toLowerCase() : ``
  const expanded = new Set(input.expanded ?? [])
  const sections: WaitSection[] = []
  for (const kind of SECTIONS) {
    const all = (byKind.get(kind) ?? []).filter((entry) => query === `` || entry.search.includes(query))
    if (all.length === 0) continue
    const limit = folded && query === `` && !expanded.has(kind) ? rules.foldRows : all.length
    const more = all.length - Math.min(limit, all.length)
    sections.push({
      kind,
      title: copy.sections[kind],
      count: all.length,
      open: !folded || query !== `` || sections.length === 0 || expanded.has(kind),
      rows: all.slice(0, limit).map((entry) => entry.row),
      more,
      moreLabel: more > 0 ? fill(copy.showMore, { n: more }) : null,
      bulk: folded && kind === `sessions` && idle.length > 0 ? { label: fill(copy.bulkFolded, { n: idle.length }), ids: idle } : null,
    })
  }
  return { strip, total: built.length, folded, sections, bulk: !folded && idle.length > 0 ? { label: fill(copy.bulk, { n: idle.length }), ids: idle } : null }
}

/** A genUI nested node (packages/exponential-ui: {id, component, props, style, children, slots, on}). */
export interface WaitsNode {
  id: string
  component: string
  props?: Record<string, unknown>
  style?: Record<string, unknown>
  children?: WaitsNode[]
  slots?: Record<string, WaitsNode>
  on?: Record<string, { event: { name: string; context?: Record<string, unknown> } }>
}

export interface WaitsSurfaceOptions {
  /** The floating Assistant widget: compact rows, no meta. */
  compact: boolean
  /** A time row's title by watch id: `at` in the viewer's local time (`16:30`, `Dec 5, 09:00`). */
  times: Record<string, string>
  /** The search field's text (folded only). */
  query: string
}

const nodeId = (prefix: string, id: string) => `${prefix}_${id.replace(/[^A-Za-z0-9]/g, `_`)}`
const event = (name: string, context?: Record<string, unknown>) => ({ event: context ? { name, context } : { name } })

/** THE sheet as ONE genUI surface every platform paints with its own renderer (body + the pinned footer). Events: `events.*`. */
export function waitsSurface(view: WaitsView, options: WaitsSurfaceOptions): { body: WaitsNode; footer: WaitsNode | null } {
  const { copy, icons, events } = WAITS
  const row = (r: WaitRow): WaitsNode => {
    const items = r.menu.map((item) => ({ label: item.label, value: item.value, icon: item.value === `open` ? icons.open : icons.stop }))
    const props: Record<string, unknown> = {
      title: r.title ?? options.times[r.id] ?? r.subtitle,
      subtitle: r.subtitle,
      icon: r.icon,
      chevron: `none`,
      pressable: r.target !== null,
    }
    if (r.identifier) props.identifier = r.identifier
    if (options.compact) props.density = `compact`
    else if (r.meta) props.meta = r.meta
    return {
      id: nodeId(`wait`, r.id),
      component: `Row`,
      props,
      ...(r.target ? { on: { press: event(events.open, { id: r.id }) } } : {}),
      slots: {
        trailing: {
          id: nodeId(`wait_menu`, r.id),
          component: `Menu`,
          props: { label: copy.more, items },
          on: { select: event(events.menu, { id: r.id }) },
          children: [{ id: nodeId(`wait_more`, r.id), component: `Button`, props: { icon: icons.menu, variant: `ghost`, size: `icon-xs`, label: copy.more } }],
        },
      },
    }
  }
  const children: WaitsNode[] = []
  if (view.folded) {
    children.push({
      id: `waits_search`,
      component: `Input`,
      props: { label: copy.searchLabel, name: `waits_search`, type: `search`, variant: `box`, size: `sm`, placeholder: fill(copy.search, { n: view.total }), value: options.query },
      on: { change: event(events.search) },
    })
  }
  for (const section of view.sections) {
    const rows = section.rows.map(row)
    if (section.moreLabel) {
      rows.push({
        id: nodeId(`waits_show_more`, section.kind),
        component: `Row`,
        props: { title: section.moreLabel, chevron: `none`, pressable: true, density: `compact` },
        on: { press: event(events.more, { kind: section.kind }) },
      })
    }
    const props: Record<string, unknown> = { title: section.title, count: section.count }
    if (view.folded) Object.assign(props, { collapsible: true, open: section.open })
    if (section.bulk) props.actionLabel = section.bulk.label
    children.push({
      id: nodeId(`waits_section`, section.kind),
      component: `Section`,
      props,
      ...(section.bulk || view.folded
        ? {
            on: {
              ...(section.bulk ? { action: event(events.bulk) } : {}),
              ...(view.folded ? { change: event(events.toggle, { kind: section.kind }) } : {}),
            },
          }
        : {}),
      children: rows,
    })
  }
  if (view.sections.length === 0) {
    children.push({ id: `waits_empty`, component: `EmptyState`, props: { icon: icons.noMatch, title: copy.noMatch, size: `list` } })
  }
  const body: WaitsNode = {
    id: `waits`,
    component: `Stack`,
    props: { direction: `vertical`, gap: options.compact ? `xs` : `sm` },
    children,
  }
  const footer: WaitsNode | null = view.bulk
    ? {
        id: `waits_footer`,
        component: `Stack`,
        props: { direction: `horizontal`, justify: `end` },
        children: [{ id: `waits_bulk`, component: `Button`, props: { label: view.bulk.label, icon: icons.stop, variant: `ghost`, size: `sm` }, on: { press: event(events.bulk) } }],
      }
    : null
  return { body, footer }
}
