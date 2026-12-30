import { createContext, useCallback, useContext } from "react"
import { inkOnLight } from "@exp/domain-contract/appearance"

// #NEW-24: the colour mode the genUI pieces of this package paint in (the
// Markdown scope, a card's surface). Dark is the default (appearance.json);
// the app provides the person's mode (#EXP-2976, apps/web lib/appearance),
// the MCP Apps views the HOST's (packages/mcp-apps), whose light is the
// `exponential` theme's own light mode.
export type ColorMode = `light` | `dark`

const ColorModeContext = createContext<ColorMode>(`dark`)

export const ColorModeProvider = ColorModeContext.Provider

export function useColorMode(): ColorMode {
  return useContext(ColorModeContext)
}

export type Ink = <T extends string | null | undefined>(color: T) => T | string

/**
 * #EXP-2976 (appearance.json INK): how a colour somebody picked (a status,
 * board, label or app) is drawn here: as stored in dark, readable on white in
 * light. Anything that is no `#rrggbb` passes through.
 */
export function useInk(): Ink {
  const mode = useColorMode()
  return useCallback((color) => (mode === `dark` || !color ? color : (inkOnLight(color) ?? `var(--foreground)`)), [mode])
}
