import { useMemo } from "react"
import { CORE_CATALOG_ID, type NestedNode } from "@exponential_app/eui"
import { ExponentialSurface, useSurface } from "@exponential_app/eui-react"
import { planCardHost } from "./plan-card"

// #EXP-2329 (fixtures/design-system-pages.json THEMED RENDER): THE web entry
// point that paints a genUI surface (the nested exponential_show / plan-card
// form `{id, component, props, children, slots}`) with a DESIGN SYSTEM
// version: its STAMPED theme (`stampTheme`, or tRPC `designSystems.get`'s
// `theme` / render_draft's `theme`) through the renderer's own
// `themeOrDefault` (an unusable theme paints the default, never throws), a
// mode and the document's density. The specimen page and the editor preview
// use it; phase 3 (#EXP-2331) renders inline plan pages with it.

export interface DesignSystemSurfaceProps {
  /** `{root, data?}`: the surface (A2UI 1.0 nested form). */
  surface: { root: unknown; data?: Record<string, unknown> | null }
  /** The stamped eUI theme file (null = the default theme). */
  theme: Record<string, unknown> | null
  mode: `light` | `dark`
  density?: string | null
  /** Unique per page (the surface id). */
  surfaceKey: string
  /** Read-only: inputs show their values, presses do nothing (default). */
  readOnly?: boolean
  className?: string
  testId?: string
}

const DENSITIES = [`compact`, `default`, `comfortable`] as const
type Density = (typeof DENSITIES)[number]

export function DesignSystemSurface({ surface, theme, mode, density, surfaceKey, readOnly = true, className, testId }: DesignSystemSurfaceProps) {
  const state = useSurface({
    surfaceId: `ds-${surfaceKey}`,
    catalogId: CORE_CATALOG_ID,
    initial: surface.root as NestedNode,
    data: { ...(surface.data ?? {}) },
  })
  const host = useMemo(() => planCardHost(undefined, null), [])
  // The renderer resolves a theme per object: one object per distinct theme.
  const themeJson = theme ? JSON.stringify(theme) : null
  const stableTheme = useMemo(() => (themeJson ? (JSON.parse(themeJson) as Record<string, unknown>) : undefined), [themeJson])
  const picked: Density = (DENSITIES as readonly string[]).includes(density ?? ``) ? (density as Density) : `default`
  return (
    <div className={className} data-testid={testId} inert={readOnly || undefined}>
      <ExponentialSurface
        surface={state}
        host={host}
        theme={stableTheme as never}
        mode={mode}
        density={picked}
      />
    </div>
  )
}
