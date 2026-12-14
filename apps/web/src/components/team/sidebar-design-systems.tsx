import { useMemo, useRef, type ReactNode } from "react"
import { Link } from "@tanstack/react-router"
import { inArray, useLiveQuery } from "@tanstack/react-db"
import { SIDEBAR_DESIGN_SYSTEM_GLYPH } from "@exp/domain-contract/sidebar-tree"
import type { IconConcept } from "@exp/icons"
import { conceptIcon, SidebarMenuButton, SidebarMenuItem, type MenuTargetProps } from "@exp/ui"
import { useSidebarTreeDensity, type SidebarRowItemProps } from "@/components/team/sidebar-folders"
import { designSystemCollection } from "@/lib/collections"

// #EXP-2773 (fixtures/sidebar-tree.json `designSystemRow`): a DESIGN SYSTEM
// is an item of its team's list: the palette glyph + its name, opening THE
// SPECIMEN PAGE (design-system-pages.json). No trailing side, no badge.

const DesignSystemGlyph = conceptIcon(SIDEBAR_DESIGN_SYSTEM_GLYPH as IconConcept)

export interface SidebarDesignSystem {
  id: string
  name: string
}

const NONE: SidebarDesignSystem[] = []

/** #PERF-13: every member team's systems (id + name; the draft stays out of
 *  the tree), read ONCE for the whole tree; a team's array keeps its
 *  identity while its rows draw the same (a memoised team section skips a
 *  render). */
export function useSidebarDesignSystemsByTeam(teamIds: readonly string[]): ReadonlyMap<string, SidebarDesignSystem[]> {
  const { data } = useLiveQuery((query) =>
    teamIds.length > 0
      ? query
          .from({ d: designSystemCollection })
          .where(({ d }) => inArray(d.teamId, [...teamIds]))
          .select(({ d }) => ({ id: d.id, teamId: d.teamId, name: d.name }))
      : undefined
  )
  const cache = useRef(new Map<string, { sig: string; rows: SidebarDesignSystem[] }>())
  return useMemo(() => {
    const byTeam = new Map<string, SidebarDesignSystem[]>()
    for (const row of (data ?? []) as { id: string; teamId: string; name: string }[]) {
      const list = byTeam.get(row.teamId) ?? []
      list.push({ id: row.id, name: row.name })
      byTeam.set(row.teamId, list)
    }
    const out = new Map<string, SidebarDesignSystem[]>()
    for (const [teamId, rows] of byTeam) {
      const sig = JSON.stringify(rows.map((row) => [row.id, row.name]))
      const prev = cache.current.get(teamId)
      if (prev && prev.sig === sig) out.set(teamId, prev.rows)
      else {
        cache.current.set(teamId, { sig, rows })
        out.set(teamId, rows)
      }
    }
    return out
  }, [data])
}

/** A team's systems off `useSidebarDesignSystemsByTeam`. */
export function sidebarDesignSystemsOf(map: ReadonlyMap<string, SidebarDesignSystem[]>, teamId: string): SidebarDesignSystem[] {
  return map.get(teamId) ?? NONE
}

export function SidebarDesignSystemRow({
  system,
  teamSlug,
  active,
  itemProps,
  guides,
  menu,
}: {
  system: SidebarDesignSystem
  teamSlug: string
  active: boolean
  itemProps: SidebarRowItemProps
  guides: ReactNode
  /** The row's context-menu target (`menuProps`). */
  menu?: MenuTargetProps
}) {
  const density = useSidebarTreeDensity()
  return (
    <SidebarMenuItem {...itemProps}>
      {guides}
      <SidebarMenuButton asChild density={density} isActive={active}>
        <Link
          to="/t/$teamSlug/settings/design-systems/$designSystemId"
          params={{ teamSlug, designSystemId: system.id }}
          data-testid="sidebar-design-system-row"
          {...menu}
        >
          <DesignSystemGlyph className="size-4 shrink-0" />
          <span className="min-w-0 flex-1 truncate">{system.name}</span>
        </Link>
      </SidebarMenuButton>
    </SidebarMenuItem>
  )
}
