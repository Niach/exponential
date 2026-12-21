import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react"
import type { CardDesignSystem } from "@exp/domain-contract/plan-card"

// #EXP-2331 (plan-card.json `designSystem`): a plan or question card's
// surfaces paint with the design system version the card was pinned to:
// its stamped theme + the document's density, read once per version from
// the host (web: tRPC `designSystems.get`) and cached for the app's life (a
// published version never changes). While it loads the surface shows THE
// skeleton; a failed read paints the default theme.

export interface CardTheme {
  theme: Record<string, unknown>
  density: string | null
}

/** The host's read of one published version. */
export interface CardDesignSystemHost {
  load: (id: string, version: number) => Promise<CardTheme>
}

const HostContext = createContext<CardDesignSystemHost | null>(null)

export function CardDesignSystemProvider({ value, children }: { value: CardDesignSystemHost; children: ReactNode }) {
  return <HostContext.Provider value={value}>{children}</HostContext.Provider>
}

const themes = new Map<string, Promise<CardTheme | null>>()
const settled = new Map<string, CardTheme | null>()

/** Fills the cache up front (a specimen paints without the network). */
export function primeCardTheme(pin: CardDesignSystem, theme: CardTheme) {
  settled.set(`${pin.id}:${pin.version}`, theme)
}

export type PinnedCardTheme = { loading: true } | { loading: false; theme: CardTheme | null }

/** The pin's theme: null = the default theme (no pin, no host, a failed read). */
export function useCardTheme(pin: CardDesignSystem | null | undefined): PinnedCardTheme {
  const host = useContext(HostContext)
  const key = pin && host ? `${pin.id}:${pin.version}` : null
  const [, setTick] = useState(0)
  useEffect(() => {
    if (!key || !pin || !host || settled.has(key)) return
    let live = true
    let request = themes.get(key)
    if (!request) {
      request = host.load(pin.id, pin.version).catch(() => null)
      themes.set(key, request)
    }
    void request.then((theme) => {
      settled.set(key, theme)
      if (!theme) themes.delete(key)
      if (live) setTick((tick) => tick + 1)
    })
    return () => {
      live = false
    }
  }, [key, pin, host])
  const done = key ? settled.get(key) : undefined
  return useMemo((): PinnedCardTheme => {
    if (!key) return { loading: false, theme: null }
    if (done === undefined) return { loading: true }
    return { loading: false, theme: done }
  }, [key, done])
}
