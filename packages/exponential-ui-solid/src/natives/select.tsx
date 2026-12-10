// FEED-128 (React's natives/select.tsx; contract §3 Select = the combobox;
// a11y.json Select). A plain single Select is Radix's Select on React
// (arrows, type-ahead, Home/End built in); here the same DOM and keyboard
// model hand-rolled: the trigger (role=combobox, aria-controls the content
// id, `data-state`, `data-placeholder`), inside a <form> Radix's hidden
// native <select>, and when open the popper wrapper + the listbox content
// whose items take focus (`data-highlighted`). `searchable` and/or
// `multiple` is the COMBOBOX (Radix's Popover on React): a trigger opening a
// listbox; with `searchable` the filter field keeps focus and drives the
// active option through aria-activedescendant, typing fires `search
// {query}` (150 ms debounce). Options come from the `options` prop
// (bindable: the host refills the bound path on `search`, the async
// source), or from the host's `optionSource(source, query)` when `source`
// names a host list. Local filtering applies only to inline, unbound
// options. `emptyText` (default `$string.noResults`) shows when nothing
// matches. #EXP-1629: React's `row` trigger parts and value-anchored popup,
// `align` / `popupWidth`, the value + chevron `button` part (its hover is
// theirs too), the opening at the top with the cursor on the first enabled
// option (a `multiple` one's on its first chosen), the list's bottom fade, item `hover` = the cursor,
// `selected` = chosen; an option's `trailing` after its label in the popup
// row only, `open` as the popup opens. #EXP-1765, React's: the `pill`
// trigger (no label part, `aria-label`, `Select.dropdown`) and its popup, no
// cursor when the pointer opened it, `loading`'s Skeleton rows, `mono`
// options' trailing run, `searchPlaceholder`, the `searchIcon` part.
// #EXP-1764: a `triggerIcon` row's `valueIcon` (the chosen option's `icon`)
// before its value.
// #EXP-2625 (React's; fixtures/select-picker.json, the rules =
// src/select-picker.ts): search past 8 options, a `multiple` Select's
// presets + the Menu's hairline, the checked preset's trigger label, the
// `itemAvatar` column, the phone sheet (`createMenuSheet`) with `done`.
// #EXP-2628 (React's): the sheet's `title`, the `create` row
// (`selectCreateRow`, fires `create {query}`), an option's `identifier`
// (the Menu's) and the local filter `selectOptionMatches`.
// #EXP-2668 (fixtures/select-picker.json (12)/(13)): the `subtle` trigger
// (the pill's parts, a single Select's chosen `icon` first) and `readOnly`:
// the trigger's parts at rest, no chevron, static text named by
// `selectReadOnly`, never opening.

import { For, Show, createEffect, createMemo, createSignal, createUniqueId, on, onCleanup, onMount, untrack, type Accessor, type JSX } from "solid-js"
import { boundPath, propColor, firstEnabledIndex, listMoreBelow, openingCursorIndex, revealOption, selectClearSize, selectItemJoins, selectLoadingNode, selectOpensWithoutCursor, selectPopupGeometry, selectSectionHeading, selectSectionOrder } from "@exponential_app/eui/web"
import { nativeRecipeProps, resolveRecipe, selectAvatars, selectCreateRow, selectOptionMatches, selectPresetPress, selectPresetStates, selectReadOnly, selectShowsSearch, selectTriggerText, type SelectPreset, type UiNode } from "@exponential_app/eui"
import { useSurfaceContext } from "../context"
import { DEBOUNCE_MS } from "../inputs"
import { FieldErrors, createField, joinIds, type FieldState } from "../form"
import { IconGlyph } from "../icons"
import { NodeView, createRootProps, type NativeProps } from "../node-view"
import { ButtonNative } from "./actions"
import { AvatarNative } from "./media"
import { createMenuSheet } from "./overlays"
import { createBoundState } from "./bound"
import { bool, BuiltinIcon, css, objects, parts, str, TextPart, type PartFn } from "./shared"
import { createDragToDismiss, createListNavigation, dismissable, findNextItem, mountIn, NativeSelect, OPEN_KEYS, popperWrapper, radixTypeahead, SELECTION_KEYS } from "../behaviors"

export interface SelectOption {
  label: string
  /** #EXP-2625: the trigger's text once chosen (`Acme › Web`). */
  selectedLabel?: string
  value: string
  icon?: string
  disabled?: boolean
  /** #EXP-1629: reads on after the label in the popup row (`main · default`). */
  trailing?: string
  /** #EXP-1765: the label in the mono type, the `trailing` its own muted run. */
  mono?: boolean
  /** #EXP-1629: a muted second line under the label (the IDE picker's `Offline`). */
  description?: string
  /** #EXP-1629: the glyph's tint (`$color.<name>`, or the host's colour). */
  iconColor?: string
  /** #EXP-1629: a small muted run at the row's end (web's picker hint). */
  hint?: string
  /** #EXP-2161: the heading its run of options sits under (web's picker group). */
  section?: string
  /** #EXP-2625: the row's avatar picture (any `image` key = the avatar column). */
  image?: string
  /** #EXP-2628: a mono id leading the label (`EXP-12`); the search matches it. */
  identifier?: string
}

/** #EXP-2628: an option's mono `identifier` leading its label (the Menu's
 *  `identifier` part and recipe; `at` = its dump id; React's). */
const ItemIdentifier = (p: { o: SelectOption; at: string; menuPart: PartFn }) => (str(p.o.identifier) ? <span {...p.menuPart(`identifier`)} data-xui-id={p.at}>{str(p.o.identifier)}</span> : null)

/** #EXP-2161: the `sectionHeading` over option `i` of the (section-ordered)
 *  `list`: web's picker group heading, never an option (React's). */
const SectionHeading = (props: { list: SelectOption[]; i: number; part: PartFn }) => {
  const heading = () => selectSectionHeading(props.list, props.i)
  return <Show when={heading() !== undefined}><div {...props.part(`sectionHeading`)} role="presentation">{heading()}</div></Show>
}

/** #EXP-1629: an option's `trailing` after its label, one space apart (the
 *  item's own style); #EXP-1765: a `mono` option's is its own run instead. */
const trailingText = (o: SelectOption) => (str(o.trailing) && !bool(o.mono) ? ` ${str(o.trailing)}` : ``)

/** #EXP-1765: a `mono` option's `trailing` run (muted, the sans type, the item's gap apart). */
const TrailingRun = (p: { o: SelectOption }) => (bool(p.o.mono) && str(p.o.trailing) ? <span class="xui-Select-trailing" aria-hidden="true">{str(p.o.trailing)}</span> : null)

const asList = (raw: unknown): string[] => (Array.isArray(raw) ? raw.map(String) : raw === undefined || raw === null || raw === `` ? [] : String(raw).split(`,`))

// ---------------------------------------------------------------------------
// Select
// ---------------------------------------------------------------------------

interface SelectState {
  /** #EXP-1764: the chosen option's icon before the row's value (`triggerIcon`). */
  ValueIcon: () => JSX.Element
  part: PartFn
  id: string
  listId: string
  multiple: () => boolean
  searchable: () => boolean
  placeholder: () => string
  options: () => SelectOption[]
  value: () => string | string[]
  commit: (next: string | string[]) => void
  open: () => boolean
  setOpen: (open: boolean) => void
  query: () => string
  setQuery: (q: string) => void
  disabled: () => boolean
  setTrigger: (el: HTMLButtonElement) => void
  trigger: () => HTMLButtonElement | undefined
  source: () => string
  localFilter: () => boolean
  field: FieldState
  /** #EXP-1629: the `row` trigger's label (inside it), its glyph slot and the popup geometry. */
  rowLabel: () => JSX.Element
  spacer: () => JSX.Element
  /** A `description`: a row's trailing `control` column (around the value and chevron); the trigger's describedby. */
  End: (p: { children: JSX.Element }) => JSX.Element
  describedBy: () => string | undefined
  /** The value box (a row popup's anchor). */
  setValueEl: (el: HTMLElement) => void
  valueEl: () => HTMLElement | undefined
  chevronSlot: () => string
  /** The row value button's hover (`End` wraps the value and chevron in it), lent to what it holds. */
  inButton: () => string | false
  geometry: (triggerWidthVar: string) => ReturnType<typeof selectPopupGeometry>
  /** #EXP-1765: a pill's label names its trigger. */
  ariaLabel: () => string | undefined
  /** Did the pointer open the popup (a pill then opens with no cursor)? */
  byPointer: { current: boolean }
  bare: () => boolean
  loading: () => boolean
  skeleton: () => NativeProps[`node`]
  searchPlaceholder: () => string
  /** The node's resolved props (#EXP-1765: the clear button's recipe). */
  props: () => Record<string, unknown>
  /** #EXP-2625: the Drawer parts while the popup is the phone sheet, else null. */
  sheet: () => PartFn | null
  /** #EXP-2625: the Menu's parts (the presets' `separator`; #EXP-2628: an option's `identifier`). */
  menuPart: PartFn
  /** #EXP-2628: the node's `emit` (the create row's `create`). */
  emit: NativeProps[`emit`]
}

export function SelectNative(props: NativeProps): JSX.Element {
  const part = parts(props)
  const ctx = useSurfaceContext()
  const id = createUniqueId()
  const listId = `${id}-list`
  const multiple = () => bool(props.props.multiple)
  const placeholder = () => str(props.props.placeholder) || ctx.t(`choose`)
  const raw = () => props.props.value
  const [value, setValue] = createBoundState<string | string[]>(() => props.node, () => props.scope, `value`, () => (multiple() ? asList(raw()) : str(raw())))
  const [trigger, setTrigger] = createSignal<HTMLButtonElement>()
  const f = createField({ node: () => props.node, domId: () => props.domId, props: () => props.props, value, focusEl: trigger })
  const disabled = () => bool(props.props.disabled) || Boolean(f.form?.disabled)
  // #EXP-2625: `open` is bindable (a host opens it: a shortcut).
  const [open, setOpenBound] = createBoundState<boolean>(() => props.node, () => props.scope, `open`, () => bool(props.props.open))
  // #EXP-2668: a `readOnly` Select never opens (an `open` write is ignored).
  const readOnly = () => bool(props.props.readOnly)
  const setOpen = (next: boolean) => setOpenBound(next)
  const [query, setQuery] = createSignal(``)
  const source = () => str(props.props.source)
  const optionsBound = () => boundPath(props.node.props, `options`, props.scope) !== undefined
  const [sourced, setSourced] = createSignal<SelectOption[] | null>(null)
  const inline = createMemo(() => objects<SelectOption>(props.props.options))
  // #EXP-2161: the unsectioned options first, then each section's run.
  const options = createMemo(() => selectSectionOrder(sourced() ?? inline()))
  // #EXP-2625: the filter field shows past `SELECT_SEARCH_AFTER` options too;
  // #EXP-2628: a `createLabel` shows it (the create row reads its query).
  const searchable = () => selectShowsSearch(bool(props.props.searchable) || str(props.props.createLabel) !== ``, options().length)
  // #EXP-2625: on a touch phone the popup is the Menu's bottom sheet.
  const sheet = createMenuSheet(() => props.node)
  const menuPart = parts({
    get node() {
      return { ...props.node, component: `Menu`, recipe: undefined }
    },
    props: {},
  })
  // Every optionSource request is numbered; a response that is not the
  // latest one is dropped (an older query resolving last must not win).
  let request = 0
  const askSource = (q: string) => {
    const src = untrack(source)
    const host = untrack(() => ctx.host)
    if (!src || !host.optionSource) return
    const mine = ++request
    const r = host.optionSource(src, q)
    const take = (list: SelectOption[] | null | undefined) => {
      if (mine === request) setSourced(objects<SelectOption>(list))
    }
    if (r && typeof (r as Promise<SelectOption[]>).then === `function`) void (r as Promise<SelectOption[]>).then(take, () => undefined)
    else take(r as SelectOption[])
  }
  onCleanup(() => request++)
  const commit = (next: string | string[]) => {
    const r = untrack(raw)
    const out = untrack(multiple) && !Array.isArray(r) && typeof r === `string` ? (next as string[]).join(`,`) : next
    setValue(next, out)
    f.change(out)
    f.touch()
    void props.emit(`change`, { value: out }, { value: out })
  }

  // #EXP-1629: `open` as the popup opens (the IDE picker's lazy fetch).
  createEffect(
    on(open, (o) => {
      if (o && !untrack(readOnly)) void props.emit(`open`)
    }, { defer: true })
  )

  // `search {query}` debounced; a host source answers the same query.
  createEffect(
    on([query, open, searchable, source], ([q, o, s]) => {
      if (!s || !o || untrack(readOnly)) return
      const t = setTimeout(() => {
        void props.emit(`search`, { query: q })
        askSource(q)
      }, DEBOUNCE_MS)
      onCleanup(() => clearTimeout(t))
    })
  )
  createEffect(
    on([source, () => ctx.host, searchable], ([src, host, s]) => {
      if (!src || !host.optionSource || s) return
      askSource(``)
    })
  )

  const row = () => str(props.props.triggerVariant) === `row`
  // #EXP-1765: a `pill` shows no label (it names the trigger) and no hint;
  // #EXP-1778: nor does a `button` (the same parts, an outline button);
  // #EXP-1629: nor an `inline` one (the same parts, no chrome);
  // #EXP-2668: nor a `subtle` one (a context row's quiet trigger).
  const pill = () => [`pill`, `button`, `inline`, `subtle`].includes(str(props.props.triggerVariant))
  // A `description`: under a field trigger; in a row UNDER the label (the
  // `labels` column), the value and chevron in the trailing `control`.
  const description = () => str(props.props.description)
  const described = () => row() && description() !== ``
  const rowLabel = () =>
    !row() ? null : described() ? (
      <div {...part(`labels`)}>
        <TextPart part={part(`label`)} text={props.props.label} />
        <TextPart part={part(`description`)} text={description()} id={`${id}-d`} />
      </div>
    ) : (
      <TextPart part={part(`label`)} text={props.props.label} />
    )
  const spacer = () => (row() && !described() ? <span class="xui-Select-spacer" aria-hidden="true" /> : null)
  // #EXP-1629: the row's value button lends its hover to what it holds.
  const [buttonHover, setButtonHover] = createSignal(false)
  const inButton = () => row() && buttonHover() && `hover`
  const button = (children: JSX.Element) =>
    row() ? (
      <span {...part(`button`)} onPointerEnter={() => setButtonHover(true)} onPointerLeave={() => setButtonHover(false)}>
        {children}
      </span>
    ) : (
      children
    )
  const End = (p: { children: JSX.Element }) => (
    <Show when={described()} fallback={button(p.children)}>
      <div {...part(`control`)}>{button(p.children)}</div>
    </Show>
  )
  const describedBy = () => joinIds(!pill() && description() && `${id}-d`, f.describedBy)
  // #EXP-1764: `triggerIcon`: the chosen option's `icon` leads the row's value
  // (a `button`'s and, #EXP-2668, a `subtle` one's always).
  const chosenIcon = () => (((row() && bool(props.props.triggerIcon)) || [`button`, `subtle`].includes(str(props.props.triggerVariant))) && !multiple() ? str(options().find((o) => o.value === str(value()))?.icon) : ``)
  const ValueIcon = () => (
    <Show when={chosenIcon()} keyed>
      {(name) => <IconGlyph icons={ctx.host.icons} name={name} {...part(`valueIcon`, inButton())} style={propColor(options().find((o) => o.value === str(value()))?.iconColor) ? { color: propColor(options().find((o) => o.value === str(value()))?.iconColor) } : undefined} />}
    </Show>
  )
  const [valueEl, setValueEl] = createSignal<HTMLElement>()
  const chevronSlot = () => (row() ? `Select.chevron` : pill() ? `Select.dropdown` : `Select.trigger`)
  const geometry = (triggerWidthVar: string) => selectPopupGeometry(props.props, triggerWidthVar)
  const ariaLabel = () => (pill() ? str(props.props.label) || undefined : undefined)
  const byPointer = { current: false }
  const bare = () => selectOpensWithoutCursor(untrack(() => props.props), byPointer.current)
  const loading = () => bool(props.props.loading)
  const skeleton = createMemo(() => selectLoadingNode(props.node.id))
  const searchPlaceholder = () => str(props.props.searchPlaceholder) || ctx.t(`search`)
  const state: SelectState = { ValueIcon, part, id, listId, multiple, searchable, placeholder, options, value, commit, open, setOpen, query, setQuery, disabled, setTrigger, trigger, source, localFilter: () => !optionsBound() && !source(), field: f, rowLabel, spacer, End, describedBy, setValueEl, valueEl, chevronSlot, inButton, geometry, ariaLabel, byPointer, bare, loading, skeleton, searchPlaceholder, props: () => props.props, sheet, menuPart, emit: props.emit }
  // #EXP-2668: what a `readOnly` trigger reads and its accessible name.
  const fixedInput = () => ({
      multiple: multiple(),
      options: options().map((o) => ({ value: o.value, label: str(o.label), ...(str(o.selectedLabel) ? { selectedLabel: str(o.selectedLabel) } : {}), disabled: bool(o.disabled) })),
      value: multiple() ? (value() as string[]) : str(value()) === `` && !options().some((o) => o.value === ``) ? [] : [str(value())],
      presets: multiple() ? objects<SelectPreset>(props.props.presets) : [],
      countLabel: str(props.props.countLabel) || null,
      placeholder: placeholder(),
      label: str(props.props.label) || null,
    })
  const fixed = createMemo(() => selectReadOnly(fixedInput()))
  // Nothing chosen (the text without a placeholder is empty): the `placeholder` part.
  const fixedEmpty = createMemo(() => selectReadOnly({ ...fixedInput(), placeholder: null }).text === ``)
  return (
    <Show when={!readOnly()} fallback={<ReadOnlyTrigger s={state} text={fixed().text} empty={fixedEmpty()} name={fixed().a11yName} tooltip={description()} rootProps={props.rootProps} label={!row() && !pill() ? props.props.label : undefined} rowLabel={row() ? props.props.label : undefined} />}>
    <div {...props.rootProps} data-source={source() || undefined}>
      <Show when={!row() && !pill()}>
        <TextPart part={part(`label`)} text={props.props.label} as="label" htmlFor={id} />
      </Show>
      <Show when={!multiple() && !searchable() && !sheet()} fallback={<Combobox s={state} emptyText={str(props.props.emptyText)} />}>
        <PlainSelect s={state} name={str(props.props.name, props.node.id)} emptyText={str(props.props.emptyText)} />
      </Show>
      <Show when={!row() && !pill()}>
        <TextPart part={part(`description`)} text={description()} id={`${id}-d`} />
      </Show>
      <FieldErrors part={part} field={f} />
    </div>
    </Show>
  )
}

/** #EXP-2668 (select-picker.json (13)): a `readOnly` Select = its trigger's
 *  parts at rest (the row's label, the value icon, the text) WITHOUT the
 *  chevron: static text (no button / combobox role, no tab stop, no hover,
 *  press or focus state, never opens), named `<label>: <text>`; a
 *  `description` is its tooltip. Not a disabled look. */
function ReadOnlyTrigger(p: { s: SelectState; text: string; empty: boolean; name: string; tooltip: string; rootProps: NativeProps[`rootProps`]; label: unknown; rowLabel: unknown }): JSX.Element {
  const s = p.s
  const part = s.part
  return (
    <div {...p.rootProps}>
      <Show when={p.label !== undefined}>
        <TextPart part={{ ...part(`label`), "aria-hidden": `true` }} text={p.label} />
      </Show>
      <span {...part(`trigger`)} role="group" data-readonly="" aria-label={p.name} title={p.tooltip || undefined} style={css({ pointerEvents: `none`, cursor: `default` })}>
        <Show when={p.rowLabel !== undefined}>
          <TextPart part={{ ...part(`label`), "aria-hidden": `true` }} text={p.rowLabel} />
          <span class="xui-Select-spacer" aria-hidden="true" />
        </Show>
        <s.ValueIcon />
        <span {...part.with(p.empty ? `placeholder` : `value`, { disabled: false })} aria-hidden="true">{p.text}</span>
      </span>
    </div>
  )
}

function PlainSelect(props: { s: SelectState; name: string; emptyText: string }): JSX.Element {
  const ctx = useSurfaceContext()
  const s = props.s
  const part = s.part
  const contentId = createUniqueId()
  const current = () => (s.value() as string) || undefined
  const chosen = () => s.options().find((o) => o.value === s.value())
  const enabled = () => s.options().filter((o) => !bool(o.disabled))
  const [inForm, setInForm] = createSignal(false)
  onMount(() => setInForm(Boolean(s.trigger()?.closest(`form`))))
  let pointerType = `touch`
  let downAt: { x: number; y: number } | null = null
  // #EXP-1765: a pointer-opened pill opens with no cursor (the content keeps focus).
  let bare = false
  const typeahead = radixTypeahead((search) => {
    const items = enabled()
    const next = findNextItem(items.map((o) => ({ label: str(o.label), o })), search, items.map((o) => ({ label: str(o.label), o })).find((i) => i.o.value === current()))
    if (next) s.commit(next.o.value)
  })
  const openUp = (e?: PointerEvent | MouseEvent) => {
    if (!s.disabled()) {
      s.byPointer.current = Boolean(e)
      bare = s.bare()
      s.setOpen(true)
      typeahead.reset()
    }
    if (e) downAt = { x: Math.round(e.pageX), y: Math.round(e.pageY) }
  }
  // Radix keys the native select by its option values (a new option list
  // remounts it).
  const optionKey = createMemo(() => s.options().map((o) => o.value).join(`;`))
  return (
    <>
      <button
        type="button"
        role="combobox"
        aria-controls={contentId}
        aria-expanded={s.open()}
        aria-autocomplete="none"
        dir={ctx.direction}
        data-state={s.open() ? `open` : `closed`}
        disabled={s.disabled()}
        data-disabled={s.disabled() ? `` : undefined}
        data-placeholder={current() === undefined ? `` : undefined}
        ref={s.setTrigger}
        id={s.id}
        {...part(`trigger`, s.open() && `open`, s.disabled() && `disabled`, s.field.invalid && `invalid`)}
        aria-invalid={s.field.invalid || undefined}
        aria-describedby={s.describedBy()}
        aria-label={s.ariaLabel()}
        onClick={(e) => {
          e.currentTarget.focus()
          if (pointerType !== `mouse`) openUp(e)
        }}
        onPointerDown={(e) => {
          pointerType = e.pointerType
          const target = e.target as HTMLElement
          if (target.hasPointerCapture?.(e.pointerId)) target.releasePointerCapture(e.pointerId)
          if (e.button === 0 && e.ctrlKey === false && e.pointerType === `mouse`) {
            openUp(e)
            e.preventDefault()
          }
        }}
        onKeyDown={(e) => {
          const typing = typeahead.search !== ``
          const modifier = e.ctrlKey || e.altKey || e.metaKey
          if (!modifier && e.key.length === 1) typeahead.type(e.key)
          if (typing && e.key === ` `) return
          if (OPEN_KEYS.includes(e.key)) {
            openUp()
            e.preventDefault()
          }
        }}
      >
        {s.rowLabel()}
        {s.spacer()}
        <s.End>
          <s.ValueIcon />
          <span ref={s.setValueEl}>
            {chosen() ? <span {...part.with(`value`, { disabled: s.disabled() }, s.inButton())} style={css({ pointerEvents: `none` })}>{str(chosen()!.selectedLabel) || str(chosen()!.label)}</span> : <span {...part.with(`placeholder`, { disabled: s.disabled() }, s.inButton())}>{s.placeholder()}</span>}
          </span>
          <BuiltinIcon slot={s.chevronSlot()} part={part(`chevron`, s.inButton())} />
        </s.End>
      </button>
      <Show when={inForm() ? `${optionKey()}#` : false} keyed>
        {(_key) => <NativeSelect name={props.name} value={current()} disabled={s.disabled()} options={s.options()} onChange={(v) => s.commit(v)} />}
      </Show>
      <Show when={s.open()}>
        <PlainSelectContent s={s} contentId={contentId} current={current} emptyText={props.emptyText} downAt={() => downAt} clearDownAt={() => (downAt = null)} bare={bare} />
      </Show>
    </>
  )
}

function PlainSelectContent(props: { s: SelectState; contentId: string; current: () => string | undefined; emptyText: string; downAt: () => { x: number; y: number } | null; clearDownAt: () => void; bare: boolean }): JSX.Element {
  const ctx = useSurfaceContext()
  const s = props.s
  const part = s.part
  let content: HTMLElement | undefined
  let viewport: HTMLDivElement | undefined
  const items: HTMLElement[] = []
  const [focused, setFocused] = createSignal(-1)
  const close = () => s.setOpen(false)
  const pick = (o: SelectOption) => {
    if (bool(o.disabled)) return
    // VAPP-146: "" is an ordinary value: compare with the value itself, not `current()` (undefined for "").
    if (o.value !== (s.value() as string)) s.commit(o.value)
    close()
  }
  // #EXP-1765: while `loading` the list holds the skeleton, no option.
  const shownOptions = () => (s.loading() ? [] : s.options())
  const enabledNodes = () => items.filter((el, i) => el && i < shownOptions().length && !bool(shownOptions()[i]?.disabled))
  const focusFirstOf = (candidates: (HTMLElement | undefined)[]) => {
    const [first, ...rest] = items
    const [last] = rest.slice(-1)
    const previous = document.activeElement
    for (const c of candidates) {
      if (!c) continue
      if (c === previous) return
      c.scrollIntoView?.({ block: `nearest` })
      if (c === first && viewport) viewport.scrollTop = 0
      if (c === last && viewport) viewport.scrollTop = viewport.scrollHeight
      c.focus()
      if (document.activeElement !== previous) return
    }
  }
  // #EXP-1629: every opening is a fresh pick: the first enabled option, at the top.
  const firstNode = () => (props.bare ? undefined : items[firstEnabledIndex(shownOptions().length, (i) => bool(shownOptions()[i]?.disabled))])
  const [moreBelow, setMoreBelow] = createSignal(false)
  const measure = () => setMoreBelow(listMoreBelow(viewport))
  const typeahead = radixTypeahead((search) => {
    const opts = s.options()
    const list = enabledNodes().map((el) => ({ el, label: str(opts[items.indexOf(el)]?.label) }))
    const next = findNextItem(list, search, list.find((i) => i.el === document.activeElement))
    if (next) setTimeout(() => next.el.focus())
  })
  const onWindowClose = () => close()
  onMount(() => {
    window.addEventListener(`blur`, onWindowClose)
    window.addEventListener(`resize`, onWindowClose)
    // A pointerdown on the trigger opened it: a pointerup within 10 px is
    // not a pick.
    if (props.downAt() !== null) {
      let delta = { x: 0, y: 0 }
      const move = (e: PointerEvent) => {
        const at = props.downAt()
        delta = { x: Math.abs(Math.round(e.pageX) - (at?.x ?? 0)), y: Math.abs(Math.round(e.pageY) - (at?.y ?? 0)) }
      }
      const up = (e: PointerEvent) => {
        if (delta.x <= 10 && delta.y <= 10) e.preventDefault()
        else if (!content?.contains(e.target as Node)) close()
        document.removeEventListener(`pointermove`, move)
        props.clearDownAt()
      }
      document.addEventListener(`pointermove`, move)
      document.addEventListener(`pointerup`, up, { capture: true, once: true })
      onCleanup(() => {
        document.removeEventListener(`pointermove`, move)
        document.removeEventListener(`pointerup`, up, { capture: true })
      })
    }
  })
  onCleanup(() => {
    window.removeEventListener(`blur`, onWindowClose)
    window.removeEventListener(`resize`, onWindowClose)
    // Radix's FocusScope restores focus a task later (so the Enter that
    // picked never lands on the trigger as a click).
    const trigger = s.trigger()
    setTimeout(() => trigger?.focus({ preventScroll: true }))
  })
  dismissable({ layer: () => content, onDismiss: close, keepOnFocusOutside: true })
  const geometry = untrack(() => s.geometry(`--radix-select-trigger-width`))
  const wrapper = popperWrapper({
    anchor: () => (geometry.anchorValue ? (s.valueEl() ?? s.trigger()) : s.trigger()),
    sideOffset: geometry.sideOffset,
    alignOffset: geometry.alignOffset,
    inset: geometry.inset,
    align: geometry.align,
    collisionPadding: geometry.collisionPadding,
    onPlaced: () => {
      focusFirstOf([firstNode(), content])
      if (viewport) viewport.scrollTop = 0
      measure()
    },
    content: (placed, ref) => (
      <div
        data-side={placed().side}
        data-align={placed().align}
        role="listbox"
        id={props.contentId}
        data-state="open"
        dir={ctx.direction}
        tabindex={-1}
        {...part(`content`, `open`)}
        data-xui-overlay="Select"
        ref={(el) => {
          content = el
          ref(el)
        }}
        style={css({
          boxSizing: `border-box`,
          pointerEvents: `auto`,
          display: `flex`,
          flexDirection: `column`,
          outline: `none`,
          minWidth: geometry.minWidth,
          width: geometry.width,
          "--radix-select-content-transform-origin": `var(--radix-popper-transform-origin)`,
          "--radix-select-content-available-width": `var(--radix-popper-available-width)`,
          "--radix-select-content-available-height": `var(--radix-popper-available-height)`,
          "--radix-select-trigger-width": `var(--radix-popper-anchor-width)`,
          "--radix-select-trigger-height": `var(--radix-popper-anchor-height)`,
          animation: placed().positioned ? undefined : `none`,
        })}
        onContextMenu={(e) => e.preventDefault()}
        onKeyDown={(e) => {
          const modifier = e.ctrlKey || e.altKey || e.metaKey
          if (e.key === `Tab`) e.preventDefault()
          if (!modifier && e.key.length === 1) typeahead.type(e.key)
          if ([`ArrowUp`, `ArrowDown`, `Home`, `End`].includes(e.key)) {
            let candidates = enabledNodes()
            if ([`ArrowUp`, `End`].includes(e.key)) candidates = candidates.slice().reverse()
            if ([`ArrowUp`, `ArrowDown`].includes(e.key)) candidates = candidates.slice(candidates.indexOf(e.target as HTMLElement) + 1)
            setTimeout(() => focusFirstOf(candidates))
            e.preventDefault()
          }
        }}
      >
        <div class="xui-Select-body">
        <style>{`[data-radix-select-viewport]{scrollbar-width:none;-ms-overflow-style:none;-webkit-overflow-scrolling:touch;}[data-radix-select-viewport]::-webkit-scrollbar{display:none}`}</style>
        <div ref={viewport} data-radix-select-viewport="" role="presentation" style={css({ position: `relative`, flex: 1, overflow: `hidden auto` })} onScroll={measure}>
          {s.loading() ? <NodeView node={s.skeleton()} /> : s.options().length === 0 ? <div {...part(`empty`)}>{props.emptyText || ctx.t(`noResults`)}</div> : null}
          <For each={shownOptions()}>
            {(o, i) => {
              const textId = createUniqueId()
              const selected = () => o.value === props.current()
              const isFocused = () => focused() === i()
              const off = () => bool(o.disabled)
              let pointer = `touch`
              return (
                <>
                <SectionHeading list={shownOptions()} i={i()} part={part} />
                <div
                  role="option"
                  aria-labelledby={textId}
                  data-highlighted={isFocused() ? `` : undefined}
                  aria-selected={selected() && isFocused()}
                  data-state={selected() ? `checked` : `unchecked`}
                  aria-disabled={off() || undefined}
                  data-disabled={off() ? `` : undefined}
                  tabindex={off() ? undefined : -1}
                  {...part(`item`, o.value === s.value() && `selected`, off() && `disabled`, isFocused() && `hover`)}
                  data-mono={bool(o.mono) ? `` : undefined}
                  ref={(el) => (items[i()] = el)}
                  onFocus={() => setFocused(i())}
                  onBlur={() => setFocused((f) => (f === i() ? -1 : f))}
                  onClick={() => {
                    if (pointer !== `mouse`) pick(o)
                  }}
                  onPointerUp={(e) => {
                    if (!e.defaultPrevented && pointer === `mouse`) pick(o)
                  }}
                  onPointerDown={(e) => (pointer = e.pointerType)}
                  onPointerMove={(e) => {
                    pointer = e.pointerType
                    if (off()) content?.focus()
                    else if (pointer === `mouse`) e.currentTarget.focus({ preventScroll: true })
                  }}
                  onPointerLeave={(e) => {
                    if (e.currentTarget === document.activeElement) content?.focus()
                  }}
                  onKeyDown={(e) => {
                    if (typeahead.search !== `` && e.key === ` `) return
                    if (SELECTION_KEYS.includes(e.key)) pick(o)
                    if (e.key === ` `) e.preventDefault()
                  }}
                >
                  {o.icon ? <span {...part(`itemIcon`)} style={propColor(o.iconColor) ? { color: propColor(o.iconColor) } : undefined}><IconGlyph icons={ctx.host.icons} name={o.icon} /></span> : null}
                  <ItemIdentifier o={o} at={`${part.domId}.itemIdentifier.${i()}`} menuPart={s.menuPart} />
                  {str(o.description) ? (
                    <span {...part(`itemText`)}>
                      <span {...part(`itemLabel`)}><span id={textId}>{str(o.label)}</span>{trailingText(o)}</span>
                      <span {...part(`itemDescription`)}>{str(o.description)}</span>
                    </span>
                  ) : trailingText(o) ? (
                    <span>
                      <span id={textId}>{str(o.label)}</span>
                      {trailingText(o)}
                    </span>
                  ) : (
                    <span id={textId}>{str(o.label)}</span>
                  )}
                  <TrailingRun o={o} />
                  {str(o.hint) ? <span {...part(`itemHint`)}>{str(o.hint)}</span> : null}
                  <Show when={selected()}>
                    <span aria-hidden="true" {...part(`check`)} class={`${part(`check`).class as string} xui-Select-check`}>
                      <BuiltinIcon slot="Select.check" size={16} />
                    </span>
                  </Show>
                </div>
                </>
              )
            }}
          </For>
        </div>
        <Show when={moreBelow()}>
          <div {...part(`fade`)} aria-hidden="true" />
        </Show>
        </div>
      </div>
    ),
  })
  mountIn(ctx.portal ?? document.body, wrapper)
  return null
}

function Combobox(props: { s: SelectState; emptyText: string }): JSX.Element {
  const s = props.s
  const part = s.part
  const contentId = createUniqueId()
  const selected = () => {
    const v = s.value()
    return s.multiple() ? (v as string[]) : v ? [v as string] : []
  }
  const chosen = () => s.options().filter((o) => selected().includes(o.value))
  // #EXP-2625: a multiple Select's presets lead the list while the search
  // is empty (rows 0..P-1, then the options); a checked one names the pick.
  const presets = createMemo(() => (s.multiple() ? objects<SelectPreset>(s.props().presets) : []))
  const presetRows = createMemo(() => (!s.query().trim() && !s.loading() ? presets() : []))
  const presetStates = createMemo(() => selectPresetStates(presetRows(), s.options(), selected()))
  const P = () => presetRows().length
  // #EXP-2625: a checked preset's label, else past one pick `countLabel`.
  const presetLabel = () => (s.multiple() && (presets().length || str(s.props().countLabel)) ? selectTriggerText(presets(), s.options().map((o) => ({ value: o.value, label: str(o.label), ...(str(o.selectedLabel) ? { selectedLabel: str(o.selectedLabel) } : {}), disabled: bool(o.disabled) })), selected(), str(s.props().countLabel) || null) : null)
  const shown = createMemo(() => {
    const q = s.query()
    // #EXP-1765: while `loading` the list holds the skeleton, no option.
    if (s.loading()) return []
    // #EXP-2628: the local filter = `selectOptionMatches` (label, identifier, hint).
    return s.localFilter() ? s.options().filter((o) => selectOptionMatches(o, q)) : s.options()
  })
  // #EXP-2628: the create row follows the options (row P + shown.length).
  const createRow = createMemo(() => (s.loading() ? null : selectCreateRow(str(s.props().createLabel), s.query(), s.options())))
  let listEl: HTMLDivElement | undefined
  const C = () => P() + shown().length
  const count = () => C() + (createRow() === null ? 0 : 1)
  const rowDisabled = (i: number) => (i < P() ? presetStates()[i]!.disabled : i >= C() ? false : bool(shown()[i - P()]?.disabled))
  const pick = (i: number) => {
    if (i === C() && createRow() !== null) {
      // #EXP-2628: `create {query}`; a single Select closes.
      void s.emit(`create`, { query: s.query().trim() })
      if (!s.multiple()) s.setOpen(false)
      return
    }
    if (i < P()) {
      // #EXP-2625: the whole set (option order); the popup stays open.
      const next = selectPresetPress(presetRows()[i]!, s.options())
      if (next) s.commit(next)
      return
    }
    const o = shown()[i - P()]
    if (!o || bool(o.disabled)) return
    if (s.multiple()) {
      const sel = selected()
      s.commit(sel.includes(o.value) ? sel.filter((v) => v !== o.value) : [...sel, o.value])
    } else {
      s.commit(o.value)
      s.setOpen(false)
    }
  }
  const nav = createListNavigation({ count, isDisabled: rowDisabled, labelOf: (i) => (i < P() ? presetRows()[i]!.label : i >= C() ? str(createRow()) : str(shown()[i - P()]?.label)), onPick: pick, typeahead: () => !s.searchable() })
  createEffect(
    on(
      s.open,
      (o) => {
        if (o) nav.setActive(s.bare() ? -1 : openingCursorIndex(count(), rowDisabled, s.multiple() ? (i) => (i < P() ? presetStates()[i]!.checked : i < C() && selected().includes(shown()[i - P()]!.value)) : undefined))
        else s.setQuery(``)
      }
    )
  )
  createEffect(
    on(
      s.query,
      () => {
        if (!untrack(s.searchable) || !untrack(s.open)) return
        nav.setActive(untrack(() => Array.from({ length: count() }, (_, i) => i).find((i) => !rowDisabled(i)) ?? -1))
      },
      { defer: true }
    )
  )
  const optionId = (i: number) => `${s.listId}-${i}`
  const activeId = () => (nav.active() >= 0 && nav.active() < count() ? optionId(nav.active()) : undefined)
  // #EXP-1629: the list (never the page) scrolls to the cursor.
  createEffect(() => {
    const a = activeId()
    if (s.open() && a) revealOption(listEl, listEl?.querySelector(`[id="${a}"]`))
  })
  return (
    <>
      <button
        type="button"
        aria-haspopup="listbox"
        aria-expanded={s.open()}
        aria-controls={s.open() ? s.listId : undefined}
        data-state={s.open() ? `open` : `closed`}
        ref={s.setTrigger}
        id={s.id}
        {...part(`trigger`, s.open() && `open`, s.disabled() && `disabled`, s.field.invalid && `invalid`)}
        disabled={s.disabled()}
        role="combobox"
        aria-invalid={s.field.invalid || undefined}
        aria-describedby={s.describedBy()}
        aria-label={s.ariaLabel()}
        onPointerDown={() => (s.byPointer.current = true)}
        onKeyDown={(e) => {
          s.byPointer.current = false
          if (!s.open() && (e.key === `ArrowDown` || e.key === `ArrowUp`)) {
            e.preventDefault()
            s.setOpen(true)
          }
        }}
        onClick={() => s.setOpen(!s.open())}
      >
        {s.rowLabel()}
        {s.spacer()}
        <s.End>
          <s.ValueIcon />
          <span ref={s.setValueEl}>{presetLabel() !== null || chosen().length ? <span {...part.with(`value`, { disabled: s.disabled() }, s.inButton())}>{presetLabel() ?? chosen().map((o) => str(o.selectedLabel) || str(o.label)).join(`, `)}</span> : <span {...part.with(`placeholder`, { disabled: s.disabled() }, s.inButton())}>{s.placeholder()}</span>}</span>
          <BuiltinIcon slot={s.chevronSlot()} part={part(`chevron`, s.inButton())} />
        </s.End>
      </button>
      <Show when={s.open()}>
        <ComboboxContent s={s} contentId={contentId} shown={shown} createRow={createRow} selected={selected} presetRows={presetRows} presetStates={presetStates} nav={nav} pick={pick} optionId={optionId} activeId={activeId} emptyText={props.emptyText} listRef={(el) => (listEl = el)} />
      </Show>
    </>
  )
}

/** #EXP-2625: an option row's 20 px avatar (`itemAvatar`): THE Avatar, size
 *  sm, the picture else the label's initials on its stable hue (React's). */
function ItemAvatar(p: { id: string; name: string; src: string | null }): JSX.Element {
  const ctx = useSurfaceContext()
  const node: UiNode = { id: p.id, component: `Avatar`, props: {}, children: [] }
  const avatarProps = () => (p.src ? { name: p.name, src: p.src, size: `sm` } : { name: p.name, size: `sm` })
  const rootProps = createRootProps(() => node, avatarProps)
  return <AvatarNative node={node} props={avatarProps()} rootProps={{ ...rootProps(), "aria-hidden": true, style: css({ width: 20, height: 20, flexShrink: 0 }) }} theme={ctx.theme} mode={ctx.mode} tokens={ctx.theme.tokens} slots={{}} emit={() => undefined} scope="" domId={p.id} />
}

/** #EXP-2625: the sheet's `done`: THE default Button, full width, closing it. */
function SheetDone(p: { id: string; onPress: () => void }): JSX.Element {
  const ctx = useSurfaceContext()
  const node: UiNode = { id: p.id, component: `Button`, props: {}, children: [] }
  const buttonProps = () => ({ label: ctx.t(`done`), variant: `default` })
  const rootProps = createRootProps(() => node, buttonProps)
  return <ButtonNative node={node} props={buttonProps()} rootProps={{ ...rootProps(), style: css({ alignSelf: `stretch`, flexShrink: 0 }) }} theme={ctx.theme} mode={ctx.mode} tokens={ctx.theme.tokens} slots={{}} emit={(event) => (event === `press` ? p.onPress() : undefined)} scope="" domId={p.id} />
}

function ComboboxContent(props: {
  s: SelectState
  contentId: string
  shown: Accessor<SelectOption[]>
  createRow: Accessor<string | null>
  selected: Accessor<string[]>
  presetRows: Accessor<SelectPreset[]>
  presetStates: Accessor<{ checked: boolean; disabled: boolean }[]>
  nav: ReturnType<typeof createListNavigation>
  pick: (i: number) => void
  optionId: (i: number) => string
  activeId: Accessor<string | undefined>
  emptyText: string
  listRef: (el: HTMLDivElement) => void
}): JSX.Element {
  const ctx = useSurfaceContext()
  const s = props.s
  const part = s.part
  let content: HTMLElement | undefined
  let listEl: HTMLDivElement | undefined
  let searchEl: HTMLInputElement | undefined
  let interactedOutside = false
  // #EXP-1765: a pill's search shows a CLEAR button while it holds text.
  const clear = createMemo(() => (str(s.props().triggerVariant) === `pill` ? selectClearSize(resolveRecipe(ctx.theme, { component: `Select`, part: `searchIcon`, props: nativeRecipeProps(`Select`, s.props(), ctx.extensionDefs) }, ctx.mode).width) : null))
  const close = () => s.setOpen(false)
  dismissable({ layer: () => content, onDismiss: close, isInside: (t) => Boolean(s.trigger()?.contains(t)), onOutside: () => (interactedOutside = true) })
  // FocusScope: mount auto-focus (the search field, else the listbox as
  // React's onOpenAutoFocus asks), unmount back to the trigger unless the
  // person interacted outside.
  onCleanup(() => {
    const trigger = s.trigger()
    if (!interactedOutside) setTimeout(() => trigger?.focus())
  })
  const geometry = untrack(() => s.geometry(`--radix-popover-trigger-width`))
  const [moreBelow, setMoreBelow] = createSignal(false)
  const measure = () => setMoreBelow(listMoreBelow(listEl))
  const P = () => props.presetRows().length
  createEffect(on(() => P() + props.shown().length + (props.createRow() === null ? 0 : 1), () => measure()))
  const sheet = untrack(s.sheet)
  const drag = createDragToDismiss(() => `bottom`, () => !!sheet, close, () => ctx.reducedMotion)
  // #EXP-2625: any option with `image` = every row leads with an avatar.
  const avatars = createMemo(() => {
    const column = selectAvatars(s.options())
    return new Map(s.options().map((o, i) => [o.value, { ...column[i]!, index: i }]))
  })
  const wrapper = popperWrapper({
    anchor: () => (geometry.anchorValue ? (s.valueEl() ?? s.trigger()) : s.trigger()),
    sideOffset: geometry.sideOffset,
    alignOffset: geometry.alignOffset,
    inset: sheet ? undefined : geometry.inset,
    align: geometry.align,
    collisionPadding: geometry.collisionPadding,
    dir: () => undefined,
    content: (placed, ref) => (
      <div
        data-side={sheet ? `bottom` : placed().side}
        data-align={sheet ? `start` : placed().align}
        data-state="open"
        role="dialog"
        id={props.contentId}
        {...(sheet ? sheet(`content`, `open`) : part(`content`, `open`))}
        data-xui-sheet={sheet ? `` : undefined}
        dir={ctx.direction}
        data-xui-overlay="Select"
        tabindex={-1}
        ref={(el) => {
          content = el
          ref(el)
          drag.setPanel(el)
        }}
        style={css({
          minWidth: sheet ? undefined : geometry.minWidth,
          width: sheet ? undefined : geometry.width,
          animation: placed().positioned ? undefined : `none`,
          "--radix-popover-content-transform-origin": `var(--radix-popper-transform-origin)`,
          "--radix-popover-content-available-width": `var(--radix-popper-available-width)`,
          "--radix-popover-content-available-height": `var(--radix-popper-available-height)`,
          "--radix-popover-trigger-width": `var(--radix-popper-anchor-width)`,
          "--radix-popover-trigger-height": `var(--radix-popper-anchor-height)`,
        })}
      >
        {sheet ? <div {...sheet(`handle`)} aria-hidden="true" onPointerDown={drag.onPointerDown} onPointerMove={drag.onPointerMove} onPointerUp={drag.onPointerUp} on:pointercancel={drag.onPointerCancel} /> : null}
        {/* #EXP-2628: the sheet's title row (the Drawer's `title`); never the popover's. */}
        {sheet && str(s.props().title) ? <div {...sheet(`title`)} data-xui-id={`${part.domId}.title`} role="heading" aria-level={2}>{str(s.props().title)}</div> : null}
        {s.searchable() ? (
          // #EXP-1629: the `search` part is the whole box (glyph + field, one hairline).
          <div {...part(`search`)} class={`${part(`search`).class as string} xui-Select-searchbox`}>
            <BuiltinIcon slot="Select.search" part={part(`searchIcon`)} />
            <input
              ref={searchEl}
              class="xui-Select-searchfield"
              role="combobox"
              aria-expanded={true}
              aria-controls={s.listId}
              aria-activedescendant={props.activeId()}
              aria-autocomplete="list"
              placeholder={s.searchPlaceholder()}
              aria-label={ctx.t(`search`)}
              value={s.query()}
              prop:defaultValue={s.query()}
              onInput={(e) => s.setQuery(e.currentTarget.value)}
              onKeyDown={props.nav.onKeyDown}
            />
            <Show when={clear() && s.query()}>
              <button
                type="button"
                class="xui-Select-clear"
                aria-label={ctx.t(`clearSearch`)}
                style={css({ width: `${clear()!.box}px`, height: `${clear()!.box}px` })}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => {
                  s.setQuery(``)
                  searchEl?.focus()
                }}
              >
                <BuiltinIcon slot="Select.clear" size={clear()!.glyph} />
              </button>
            </Show>
          </div>
        ) : null}
        <div class="xui-Select-body">
        <div
          ref={(el) => {
            listEl = el
            props.listRef(el)
          }}
          onScroll={measure}
          id={s.listId}
          role="listbox"
          tabindex={s.searchable() ? -1 : 0}
          aria-multiselectable={s.multiple() || undefined}
          aria-activedescendant={s.searchable() ? undefined : props.activeId()}
          aria-labelledby={s.id}
          class="xui-Select-listbox"
          onKeyDown={(e) => {
            if (!s.searchable()) props.nav.onKeyDown(e)
          }}
        >
          <For each={props.presetRows()}>
            {(preset, k) => {
              const state = () => props.presetStates()[k()] ?? { checked: false, disabled: false }
              const isActive = () => k() === props.nav.active()
              return (
                <div
                  id={props.optionId(k())}
                  role="option"
                  aria-selected={state().checked}
                  aria-disabled={state().disabled || undefined}
                  data-active={isActive() ? `` : undefined}
                  data-preset=""
                  {...part.at(`item`, `preset${k()}`, state().checked && `selected`, state().disabled && `disabled`, isActive() && `hover`)}
                  onPointerMove={() => props.nav.setActive(k())}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => props.pick(k())}
                >
                  {str(preset.icon) ? <span {...part(`itemIcon`)}><IconGlyph icons={ctx.host.icons} name={str(preset.icon)} /></span> : null}
                  <span>{str(preset.label)}</span>
                  {state().checked ? (
                    <span {...part(`check`)} class={`${part(`check`).class as string} xui-Select-check`}>
                      <BuiltinIcon slot="Select.check" size={16} />
                    </span>
                  ) : null}
                </div>
              )
            }}
          </For>
          <Show when={P()}>
            <div {...s.menuPart(`separator`)} role="separator" data-xui-id={`${part.domId}.separator`} />
          </Show>
          {s.loading() ? <NodeView node={s.skeleton()} /> : props.shown().length === 0 && props.createRow() === null ? <div {...part(`empty`)}>{props.emptyText || ctx.t(`noResults`)}</div> : null}
          <For each={props.shown()}>
            {(o, i) => {
              const isSel = () => props.selected().includes(o.value)
              const isActive = () => P() + i() === props.nav.active()
              const avatar = () => avatars().get(o.value)
              return (
                <>
                <SectionHeading list={props.shown()} i={i()} part={part} />
                <div
                  id={props.optionId(P() + i())}
                  role="option"
                  aria-selected={isSel()}
                  aria-disabled={bool(o.disabled) || undefined}
                  data-active={isActive() ? `` : undefined}
                  {...part.with(`item`, selectItemJoins(s.multiple(), props.shown().length, (j) => props.selected().includes(props.shown()[j]!.value), i(), (j) => selectSectionHeading(props.shown(), j) !== undefined), isSel() && `selected`, bool(o.disabled) && `disabled`, isActive() && `hover`)}
                  data-mono={bool(o.mono) ? `` : undefined}
                  onPointerMove={() => props.nav.setActive(P() + i())}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => props.pick(P() + i())}
                >
                  {avatar()?.avatar ? <ItemAvatar id={`${part.domId}.itemAvatar.${avatar()!.index}`} name={str(o.label)} src={avatar()!.src} /> : o.icon ? <span {...part(`itemIcon`)} style={propColor(o.iconColor) ? { color: propColor(o.iconColor) } : undefined}><IconGlyph icons={ctx.host.icons} name={o.icon} /></span> : null}
                  <ItemIdentifier o={o} at={`${part.domId}.itemIdentifier.${s.options().indexOf(o)}`} menuPart={s.menuPart} />
                  {str(o.description) ? (
                    <span {...part(`itemText`)}>
                      <span {...part(`itemLabel`)}>{str(o.label)}{trailingText(o)}</span>
                      <span {...part(`itemDescription`)}>{str(o.description)}</span>
                    </span>
                  ) : (
                    <span>{str(o.label)}{trailingText(o)}</span>
                  )}
                  <TrailingRun o={o} />
                  {str(o.hint) ? <span {...part(`itemHint`)}>{str(o.hint)}</span> : null}
                  {isSel() ? (
                    <span {...part(`check`)} class={`${part(`check`).class as string} xui-Select-check`}>
                      <BuiltinIcon slot="Select.check" size={16} />
                    </span>
                  ) : null}
                </div>
                </>
              )
            }}
          </For>
          {props.createRow() !== null ? (
            <div
              id={props.optionId(P() + props.shown().length)}
              role="option"
              aria-selected={false}
              data-active={P() + props.shown().length === props.nav.active() ? `` : undefined}
              data-create=""
              {...part.at(`item`, `create`, P() + props.shown().length === props.nav.active() && `hover`)}
              onPointerMove={() => props.nav.setActive(P() + props.shown().length)}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => props.pick(P() + props.shown().length)}
            >
              <BuiltinIcon slot="Select.create" part={part(`itemIcon`)} />
              <span>{props.createRow()}</span>
            </div>
          ) : null}
        </div>
        <Show when={moreBelow()}>
          <div {...part(`fade`)} aria-hidden="true" />
        </Show>
        </div>
        {sheet && s.multiple() ? <SheetDone id={`${part.domId}.done`} onPress={close} /> : null}
      </div>
    ),
  })
  if (sheet) {
    const backdrop = (<div data-state="open" {...sheet(`overlay`, `open`)} data-xui-overlay-backdrop="Select" style={{ "pointer-events": `auto` }} aria-hidden="true" />) as HTMLElement
    mountIn(ctx.portal ?? document.body, backdrop)
  }
  mountIn(ctx.portal ?? document.body, wrapper)
  onMount(() => {
    if (s.searchable()) content?.querySelector<HTMLInputElement>(`input`)?.focus()
    else listEl?.focus()
  })
  return null
}

export const NATIVES_SELECT: Record<string, (props: NativeProps) => JSX.Element> = { Select: SelectNative }
