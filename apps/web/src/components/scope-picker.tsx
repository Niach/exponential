import { useEffect, useRef, useState, type ReactNode } from "react"
import {
  SCOPE_FLASH_MS,
  SCOPE_PICKER_TEST_IDS,
  SCOPE_REASON_HINTS,
  scopeSelectChange,
  scopeSelectProps,
  type ScopeDefault,
  type ScopeEntry,
  type ScopeMode,
  type ScopeOption,
  type ScopeReason,
  type ScopeValue,
} from "@exp/domain-contract/scope-picker"
import { cn, Tooltip, TooltipContent, TooltipProvider, TooltipTrigger, useIsMobile, type MenuAnchor } from "@exp/ui"
import { GenuiSelect, SELECT_PILL_HUG } from "@/components/genui-select"
import { registerScopeShortcut } from "@/lib/scope-shortcut"
import { scopeWorld, type ScopeBoardRow, type ScopeTeamRow } from "@/lib/scope-world"

// #EXP-2249 (scope-picker.json): THE ScopePicker, every place a team or a
// team › board is chosen. #EXP-2625 / #EXP-2628 (scope-picker.json `select`):
// the pill and its popup ARE the genUI Select ×4 (presets All / Only <team>,
// `{count} teams`, avatars, search past 8, the phone sheet). A host that
// draws its own trigger (the share page's rows, the board chip, a property
// row) or none at all (a menu item: the issue menu's "Move to board") opens
// the SAME Select: its own trigger sits invisible under the host's (or at
// the menu's anchor), so the popup anchors there, exactly like the natives'
// hidden Select.

export interface ScopePickerProps {
  mode: ScopeMode
  multi?: boolean
  teams: readonly ScopeTeamRow[]
  boards?: readonly ScopeBoardRow[]
  value: ScopeValue
  /** The resolved default (its reason hints under the picked row). */
  resolved?: ScopeDefault | null
  /** Feeds resolveScopeDefault upstream; kept for the callers' symmetry. */
  recents?: readonly ScopeEntry[]
  /** Why the value is what it is; null = picked by hand. */
  reason?: ScopeReason | null
  /** Counts the cues that moved the pick: each makes the pill flash. */
  flash?: number
  onPick?: (option: ScopeOption) => void
  /** `multi`: the new checked set (null = every team). */
  onToggle?: (teamIds: string[] | null) => void
  /** `multi`: the team Only this team targets (null = none: disabled). */
  current?: string | null
  /** `multi`: a team that never unchecks (a plain chat's own). */
  locked?: string | null
  /** Instead of the pill (the share page's rows, the board chip): a press
   *  on it opens the Select's popup under it. */
  trigger?: ReactNode
  /** #EXP-2668: the `trigger` IS the surface's pill (New issue's board
   *  chip): it flashes with its hint and the scope shortcut opens it. */
  asPill?: boolean
  disabled?: boolean
  className?: string
  /** Driven by the host (a menu item), with no trigger of its own: `true`
   *  opens the popup; the host's `onOpenChange(false)` follows at once. */
  open?: boolean
  onOpenChange?: (open: boolean) => void
  hideTrigger?: boolean
  /** `hideTrigger`: where the popup anchors (the menu's pointer anchor). */
  anchor?: MenuAnchor
  /** The popup closed (picked or dismissed). */
  onClose?: () => void
  /** The phone sheet's title (`select.copy.moveTitle` / `createTitle`). */
  title?: string
  /** #EXP-2668: the composer context row's quiet trigger. */
  subtle?: boolean
  /** #EXP-2668: shown, never opened (an agent's team). */
  readOnly?: boolean
}

/** The pill's hint (a tooltip on a pointer, the sheet's caption on phones). */
export function scopeReasonHint(reason: ScopeReason | null | undefined): string | null {
  return reason ? SCOPE_REASON_HINTS[reason] : null
}

export function ScopePicker({
  mode,
  multi = false,
  teams,
  boards = [],
  value,
  reason = null,
  flash = 0,
  onPick,
  onToggle,
  current = null,
  locked = null,
  trigger,
  disabled,
  className,
  open: controlledOpen,
  onOpenChange,
  hideTrigger,
  anchor,
  onClose,
  title,
  subtle = false,
  readOnly = false,
  asPill = false,
}: ScopePickerProps) {
  const [uncontrolledOpen, setUncontrolledOpen] = useState(false)
  const open = controlledOpen ?? uncontrolledOpen
  const isMobile = useIsMobile()
  const changeOpen = (next: boolean) => (onOpenChange ?? setUncontrolledOpen)(next)
  const hosted = !asPill && (Boolean(trigger) || Boolean(hideTrigger))

  // #EXP-2273: a cue moved the pick: the pill flashes and says why.
  const [flashing, setFlashing] = useState(false)
  const flashed = useRef(flash)
  useEffect(() => {
    if (flashed.current === flash) return
    flashed.current = flash
    setFlashing(true)
    const timer = setTimeout(() => setFlashing(false), SCOPE_FLASH_MS)
    return () => clearTimeout(timer)
  }, [flash])

  // #EXP-2273: the chord opens the focused surface's pill.
  const pillRef = useRef<HTMLSpanElement>(null)
  const openRef = useRef(changeOpen)
  openRef.current = changeOpen
  const shortcut = !hosted && !disabled && !isMobile
  useEffect(() => {
    if (!shortcut) return
    return registerScopeShortcut({
      element: () => pillRef.current,
      open: () => openRef.current(true),
    })
  }, [shortcut])

  const world = scopeWorld(teams, boards)
  const images = Object.fromEntries(teams.map((team) => [team.id, team.iconUrl ?? null]))
  const select = (
    <GenuiSelect
      surfaceId={`scope-${mode}-${multi ? `multi` : `one`}`}
      props={{
        ...(scopeSelectProps({ ...world, mode, multi, value, current, images, reason, title }) as unknown as Record<string, unknown>),
        ...(subtle ? { triggerVariant: `subtle` } : {}),
        ...(readOnly ? { readOnly: true } : {}),
      }}
      disabled={disabled}
      trigger={trigger}
      hideTrigger={hideTrigger}
      anchor={anchor}
      className={hosted ? className : undefined}
      // #EXP-2273 / #EXP-2625: the chord (or the host's item) OPENS the popup.
      open={open}
      onOpenChange={changeOpen}
      onClose={onClose}
      onChange={(raw) => {
        const next = scopeSelectChange({ ...world, mode, multi, value: Array.isArray(raw) ? raw.join(`,`) : raw, locked })
        if (multi) onToggle?.(next.teamIds)
        else onPick?.(scopeOptionOf(next, mode))
      }}
    />
  )
  if (hosted) return select

  const hint = scopeReasonHint(reason)
  return (
    <TooltipProvider>
      <Tooltip open={flashing && hint !== null && !isMobile}>
        <TooltipTrigger asChild>
          <span ref={pillRef} className={cn(SELECT_PILL_HUG, className)} data-testid={SCOPE_PICKER_TEST_IDS.pill} data-flash={flashing || undefined}>
            {select}
          </span>
        </TooltipTrigger>
        <TooltipContent data-testid="scope-flash">{hint}</TooltipContent>
      </Tooltip>
    </TooltipProvider>
  )
}

/** The picked value as the option the single-pick callers take. */
function scopeOptionOf(value: ScopeValue, mode: ScopeMode): ScopeOption {
  const id = (mode === `teamBoard` ? value.boardId : value.teamId) ?? ``
  return { id, team: value.teamId ?? ``, board: value.boardId, label: ``, prefix: null, icon: null, hint: null }
}
