import { useEffect, useMemo, useRef, type CSSProperties } from "react"
import { BOARD_ICON_COMPONENTS, cn, ExponentialLogo } from "@exp/ui"
import { DEFAULT_THEME_ID, type NestedNode } from "@exponential_app/eui"
import { ExponentialSurface, useSurface, type HostPlugin, type IconMap } from "@exponential_app/eui-react"
import { exponentialUiIcons } from "@/lib/exponential-ui-icons"

// #EXP-2696: THE genUI Tabs on the web, hosted like `genui-select.tsx`
// hosts the Select: the host hands in the headers and the value and gets the
// picked value back. ONE Tabs: `separatorBefore` draws the catalog's divider,
// `iconColor` tints an agent's glyph, the indicator slides across the whole
// row (#76: `quiet`, the sliding indicator, header-only Tabs).

export type GenuiTabsVariant = `quiet` | `pill` | `strip`

export interface GenuiTab {
  value: string
  label: string
  /** An icon name (a concept, a registry or board icon name). */
  icon?: string
  /** Tints the icon only (an agent's colour). */
  iconColor?: string
  /** A divider stands before it. */
  separatorBefore?: boolean
}

export interface GenuiTabsProps {
  /** One per mounted tabs (the surface's id). */
  surfaceId: string
  tabs: readonly GenuiTab[]
  value: string
  variant?: GenuiTabsVariant
  onChange: (value: string) => void
  className?: string
  "data-testid"?: string
}

export function GenuiTabs({ surfaceId, tabs, value, variant = `pill`, onChange, className, ...rest }: GenuiTabsProps) {
  return (
    // A surface is an inline-size container (intrinsic width 0): here the
    // row is as wide as its tabs.
    <div
      role="presentation"
      data-testid={rest[`data-testid`]}
      className={cn(`flex min-w-0 shrink-0 items-center [&_.xui-container]:![container-type:normal]`, className)}
    >
      <TabsSurface surfaceId={surfaceId} tabs={tabs} value={value} variant={variant} onChange={onChange} />
    </div>
  )
}

const CHANGE = `genui-tabs-change`

/** The Assistant's tab glyph: THE brand mark (agent-settings.json
 *  `assistant`: never its stored icon), in the tab's own colour. */
export const ASSISTANT_MARK_ICON = `exp-assistant-mark`
function AssistantMarkGlyph({ className, style }: { className?: string; style?: CSSProperties }) {
  return (
    <span aria-hidden className={className} style={{ display: `inline-flex`, ...style }}>
      <ExponentialLogo variant="light" size={16} className="size-full" />
    </span>
  )
}

/** The host's icons plus the board / agent glyph names (`agentGlyph`). */
const hostIcons = exponentialUiIcons as (name: string) => unknown
const tabIcons = ((name: string) =>
  name === ASSISTANT_MARK_ICON
    ? AssistantMarkGlyph
    : (hostIcons(name) ?? (BOARD_ICON_COMPONENTS as Record<string, unknown>)[name])) as IconMap

function TabsSurface({
  surfaceId,
  tabs,
  value,
  variant,
  onChange,
}: {
  surfaceId: string
  tabs: readonly GenuiTab[]
  value: string
  variant: string
  onChange: (value: string) => void
}) {
  const tree = useMemo<NestedNode>(
    () => ({
      id: `${surfaceId}-root`,
      component: `Box`,
      style: { display: `flex`, flexDirection: `row`, minWidth: 0 },
      children: [
        {
          id: surfaceId,
          component: `Tabs`,
          props: {
            variant,
            value,
            tabs: tabs.map((tab) => ({
              value: tab.value,
              label: tab.label,
              ...(tab.icon ? { icon: tab.icon } : {}),
              ...(tab.iconColor ? { iconColor: tab.iconColor } : {}),
              ...(tab.separatorBefore ? { separatorBefore: true } : {}),
            })),
          },
          on: { change: { event: { name: CHANGE } } },
        },
      ],
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [surfaceId, variant, value, JSON.stringify(tabs)]
  )
  const surface = useSurface({ surfaceId, initial: tree, data: {} })
  const { setNested } = surface
  const painted = useRef(tree)
  useEffect(() => {
    if (painted.current === tree) return
    painted.current = tree
    setNested(tree)
  }, [setNested, tree])
  const changeRef = useRef(onChange)
  changeRef.current = onChange
  const host = useMemo<HostPlugin>(
    () => ({
      icons: tabIcons,
      onAction: (event) => {
        if (event.name !== CHANGE) return
        const payload = event.payload as { value?: unknown } | undefined
        if (typeof payload?.value === `string`) changeRef.current(payload.value)
      },
    }),
    []
  )
  return <ExponentialSurface surface={surface} host={host} theme={DEFAULT_THEME_ID} mode="dark" width="auto" />
}
