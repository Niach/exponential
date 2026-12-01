import { useEffect, useRef, useState, type ReactNode } from "react"
import {
  SCOPE_FLASH_MS,
  SCOPE_PICKER_COPY,
  SCOPE_PICKER_TEST_IDS,
  SCOPE_REASON_HINTS,
  scopeOptions,
  scopePillLabel,
  type ScopeDefault,
  type ScopeEntry,
  type ScopeMode,
  type ScopeOption,
  type ScopeReason,
  type ScopeValue,
} from "@exp/domain-contract/scope-picker"
import { SHARE_TARGETS } from "@exp/domain-contract/share-targets"
import {
  cn,
  conceptIcon,
  getBoardIcon,
  Picker,
  PickerItemBody,
  PickerList,
  PickerTrigger,
  PILL_PRIMARY_PAINT,
  TeamAvatar,
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
  useIsMobile,
  type PickerItem,
} from "@exp/ui"
import { registerScopeShortcut } from "@/lib/scope-shortcut"
import { scopeWorld, type ScopeBoardRow, type ScopeTeamRow } from "@/lib/scope-world"

// #EXP-2249 (scope-picker.json): THE ScopePicker, every place a team or a
// team › board is chosen: the shared Picker (popover at the pill md+, bottom
// sheet below) over the pure model's sections. `teamBoard` = an issue's home;
// `team` = a chat's team; `multi` = checkboxes over every team.

const CheckIcon = conceptIcon(`ui-check`)

export interface ScopePickerProps {
  mode: ScopeMode
  multi?: boolean
  teams: readonly ScopeTeamRow[]
  boards?: readonly ScopeBoardRow[]
  value: ScopeValue
  /** The resolved default (Suggested leads with a context or cue one). */
  resolved?: ScopeDefault | null
  recents?: readonly ScopeEntry[]
  /** Why the value is what it is; null = picked by hand. */
  reason?: ScopeReason | null
  /** Counts the cues that moved the pick: each makes the pill flash. */
  flash?: number
  onPick?: (option: ScopeOption) => void
  /** `multi`: a changed set of checked team ids. */
  onToggle?: (teamIds: string[]) => void
  /** Instead of the pill (the share page's rows). */
  trigger?: ReactNode
  /** The sheet's title on a phone. */
  title?: string
  disabled?: boolean
  className?: string
  /** Driven by the host's menu item, with no trigger of its own. */
  open?: boolean
  onOpenChange?: (open: boolean) => void
  hideTrigger?: boolean
}

/** The pill's hint (a tooltip on a pointer, the sheet's caption on phones). */
export function scopeReasonHint(reason: ScopeReason | null | undefined): string | null {
  return reason ? SCOPE_REASON_HINTS[reason] : null
}

// The same destination may sit in Suggested and in its team's section.
const ROW_SEPARATOR = `:`

type ScopeRowsInput = Pick<
  ScopePickerProps,
  `mode` | `multi` | `teams` | `boards` | `value` | `resolved` | `recents` | `onPick` | `onToggle`
>

/** The rows both surfaces draw: the popover or sheet, and a menu's submenu. */
function useScopeRows({
  mode,
  multi = false,
  teams,
  boards = [],
  value,
  resolved = null,
  recents = [],
  onPick,
  onToggle,
  active,
  onPicked,
}: ScopeRowsInput & {
  /** The rows are on screen (⌘1–9 listens). */
  active: boolean
  /** A single pick by shortcut closes the surface. */
  onPicked?: () => void
}) {
  const [query, setQuery] = useState(``)
  const world = scopeWorld(teams, boards)
  const sections = scopeOptions({ ...world, mode, multi, recents: [...recents], resolved, query })
  const rows = sections.flatMap((section) =>
    section.options.map((option) => ({ section, option, key: `${section.id}${ROW_SEPARATOR}${option.id}` }))
  )
  const rowOf = new Map(rows.map((row) => [row.key, row]))
  const teamOf = new Map(teams.map((team) => [team.id, team]))
  const boardOf = new Map(boards.map((board) => [board.id, board]))
  const checkedTeams = new Set(value.teamIds ?? teams.map((team) => team.id))
  const picked = (option: ScopeOption): boolean =>
    multi ? checkedTeams.has(option.team) : option.id === (mode === `teamBoard` ? value.boardId : value.teamId)

  const items: PickerItem[] = rows.map(({ section, option, key }) => {
    const board = option.board ? boardOf.get(option.board) : undefined
    return {
      value: key,
      label: option.label,
      section: section.title,
      ...(board ? { icon: getBoardIcon(board), color: board.color ?? undefined } : {}),
      ...(option.hint ? { description: option.hint } : {}),
      ...(option.prefix ? { hint: option.prefix } : {}),
      ...(multi ? {} : { checked: picked(option) }),
    }
  })

  const pick = (key: string) => {
    const option = rowOf.get(key)?.option
    if (!option) return
    if (multi) {
      const next = teams.filter((team) => (team.id === option.team ? !checkedTeams.has(team.id) : checkedTeams.has(team.id)))
      onToggle?.(next.map((team) => team.id))
      return
    }
    onPick?.(option)
  }

  // ⌘1–9 picks the nth visible row.
  const shortcutRef = useRef<(index: number) => void>(() => {})
  shortcutRef.current = (index) => {
    const row = rows[index]
    if (!row) return
    pick(row.key)
    if (!multi) onPicked?.()
  }
  useEffect(() => {
    if (!active) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey || !/^[1-9]$/.test(event.key)) return
      event.preventDefault()
      event.stopPropagation()
      shortcutRef.current(Number(event.key) - 1)
    }
    window.addEventListener(`keydown`, onKeyDown, true)
    return () => window.removeEventListener(`keydown`, onKeyDown, true)
  }, [active])

  const renderItem = (item: PickerItem) => {
    const row = rowOf.get(item.value)
    if (!row) return null
    const team = row.option.board ? undefined : teamOf.get(row.option.team)
    return (
      <span
        className="contents"
        data-testid={SCOPE_PICKER_TEST_IDS.option.replace(`{id}`, row.option.id)}
        data-section={row.section.id}
      >
        {team && <TeamAvatar iconUrl={team.iconUrl} size={16} />}
        <PickerItemBody item={item} />
        {multi && picked(row.option) && <CheckIcon aria-hidden className="ml-auto size-4 shrink-0" />}
      </span>
    )
  }
  return { world, rows, items, picked, pick, query, setQuery, renderItem }
}

/** THE rows in a surface the host already has (the issue menu's "Move to
 *  board" submenu). */
export function ScopePickerList({ onPicked, ...props }: ScopeRowsInput & { onPicked: () => void }) {
  const { items, pick, query, setQuery, renderItem } = useScopeRows({ ...props, active: true, onPicked })
  return (
    <PickerList
      mode="single"
      items={items}
      value={null}
      onChange={(key) => {
        pick(key)
        onPicked()
      }}
      search
      query={query}
      onQueryChange={setQuery}
      shouldFilter={false}
      renderItem={renderItem}
    />
  )
}

export function ScopePicker({
  mode,
  multi = false,
  teams,
  boards = [],
  value,
  resolved = null,
  recents = [],
  reason = null,
  flash = 0,
  onPick,
  onToggle,
  trigger,
  title,
  disabled,
  className,
  open: controlledOpen,
  onOpenChange,
  hideTrigger,
}: ScopePickerProps) {
  const [uncontrolledOpen, setUncontrolledOpen] = useState(false)
  const open = controlledOpen ?? uncontrolledOpen
  const isMobile = useIsMobile()
  const changeOpen = (next: boolean) => {
    if (!next) setQuery(``)
    ;(onOpenChange ?? setUncontrolledOpen)(next)
  }
  const { world, rows, items, picked, pick, query, setQuery, renderItem } = useScopeRows({
    mode,
    multi,
    teams,
    boards,
    value,
    resolved,
    recents,
    onPick,
    onToggle,
    active: open,
    onPicked: () => changeOpen(false),
  })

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

  // #EXP-2273: the chord opens the focused surface's pill, Escape gives the
  // focus back to where it came from.
  const pillRef = useRef<HTMLSpanElement>(null)
  const returnFocus = useRef<HTMLElement | null>(null)
  const openRef = useRef(changeOpen)
  openRef.current = changeOpen
  const shortcut = !trigger && !hideTrigger && !disabled && !isMobile
  useEffect(() => {
    if (!shortcut) return
    return registerScopeShortcut({
      element: () => pillRef.current,
      open: (from) => {
        returnFocus.current = from
        openRef.current(true)
      },
    })
  }, [shortcut])

  const label = scopePillLabel({ ...world, mode, multi, value })
  const hint = scopeReasonHint(reason)
  const shared = {
    items,
    search: true,
    query,
    onQueryChange: setQuery,
    shouldFilter: false,
    open,
    onOpenChange: changeOpen,
    hideTrigger,
    disabled,
    width: `lg` as const,
    mobileTitle: title ?? (mode === `teamBoard` ? SHARE_TARGETS.issuePage.copy.createIn : SCOPE_PICKER_COPY.chooseTeam),
    renderItem,
    ...(isMobile && hint ? { footer: <p className="px-4 py-2 text-xs text-muted-foreground">{hint}</p> } : {}),
    trigger: trigger ?? (
      <PickerTrigger
        variant="pill"
        label={label}
        value={label}
        disabled={disabled}
        title={hint ?? label}
        data-testid={SCOPE_PICKER_TEST_IDS.pill}
        data-flash={flashing || undefined}
        // The popover hands the focus to its trigger as it closes.
        onFocus={() => {
          const target = returnFocus.current
          if (!target || open) return
          returnFocus.current = null
          if (target.isConnected) target.focus()
        }}
        className={cn(
          `min-w-0 shrink transition-colors duration-slow motion-reduce:transition-none`,
          flashing && PILL_PRIMARY_PAINT,
          className
        )}
      />
    ),
  }
  const picker = multi ? (
    <Picker
      {...shared}
      mode="multi"
      value={rows.filter((row) => picked(row.option)).map((row) => row.key)}
      onChange={(next) => {
        const before = new Set(rows.filter((row) => picked(row.option)).map((row) => row.key))
        const changed = rows.find((row) => next.includes(row.key) !== before.has(row.key))
        if (changed) pick(changed.key)
      }}
    />
  ) : (
    <Picker {...shared} mode="single" value={null} onChange={pick} />
  )
  if (trigger || hideTrigger) return picker
  return (
    <TooltipProvider>
      <Tooltip open={flashing && hint !== null && !open && !isMobile}>
        <TooltipTrigger asChild>
          <span ref={pillRef} className="inline-flex min-w-0 shrink">
            {picker}
          </span>
        </TooltipTrigger>
        <TooltipContent data-testid="scope-flash">{hint}</TooltipContent>
      </Tooltip>
    </TooltipProvider>
  )
}
