import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react"
import { createPortal } from "react-dom"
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
import { DEFAULT_THEME_ID, type NestedNode } from "@exponential_app/eui"
import { ExponentialSurface, useSurface, type HostPlugin } from "@exponential_app/eui-react"
import { exponentialUiIcons } from "@/lib/exponential-ui-icons"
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
}

/** #EXP-2663: a surface is an inline-size container with no intrinsic
 *  width, so in a content-sized row (the composer's tools) the pill's box
 *  collapsed to 0 and its trigger painted empty over the field. Lifted here
 *  so the pill hugs its trigger, capped by the host's max width (`!`: the
 *  surface's own unlayered sheet outranks the utilities layer). */
export const SCOPE_PILL_HUG = `inline-flex min-w-0 shrink [&_.xui-surface]:max-w-full [&_.xui-container]:w-max! [&_.xui-container]:max-w-full! [&_.xui-container]:[container-type:normal]!`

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
}: ScopePickerProps) {
  const [uncontrolledOpen, setUncontrolledOpen] = useState(false)
  const open = controlledOpen ?? uncontrolledOpen
  const isMobile = useIsMobile()
  const changeOpen = (next: boolean) => (onOpenChange ?? setUncontrolledOpen)(next)
  const hosted = Boolean(trigger) || Boolean(hideTrigger)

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

  const select = (
    <ScopeSelect
      mode={mode}
      multi={multi}
      teams={teams}
      boards={boards}
      value={value}
      current={current}
      locked={locked}
      disabled={disabled}
      reason={reason}
      hidden={hosted}
      // #EXP-2273 / #EXP-2625: the chord (or the host's item) OPENS the popup.
      requestOpen={open && !disabled}
      onOpened={() => changeOpen(false)}
      onClosed={onClose}
      onPick={(next) => {
        if (multi) onToggle?.(next.teamIds)
        else onPick?.(scopeOptionOf(next, mode))
      }}
    />
  )

  // A host trigger: a press on it opens the Select whose invisible trigger
  // covers it (the popup anchors to the host's row, chip or pill).
  if (trigger) {
    return (
      <div
        className={cn(`relative min-w-0`, className)}
        onClick={() => {
          if (!disabled) changeOpen(true)
        }}
      >
        {trigger}
        <div className="pointer-events-none absolute inset-0">
          {select}
        </div>
      </div>
    )
  }
  // No trigger at all: the popup anchors at the host's point (a menu's
  // pointer anchor), else where the picker sits in the tree. Portaled: a
  // blurred header would trap the popup's fixed layer in its own box.
  if (hideTrigger) {
    return <HiddenScopeSelect anchor={anchor}>{select}</HiddenScopeSelect>
  }

  const hint = scopeReasonHint(reason)
  return (
    <TooltipProvider>
      <Tooltip open={flashing && hint !== null && !isMobile}>
        <TooltipTrigger asChild>
          <span ref={pillRef} className={cn(SCOPE_PILL_HUG, className)} data-testid={SCOPE_PICKER_TEST_IDS.pill} data-flash={flashing || undefined}>
            {select}
          </span>
        </TooltipTrigger>
        <TooltipContent data-testid="scope-flash">{hint}</TooltipContent>
      </Tooltip>
    </TooltipProvider>
  )
}

/** A hosted Select with no trigger of its own, fixed at `anchor` (else at
 *  the spot it is mounted) on the document's top layer. */
function HiddenScopeSelect({ anchor, children }: { anchor?: MenuAnchor; children: ReactNode }) {
  const spot = useRef<HTMLSpanElement>(null)
  const [at, setAt] = useState<MenuAnchor | null>(null)
  useLayoutEffect(() => {
    if (anchor) return
    const rect = spot.current?.getBoundingClientRect()
    if (!rect) return
    if (at && at.x === rect.left && at.y === rect.top) return
    setAt({ x: rect.left, y: rect.top, width: 0, height: 0 })
  })
  const box = anchor ?? at
  return (
    <>
      {anchor ? null : <span ref={spot} className="inline-block size-0" />}
      {box && typeof document !== `undefined`
        ? createPortal(
            <div
              className="pointer-events-none fixed z-50"
              style={{ left: box.x, top: box.y, width: Math.max(box.width, 1), height: Math.max(box.height, 1) }}
            >
              {children}
            </div>,
            document.body
          )
        : null}
    </>
  )
}

/** The picked value as the option the single-pick callers take. */
function scopeOptionOf(value: ScopeValue, mode: ScopeMode): ScopeOption {
  const id = (mode === `teamBoard` ? value.boardId : value.teamId) ?? ``
  return { id, team: value.teamId ?? ``, board: value.boardId, label: ``, prefix: null, icon: null, hint: null }
}

/** #EXP-2625: the scope pick as ONE genUI Select in its own surface. */
function ScopeSelect({
  mode,
  multi,
  teams,
  boards,
  value,
  current,
  locked,
  disabled,
  requestOpen,
  onOpened,
  onClosed,
  onPick,
  reason,
  hidden,
}: {
  reason: ScopeReason | null
  requestOpen: boolean
  onOpened: () => void
  onClosed?: () => void
  /** The host draws the trigger: this one fills its box, invisible. */
  hidden: boolean
  mode: ScopeMode
  multi: boolean
  teams: readonly ScopeTeamRow[]
  boards: readonly ScopeBoardRow[]
  value: ScopeValue
  current: string | null
  locked: string | null
  disabled?: boolean
  onPick: (next: ScopeValue) => void
}) {
  const world = scopeWorld(teams, boards)
  const images = Object.fromEntries(teams.map((team) => [team.id, team.iconUrl ?? null]))
  const props = scopeSelectProps({ ...world, mode, multi, value, current, images, reason })
  const tree = useMemo<NestedNode>(
    () => ({
      id: `scope-root`,
      component: `Box`,
      style: hidden ? { display: `flex`, width: `100%`, height: `100%` } : { display: `flex`, flexDirection: `row`, minWidth: 0 },
      children: [
        {
          id: `scope`,
          component: `Select`,
          props: { ...props, open: { "@path": `/open` }, ...(disabled ? { disabled: true } : {}) },
          // Hidden: the trigger only anchors the popup (the host's covers it).
          ...(hidden ? { style: { opacity: 0, width: `100%`, height: `100%`, overflow: `hidden` } } : {}),
          on: { change: { event: { name: `scope-change` } } },
        },
      ],
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [JSON.stringify(props), disabled, hidden]
  )
  const surface = useSurface({ surfaceId: `scope-${mode}-${multi ? `multi` : `one`}`, initial: tree, data: { open: false } })
  const { setNested, setData } = surface
  useEffect(() => {
    if (!requestOpen) return
    setData(`/open`, true)
    onOpened()
  }, [requestOpen, setData, onOpened])
  const painted = useRef(tree)
  useEffect(() => {
    if (painted.current === tree) return
    painted.current = tree
    setNested(tree)
  }, [setNested, tree])
  const pickRef = useRef(onPick)
  pickRef.current = onPick
  const closedRef = useRef(onClosed)
  closedRef.current = onClosed
  const worldRef = useRef({ world, mode, multi, locked })
  worldRef.current = { world, mode, multi, locked }
  const host = useMemo<HostPlugin>(
    () => ({
      icons: exponentialUiIcons,
      onAction: (event) => {
        if (event.name !== `scope-change`) return
        // The popup's open / close fires `change {open}` with no value.
        const payload = event.payload as { value?: unknown; open?: unknown } | undefined
        if (payload?.open === false) closedRef.current?.()
        if (!payload || !(`value` in payload)) return
        const raw = payload.value
        const next = Array.isArray(raw) ? raw.join(`,`) : typeof raw === `string` ? raw : ``
        const { world, mode, multi, locked } = worldRef.current
        pickRef.current(scopeSelectChange({ ...world, mode, multi, value: next, locked }))
      },
    }),
    []
  )
  return (
    <ExponentialSurface
      surface={surface}
      host={host}
      theme={DEFAULT_THEME_ID}
      mode="dark"
      width="auto"
      {...(hidden ? { style: { width: `100%`, height: `100%` } } : {})}
    />
  )
}
