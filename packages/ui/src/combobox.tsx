import * as React from "react"

import { cn } from "./cn"
import { ListEmpty } from "./empty-state"
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "./command"
import {
  SelectionCheck,
  isMultiple,
  pickedAttr,
  pickedRowClass,
  resolveSelection,
  selectedValuesOf,
  type ComboboxSelection,
  type RenderComboboxOption,
} from "./combobox-core"
import {
  MobilePopover,
  MobilePopoverContent,
  MobilePopoverTrigger,
} from "./mobile-popover"
import { PickerItemBody, pickerItemKeywords, type PickerItem } from "./picker/picker-item"
import { SkeletonRows } from "./skeleton"
import { Slot } from "radix-ui"
import { createPortal } from "react-dom"
import { InlinePickerRowContext } from "./picker/inline-picker-row"

import { useIsMobile } from "./use-mobile"
import {
  PICKER_INLINE_WORD,
  PickerTrigger,
  pickerSummary,
  type PickerTriggerVariant,
} from "./picker/picker-trigger"

/** `--menu-touch-item-height` / `--menu-pointer-item-height` (styles.css):
 *  a `CommandItem` row's height per density, for the loading placeholder. */
const MENU_ROW_HEIGHT = { touch: 48, pointer: 36 } as const

// EXP-941 — the picker SURFACE, internal to `Picker` since the UI cleanup
// batch (not exported for app code; `@exp/ui` keeps a transitional export for
// the styleguide's legacy specs only).
//
// The `MobilePopover` + `Command` shell was copy-pasted about twelve times;
// this is the one copy: a popover at the trigger md+, a bottom sheet below,
// cmdk owning the filter and the keys. It fixes what a reader can see:
//
//  * how a picked row LOOKS — ONE language: a single pick wears a trailing
//    `ui-check`, a multi pick the row's own highlight (`data-picked`; the
//    circle pair EXP-957 drew is gone everywhere);
//  * what `value=` carries — the IDENTITY; `keywords` carry the search terms,
//    so a duplicate label is not a bug;
//  * the popover width — the `width` enum;
//  * "nothing picked" — `noneLabel` renders a row that reports `null`; no
//    sentinel ever reaches a caller.
//
// Single select closes on pick, multi stays open. `ComboboxList` is the same
// body without the popover (`PickerList` wraps it). The `row` trigger is the
// glass form ladder's picker row, `inline` a WORD of a muted sentence that
// collapses to plain text when there is only one thing it could say.

// The four trigger shapes are `picker/picker-trigger.tsx`'s (EXP-1021), so
// a `Picker` call site and a `Combobox` draw ONE set.

/** The four popover widths the app actually used, as literals — Tailwind
 *  scans these sources, so a width composed at runtime would not exist. */
const WIDTH_CLASS = {
  sm: `w-[14rem]`,
  md: `w-[16rem]`,
  lg: `w-[18rem]`,
  xl: `w-[22rem]`,
} as const

type ComboboxWidth = keyof typeof WIDTH_CLASS

/** N-6: the popover-or-sheet pair, or the rows inline under the trigger. */
type ComboboxPresentation = `popover` | `inline`

/** What both arms of the union share — everything that is not selection. */
interface ComboboxListBaseProps<TValue extends string> {
  options: readonly PickerItem<TValue>[]
  /** The row BODY only. The selection glyph stays the primitive's, so a
   *  custom row can never invent a seventh "this is picked" language. */
  renderOption?: RenderComboboxOption<TValue>
  /** The filter field. On by default; pass `false` for a short fixed list. */
  searchable?: boolean
  /** The filter field's placeholder. */
  placeholder?: string
  /** Rendered inside the filter field's row, before the search glyph (a back
   *  arrow). Inside the cmdk root, so the keys stay the list's. */
  leading?: React.ReactNode
  /** `field` draws the `SearchField` box (glyph inside, trailing clear)
   *  around the filter input — for a page-like host; popovers stay `inline`. */
  inputVariant?: `inline` | `field`
  /** Shown when the filter matches nothing. */
  emptyText?: React.ReactNode
  /** Controlled search text — for an external ranking engine. */
  query?: string
  onQueryChange?: (query: string) => void
  /** `false` hands ranking to the caller: the options are rendered in the
   *  order given, verbatim (`useIssueSearchResults` pins checked rows first). */
  shouldFilter?: boolean
  /** D8: skeleton rows in the list's own row geometry instead of the list. */
  loading?: boolean
  /** A muted row instead of the list (a retry button belongs here). */
  error?: React.ReactNode
  /** Rendered after the list — a "Create label" action row. */
  footer?: React.ReactNode
  /** #EXP-2321: rendered between the filter field and the rows (the scope
   *  picker's shortcut chips); stays while a search filters the rows. */
  header?: React.ReactNode
  /** #EXP-2321: a key inside the list, ahead of cmdk's own handling, with the
   *  highlighted row's value (null = none). `preventDefault` keeps it from
   *  cmdk (Enter then picks nothing). */
  onListKeyDown?: (event: React.KeyboardEvent<HTMLDivElement>, active: string | null) => void
  /** REPLACES the search field and the list: an inline sub-view (the create
   *  form the label picker swaps in). */
  panel?: React.ReactNode
  className?: string
  /** Extra classes on the scrolling list itself — its max height, when the
   *  host (a full-screen search, a card) is the one that caps it. */
  listClassName?: string
}

type ComboboxListProps<TValue extends string> =
  ComboboxListBaseProps<TValue> & ComboboxSelection<TValue>

interface ComboboxShellProps<TValue extends string> {
  /** The sheet arm's headline. Required: every mobile sheet is titled
   *  (EXP-687), and a picker with no title reads as a mystery panel. The
   *  `row` variant leads its row with it; `inline` names its word for the
   *  assistive tree (`title` + `aria-label`). */
  mobileTitle: string
  /** `pill` = the property-chip trigger, `field` = a full-width form row,
   *  `row` = the glass form ladder's picker row (`mobileTitle` leading, the
   *  picked label trailing), `inline` = one word of a muted sentence, which
   *  collapses to plain text while there is at most one option. */
  triggerVariant?: PickerTriggerVariant
  /** The trigger's text while nothing is picked. */
  triggerLabel?: string
  /** A bespoke trigger. Must be ONE element — it is wrapped `asChild`. */
  renderTrigger?: (state: {
    selected: PickerItem<TValue>[]
    summary: string
    open: boolean
  }) => React.ReactNode
  width?: ComboboxWidth
  /** Defaults to `start`; the `row` variant defaults to `end`, under the
   *  value it trails with. */
  align?: `start` | `end`
  open?: boolean
  onOpenChange?: (open: boolean) => void
  /** Controlled-open with no trigger element: a host that opens the picker
   *  from its own menu item (the issue row's "Move to board"). */
  hideTrigger?: boolean
  /** N-6: where the rows open. `popover` (default) = the popover-or-sheet
   *  pair; `inline` = in the host's flow under the trigger, for a host that
   *  already is a surface (a dialog window, a phone form sheet). */
  presentation?: ComboboxPresentation
  /** N-14: where INLINE rows go — `rowSlot` = the row host's slot under the
   *  whole row (`InlinePickerRow`), `underTrigger` = the host's flow under
   *  the trigger. Unset = `rowSlot` inside a row host, else `underTrigger`.
   *  `Picker` passes the resolved `pickerPlacement` body. */
  inlineBody?: `rowSlot` | `underTrigger`
  /** Extra classes on the SURFACE (the popover panel). `className` styles the
   *  trigger, which a `renderTrigger` caller owns and styles itself — so a
   *  host that builds its own trigger has no other way to size the panel it
   *  opens (the icon grid is wider than any of the four widths). Applied
   *  after `width`, so `w-auto` can hug a fixed-size body. The sheet arm is
   *  the screen and ignores it. */
  surfaceClassName?: string
  disabled?: boolean
  "data-testid"?: string
}

type ComboboxProps<TValue extends string> = ComboboxListProps<TValue> &
  ComboboxShellProps<TValue>

/** The picker BODY — search field, rows, footer — with no popover around it.
 *  `Combobox` renders this inside its content; an inline host renders it on
 *  its own. */
function ComboboxList<TValue extends string>(props: ComboboxListProps<TValue>) {
  const {
    options,
    renderOption,
    searchable = true,
    placeholder,
    leading,
    inputVariant,
    emptyText = `No results`,
    query,
    onQueryChange,
    shouldFilter,
    loading = false,
    error,
    footer,
    header,
    onListKeyDown,
    panel,
    className,
    listClassName,
  } = props
  // The rows' height = `--menu-item-height` (styles.css: touch 48px below
  // md, pointer 36px from md up), so the placeholder matches it.
  const isMobile = useIsMobile()

  if (panel !== undefined && panel !== null) {
    return (
      <div
        data-slot="combobox-panel"
        className={cn(`min-h-0 flex-1 overflow-y-auto`, className)}
      >
        {panel}
      </div>
    )
  }

  const selection = resolveSelection(props)
  const { multiple, noneLabel, noneMarked } = selection
  // #EXP-2161: rows with a `section` sit under its heading, in first-seen order.
  const plain = options.filter((option) => option.section === undefined)
  const sections: { title: string; options: PickerItem<TValue>[] }[] = []
  for (const option of options) {
    if (option.section === undefined) continue
    const run = sections.find((section) => section.title === option.section)
    if (run) run.options.push(option)
    else sections.push({ title: option.section, options: [option] })
  }

  const renderRow = (option: PickerItem<TValue>) => {
    const state = selection.stateOf(option)
    const isSelected = state === `selected`
    return (
      <CommandItem
        key={option.value}
        value={option.value}
        keywords={pickerItemKeywords(option)}
        disabled={selection.isDisabled(option)}
        aria-pressed={
          multiple
            ? state === `indeterminate`
              ? `mixed`
              : isSelected
            : undefined
        }
        data-picked={pickedAttr(multiple, state)}
        className={cn(
          `flex items-center gap-2.5`,
          pickedRowClass(multiple, state)
        )}
        onSelect={() => selection.pick(option)}
      >
        {renderOption ? (
          renderOption(option, { selected: isSelected })
        ) : (
          <PickerItemBody item={option} />
        )}
        {!multiple && <SelectionCheck state={state} />}
      </CommandItem>
    )
  }

  return (
    <Command
      data-slot="combobox-list"
      shouldFilter={shouldFilter}
      // With no search field nothing inside is tabbable, so the popover's
      // focus scope would settle on its own container and cmdk's ↑/↓/Enter
      // handler (on this root) would never run. Making the root itself
      // focusable keeps the key owner where the field would have been.
      tabIndex={searchable ? undefined : 0}
      // The sheet arm drops `className` on the content, so the height chain
      // has to start here or a capped popover never lets the list shrink.
      className={cn(`min-h-0 flex-1`, className)}
      onKeyDownCapture={
        onListKeyDown
          ? (event) => {
              const active = event.currentTarget.querySelector<HTMLElement>(
                `[cmdk-item][data-selected="true"]`
              )
              onListKeyDown(event, active?.getAttribute(`data-value`) ?? null)
            }
          : undefined
      }
    >
      {searchable && (
        <CommandInput
          leading={leading}
          variant={inputVariant}
          placeholder={placeholder ?? `Search…`}
          value={query}
          onValueChange={onQueryChange}
        />
      )}
      {header !== undefined && header !== null ? (
        <div data-slot="combobox-header" className="shrink-0">
          {header}
        </div>
      ) : null}
      <CommandList className={cn(`min-h-0 flex-1`, listClassName)}>
        {loading ? (
          <SkeletonRows rowHeight={isMobile ? MENU_ROW_HEIGHT.touch : MENU_ROW_HEIGHT.pointer} />
        ) : null}
        {!loading && error ? (
          <div
            data-slot="combobox-error"
            className="px-3 py-2 text-sm text-muted-foreground"
          >
            {error}
          </div>
        ) : null}
        {!loading && !error ? (
          <>
            {/* cmdk decides WHEN (no row survives the filter); the shared
                list-size line decides how it reads (EXP-1274). */}
            <CommandEmpty className="">
              <ListEmpty>{emptyText}</ListEmpty>
            </CommandEmpty>
            {(noneLabel !== undefined || plain.length > 0 || sections.length === 0) && (
            <CommandGroup>
              {noneLabel !== undefined && (
                // No `value`: cmdk derives it from the row's own text, so the
                // sentinel values this retires never come back as strings.
                <CommandItem
                  data-combobox-none="true"
                  keywords={[noneLabel]}
                  className="flex items-center gap-2.5"
                  onSelect={() => selection.pickNone()}
                >
                  <span className="min-w-0 flex-1 truncate text-sm">
                    {noneLabel}
                  </span>
                  <SelectionCheck
                    state={noneMarked ? `selected` : `unselected`}
                  />
                </CommandItem>
              )}
              {plain.map(renderRow)}
            </CommandGroup>
            )}
            {sections.map((section) => (
              <CommandGroup key={section.title} heading={section.title}>
                {section.options.map(renderRow)}
              </CommandGroup>
            ))}
          </>
        ) : null}
      </CommandList>
      {footer !== undefined && footer !== null ? (
        <div
          data-slot="combobox-footer"
          className="shrink-0 border-t border-glass-stroke"
        >
          {footer}
        </div>
      ) : null}
    </Command>
  )
}

function Combobox<TValue extends string>(props: ComboboxProps<TValue>) {
  const {
    mobileTitle,
    triggerVariant = `pill`,
    triggerLabel,
    renderTrigger,
    presentation = `popover`,
    inlineBody,
    width = `md`,
    align = triggerVariant === `row` ? `end` : `start`,
    open: openProp,
    onOpenChange,
    hideTrigger = false,
    surfaceClassName,
    disabled = false,
    className,
    options,
  } = props
  const testId = props[`data-testid`]

  const [uncontrolledOpen, setUncontrolledOpen] = React.useState(false)
  const open = disabled ? false : (openProp ?? uncontrolledOpen)
  const setOpen = (next: boolean) => {
    if (disabled) {
      return
    }
    if (openProp === undefined) {
      setUncontrolledOpen(next)
    }
    onOpenChange?.(next)
  }

  // N-14: an inline picker in a row host discloses into the row's ONE slot;
  // opening another picker of the row folds this one.
  const inline = presentation === `inline`
  const row = React.useContext(InlinePickerRowContext)
  const inSlot = inline && row !== null && (inlineBody ?? `rowSlot`) === `rowSlot`
  const slotId = React.useId()
  const setOpenRef = React.useRef(setOpen)
  setOpenRef.current = setOpen
  React.useLayoutEffect(() => {
    if (!inSlot || !row) return
    if (open) row.claim(slotId)
    else row.release(slotId)
  }, [inSlot, open, slotId])
  // Only a CHANGE of the slot's owner folds this picker: on its own opening
  // render the slot still names the previous owner.
  const slotOwner = row?.openId ?? null
  const lastSlotOwner = React.useRef(slotOwner)
  React.useLayoutEffect(() => {
    const previous = lastSlotOwner.current
    lastSlotOwner.current = slotOwner
    if (previous === slotOwner) return
    if (inSlot && open && slotOwner !== null && slotOwner !== slotId) {
      setOpenRef.current(false)
    }
  }, [inSlot, open, slotOwner, slotId])
  React.useEffect(
    () => () => {
      row?.release(slotId)
    },
    [row?.release, slotId]
  )

  // Escape and a click outside fold the inline rows. Escape is caught on the
  // WINDOW's capture phase, ahead of the dialog's own document listener, so
  // it folds the rows instead of closing the host.
  const triggerRef = React.useRef<HTMLElement | null>(null)
  const bodyRef = React.useRef<HTMLDivElement | null>(null)
  React.useEffect(() => {
    if (!inline || !open) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== `Escape`) return
      event.stopPropagation()
      event.preventDefault()
      setOpenRef.current(false)
    }
    // A CLICK (not a pointerdown): the rows folding would move what sits
    // under them before the button comes up, losing the click on another
    // pin; on a click, this fold and the other pin's opening land together.
    const onClickOutside = (event: MouseEvent) => {
      const target = event.target as Node | null
      if (!target) return
      if (triggerRef.current?.contains(target)) return
      if (bodyRef.current?.contains(target)) return
      setOpenRef.current(false)
    }
    window.addEventListener(`keydown`, onKey, true)
    document.addEventListener(`click`, onClickOutside, true)
    return () => {
      window.removeEventListener(`keydown`, onKey, true)
      document.removeEventListener(`click`, onClickOutside, true)
    }
  }, [inline, open])

  const selectedValues = selectedValuesOf(props)
  const selectedSet = new Set<string>(selectedValues)
  const selectedOptions = options.filter((option) =>
    selectedSet.has(option.value)
  )
  const summary = pickerSummary(
    selectedOptions.map((option) =>
      typeof option.label === `string` ? option.label : option.value
    ),
    triggerLabel ?? mobileTitle
  )
  const nothingPicked = selectedValues.length === 0

  // Single select is one pick and done; a multi select is a batch, so it stays
  // open across toggles.
  const listProps: ComboboxListProps<TValue> = isMultiple(props)
    ? { ...props, onChange: props.onChange }
    : {
        ...props,
        onChange: (value: TValue | null) => {
          props.onChange(value)
          setOpen(false)
        },
      }

  // The word an `inline` picker is, and the value a `row` trails with: the
  // picked option's own label NODE (an action's icon flows inline with its
  // name), not the string summary — these two arms are single-select rows
  // of a form, never a multi summary.
  const picked = selectedOptions[0]
  const PickedGlyph = picked?.icon

  if (triggerVariant === `inline` && options.length <= 1) {
    // One option is not a choice: the sentence just says it. Nothing picked
    // and one option still reads as that option — there is nothing else.
    const word = picked ?? options[0]
    const WordGlyph = word?.icon
    return (
      <span
        data-slot="combobox-inline-word"
        data-testid={testId}
        className={cn(PICKER_INLINE_WORD, className)}
        title={mobileTitle}
      >
        {WordGlyph && <WordGlyph aria-hidden className="size-3.5 shrink-0" />}
        {word ? word.label : (triggerLabel ?? mobileTitle)}
      </span>
    )
  }

  const trigger = renderTrigger ? (
    renderTrigger({ selected: selectedOptions, summary, open })
  ) : (
    <PickerTrigger
      variant={triggerVariant}
      label={mobileTitle}
      placeholder={triggerLabel}
      // The `inline` word and the `row` value are the picked option's own
      // label NODE (an action's icon flows inline with its name); `pill` and
      // `field` are single OR multi, so they take the string summary.
      value={
        triggerVariant === `inline` || triggerVariant === `row`
          ? picked?.label
          : nothingPicked
            ? undefined
            : summary
      }
      icon={triggerVariant === `inline` ? PickedGlyph : undefined}
      disabled={disabled}
      className={className}
    />
  )

  // N-6: the INLINE presentation — the body in the host's flow under the
  // trigger, no popover and no sheet. For a host that is already a surface
  // and cannot afford a second one (a dialog window on the IDE, a sheet of
  // form rows on a phone): the trigger discloses the same rows below
  // itself, the host grows with them, a single pick folds them away again.
  // The rows are the primitive's rows (`ComboboxList`) under the same
  // markers, so every assertion on a picker holds here too.
  //
  // N-14: the COLLAPSED trigger never changes — the wrapper is `contents`,
  // so the trigger renders at its intrinsic size exactly as the popover
  // trigger does. Opened, the rows go into the row host's slot under the
  // whole row (`rowSlot`), or directly under the trigger at the host's width.
  if (inline) {
    const body = open ? (
      <div
        ref={bodyRef}
        data-slot="combobox-inline-body"
        data-inline-body={inSlot ? `rowSlot` : `underTrigger`}
        data-testid={testId}
        className={cn(
          `mt-1 flex max-h-72 min-h-0 w-full flex-col overflow-hidden border-t border-border/50 pt-1`,
          surfaceClassName
        )}
      >
        <ComboboxList {...listProps} className={undefined} />
      </div>
    ) : null
    return (
      <span
        data-slot="combobox-inline"
        data-state={open ? `open` : `closed`}
        className="contents"
      >
        {!hideTrigger && (
          <Slot.Root
            ref={triggerRef}
            aria-expanded={open}
            data-state={open ? `open` : `closed`}
            onClick={() => setOpen(!open)}
          >
            {trigger}
          </Slot.Root>
        )}
        {body && inSlot
          ? row?.slot
            ? createPortal(body, row.slot)
            : null
          : body}
      </span>
    )
  }

  return (
    <MobilePopover open={open} onOpenChange={setOpen}>
      {!hideTrigger && (
        <MobilePopoverTrigger asChild disabled={disabled}>
          {trigger}
        </MobilePopoverTrigger>
      )}
      <MobilePopoverContent
        align={align}
        collisionPadding={12}
        mobileTitle={mobileTitle}
        data-testid={testId}
        className={cn(
          `flex max-h-(--radix-popover-content-available-height) flex-col overflow-hidden p-0`,
          WIDTH_CLASS[width],
          surfaceClassName
        )}
      >
        <ComboboxList {...listProps} className={undefined} />
      </MobilePopoverContent>
    </MobilePopover>
  )
}

export { Combobox, ComboboxList, WIDTH_CLASS as COMBOBOX_WIDTH_CLASS }
export type {
  ComboboxListProps,
  ComboboxPresentation,
  ComboboxProps,
  ComboboxSelection,
  ComboboxWidth,
}
