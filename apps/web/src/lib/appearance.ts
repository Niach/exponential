import { useSyncExternalStore } from "react"
import { APPEARANCE, appearanceMode, parseAppearance, type AppearanceChoice, type AppearanceMode } from "@exp/domain-contract/appearance"

// #EXP-2976 (appearance.json): this browser's appearance. The choice lives in
// localStorage, the mode is the `dark` class on <html>: `APPEARANCE_BOOT`
// sets it before the first paint, `applyMode` whenever the choice (here or in
// another tab) or the system's look changes.

/** Is the setting shown? Off until light looks right on every screen. */
export const APPEARANCE_AVAILABLE: boolean = APPEARANCE.available.web

/** The browser chrome around the page, per mode (`--background`). */
export const THEME_COLOR: Record<AppearanceMode, string> = { dark: `#09090b`, light: `#fafafa` }
const SYSTEM_DARK = `(prefers-color-scheme: dark)`

const listeners = new Set<() => void>()

function stored(): string | null {
  try {
    return localStorage.getItem(APPEARANCE.storageKey)
  } catch {
    return null // storage blocked = the default
  }
}

function systemDark(): boolean {
  return typeof matchMedia !== `function` || matchMedia(SYSTEM_DARK).matches
}

const choiceNow = (): AppearanceChoice => parseAppearance(stored())
const modeNow = (): AppearanceMode => appearanceMode(choiceNow(), systemDark())

function applyMode() {
  const mode = modeNow()
  document.documentElement.classList.toggle(`dark`, mode === `dark`)
  for (const meta of document.querySelectorAll(`meta[name="theme-color"]`)) meta.setAttribute(`content`, THEME_COLOR[mode])
}

function changed() {
  applyMode()
  for (const listener of listeners) listener()
}

function onStorage(event: StorageEvent) {
  if (event.key === null || event.key === APPEARANCE.storageKey) changed()
}

function subscribe(listener: () => void) {
  const query = typeof matchMedia === `function` ? matchMedia(SYSTEM_DARK) : null
  if (listeners.size === 0) {
    window.addEventListener(`storage`, onStorage)
    query?.addEventListener(`change`, changed)
    applyMode()
  }
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
    if (listeners.size > 0) return
    window.removeEventListener(`storage`, onStorage)
    query?.removeEventListener(`change`, changed)
  }
}

export function setAppearance(choice: AppearanceChoice) {
  try {
    localStorage.setItem(APPEARANCE.storageKey, choice)
  } catch {
    // Storage blocked: nothing to keep it in, the page stays as it is.
  }
  changed()
}

export function useAppearance(): AppearanceChoice {
  return useSyncExternalStore(subscribe, choiceNow, () => APPEARANCE.default as AppearanceChoice)
}

export function useAppearanceMode(): AppearanceMode {
  return useSyncExternalStore(subscribe, modeNow, () => `dark`)
}

/** Runs in <head>, before anything is painted: no dark flash in light. The
 *  installed iPhone web app also gets dark status bar text. */
export const APPEARANCE_BOOT = `(function(){try{var c=localStorage.getItem(${JSON.stringify(APPEARANCE.storageKey)});if(c==="light"||c==="system"&&!matchMedia(${JSON.stringify(SYSTEM_DARK)}).matches){document.documentElement.classList.remove("dark");var s=function(n,v){var m=document.querySelector('meta[name="'+n+'"]');if(m)m.setAttribute("content",v)};s("theme-color",${JSON.stringify(THEME_COLOR.light)});s("apple-mobile-web-app-status-bar-style","default")}}catch(e){}})()`
