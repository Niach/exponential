// #EDE-273: System Settings on eDE (Mint's cinnamon-settings), the TypeScript
// reference of fixtures/system-settings.json (its $comment is the spec); the
// uicore-model crate replays the same cases (settings.rs).

import fixture from "../fixtures/system-settings.json" with { type: "json" }

export type SettingsKind = `module` | `later` | `launch` | `holder`

export interface SettingsModule {
  id: string
  name: string
  category: string
  icon: string
  keywords: string
  kind: SettingsKind
  command?: string
  opens?: string
  /** #AOS-4: not there at all (no tile, no page) until the host lists it. */
  whenInstalled?: boolean
  /** #EDE-274: the module's stack switcher (its pages, in order). */
  tabs?: { value: string; label: string }[]
}

export interface SettingsTile {
  id: string
  name: string
  icon: string
  kind: SettingsKind
  later: boolean
  installed: boolean
  /** #EDE-301: the keyword the query found when the name does not hold it (`` otherwise). */
  match: string
}

export interface SettingsCategory {
  id: string
  title: string
  modules: SettingsTile[]
}

export interface SettingsState {
  module: string
  query: string
  tab: string
  /** #EDE-301: the jump list's category (`` = every category). */
  category: string
}

export type SettingsEvent = { kind: `open`; id: string } | { kind: `back` } | { kind: `query`; text: string } | { kind: `submit` } | { kind: `link`; target: string } | { kind: `tab`; value: string } | { kind: `category`; id: string } | { kind: string }

export interface SettingsNavigation {
  state: SettingsState
  launch: string | null
  title: string
}

export const SETTINGS_TITLE: string = fixture.title
export const SETTINGS_CATEGORIES = fixture.categories as { id: string; title: string }[]
export const SETTINGS_MODULES = fixture.modules as SettingsModule[]
export const SETTINGS_ALIASES = fixture.aliases as Record<string, string>

const here = (m: SettingsModule, installed: string[]): boolean => !m.whenInstalled || installed.includes(m.id)

const matches = (m: SettingsModule, q: string): boolean => m.name.toLowerCase().includes(q) || m.keywords.toLowerCase().includes(q)

/** #EDE-301: the keyword `q` found, when the name does not hold it. */
const matchOf = (m: SettingsModule, q: string): string =>
  q === `` || m.name.toLowerCase().includes(q) ? `` : (m.keywords.split(`,`).map((k) => k.trim()).find((k) => k.toLowerCase().includes(q)) ?? ``)

/** The grid's categories and tiles for `query` (`installed` = the launch modules whose tool the host finds). */
export function settingsGrid(query: string, installed: string[]): SettingsCategory[] {
  const q = query.trim().toLowerCase()
  return SETTINGS_CATEGORIES.map((c) => ({
    id: c.id,
    title: c.title,
    modules: SETTINGS_MODULES.filter((m) => m.category === c.id && here(m, installed) && (q === `` || matches(m, q))).map((m) => ({ id: m.id, name: m.name, icon: m.icon, kind: m.kind, later: m.kind === `later`, installed: m.kind === `launch` || m.kind === `holder` ? installed.includes(m.id) : true, match: matchOf(m, q) })),
  })).filter((c) => c.modules.length > 0)
}

const titleOf = (module: string): string => SETTINGS_MODULES.find((m) => m.id === module)?.name ?? SETTINGS_TITLE

function resolve(id: string): SettingsModule | undefined {
  const m = SETTINGS_MODULES.find((x) => x.id === id)
  return m?.opens ? SETTINGS_MODULES.find((x) => x.id === m.opens) : m
}

const result = (state: SettingsState, launch: string | null = null): SettingsNavigation => ({ state, launch, title: titleOf(state.module) })

function open(state: SettingsState, id: string, installed: string[]): SettingsNavigation {
  const m = resolve(id)
  if (!m || !here(m, installed)) return result(state)
  if (m.kind === `launch` && installed.includes(m.id)) return result(state, m.command ?? null)
  return result({ module: m.id, query: state.query, tab: firstTab(m), category: state.category })
}

const firstTab = (m: SettingsModule): string => m.tabs?.[0]?.value ?? ``

/** One navigation step of the window. */
export function settingsNavigate(state: SettingsState, event: SettingsEvent, installed: string[]): SettingsNavigation {
  const s = { ...state }
  switch (event.kind) {
    case `open`:
      return open(s, (event as { id: string }).id, installed)
    case `back`:
      return result({ ...s, module: ``, tab: `` })
    case `query`:
      if (s.module) return result(s)
      const text = (event as { text: string }).text
      return result({ ...s, query: text, category: text.trim() ? `` : s.category })
    case `submit`: {
      if (s.module || !s.query.trim()) return result(s)
      // Enter opens the best match (a name starting with the query, then a
      // name holding it, then a keyword hit); ties keep the grid's order.
      const q = s.query.trim().toLowerCase()
      const rank = (t: SettingsTile): number => (t.name.toLowerCase().startsWith(q) ? 0 : t.name.toLowerCase().includes(q) ? 1 : 2)
      const tiles = settingsGrid(s.query, installed).flatMap((c) => c.modules)
      const best = tiles.reduce<SettingsTile | undefined>((b, t) => (b === undefined || rank(t) < rank(b) ? t : b), undefined)
      return best ? open(s, best.id, installed) : result(s)
    }
    case `link`: {
      let t = (event as { target: string }).target
      if (t.startsWith(`~/settings`)) t = t.slice(`~/settings`.length)
      t = t.replace(/^\/+|\/+$/g, ``)
      const grid = { module: ``, query: ``, tab: ``, category: `` }
      const stack = resolve(t) ? undefined : SETTINGS_MODULES.find((m) => m.tabs?.some((page) => page.value === t))
      if (stack) return result({ ...grid, module: stack.id, tab: t })
      t = SETTINGS_ALIASES[t] ?? t
      const m = t ? resolve(t) : undefined
      if (!m || !here(m, installed)) return result(grid)
      if (m.kind === `launch` && installed.includes(m.id)) return result(grid, m.command ?? null)
      return result({ module: m.id, query: ``, tab: firstTab(m), category: `` })
    }
    case `tab`: {
      const value = (event as { value: string }).value
      const m = SETTINGS_MODULES.find((x) => x.id === s.module)
      return result(m?.tabs?.some((t) => t.value === value) ? { ...s, tab: value } : s)
    }
    case `category`: {
      const id = (event as { id: string }).id
      return result(!s.module && (id === `` || SETTINGS_CATEGORIES.some((c) => c.id === id)) ? { ...s, category: id } : s)
    }
    default:
      return result(s)
  }
}
