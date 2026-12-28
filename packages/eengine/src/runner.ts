// E6 (#VAPP-266 … #VAPP-269): the runner, the prebuilt shell an exported app
// runs in on macOS, Windows, Linux, Android, iOS and the web. It has no chrome
// of its own: its navigation, a package that cannot load and the failed-action toast are genUI surfaces made of existing
// components, built here once (the Rust twin `eengine::runner` replays the
// same cases; Swift and Kotlin reach it over `eengine-ffi`). Locked by
// `fixtures/runner.json`.

import { navScreens, packageScreens } from "@exponential_app/eui/host"

import fixture from "../fixtures/runner.json" with { type: "json" }
import type { NetworkPolicy } from "./providers"

export const RUNNER_COPY = fixture.copy
export const RUNNER_BUNDLE = fixture.bundle
export const RUNNER_SHELL = fixture.shell

/** One component of a genUI surface. */
export type SurfaceComponent = Record<string, unknown> & { id: string; component: string }

export type FormFactor = `wide` | `compact`
export type RunnerFailure = `missing` | `config` | `signature` | `invalid` | `busy`

// ---------------------------------------------------------------- config

/** A bundle's `runner.json`, validated. */
export interface RunnerConfig {
  id: string
  name: string
  version: string
  network: NetworkPolicy
}

export interface RunnerConfigIssue {
  key: string
  code: string
}

const CONFIG_KEYS = Object.keys(fixture.config.keys)

/** `runner.json` → the config (absent optional keys = their default) and its issues, in key order then the extra keys sorted. */
export function runnerConfig(input: unknown): { config: RunnerConfig | null; issues: RunnerConfigIssue[] } {
  if (!input || typeof input !== `object` || Array.isArray(input)) return { config: null, issues: [{ key: ``, code: `notAnObject` }] }
  const raw = input as Record<string, unknown>
  const issues: RunnerConfigIssue[] = []
  const out: Record<string, unknown> = {}
  for (const key of CONFIG_KEYS) {
    const def = (fixture.config.keys as Record<string, { required?: boolean; pattern?: string; maxLength?: number; values?: string[]; default?: string }>)[key]!
    const value = raw[key]
    if (value === undefined) {
      if (def.required) issues.push({ key, code: `missing` })
      else out[key] = def.default
      continue
    }
    const ok =
      typeof value === `string` &&
      (!def.pattern || new RegExp(def.pattern).test(value)) &&
      (!def.maxLength || ([...value].length <= def.maxLength && value.trim().length > 0)) &&
      (!def.values || def.values.includes(value))
    if (ok) out[key] = value
    else issues.push({ key, code: `invalid` })
  }
  const extra = Object.keys(raw)
    .filter((k) => !CONFIG_KEYS.includes(k))
    .sort()
  for (const key of extra) issues.push({ key, code: fixture.config.forbidden.includes(key) ? `forbidden` : `unknown` })
  return { config: issues.length ? null : (out as unknown as RunnerConfig), issues }
}

// ---------------------------------------------------------------- the shell

type Pkg = Record<string, unknown> & { name?: unknown; templates?: unknown; screens?: unknown }
type Template = Record<string, unknown> & { components?: unknown; data?: unknown }

const navigate = (screen: unknown) => ({ event: { name: `runner.navigate`, context: { screen } } })

/** The shell around one screen's template: its components (the template's root becomes `runner_page`) and its extra data. */
function shellComponents(pkg: Pkg, screen: string, components: SurfaceComponent[], formFactor: FormFactor): { components: SurfaceComponent[]; data: Record<string, unknown> | null } {
  const nav = navScreens(pkg)
  const page = components.map((c) => (c.id === `root` ? { ...c, id: `runner_page` } : c))
  if (nav.length < 2)
    return { components: [{ id: `root`, component: `Box`, style: { display: `flex`, flexDirection: `column`, height: `100%`, overflowY: `auto` }, children: [`runner_page`] }, ...page], data: null }
  const S = fixture.shell
  if (formFactor === `wide`) {
    const shell: SurfaceComponent[] = [
      { id: `root`, component: `Stack`, direction: `horizontal`, gap: `none`, align: `stretch`, style: { height: `100%` }, children: [`runner_sidebar`] },
      { id: `runner_sidebar`, component: `Sidebar`, width: S.sidebarWidth, collapseBelow: `never`, children: [`runner_scroll`], slots: { sidebar: `runner_nav` } },
      { id: `runner_scroll`, component: `Box`, style: { display: `flex`, flexDirection: `column`, flexGrow: 1, minHeight: 0, overflowY: `auto` }, children: [`runner_page`] },
      { id: `runner_nav`, component: `Stack`, gap: `sm`, style: { padding: `$spacing.sm` }, children: [`runner_title`, `runner_screens`] },
      { id: `runner_title`, component: `Heading`, text: typeof pkg.name === `string` ? pkg.name : ``, level: S.titleLevel },
      { id: `runner_screens`, component: `List`, children: nav.map((_, i) => `runner_screen_${i}`) },
      ...nav.map((s, i) => ({
        id: `runner_screen_${i}`,
        component: `Row`,
        title: s.title ?? s.template,
        ...(s.icon ? { icon: s.icon } : {}),
        selected: s.template === screen,
        density: `compact`,
        pressable: true,
        on: { press: navigate(s.template) },
      })),
    ]
    return { components: [...shell, ...page], data: null }
  }
  const shell: SurfaceComponent[] = [
    { id: `root`, component: `Stack`, gap: `none`, style: { height: `100%` }, children: [`runner_main`, `runner_separator`, `runner_bar`] },
    { id: `runner_main`, component: `Box`, style: { display: `flex`, flexDirection: `column`, flexGrow: 1, minHeight: 0, overflowY: `auto` }, children: [`runner_page`] },
    { id: `runner_separator`, component: `Separator` },
    { id: `runner_bar`, component: `Stack`, direction: `horizontal`, gap: `sm`, align: `center`, justify: `end`, style: { padding: `$spacing.sm` }, children: [`runner_tabs_box`] },
    { id: `runner_tabs_box`, component: `Box`, style: { display: `flex`, flexDirection: `column`, flexGrow: 1, minWidth: 0 }, children: [`runner_tabs`] },
    {
      id: `runner_tabs`,
      component: `Tabs`,
      tabs: nav.map((s) => ({ label: s.title ?? s.template, value: s.template, ...(s.icon ? { icon: s.icon } : {}) })),
      value: { "@path": `/runner/screen` },
      fill: true,
      on: { change: navigate({ "@path": `/runner/screen` }) },
    },
  ]
  return { components: [...shell, ...page], data: { runner: { screen } } }
}

/**
 * The package the runner's painter installs: every screen's template wrapped
 * in the shell for `formFactor`. A package without screens gets one, its first
 * template. The Engine keeps the ORIGINAL package; only the painter
 * sees this one.
 */
export function runnerPackage(pkg: Pkg, formFactor: FormFactor): Pkg {
  const templates = pkg.templates && typeof pkg.templates === `object` ? (pkg.templates as Record<string, Template>) : {}
  let out: Pkg = pkg
  if (packageScreens(pkg).length === 0) {
    const first = Object.keys(templates)[0]
    if (!first) return pkg
    out = { ...pkg, screens: [{ template: first, title: typeof pkg.name === `string` ? pkg.name : first }] }
  }
  const wrapped: Record<string, Template> = { ...templates }
  for (const s of packageScreens(out)) {
    const t = templates[s.template]
    if (!t || !Array.isArray(t.components)) continue
    const { components, data } = shellComponents(out, s.template, t.components as SurfaceComponent[], formFactor)
    if (components === t.components) continue
    const base = t.data && typeof t.data === `object` && !Array.isArray(t.data) ? (t.data as Record<string, unknown>) : {}
    wrapped[s.template] = { ...t, components, ...(data ? { data: { ...base, ...data } } : {}) }
  }
  return { ...out, templates: wrapped }
}

// ---------------------------------------------------------------- surfaces

/** What the runner paints instead of the app when its bundle cannot load. */
export function runnerFailure(kind: RunnerFailure): SurfaceComponent[] {
  return [{ id: `root`, component: `EmptyState`, icon: fixture.shell.failureIcon, title: fixture.copy.failed.title, description: fixture.copy.failed[kind] }]
}

/** The failed-action toast (a refused call, a refused link): surface `toast`; a reason reads as `copy.refusals`: the whole reason's words, else its code's (before the `:`). */
export function runnerToast(message: string): SurfaceComponent[] {
  const refusals = fixture.copy.refusals as Record<string, string>
  const words = (key: string): string | undefined => (Object.hasOwn(refusals, key) ? refusals[key] : undefined)
  return [{ id: `root`, component: `Toast`, title: words(message) ?? words(message.split(`: `, 1)[0]!) ?? message, type: `error` }]
}
