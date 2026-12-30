// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { APPEARANCE_BOOT, THEME_COLOR, setAppearance, useAppearance, useAppearanceMode } from "./appearance"

let systemDark = true
let onSystem: (() => void) | null = null
const html = document.documentElement
const color = () => document.querySelector(`meta[name="theme-color"]`)?.getAttribute(`content`)

beforeEach(() => {
  systemDark = true
  localStorage.clear()
  html.className = `dark`
  document.head.innerHTML = `<meta name="theme-color" content="${THEME_COLOR.dark}"><meta name="apple-mobile-web-app-status-bar-style" content="black-translucent">`
  vi.stubGlobal(`matchMedia`, () => ({
    get matches() {
      return systemDark
    },
    addEventListener: (_: string, listener: () => void) => (onSystem = listener),
    removeEventListener: () => (onSystem = null),
  }))
})
afterEach(() => vi.unstubAllGlobals())

// Exactly what the browser runs in <head>.
const boot = () => new Function(APPEARANCE_BOOT)()

describe(`the appearance of this browser`, () => {
  it(`stays dark until somebody chooses, also on a light system`, () => {
    systemDark = false
    boot()
    const { result } = renderHook(() => [useAppearance(), useAppearanceMode()])
    expect(result.current).toEqual([`dark`, `dark`])
    expect(html.classList.contains(`dark`)).toBe(true)
    expect(color()).toBe(THEME_COLOR.dark)
  })

  it(`is light before the first paint once Light is stored`, () => {
    localStorage.setItem(`exp.appearance`, `light`)
    boot()
    expect(html.classList.contains(`dark`)).toBe(false)
    expect(color()).toBe(THEME_COLOR.light)
  })

  it(`switches at once and back`, () => {
    const { result } = renderHook(() => useAppearanceMode())
    act(() => setAppearance(`light`))
    expect([result.current, html.classList.contains(`dark`), color()]).toEqual([`light`, false, THEME_COLOR.light])
    act(() => setAppearance(`dark`))
    expect([result.current, html.classList.contains(`dark`), color()]).toEqual([`dark`, true, THEME_COLOR.dark])
  })

  it(`System follows the system while the page is open`, () => {
    const { result } = renderHook(() => useAppearanceMode())
    act(() => setAppearance(`system`))
    expect(result.current).toBe(`dark`)
    systemDark = false
    act(() => onSystem?.())
    expect([result.current, html.classList.contains(`dark`)]).toEqual([`light`, false])
  })

  it(`follows a choice made in another tab`, () => {
    const { result } = renderHook(() => useAppearanceMode())
    localStorage.setItem(`exp.appearance`, `light`)
    act(() => void window.dispatchEvent(new StorageEvent(`storage`, { key: `exp.appearance` })))
    expect(result.current).toBe(`light`)
  })
})
