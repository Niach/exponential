import { useEffect, useMemo, useRef, type CSSProperties } from "react"
import { BOARD_ICON_COMPONENTS, cn, ExponentialLogo } from "@exp/ui"
import { DEFAULT_THEME_ID, type NestedNode } from "@exponential_app/eui"
import { ExponentialSurface, useSurface, type HostPlugin, type IconMap } from "@exponential_app/eui-react"
import { exponentialUiIcons } from "@/lib/exponential-ui-icons"

// #EXP-2696: THE genUI Tabs on the web, hosted like `genui-select.tsx`
// hosts the Select: the host hands in the headers and the value and gets the
// picked value back. `variant: "quiet"` is the New composer's (no track, the
// soft fill slides); until the catalog carries it, it renders as `pill`
// (`QUIET_FALLBACK`), so switching is this one line.
//
// genUI Tabs has no divider yet: a header with `separatorBefore` starts a
// new group (its own Tabs, a hairline before it); the selection slides
// within a group.

export type GenuiTabsVariant = `quiet` | `pill` | `strip`

/** The catalog's variant for ours (`quiet` lands with the sibling change). */
const QUIET_FALLBACK = `pill`

export interface GenuiTab {
  value: string
  label: string
  /** An icon name (a concept, a registry or board icon name). */
  icon?: string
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

/** No tab of a group is selected (the selection is in another group). */
const NONE = `__none__`

export function GenuiTabs({ surfaceId, tabs, value, variant = `pill`, onChange, className, ...rest }: GenuiTabsProps) {
  const groups = useMemo(() => {
    const out: GenuiTab[][] = []
    for (const tab of tabs) {
      if (out.length === 0 || tab.separatorBefore) out.push([])
      out[out.length - 1]!.push(tab)
    }
    return out
  }, [tabs])
  return (
    // The headers only: genUI Tabs keeps an (empty) panel per tab whose
    // padding would stand under the row and push it off its neighbours'
    // center line. A surface is an inline-size container, so its intrinsic
    // width is 0: each group would collapse and the next one paint over it;
    // here a group is as wide as its tabs.
    <div
      role="presentation"
      data-testid={rest[`data-testid`]}
      className={cn(`flex min-w-0 items-center gap-1 [&_.xui-Tabs-content]:!hidden [&_.xui-container]:![container-type:normal]`, className)}
    >
      {groups.map((group, index) => (
        <div key={group[0]!.value} className="flex shrink-0 items-center gap-1">
          {index > 0 && <span aria-hidden className="mx-1 h-5 w-px shrink-0 bg-border" />}
          <TabsSurface
            surfaceId={`${surfaceId}-${index}`}
            tabs={group}
            value={group.some((tab) => tab.value === value) ? value : NONE}
            variant={variant === `quiet` ? QUIET_FALLBACK : variant}
            onChange={onChange}
          />
        </div>
      ))}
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
            tabs: tabs.map((tab) => ({ value: tab.value, label: tab.label, ...(tab.icon ? { icon: tab.icon } : {}) })),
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
        if (typeof payload?.value === `string` && payload.value !== NONE) changeRef.current(payload.value)
      },
    }),
    []
  )
  return <ExponentialSurface surface={surface} host={host} theme={DEFAULT_THEME_ID} mode="dark" width="auto" />
}
