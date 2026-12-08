import { useSyncExternalStore } from "react"
import { redirect } from "@tanstack/react-router"
import { settingsLinkTarget, type SettingsTarget } from "@exp/domain-contract/settings-dialog"
import { homePath } from "@/lib/app-paths"

// #EXP-2549 (settings-nav.json `dialog`): Settings is ONE dialog over the
// page it was opened from. Its state lives here, outside the router: every
// settings URL (`/settings/…`, `/t/$teamSlug/settings/…`,
// `/devices/$id/settings`) opens the dialog on its page and puts the URL back
// to the route it came from (`openSettingsFromRoute`, the settings layouts'
// beforeLoad), so every link, bookmark and in-page `navigate` into settings
// keeps working.

export interface SettingsDialogState {
  open: boolean
  /** The open page (null = the phones' list). */
  page: string | null
  /** The switcher's team (slug). */
  team: string | null
  /** The page's own sub-page (a board, prompt, `new`, `activity`…). */
  sub: string | null
  /** The URL's search params (a provider link return, an MCP request). */
  search: Record<string, unknown>
  /** The search field. */
  query: string
}

const CLOSED: SettingsDialogState = { open: false, page: null, team: null, sub: null, search: {}, query: `` }

let state: SettingsDialogState = CLOSED
/** The page open last in this app run (the gear reopens it). */
let lastPage: string | null = null
/** The last route the app showed (a settings URL never resolves). */
let lastHref: string | null = null
const listeners = new Set<() => void>()

function set(next: SettingsDialogState) {
  state = next
  if (next.page) lastPage = next.page
  for (const listener of listeners) listener()
}

export function useSettingsDialog(): SettingsDialogState {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    () => state,
    () => CLOSED
  )
}

export function settingsDialogState(): SettingsDialogState {
  return state
}

export function openSettings(target: Partial<SettingsTarget> & { search?: Record<string, unknown> }) {
  set({
    open: true,
    page: target.page === undefined ? (lastPage ?? `account`) : target.page,
    team: target.team ?? state.team,
    sub: target.sub ?? null,
    search: target.search ?? {},
    query: ``,
  })
}

/** Moves inside the open dialog (a nav row, Open on a result, a sub-page). */
export function showSettingsPage(page: string | null, sub: string | null = null) {
  set({ ...state, open: true, page, sub, search: {}, query: `` })
}

export function setSettingsTeam(team: string) {
  set({ ...state, team })
}

export function setSettingsQuery(query: string) {
  set({ ...state, query })
}

/** The page's one-shot search params are consumed. */
export function clearSettingsSearch() {
  if (Object.keys(state.search).length > 0) set({ ...state, search: {} })
}

export function closeSettings() {
  set({ ...state, open: false, query: `` })
}

/** The app shell reports every route it shows (never a settings URL). */
export function rememberAppHref(href: string) {
  // The router's location is the PENDING one while a settings URL redirects
  // back: never remember a settings URL (it would redirect to itself, "Too
  // many redirects", e.g. a board row's link inside the dialog).
  if (isSettingsHref(href)) return
  lastHref = href
}

const SETTINGS_PATH = /^(?:\/t\/[^/?#]+)?\/settings(?:[/?#]|$)|^\/devices\/[^/?#]+\/settings(?:[/?#]|$)/

/** Whether [href] is a settings URL (`/settings…`, `/t/<team>/settings…`, `/devices/<id>/settings`). */
export function isSettingsHref(href: string): boolean {
  return SETTINGS_PATH.test(href)
}

/**
 * The settings layouts' `beforeLoad`: open the dialog on the URL's page and
 * send the router back to where the app was (a cold load: Home).
 */
export function openSettingsFromRoute(
  location: { pathname: string; search: unknown },
  currentTeam: string | null,
  preload = false
): void {
  // A Link in view preloads its route (`defaultPreload: viewport`): only a
  // real navigation opens the dialog.
  if (preload) return
  // The app is client-only (`defaultSsr: false`); phones = below `md`, like
  // `useIsMobile`.
  const isMobile = typeof window !== `undefined` && window.innerWidth < 768
  const target = settingsLinkTarget(location.pathname, {
    platform: isMobile ? `web-mobile` : `web`,
    // The page checks its own access (`SettingsSectionGuard`); the dialog
    // falls back to the first visible page once permissions resolve.
    isOwner: true,
    isCloud: true,
    currentTeam,
    thisDevice: null,
  })
  const search = (location.search ?? {}) as Record<string, unknown>
  // The gear / More's bare `/settings` reopens the page last open in this
  // app run (phones: that page pushed over the list), else Account / the list.
  const bare = location.pathname.replace(/\/+$/, ``) === `/settings`
  if (target && bare && lastPage) target.page = lastPage
  if (target && typeof window !== `undefined`) openSettings({ ...target, search })
  throw redirect({ href: lastHref ?? homePath(), replace: true })
}
