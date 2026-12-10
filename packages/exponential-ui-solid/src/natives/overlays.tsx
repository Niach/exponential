// FEED-128 (React's natives/overlays.tsx): the OVERLAYS — Dialog, Drawer,
// Popover, Tooltip, Menu (press | contextmenu) and the Toast. Every portal
// mounts into the surface's OVERLAY LAYER inside the `xui` container (so a
// breakpoint still matches inside a Dialog, audit bug C); toasts mount into
// the TOAST layer above it.
//
// React paints these on Radix; the Solid painter paints Radix's DOM itself
// (Kobalte's parts cannot produce it: their wrappers, attribute names,
// portal containers and positioning differ) on plain elements, with the
// SAME machinery underneath: `@floating-ui/dom` with Radix Popper's exact
// middleware (offset → shift(limitShift) → flip → size → transformOrigin,
// `strategy: fixed`, `OVERLAY_OFFSET`/`OVERLAY_PADDING`, so `placeOverlay`
// and fixtures/overlay-geometry.json hold), `aria-hidden`'s `hideOthers`,
// the dismissable-layer stack (Escape, pointer-down and focus outside, the
// body's pointer-events while a modal layer is up), the focus-scope stack
// (auto focus, trap, loop, return), the focus guards and the scroll lock,
// each writing what Radix writes in the order Radix writes it (the
// web-parity check diffs the `style` attribute strings).

import { For, Show, createContext, createEffect, createMemo, createSignal, createUniqueId, on, onCleanup, onMount, untrack, useContext, type Accessor, type Component, type JSX } from "solid-js"
import { Dynamic } from "solid-js/web"
import type { VirtualElement } from "@floating-ui/dom"
import { MENU_SHEET_BREAKPOINT, OVERLAY_OFFSET, OVERLAY_PADDING, menuSheetMedia, type UiNode } from "@exponential_app/eui"
import { MENU_OPEN_EVENT, absolutePath, findAnchor, isFieldAnchorElement, isPickerPopover, propColor, popoverPanelWidth, holdDialogBottom, isBinding, linkAnchor, markAnchor, overlayOpenFocus, tooltipFocusHost, tooltipPhysicalSide, watchAnchor, withinAnchor, withinOtherOverlay, hostedPopupOf, mountHostedPopup, imageMenuOwns, menuSwitchParts, switchTravel, type AnchorLink, type HostedPopup } from "@exponential_app/eui/web"
import { useSurfaceContext } from "../context"
import { ClosePickerContext, CloseOnSubmitContext } from "../form"
import { IconGlyph } from "../icons"
import type { NativeProps } from "../node-view"
import { createBoundState } from "./bound"
import { createMediaQuery } from "../platform"
import { bool, BuiltinIcon, css, num, objects, parts, str, type Attrs, type PartFn } from "./shared"
import { SearchBody, type SearchItem } from "./search"
import { MenuPreviewContext, MenuPreviewPanel, anyPreview, createMenuPreview, hasPreview, insidePreview, menuPreviewRow, useMenuPreviewApi } from "./menu-preview"
import { bindStyle, createDragToDismiss, createFocusScope, createLayer, createMenuRow, createPresence, createSelectable, graceArea, inPolygon, LayerContext, LayerPortal, MenuContent, Popper, popperContentStyle, searchMatches, useFocusGuards, isUsingKeyboard, useKeyboardTracking, useModalEffects, useScrollLock, VisuallyHidden, type Point, type Side } from "../behaviors"

// The machinery (Radix's primitives on plain elements: the layer stack, the
// focus scopes, the popper, the menu content) lives in `../behaviors`; this
// file paints the overlays' parts on it.

// ---------------------------------------------------------------------------
// Shared pieces of the overlays
// ---------------------------------------------------------------------------

/** Radix's triggers write `type="button"` on the slot wrapper span too. Their
 *  toggle runs on the way down (`oncapture:click`): a Button in the slot stops
 *  its click (so it never presses a Row behind it), which must not stop the
 *  overlay it opens. */
const TYPE_BUTTON: Attrs = { type: `button` }

/** An overlay's `open`: local mirror, bound path written, `change {open}`. */
function createOpenState(props: NativeProps): [Accessor<boolean>, (next: boolean) => void] {
  const [open, setOpen] = createBoundState(
    () => props.node,
    () => props.scope,
    `open`,
    () => bool(props.props.open)
  )
  const change = (next: boolean) => {
    setOpen(next)
    void props.emit(`change`, { open: next }, { open: next })
  }
  return [open, change]
}

/** #EDE-253: a Menu's `open` ({@link createOpenState}) that writes and fires
 *  only on a CHANGE (a pick's close and a dismiss in one event fire once). */
function createMenuOpenState(props: NativeProps): [Accessor<boolean>, (next: boolean) => void] {
  const [open, change] = createOpenState(props)
  let last = untrack(open)
  createEffect(on(open, (o) => void (last = o)))
  const set = (next: boolean) => {
    if (next === last) return
    last = next
    change(next)
  }
  return [open, set]
}

/** Round 2 §7: an overlay is LAYOUT-TRANSPARENT — its frame is its
 *  trigger's; without a trigger it lays out nothing. */
function overlayRootProps(rootProps: Record<string, unknown>, trigger: boolean, triggerNode?: { component: string } | null): Record<string, unknown> {
  if (!trigger) return { ...rootProps, "data-xui-overlay-root": `none` }
  return { ...rootProps, "data-xui-overlay-root": triggerNode?.component === `Link` ? `stretch` : `` }
}

// ---------------------------------------------------------------------------
// Dialog + Drawer
// ---------------------------------------------------------------------------

export function DialogNative(props: NativeProps): JSX.Element {
  return <ModalNative {...props} kind="Dialog" />
}
export function DrawerNative(props: NativeProps): JSX.Element {
  return <ModalNative {...props} kind="Drawer" />
}

function ModalNative(props: NativeProps & { kind: `Dialog` | `Drawer` }): JSX.Element {
  const ctx = useSurfaceContext()
  const part = parts(props)
  const [open, setOpen] = createOpenState(props)
  const dismissible = () => props.props.dismissible !== false
  const side = () => str(props.props.side, `bottom`)
  const title = () => str(props.props.title)
  const description = () => str(props.props.description)
  // #EXP-2549: a `panel` Dialog = the settings frame its children fill: no
  // head (the title stays its accessible name), no bottom hold, and below
  // `sm` a full-screen sheet (`data-xui-sheet`, base-css.ts).
  const panel = () => props.kind === `Dialog` && props.props.size === `panel`
  const sheet = () => panel() && ctx.breakpoint === null
  const contentId = createUniqueId()
  const titleId = createUniqueId()
  const descriptionId = createUniqueId()
  const onOpenChange = (next: boolean) => (next || untrack(dismissible) ? setOpen(next) : undefined)
  const close = () => setOpen(false)
  const drag = createDragToDismiss(side, () => props.kind === `Drawer` && props.props.dragToDismiss !== false && dismissible(), () => setOpen(false), () => ctx.reducedMotion)
  const hasTrigger = () => Boolean(props.node.slots?.trigger)
  let triggerEl: HTMLSpanElement | undefined
  const state = () => (open() ? `open` : `closed`)
  const overlayPresence = createPresence(open)
  const contentPresence = createPresence(open)

  const Content = (): JSX.Element => {
    const layer = createLayer({
      disableOutsidePointerEvents: () => true,
      onEscapeKeyDown: (e) => {
        if (!untrack(dismissible)) e.preventDefault()
      },
      onPointerDownOutside: (e) => {
        const original = e.detail.originalEvent as PointerEvent
        const ctrlLeftClick = original.button === 0 && original.ctrlKey === true
        if (original.button === 2 || ctrlLeftClick) e.preventDefault()
        if (!untrack(dismissible)) e.preventDefault()
      },
      onFocusOutside: (e) => e.preventDefault(),
      onInteractOutside: (e) => {
        if (!untrack(dismissible)) e.preventDefault()
      },
      onDismiss: () => onOpenChange(false),
    })
    const scope = createFocusScope({
      trapped: () => true,
      loop: true,
      onMountAutoFocus: overlayOpenFocus,
      onUnmountAutoFocus: (e) => {
        e.preventDefault()
        triggerEl?.focus()
      },
    })
    const [registered, setRegistered] = createSignal(false)
    const el = (
      <div
        {...part(`content`, open() && `open`)}
        data-side={props.kind === `Drawer` ? side() : undefined}
        data-xui-sheet={sheet() ? `` : undefined}
        data-xui-overlay={props.kind}
        dir={ctx.direction}
        role={props.kind === `Dialog` && !dismissible() ? `alertdialog` : `dialog`}
        id={contentId}
        aria-describedby={description() && !panel() ? descriptionId : undefined}
        aria-labelledby={titleId}
        data-state={state()}
        tabindex="-1"
        onKeyDown={scope.onKeyDown}
      >
        {props.kind === `Drawer` && (side() === `bottom` || side() === `top`) ? <div {...part(`handle`)} aria-hidden="true" onPointerDown={drag.onPointerDown} onPointerMove={drag.onPointerMove} onPointerUp={drag.onPointerUp} on:pointercancel={drag.onPointerCancel} /> : null}
        {panel() ? (
          <h2 class="xui-sr-only" id={titleId}>
            {title() || ctx.t(`dialog`)}
          </h2>
        ) : title() || description() ? (
          props.kind === `Drawer` ? (
            <div class="xui-overlay-head" onPointerDown={drag.onPointerDown} onPointerMove={drag.onPointerMove} onPointerUp={drag.onPointerUp} on:pointercancel={drag.onPointerCancel}>
              <ModalHead part={part} title={title()} description={description()} titleId={titleId} descriptionId={descriptionId} fallback={ctx.t(`dialog`)} />
            </div>
          ) : (
            <div class="xui-overlay-head">
              <ModalHead part={part} title={title()} description={description()} titleId={titleId} descriptionId={descriptionId} fallback={ctx.t(`dialog`)} />
            </div>
          )
        ) : (
          <h2 class="xui-sr-only" id={titleId}>
            {ctx.t(`dialog`)}
          </h2>
        )}
        {/* Round 4: a valid submit closes THIS overlay when it is the
            nearest one around the form and dismissible (an AlertDialog,
            dismissible false, never auto-closes). */}
        <CloseOnSubmitContext.Provider value={() => (untrack(dismissible) ? close() : undefined)}>
          <LayerContext.Provider value={layer.layer}>
            <div class="xui-overlay-body">{props.children}</div>
            <Show when={props.node.slots?.footer}>
              <div {...part(`footer`)}>{props.slots.footer}</div>
            </Show>
          </LayerContext.Provider>
        </CloseOnSubmitContext.Provider>
        {props.kind === `Dialog` && dismissible() ? (
          <button type="button" {...part(`close`)} aria-label={ctx.t(`close`)} onClick={() => onOpenChange(false)}>
            <BuiltinIcon slot="Dialog.close" />
          </button>
        ) : null}
      </div>
    ) as HTMLDivElement
    contentPresence.ref(el)
    drag.setPanel(el)
    bindStyle(el, () => ({ "pointer-events": layer.pointerEvents(registered()) }))
    onMount(() => {
      layer.attach(el)
      setRegistered(true)
      scope.attach(el)
      useFocusGuards()
      useModalEffects(el, false)
      // EXP-1676: an open Dialog holds its bottom edge (the core's rule).
      if (props.kind === `Dialog` && !untrack(panel)) onCleanup(holdDialogBottom(el))
    })
    return el
  }

  const Overlay = (): JSX.Element => {
    const el = (<div {...part(`overlay`, open() && `open`)} data-xui-overlay-backdrop={props.kind} data-state={state()} />) as HTMLDivElement
    overlayPresence.ref(el)
    bindStyle(el, () => ({ "pointer-events": `auto` }))
    // react-remove-scroll sits on the Dialog's overlay.
    onMount(() => useScrollLock())
    return el
  }

  return (
    <>
      <div {...overlayRootProps(props.rootProps, hasTrigger(), props.node.slots?.trigger)}>
        <Show when={hasTrigger()}>
          <span ref={triggerEl} class="xui-trigger" {...TYPE_BUTTON} aria-haspopup="dialog" aria-expanded={open()} aria-controls={contentId} data-state={state()} oncapture:click={() => onOpenChange(!untrack(open))}>
            {props.slots.trigger}
          </span>
        </Show>
      </div>
      {/* Radix: one portal per part (the overlay's, then the content's). */}
      <LayerPortal mount={ctx.portal}>
        <Show when={overlayPresence.mounted()}>
          <Overlay />
        </Show>
      </LayerPortal>
      <LayerPortal mount={ctx.portal}>
        <Show when={contentPresence.mounted()}>
          <Content />
        </Show>
      </LayerPortal>
    </>
  )
}

function ModalHead(props: { part: PartFn; title: string; description: string; titleId: string; descriptionId: string; fallback: string }): JSX.Element {
  return (
    <>
      {props.title ? (
        <h2 {...props.part(`title`)} id={props.titleId}>
          {props.title}
        </h2>
      ) : (
        <h2 class="xui-sr-only" id={props.titleId}>
          {props.fallback}
        </h2>
      )}
      {props.description ? (
        <p {...props.part(`description`)} id={props.descriptionId}>
          {props.description}
        </p>
      ) : null}
    </>
  )
}

// ---------------------------------------------------------------------------
// VAPP-276: anchor by id
// ---------------------------------------------------------------------------

/** The element of the overlay's `anchor` node (looked up on mount, when the
 *  id changes and on every open change, so a node painted later in the
 *  tree is picked up), wired as the overlay's trigger (`linkAnchor`), its
 *  open state mirrored (`markAnchor`). `null` without an `anchor` prop. */
function createAnchor(id: Accessor<string>, from: Accessor<Element | undefined>, link: AnchorLink, open: Accessor<boolean>, contentId: string): Accessor<HTMLElement | null> {
  const ctx = useSurfaceContext()
  const [el, setEl] = createSignal<HTMLElement | null>(null)
  const find = () => {
    const found = id() ? findAnchor(from() ?? ctx.portal, ctx.surfaceId, id()) : null
    if (found !== untrack(el)) setEl(found)
  }
  onMount(find)
  createEffect(on([id, open], find, { defer: true }))
  createEffect(() => {
    const e = el()
    if (!e) return
    const off = linkAnchor(e, link)
    onCleanup(off)
  })
  createEffect(() => {
    const e = el()
    if (e) markAnchor(e, open(), contentId)
  })
  return el
}

/** VAPP-281: where an open popup's content goes: the host's element, null
 *  (the in-surface overlay), or `pending` while the host is asked. */
type HostedContainer = HTMLElement | null | `pending`

/** VAPP-281: with `host.popupHost`, ask it for a container when the popup
 *  opens (its anchor's box in surface coordinates, side, align); tell it
 *  when it closes. #EXP-2047: `.follow()` = the reposition while the host
 *  holds it (its anchor moved: `mount` again with the same owner and the
 *  anchor's new box), else undefined. */
function createHostedPopup(owner: Accessor<string>, kind: HostedPopup[`kind`], open: Accessor<boolean>, anchorOf: () => Element | null | undefined, side: Accessor<Side>, align: Accessor<`start` | `center` | `end`>): Accessor<HostedContainer> & { follow: Accessor<(() => void) | undefined> } {
  const ctx = useSurfaceContext()
  const [asked, setAsked] = createSignal<{ el: HTMLElement | null } | null>(null)
  createEffect(() => {
    const host = ctx.host.popupHost
    if (!host || !open()) return
    // Asked again when the anchor's element changes (an `anchor` node is
    // found after the first pass).
    const el = anchorOf()
    const popup = untrack(() => hostedPopupOf(owner(), kind, el, side(), align(), ctx.direction))
    setAsked({ el: mountHostedPopup(host, popup, el) })
    onCleanup(() => {
      host.unmount?.(popup)
      setAsked(null)
    })
  })
  const container = (): HostedContainer => {
    if (!ctx.host.popupHost || !open()) return null
    const a = asked()
    return a ? a.el : `pending`
  }
  const reposition = () => {
    const host = ctx.host.popupHost
    if (!host) return
    const el = untrack(anchorOf)
    const mounted = mountHostedPopup(host, untrack(() => hostedPopupOf(owner(), kind, el, side(), align(), ctx.direction)), el)
    if (untrack(asked)?.el !== mounted) setAsked({ el: mounted })
  }
  return Object.assign(container, {
    follow: () => {
      const c = container()
      return c && c !== `pending` ? reposition : undefined
    },
  })
}

/** The overlay layer, or the host's container (VAPP-281). */
function popupMount(hosted: HostedContainer, portal: HTMLElement | null): HTMLElement | null {
  return hosted === `pending` ? null : (hosted ?? portal)
}

// ---------------------------------------------------------------------------
// Popover
// ---------------------------------------------------------------------------

const HOVER_OPEN_MS = 200
const HOVER_CLOSE_MS = 150

/** #EXP-1739 (overlayAnchor): while `open`, the overlay closes once its
 *  anchor (`get`, read every frame) scrolls, moves or goes. #EXP-2047: a
 *  hosted popup passes `moved` (`createHostedPopup`'s follow): a move
 *  follows. */
function closeOnAnchorLost(open: Accessor<boolean>, get: () => Element | null | undefined, close: () => void, moved?: Accessor<(() => void) | undefined>): void {
  createEffect(() => {
    if (!open()) return
    // Watched from the element it resolved to; a newly resolved one restarts it.
    const el = get()
    if (!el) return
    const follow = moved?.()
    onCleanup(watchAnchor(() => el, close, follow))
  })
}

export function PopoverNative(props: NativeProps): JSX.Element {
  const ctx = useSurfaceContext()
  const part = parts(props)
  const [open, setOpen] = createOpenState(props)
  const side = () => str(props.props.side, `bottom`) as Side
  // `openOn: hover` (a hover card): opens on pointer hover AND keyboard focus
  // of the trigger, stays while the pointer is over the content; touch
  // (no hover pointer) keeps press.
  const hoverMode = () => props.props.openOn === `hover` && ctx.hover
  const contentId = createUniqueId()
  const hasTrigger = () => Boolean(props.node.slots?.trigger)
  let timer: ReturnType<typeof setTimeout> | undefined
  // THIS popover's content (focus moving from the trigger into it keeps it open).
  let contentEl: HTMLElement | undefined
  const schedule = (next: boolean) => {
    if (timer) clearTimeout(timer)
    timer = setTimeout(
      () => {
        if (untrack(open) !== next) setOpen(next)
      },
      next ? HOVER_OPEN_MS : HOVER_CLOSE_MS
    )
  }
  onCleanup(() => timer && clearTimeout(timer))
  const [own, setAnchor] = createSignal<HTMLElement>()
  // VAPP-276: `anchor` = a node elsewhere opens it and places it; `align`
  // along the side.
  const align = () => str(props.props.align, `center`) as `start` | `center` | `end`
  const anchorId = () => str(props.props.anchor)
  const anchored = () => Boolean(anchorId())
  const [wrapper, setWrapper] = createSignal<HTMLElement>()
  const linked = createAnchor(anchorId, wrapper, { haspopup: `dialog`, toggle: () => setOpen(!untrack(open)), hover: { active: hoverMode, enter: () => schedule(true), leave: () => schedule(false) } }, open, contentId)
  const anchor = () => (anchored() ? (linked() ?? undefined) : own())
  // #EDE-65 typeaheadFocus: anchored on a text field = a typeahead: opening
  // it never takes the focus from the field, closing it returns it nowhere.
  const typeahead = () => anchored() && isFieldAnchorElement(linked())
  const hosted = createHostedPopup(() => props.node.id, `Popover`, open, anchor, side, align)
  closeOnAnchorLost(open, () => anchor() ?? wrapper(), () => setOpen(false), hosted.follow)
  const state = () => (open() ? `open` : `closed`)
  const presence = createPresence(open)

  const Content = (): JSX.Element => {
    let hasInteractedOutside = false
    let hasPointerDownOutside = false
    const layer = createLayer({
      onInteractOutside: (e) => {
        // VAPP-276: a press or focus in ANOTHER open overlay (a second panel
        // applet) dismisses nothing (the core's rule), and a press on the
        // anchor is its toggle. These are React's own onInteractOutside, so
        // they run BEFORE Radix's bookkeeping: an interaction they prevent
        // is not "outside", and the close still returns focus to the anchor.
        if (withinOtherOverlay(contentEl, e.target) || (anchored() && withinAnchor(anchor(), e.target))) e.preventDefault()
        if (!e.defaultPrevented) {
          hasInteractedOutside = true
          if (e.detail.originalEvent.type === `pointerdown`) hasPointerDownOutside = true
        }
        if (withinAnchor(anchor(), e.target) && hasTrigger()) e.preventDefault()
        if (e.detail.originalEvent.type === `focusin` && hasPointerDownOutside) e.preventDefault()
      },
      onDismiss: () => setOpen(false),
    })
    const scope = createFocusScope({
      trapped: () => false,
      loop: true,
      onMountAutoFocus: (e) => {
        if (untrack(hoverMode) || untrack(typeahead)) e.preventDefault()
        // #EXP-1760: a picker opens with the focus on its panel (Tab walks
        // the grid), not a focus ring on its first cell.
        else if (isPickerPopover(props.node.recipe)) {
          e.preventDefault()
          contentEl?.focus()
        }
      },
      onUnmountAutoFocus: (e) => {
        if (!hasInteractedOutside && (hasTrigger() || anchored()) && !untrack(hoverMode) && !untrack(typeahead)) anchor()?.focus()
        e.preventDefault()
        hasInteractedOutside = false
        hasPointerDownOutside = false
      },
    })
    const [registered, setRegistered] = createSignal(false)
    return (
      <Popper anchor={anchor()} side={side()} align={align()} sideOffset={OVERLAY_OFFSET} collisionPadding={OVERLAY_PADDING} dir={ctx.direction}>
        {(popper) => {
          const el = (
            <div
              {...part(`content`, open() && `open`)}
              data-side={popper.placedSide()}
              data-align={popper.placedAlign()}
              data-state={state()}
              role="dialog"
              id={contentId}
              data-xui-overlay="Popover"
              data-open-on={hoverMode() ? `hover` : undefined}
              dir={ctx.direction}
              tabindex="-1"
              onKeyDown={scope.onKeyDown}
              onPointerEnter={() => hoverMode() && schedule(true)}
              onPointerLeave={() => hoverMode() && schedule(false)}
            >
              {/* The nearest overlay decides: a Form in a Popover closes nothing,
                  not even a Dialog around the Popover. */}
              <CloseOnSubmitContext.Provider value={null}>
                {/* #EXP-1760: a pick in an IconPicker / ColorPicker grid closes it. */}
                <ClosePickerContext.Provider value={isPickerPopover(props.node.recipe) ? () => setOpen(false) : null}>
                  <LayerContext.Provider value={layer.layer}>{props.children}</LayerContext.Provider>
                </ClosePickerContext.Provider>
              </CloseOnSubmitContext.Provider>
            </div>
          ) as HTMLDivElement
          contentEl = el
          presence.ref(el)
          popper.setContent(el)
          // `matchAnchorWidth`: exactly the anchor's (else the trigger's)
          // width, the popper's anchor-width variable (re-measured on a resize).
          bindStyle(el, () => {
            const width = popoverPanelWidth(props.props, `--radix-popover-trigger-width`)
            return popperContentStyle(`popover`, `trigger`, layer.pointerEvents(registered()), popper.isPositioned(), width ? { width } : {})
          })
          onMount(() => {
            layer.attach(el)
            setRegistered(true)
            scope.attach(el)
            useFocusGuards()
          })
          return el
        }}
      </Popper>
    )
  }

  return (
    <>
      <div ref={setWrapper} {...overlayRootProps(props.rootProps, hasTrigger(), props.node.slots?.trigger)}>
        <Show when={hasTrigger()} fallback={<Show when={!anchored()}><span ref={setAnchor} style={css({ display: `inline-flex` })} /></Show>}>
          <span
            ref={setAnchor}
            class="xui-trigger"
            {...TYPE_BUTTON}
            aria-haspopup="dialog"
            aria-expanded={open()}
            aria-controls={contentId}
            data-state={state()}
            oncapture:click={() => setOpen(!untrack(open))}
            onPointerEnter={(e) => hoverMode() && e.pointerType !== `touch` && schedule(true)}
            onPointerLeave={(e) => hoverMode() && e.pointerType !== `touch` && schedule(false)}
            onFocusIn={() => hoverMode() && schedule(true)}
            onFocusOut={(e) => {
              if (!hoverMode()) return
              const to = e.relatedTarget as Node | null
              if (!to || !contentEl?.contains(to)) schedule(false)
            }}
          >
            {props.slots.trigger}
          </span>
        </Show>
      </div>
      <LayerPortal mount={popupMount(hosted(), ctx.portal)}>
        <Show when={presence.mounted()}>
          <Content />
        </Show>
      </LayerPortal>
    </>
  )
}

// ---------------------------------------------------------------------------
// Tooltip
// ---------------------------------------------------------------------------

const TOOLTIP_OPEN = `tooltip.open`
const TOOLTIP_DELAY_MS = 300
const TOOLTIP_SKIP_DELAY_MS = 300

/** Tooltip: shows on hover AND keyboard focus (a11y.json), Escape hides.
 *  #VAPP-277: `side` may be logical (`start`/`end`, mirrored under RTL);
 *  inside a focusable host (a pressable rail Row) the anchor adds no tab
 *  stop and the host's keyboard focus opens it. */
export function TooltipNative(props: NativeProps): JSX.Element {
  const ctx = useSurfaceContext()
  const part = parts(props)
  const side = () => tooltipPhysicalSide(str(props.props.side, `top`), ctx.direction) as Side
  const [hosted, setHosted] = createSignal(false)
  const content = () => str(props.props.content) || str(props.props.text)
  const contentId = createUniqueId()
  const [open, setOpenState] = createSignal(false)
  const [delayed, setDelayed] = createSignal(false)
  let openDelayed = true
  let openTimer: ReturnType<typeof setTimeout> | undefined
  let skipTimer: ReturnType<typeof setTimeout> | undefined
  let pointerMoveOpened = false
  let pointerDown = false
  let anchorEl: HTMLDivElement | undefined
  let contentEl: HTMLElement | undefined
  const setOpen = (next: boolean) => {
    if (next) {
      clearTimeout(skipTimer)
      openDelayed = false
      document.dispatchEvent(new CustomEvent(TOOLTIP_OPEN))
    } else {
      clearTimeout(skipTimer)
      skipTimer = setTimeout(() => (openDelayed = true), TOOLTIP_SKIP_DELAY_MS)
    }
    setOpenState(next)
  }
  const handleOpen = () => {
    clearTimeout(openTimer)
    setDelayed(false)
    setOpen(true)
  }
  const handleClose = () => {
    clearTimeout(openTimer)
    if (untrack(open)) setOpen(false)
  }
  closeOnAnchorLost(open, () => anchorEl, () => handleClose())
  const handleDelayedOpen = () => {
    clearTimeout(openTimer)
    openTimer = setTimeout(() => {
      setDelayed(true)
      setOpen(true)
    }, TOOLTIP_DELAY_MS)
  }
  onCleanup(() => {
    clearTimeout(openTimer)
    clearTimeout(skipTimer)
  })
  onMount(() => {
    const host = anchorEl ? tooltipFocusHost(anchorEl) : null
    setHosted(Boolean(host))
    if (!host) return
    let pointer = false
    const onDown = () => (pointer = true)
    const onFocus = () => {
      if (!pointer) handleOpen()
      pointer = false
    }
    host.addEventListener(`pointerdown`, onDown)
    host.addEventListener(`focus`, onFocus)
    host.addEventListener(`blur`, handleClose)
    onCleanup(() => {
      host.removeEventListener(`pointerdown`, onDown)
      host.removeEventListener(`focus`, onFocus)
      host.removeEventListener(`blur`, handleClose)
    })
  })
  const stateAttribute = () => (open() ? (delayed() ? `delayed-open` : `instant-open`) : `closed`)
  // Hoverable content: leaving the trigger toward the content keeps it open.
  let grace: Point[] | null = null
  const trackGrace = (e: PointerEvent) => {
    if (!grace) return
    const target = e.target as Node | null
    const point = { x: e.clientX, y: e.clientY }
    const overTrigger = anchorEl?.contains(target) ?? false
    const overContent = contentEl?.contains(target) ?? false
    if (overTrigger || overContent) grace = null
    else if (!inPolygon(point, grace)) {
      grace = null
      handleClose()
    }
  }
  // Radix tracks the grace area from an effect after the leave: the
  // pointer move that caused the leave itself is never judged.
  const leave = (e: PointerEvent, from: HTMLElement | undefined, to: HTMLElement | undefined) => {
    if (!from || !to || !untrack(open)) return
    const area = graceArea({ x: e.clientX, y: e.clientY }, from.getBoundingClientRect(), to.getBoundingClientRect())
    setTimeout(() => (grace = area), 0)
  }
  document.addEventListener(`pointermove`, trackGrace)
  onCleanup(() => document.removeEventListener(`pointermove`, trackGrace))
  const presence = createPresence(open)

  const Content = (): JSX.Element => {
    const layer = createLayer({ onFocusOutside: (e) => e.preventDefault(), onDismiss: handleClose })
    const [registered, setRegistered] = createSignal(false)
    const onOtherOpen = () => handleClose()
    const onScroll = (e: Event) => {
      const target = e.target as Node | null
      if (target && anchorEl && (target as Node).contains?.(anchorEl)) handleClose()
    }
    return (
      <Popper anchor={anchorEl} side={side()} align="center" sideOffset={OVERLAY_OFFSET} collisionPadding={OVERLAY_PADDING}>
        {(popper) => {
          const el = (
            <div {...part(`content`)} data-side={popper.placedSide()} data-align={popper.placedAlign()} data-state={stateAttribute()} data-xui-overlay="Tooltip" onPointerLeave={(e) => leave(e, contentEl, anchorEl)}>
              {content()}
              <VisuallyHidden id={contentId}>{content()}</VisuallyHidden>
            </div>
          ) as HTMLDivElement
          contentEl = el
          presence.ref(el)
          popper.setContent(el)
          bindStyle(el, () => popperContentStyle(`tooltip`, `trigger`, layer.pointerEvents(registered()), popper.isPositioned()))
          onMount(() => {
            layer.attach(el)
            setRegistered(true)
            // Another tooltip opening closes this one; so does scrolling the trigger away.
            setTimeout(() => document.addEventListener(TOOLTIP_OPEN, onOtherOpen), 0)
            window.addEventListener(`scroll`, onScroll, { capture: true })
            onCleanup(() => {
              document.removeEventListener(TOOLTIP_OPEN, onOtherOpen)
              window.removeEventListener(`scroll`, onScroll, { capture: true })
            })
          })
          return el
        }}
      </Popper>
    )
  }

  // The tooltip wraps its children in the ANCHOR (`<id>.anchor`), the frame
  // it shows against; the root is layout-transparent around it.
  return (
    <>
      <div {...props.rootProps} data-xui-overlay-root="">
        <div
          ref={anchorEl}
          {...part(`anchor`)}
          tabindex={hosted() ? undefined : `0`}
          aria-describedby={open() ? contentId : undefined}
          data-state={stateAttribute()}
          onPointerMove={(e) => {
            if (e.pointerType === `touch`) return
            if (!pointerMoveOpened && !grace) {
              if (openDelayed) handleDelayedOpen()
              else handleOpen()
              pointerMoveOpened = true
            }
          }}
          onPointerLeave={(e) => {
            clearTimeout(openTimer)
            pointerMoveOpened = false
            leave(e, anchorEl, contentEl)
          }}
          onPointerDown={() => {
            if (untrack(open)) handleClose()
            pointerDown = true
            document.addEventListener(`pointerup`, () => setTimeout(() => (pointerDown = false), 0), { once: true })
          }}
          onFocusIn={() => {
            if (!pointerDown) handleOpen()
          }}
          onFocusOut={handleClose}
          onClick={handleClose}
        >
          {props.children}
        </div>
      </div>
      <LayerPortal mount={ctx.portal}>
        <Show when={presence.mounted()}>
          <Content />
        </Show>
      </LayerPortal>
    </>
  )
}

// ---------------------------------------------------------------------------
// Menu (round 3: ONE native for press and context menus)
// ---------------------------------------------------------------------------

export interface MenuItem {
  label?: string
  value?: string
  kind?: `item` | `checkbox` | `separator` | `label` | `submenu` | `switch`
  icon?: string
  /** #EXP-1629: the glyph's tint (`$color.<name>`, or the host's colour). */
  iconColor?: string
  shortcut?: string
  checked?: boolean
  destructive?: boolean
  disabled?: boolean
  separator?: boolean
  items?: MenuItem[]
  /** EXP-1259: the submenu is a search list of its entries. */
  searchable?: boolean
  placeholder?: string
  /** #EXP-1629: a mono id before the label, muted text after it, a nested
   *  surface beside the row while hovered or highlighted. */
  identifier?: string
  detail?: string
  preview?: unknown
  /** #EXP-2696: an action that fires `select` and keeps the menu open. */
  keepOpen?: boolean
}

interface MenuRoot {
  close: () => void
  /** #EXP-2696: in the phone sheet, opening a submenu REPLACES the rows
   *  (its index at the shown level); null = submenus open beside. */
  drill?: () => ((index: number) => void) | null
  dir: () => `ltr` | `rtl`
  overlay: string
  openOn: string
  part: PartFn
  emit: NativeProps[`emit`]
  scope: () => string
}
const MenuRootContext = createContext<MenuRoot>()
/** The menu content's `--radix-<kind>-content-*` prefix. */
const menuKind = (root: MenuRoot) => (root.openOn === `contextmenu` ? `context-menu` : `dropdown-menu`)

function MenuEntry(props: { item: MenuItem; raw: Record<string, unknown> | undefined; path: string }): JSX.Element {
  const root = useContext(MenuRootContext)!
  const kind = () => (props.item.separator ? `separator` : (props.item.kind ?? `item`))
  return (
    <Dynamic
      component={(() => {
        const k = kind()
        if (k === `separator`) return MenuSeparator
        if (k === `label`) return MenuLabel
        if (k === `submenu`) return root.drill?.() ? MenuDrill : MenuSub
        // FEED-316: a switch entry IS a checkbox entry with THE compact Switch at its end.
        if (k === `checkbox` || k === `switch`) return MenuCheckbox
        return MenuPlainItem
      })()}
      item={props.item}
      raw={props.raw}
      path={props.path}
      root={root}
    />
  )
}

type EntryProps = { item: MenuItem; raw: Record<string, unknown> | undefined; path: string; root: MenuRoot }

function MenuSeparator(props: EntryProps): JSX.Element {
  return <div role="separator" aria-orientation="horizontal" {...props.root.part(`separator`)} />
}
function MenuLabel(props: EntryProps): JSX.Element {
  return <div {...props.root.part(`label`)}>{str(props.item.label)}</div>
}

function ItemIcon(props: { name?: string; color?: string }): JSX.Element {
  const ctx = useSurfaceContext()
  return <Show when={props.name}>{(name) => <IconGlyph icons={ctx.host.icons} name={name()} style={propColor(props.color) ? { color: propColor(props.color) } : undefined} />}</Show>
}
function Shortcut(props: { text?: string; part: PartFn }): JSX.Element {
  return <Show when={props.text}>{(t) => <span {...props.part(`shortcut`)}>{t()}</span>}</Show>
}
/** #EXP-1629: the mono id between the icon and the label. */
function Identifier(props: { text?: unknown; part: PartFn }): JSX.Element {
  return <Show when={typeof props.text === `string` && props.text ? (props.text as string) : null}>{(t) => <span {...props.part(`identifier`)}>{t()}</span>}</Show>
}
/** #EXP-1629: the muted detail after the label (before the shortcut / the indicator). */
function Detail(props: { text?: unknown; part: PartFn }): JSX.Element {
  return <Show when={typeof props.text === `string` && props.text ? (props.text as string) : null}>{(t) => <span {...props.part(`detail`)}>{t()}</span>}</Show>
}

function MenuPlainItem(props: EntryProps): JSX.Element {
  const disabled = () => bool(props.item.disabled)
  const row = createSelectable(disabled, (e) => {
    void props.root.emit(`select`, { value: props.item.value ?? props.item.label })
    // #EXP-2696: `keepOpen` = multi-pick, the menu stays.
    if (bool(props.item.keepOpen)) e.preventDefault()
  }, props.root.close)
  const pv = menuPreviewRow(useMenuPreviewApi(), props.path, hasPreview(props.item), isUsingKeyboard)
  return (
    <div
      ref={(el) => {
        row.ref(el)
        pv.ref(el)
      }}
      role="menuitem"
      {...props.root.part.with(`item`, { destructive: bool(props.item.destructive) }, disabled() && `disabled`)}
      data-destructive={props.item.destructive ? `true` : undefined}
      {...row.attrs()}
      onClick={row.handlers.onClick}
      onPointerDown={row.handlers.onPointerDown}
      onPointerUp={row.handlers.onPointerUp}
      onPointerMove={row.handlers.onPointerMove}
      onPointerEnter={pv.enter}
      onPointerLeave={(e: PointerEvent) => {
        row.handlers.onPointerLeave(e)
        pv.leave()
      }}
      onKeyDown={(e: KeyboardEvent) => {
        pv.key()
        row.handlers.onKeyDown(e)
      }}
      onFocus={() => {
        row.handlers.onFocus()
        pv.focus()
      }}
      onBlur={() => {
        row.handlers.onBlur()
        pv.blur()
      }}
    >
      <ItemIcon name={props.item.icon} color={props.item.iconColor} />
      <Identifier text={props.item.identifier} part={props.root.part} />
      <span class="xui-menu-label">{str(props.item.label)}</span>
      <Detail text={props.item.detail} part={props.root.part} />
      <Shortcut text={props.item.shortcut} part={props.root.part} />
    </div>
  )
}

function MenuCheckbox(props: EntryProps): JSX.Element {
  const ctx = useSurfaceContext()
  const disabled = () => bool(props.item.disabled)
  const checked = () => bool(props.item.checked)
  const isSwitch = () => props.item.kind === `switch`
  const sw = createMemo(() => menuSwitchParts(ctx.compiled.scope, checked(), ctx.states))
  const travel = createMemo(() => switchTravel(ctx.theme, `compact`))
  const row = createSelectable(disabled, (e) => {
    const next = !untrack(checked)
    const raw = props.raw?.checked
    if (isBinding(raw)) ctx.setData(absolutePath(raw[`@path`], props.root.scope()), next)
    void props.root.emit(`select`, { value: props.item.value ?? props.item.label, checked: next })
    e.preventDefault()
  }, props.root.close)
  const pv = menuPreviewRow(useMenuPreviewApi(), props.path, hasPreview(props.item), isUsingKeyboard)
  return (
    <div
      ref={(el) => {
        row.ref(el)
        pv.ref(el)
      }}
      role="menuitemcheckbox"
      aria-checked={checked() ? `true` : `false`}
      {...props.root.part(`item`, disabled() && `disabled`, checked() && `checked`)}
      data-state={checked() ? `checked` : `unchecked`}
      {...row.attrs()}
      onClick={row.handlers.onClick}
      onPointerDown={row.handlers.onPointerDown}
      onPointerUp={row.handlers.onPointerUp}
      onPointerMove={row.handlers.onPointerMove}
      onPointerEnter={pv.enter}
      onPointerLeave={(e: PointerEvent) => {
        row.handlers.onPointerLeave(e)
        pv.leave()
      }}
      onKeyDown={(e: KeyboardEvent) => {
        pv.key()
        row.handlers.onKeyDown(e)
      }}
      onFocus={() => {
        row.handlers.onFocus()
        pv.focus()
      }}
      onBlur={() => {
        row.handlers.onBlur()
        pv.blur()
      }}
    >
      <Show when={!isSwitch()}>
        <span {...props.root.part(`check`)}>
          <Show when={checked()}>
            <span data-state="checked">
              <BuiltinIcon slot="Menu.check" />
            </span>
          </Show>
        </span>
      </Show>
      <ItemIcon name={props.item.icon} color={props.item.iconColor} />
      <Identifier text={props.item.identifier} part={props.root.part} />
      <span class="xui-menu-label">{str(props.item.label)}</span>
      <Detail text={props.item.detail} part={props.root.part} />
      <Shortcut text={props.item.shortcut} part={props.root.part} />
      <Show when={isSwitch()}>
        <span class={sw().track.class} {...sw().track.attrs} style={css({ "--xui-switch-travel": `${travel()}px` })}>
          <span class={sw().thumb.class} {...sw().thumb.attrs} />
        </span>
      </Show>
    </div>
  )
}

/** #EXP-2696: a submenu row in the phone sheet: picking it shows its
 *  entries in place of the sheet's rows (`root.drill`). */
function MenuDrill(props: EntryProps): JSX.Element {
  const disabled = () => bool(props.item.disabled)
  const row = createSelectable(disabled, (e) => {
    e.preventDefault()
    props.root.drill?.()?.(Number(props.path.split(`.`).pop()))
  }, props.root.close)
  return (
    <div
      ref={row.ref}
      role="menuitem"
      aria-haspopup="menu"
      {...props.root.part(`item`, disabled() && `disabled`)}
      {...row.attrs()}
      onClick={row.handlers.onClick}
      onPointerDown={row.handlers.onPointerDown}
      onPointerUp={row.handlers.onPointerUp}
      onPointerMove={row.handlers.onPointerMove}
      onPointerLeave={row.handlers.onPointerLeave}
      onKeyDown={row.handlers.onKeyDown}
      onFocus={row.handlers.onFocus}
      onBlur={row.handlers.onBlur}
    >
      <ItemIcon name={props.item.icon} color={props.item.iconColor} />
      <Identifier text={props.item.identifier} part={props.root.part} />
      <span class="xui-menu-label">{str(props.item.label)}</span>
      <Detail text={props.item.detail} part={props.root.part} />
      <span {...props.root.part(`submenuIndicator`)}>
        <BuiltinIcon slot="Menu.submenuIndicator" />
      </span>
    </div>
  )
}

/** #EXP-2696: the sheet's Back row (the `back` part on the `item` look, the
 *  `Menu.back` glyph + `$string.back`): up one level, the sheet stays. */
function SheetBack(props: { root: MenuRoot; onBack: () => void }): JSX.Element {
  const ctx = useSurfaceContext()
  const row = createSelectable(() => false, (e) => {
    e.preventDefault()
    props.onBack()
  }, props.root.close)
  const attrs = () => {
    const a = props.root.part(`back`)
    return { ...a, class: String(a.class).replace(`xui-Menu-back`, `xui-Menu-item xui-Menu-back`) }
  }
  return (
    <div
      ref={row.ref}
      role="menuitem"
      {...attrs()}
      {...row.attrs()}
      onClick={row.handlers.onClick}
      onPointerDown={row.handlers.onPointerDown}
      onPointerUp={row.handlers.onPointerUp}
      onPointerMove={row.handlers.onPointerMove}
      onPointerLeave={row.handlers.onPointerLeave}
      onKeyDown={row.handlers.onKeyDown}
      onFocus={row.handlers.onFocus}
      onBlur={row.handlers.onBlur}
    >
      <BuiltinIcon slot="Menu.back" />
      <span class="xui-menu-label">{ctx.t(`back`)}</span>
    </div>
  )
}

function MenuSub(props: EntryProps): JSX.Element {
  const ctx = useSurfaceContext()
  const disabled = () => bool(props.item.disabled)
  const row = createMenuRow(disabled)
  const [open, setOpen] = createSignal(false)
  const triggerId = createUniqueId()
  const contentId = createUniqueId()
  const [trigger, setTrigger] = createSignal<HTMLElement>()
  const [content, setContent] = createSignal<HTMLElement>()
  let openTimer: ReturnType<typeof setTimeout> | undefined
  let graceTimer: ReturnType<typeof setTimeout> | undefined
  onCleanup(() => {
    clearTimeout(openTimer)
    clearTimeout(graceTimer)
  })
  const rtl = () => props.root.dir() === `rtl`
  const openKeys = () => [`Enter`, ` `, rtl() ? `ArrowLeft` : `ArrowRight`]
  const closeKey = () => (rtl() ? `ArrowRight` : `ArrowLeft`)
  const presence = createPresence(open)
  return (
    <>
      <div
        ref={(el) => {
          row.ref(el)
          setTrigger(el)
        }}
        role="menuitem"
        id={triggerId}
        aria-haspopup="menu"
        aria-expanded={open() ? `true` : `false`}
        aria-controls={contentId}
        data-state={open() ? `open` : `closed`}
        {...props.root.part(`item`, disabled() && `disabled`)}
        {...row.attrs()}
        onClick={() => {
          if (!untrack(disabled) && !untrack(open)) setOpen(true)
        }}
        onPointerMove={(e: PointerEvent) => {
          row.handlers.onPointerMove(e)
          if (e.pointerType !== `mouse`) return
          if (!untrack(disabled) && !untrack(open) && !openTimer) {
            row.level.setGrace(null)
            openTimer = setTimeout(() => {
              setOpen(true)
              openTimer = undefined
            }, 100)
          }
        }}
        onPointerLeave={(e: PointerEvent) => {
          if (e.pointerType !== `mouse`) return
          clearTimeout(openTimer)
          openTimer = undefined
          const rect = content()?.getBoundingClientRect()
          if (rect) {
            const s = content()?.dataset.side as Side
            const right = s === `right`
            const bleed = right ? -5 : 5
            const near = rect[right ? `left` : `right`]
            const far = rect[right ? `right` : `left`]
            row.level.setGrace({
              area: [
                { x: e.clientX + bleed, y: e.clientY },
                { x: near, y: rect.top },
                { x: far, y: rect.top },
                { x: far, y: rect.bottom },
                { x: near, y: rect.bottom },
              ],
              side: s,
            })
            clearTimeout(graceTimer)
            graceTimer = setTimeout(() => row.level.setGrace(null), 300)
          } else {
            if (row.level.onTriggerLeave(e)) return
            row.level.setGrace(null)
            row.handlers.onPointerLeave(e)
          }
        }}
        onKeyDown={(e: KeyboardEvent) => {
          const typingAhead = row.level.search() !== ``
          if (untrack(disabled) || (typingAhead && e.key === ` `)) return
          if (openKeys().includes(e.key)) {
            if (untrack(open)) content()?.focus({ preventScroll: true })
            else setOpen(true)
            e.preventDefault()
            return
          }
          row.handlers.onKeyDown(e)
        }}
        onFocus={row.handlers.onFocus}
        onBlur={row.handlers.onBlur}
      >
        <ItemIcon name={props.item.icon} color={props.item.iconColor} />
        <Identifier text={props.item.identifier} part={props.root.part} />
        <span class="xui-menu-label">{str(props.item.label)}</span>
        <Detail text={props.item.detail} part={props.root.part} />
        <span {...props.root.part(`submenuIndicator`)}>
          <BuiltinIcon slot="Menu.submenuIndicator" />
        </span>
      </div>
      <LayerPortal mount={ctx.portal}>
        <Show when={presence.mounted()}>
          <MenuContent
            anchor={trigger()}
            side={rtl() ? `left` : `right`}
            align="start"
            sideOffset={2}
            dir={props.root.dir()}
            kind={menuKind(props.root)}
            root={false}
            id={contentId}
            labelledBy={triggerId}
            state={() => (open() ? `open` : `closed`)}
            attrs={() => ({ ...props.root.part(`content`), "data-xui-overlay": `${props.root.overlay}.sub`, "data-searchable": props.item.searchable ? `true` : undefined })}
            setContent={(el) => {
              setContent(el)
              if (el) presence.ref(el)
            }}
            onDismiss={() => setOpen(false)}
            onEscapeKeyDown={(e) => {
              props.root.close()
              e.preventDefault()
            }}
            onFocusOutside={(e) => {
              if (insidePreview(e)) return
              // #EXP-2696: a nested submenu's search field takes the focus
              // before its layer registers under this one: still inside.
              if (inNestedSub(content(), e.target)) return e.preventDefault()
              if (e.target !== trigger()) setOpen(false)
            }}
            onInteractOutside={(e) => void insidePreview(e)}
            onCloseAutoFocus={(e) => e.preventDefault()}
            onKeyDown={(e) => {
              const el = content()
              if (el?.contains(e.target as Node) && e.key === closeKey()) {
                setOpen(false)
                trigger()?.focus()
                e.preventDefault()
              }
            }}
          >
            <Show when={props.item.searchable} fallback={<MenuEntries items={objects<MenuItem>(props.item.items)} raws={objects<Record<string, unknown>>(props.raw?.items)} path={`${props.path}.`} />}>
              <MenuSearch item={props.item} i={props.path} />
            </Show>
          </MenuContent>
        </Show>
      </LayerPortal>
    </>
  )
}

/** #EXP-2696: whether `target` sits in a submenu opened (directly or
 *  deeper) from a row of `content` (each sub content is labelled by its
 *  trigger row). */
function inNestedSub(content: HTMLElement | undefined, target: EventTarget | null): boolean {
  let sub = target instanceof Element ? target.closest<HTMLElement>(`[data-xui-overlay$=".sub"]`) : null
  while (sub && content && sub !== content) {
    const trigger = document.getElementById(sub.getAttribute(`aria-labelledby`) ?? ``)
    if (!trigger) return false
    if (content.contains(trigger)) return true
    sub = trigger.closest<HTMLElement>(`[data-xui-overlay$=".sub"]`)
  }
  return false
}

/** EXP-1259: a searchable submenu = the search list (head, the entries that
 *  match as menu rows, the highlighted one `selected`, the fade): its field
 *  takes the focus when it opens (and when the pointer enters), ↑/↓ move,
 *  Enter or Tab pick (the menu closes), ← at the caret's start returns to
 *  the parent row. The list itself is the SearchList's body (search.tsx). */
function MenuSearch(props: { item: MenuItem; i: string }): JSX.Element {
  const ctx = useSurfaceContext()
  const root = useContext(MenuRootContext)!
  const [query, setQuery] = createSignal(``)
  let box: HTMLDivElement | undefined
  // The field takes the focus once the opened content has it.
  onMount(() => {
    const frame = requestAnimationFrame(() => box?.querySelector<HTMLInputElement>(`input`)?.focus({ preventScroll: true }))
    onCleanup(() => cancelAnimationFrame(frame))
  })
  const rows = createMemo(() =>
    objects<MenuItem>(props.item.items)
      .map((entry, index) => ({ index, entry }))
      .filter(({ entry }) => entry.kind !== `separator` && entry.kind !== `label` && !entry.separator && searchMatches({ label: str(entry.label), identifier: entry.identifier }, query()))
      .map(({ index, entry }) => ({ index, item: { label: str(entry.label), value: str(entry.value ?? entry.label), icon: entry.icon, iconColor: entry.iconColor, identifier: entry.identifier, detail: entry.detail, disabled: bool(entry.disabled) } as SearchItem }))
  )
  return (
    <div
      ref={box}
      class="xui-menu-search"
      onPointerEnter={(e) => {
        const input = e.currentTarget.querySelector<HTMLInputElement>(`input`)
        if (input && !e.currentTarget.contains(document.activeElement)) input.focus({ preventScroll: true })
      }}
    >
      <SearchBody
        part={root.part}
        owner="Menu"
        suffix={`.${props.i}`}
        rows={rows()}
        query={query()}
        onQuery={setQuery}
        placeholder={str(props.item.placeholder) || ctx.t(`search`)}
        emptyText={ctx.t(`noResults`)}
        maxRows={8}
        showCount
        autoFocus
        leaveBubbles
        onPick={(picked) => {
          void root.emit(`select`, { value: picked.value })
          // #EXP-2696: a `keepOpen` entry keeps the menu open (multi-pick).
          if (!objects<MenuItem>(props.item.items).some((entry) => bool(entry.keepOpen) && str(entry.value ?? entry.label) === picked.value)) root.close()
        }}
        rowPart={(_, __, active) => root.part(`item`, active && `selected`)}
        renderRow={(row) => (
          <>
            <ItemIcon name={row.icon} color={row.iconColor} />
            <Identifier text={row.identifier} part={root.part} />
            <span class="xui-menu-label">{row.label}</span>
            <Detail text={row.detail} part={root.part} />
          </>
        )}
      />
    </div>
  )
}

/** The entries of one level. A submenu's `items` may be a binding (`{path}`
 *  to rows a host source feeds): the bind pass resolved it already. */
function MenuEntries(props: { items: MenuItem[]; raws: Record<string, unknown>[]; path: string }): JSX.Element {
  const indexes = createMemo(() => props.items.map((_, i) => i), undefined, { equals: (a, b) => a.length === b.length })
  return <For each={indexes()}>{(i) => <MenuEntry item={props.items[i]} raw={props.raws[i]} path={`${props.path}${i}`} />}</For>
}

/** Menu: `openOn: press` (default) = a dropdown menu, its ONE child the
 *  trigger (no child = the default outline Button from label/icon, no
 *  chevron), anchored bottom-start; `openOn: contextmenu` = a context menu
 *  over the child (right-click / long-press / Shift+F10 / the Menu key),
 *  opened at the pointer (the child's corner from the keyboard). */
export function MenuNative(props: NativeProps): JSX.Element {
  return (
    <Show when={props.props.openOn === `contextmenu`} fallback={<PressMenuOpening {...props} />}>
      <ContextMenuOpening {...props} />
    </Show>
  )
}

function createMenuRoot(props: NativeProps, part: PartFn, close: () => void, openOn: string): MenuRoot {
  const ctx = useSurfaceContext()
  useKeyboardTracking()
  return { close, dir: () => ctx.direction, overlay: `Menu`, openOn, part, emit: props.emit, scope: () => props.scope }
}

/** #EXP-2460: the Drawer recipe props a Menu's bottom sheet paints with. */
const MENU_SHEET_PROPS = { side: `bottom`, dismissible: true }

/** #EXP-2460 (overlay-geometry.json `sheet`): a press Menu on a compact
 *  touch viewport (`menuSheetMedia` at the theme's `md`), and not hosted,
 *  presents as THE bottom action sheet: the Drawer's
 *  overlay, content and handle parts (a drag down dismisses), its rows the
 *  Menu's. The Drawer parts while it does, else null. */
export function createMenuSheet(node: () => UiNode): Accessor<PartFn | null> {
  const ctx = useSurfaceContext()
  const md = () => Number(ctx.theme.tokens.breakpoint?.md) || MENU_SHEET_BREAKPOINT
  const compact = createMemo(() => createMediaQuery(menuSheetMedia(md()))())
  const sheetPart = parts({
    get node() {
      return { ...node(), component: `Drawer`, recipe: undefined }
    },
    props: MENU_SHEET_PROPS,
  })
  return () => (compact() && !ctx.host.popupHost ? sheetPart : null)
}

function PressMenuOpening(props: NativeProps): JSX.Element {
  const ctx = useSurfaceContext()
  const part = parts(props)
  const sheet = createMenuSheet(() => props.node)
  const label = () => str(props.props.label)
  const icon = () => str(props.props.icon)
  // #EDE-253: `open` (bindable, like Popover's): a host opens it; a dismiss,
  // a pick or the trigger writes the new value through + fires `change`.
  const [open, setOpen] = createMenuOpenState(props)
  const hasChild = () => props.node.children.length > 0
  // VAPP-276: `side` + `align`; `anchor` = a node elsewhere is the trigger
  // the popper measures (its child, when given, still toggles it).
  const anchorId = () => str(props.props.anchor)
  const anchored = () => Boolean(anchorId())
  const [wrapper, setWrapper] = createSignal<HTMLElement>()
  const contentId = createUniqueId()
  const linked = createAnchor(anchorId, wrapper, { haspopup: `menu`, toggle: () => setOpen(!untrack(open)), open: () => setOpen(true) }, open, contentId)
  // #EXP-2460: a Row's long-press (`attachRowLongPress`) opens this Menu.
  createEffect(() => {
    const el = wrapper()
    if (!el) return
    const onOpen = () => setOpen(true)
    el.addEventListener(MENU_OPEN_EVENT, onOpen)
    onCleanup(() => el.removeEventListener(MENU_OPEN_EVENT, onOpen))
  })
  return (
    <PressMenu
      part={part}
      sheet={sheet}
      emit={props.emit}
      scope={props.scope}
      items={objects<MenuItem>(props.props.items)}
      raws={objects<Record<string, unknown>>(props.node.props.items)}
      open={open}
      setOpen={setOpen}
      side={str(props.props.side, `bottom`) as Side}
      align={str(props.props.align, `start`) as `start` | `center` | `end`}
      anchor={() => (anchored() ? linked() : null)}
      hostAs={props.node.id}
      contentId={contentId}
      trigger={(t) => (
        <Show
          when={!anchored()}
          fallback={
            <div ref={setWrapper} {...overlayRootProps(props.rootProps, hasChild(), props.node.children[0] ?? null)}>
              <Show when={hasChild()}>
                <span class="xui-trigger" oncapture:click={() => setOpen(!untrack(open))}>
                  {props.children}
                </span>
              </Show>
            </div>
          }
        >
        <div ref={setWrapper} {...overlayRootProps(props.rootProps, true, props.node.children[0] ?? null)}>
          <Show
            when={hasChild()}
            fallback={
              // Round 2 §7: the default trigger = an outline button with the
              // icon (when set) and the label (`$string.menu` without one and
              // without an icon), no chevron.
              <button ref={t.ref} {...t.attrs()} {...part(`trigger`, open() && `open`)} aria-label={label() || ctx.t(`menu`)} onPointerDown={t.onPointerDown} onKeyDown={t.onKeyDown}>
                {icon() ? <IconGlyph icons={ctx.host.icons} name={icon()} class="xui-icon" width={16} height={16} /> : null}
                {label() || !icon() ? <span>{label() || ctx.t(`menu`)}</span> : null}
              </button>
            }
          >
            <span ref={t.ref} class="xui-trigger" {...t.attrs()} onPointerDown={t.onPointerDown} onKeyDown={t.onKeyDown}>
              {props.children}
            </span>
          </Show>
        </div>
        </Show>
      )}
    />
  )
}

/** What a press menu's trigger wires (`PressMenu`): its element, Radix's
 *  trigger attributes and the pointer / key opening. */
export interface PressMenuTrigger {
  ref: (el: HTMLElement) => void
  attrs: () => Attrs
  onPointerDown: (e: PointerEvent) => void
  onKeyDown: (e: KeyboardEvent) => void
}

/** THE press opening of the Menu (Radix DropdownMenu's root + trigger
 *  behaviour, the modal content in the overlay layer) around a trigger the
 *  painter draws: the Menu native's, and a native that opens THE Menu from
 *  its own part (EXP-1586: the ZoomableImage's percent). `part` = the Menu's
 *  parts; `emit` receives the rows' `select`. */
export function PressMenu(props: {
  part: PartFn
  emit: NativeProps[`emit`]
  scope: string
  items: MenuItem[]
  raws: Record<string, unknown>[]
  open: Accessor<boolean>
  setOpen: (open: boolean) => void
  side?: Side
  align?: `start` | `center` | `end`
  /** VAPP-276: the anchor node's element (`anchor` prop): placed against it,
   *  focus returns to it. */
  anchor?: Accessor<HTMLElement | null>
  contentId?: string
  /** VAPP-281: the Menu's id: `host.popupHost` may host it outside the surface. */
  hostAs?: string
  /** #EXP-2460: the Drawer parts while the Menu presents as the bottom
   *  sheet (`createMenuSheet`), else null. */
  sheet?: Accessor<PartFn | null>
  trigger: (t: PressMenuTrigger) => JSX.Element
}): JSX.Element {
  const ctx = useSurfaceContext()
  const open = () => props.open()
  const setOpen = (next: boolean) => props.setOpen(next)
  const triggerId = createUniqueId()
  const contentId = props.contentId ?? createUniqueId()
  const [own, setTrigger] = createSignal<HTMLElement>()
  const trigger = () => props.anchor?.() ?? own()
  const hosted = createHostedPopup(() => props.hostAs ?? ``, `Menu`, () => !!props.hostAs && open(), trigger, () => props.side ?? `bottom`, () => props.align ?? `start`)
  closeOnAnchorLost(open, trigger, () => setOpen(false), hosted.follow)
  useKeyboardTracking()
  const sheet = () => props.sheet?.() ?? null
  // #EXP-2696 (round-10 contract §3): the level the phone sheet shows: the
  // trail of opened submenus (indexes from the top), each replacing the rows
  // with its own; closing the menu returns to the top.
  const [trail, setTrail] = createSignal<number[]>([])
  createEffect(() => {
    if (!open()) setTrail([])
  })
  const level = createMemo(() => {
    let items = props.items
    let raws = props.raws
    let path = ``
    let item: MenuItem | null = null
    for (const i of trail()) {
      const entry = items[i]
      if (!entry || entry.kind !== `submenu`) break
      item = entry
      raws = objects<Record<string, unknown>>(raws[i]?.items)
      items = objects<MenuItem>(entry.items)
      path = `${path}${i}.`
    }
    return { item, items, raws, path }
  })
  let panel: HTMLElement | undefined
  const move = (next: number[]) => {
    setTrail(next)
    queueMicrotask(() => panel?.querySelector<HTMLElement>(`[role^="menuitem"],input`)?.focus({ preventScroll: true }))
  }
  const drill = (i: number) => move([...untrack(trail), i])
  const root: MenuRoot = { close: () => setOpen(false), drill: () => (sheet() ? drill : null), dir: () => ctx.direction, overlay: `Menu`, openOn: `press`, part: props.part, emit: props.emit, scope: () => props.scope }
  const preview = createMenuPreview(open)
  const presence = createPresence(open)
  const drag = createDragToDismiss(() => `bottom`, () => !!sheet(), () => setOpen(false), () => ctx.reducedMotion)
  let interactedOutside = false
  const triggerAttrs = (): Attrs => ({
    type: `button`,
    id: triggerId,
    "aria-haspopup": `menu`,
    "aria-expanded": open() ? `true` : `false`,
    "aria-controls": open() ? contentId : undefined,
    "data-state": open() ? `open` : `closed`,
  })
  const onPointerDown = (e: PointerEvent) => {
    if (e.button === 0 && e.ctrlKey === false) {
      const was = untrack(open)
      setOpen(!was)
      if (!was) e.preventDefault()
    }
  }
  const onKeyDown = (e: KeyboardEvent) => {
    if ([`Enter`, ` `].includes(e.key)) setOpen(!untrack(open))
    if (e.key === `ArrowDown`) setOpen(true)
    if ([`Enter`, ` `, `ArrowDown`].includes(e.key)) e.preventDefault()
  }
  return (
    <MenuRootContext.Provider value={root}>
    <MenuPreviewContext.Provider value={anyPreview(props.items) ? preview : null}>
      {props.trigger({ ref: setTrigger, attrs: triggerAttrs, onPointerDown, onKeyDown })}
      <Show when={open() && sheet()}>
        {(s) => (
          <LayerPortal mount={ctx.portal ?? document.body}>
            <div data-state="open" {...s()(`overlay`, `open`)} data-xui-overlay-backdrop="Menu" style={{ "pointer-events": `auto` }} aria-hidden="true" />
          </LayerPortal>
        )}
      </Show>
      <LayerPortal mount={popupMount(hosted(), ctx.portal)}>
        <Show when={presence.mounted()}>
          <MenuContent
            anchor={trigger()}
            side={sheet() ? `bottom` : (props.side ?? `bottom`)}
            align={sheet() ? `start` : (props.align ?? `start`)}
            avoidCollisions={sheet() ? false : undefined}
            sideOffset={OVERLAY_OFFSET}
            dir={root.dir()}
            kind={menuKind(root)}
            root
            id={contentId}
            labelledBy={triggerId}
            state={() => (open() ? `open` : `closed`)}
            attrs={() => {
              const s = sheet()
              // #EXP-2460: the bottom sheet (the popper wrapper pinned to the
              // viewport's bottom edge by the base CSS on `data-xui-sheet`).
              return s ? { ...s(`content`, open() && `open`), "data-xui-sheet": ``, "data-xui-overlay": `Menu`, "data-open-on": `press` } : { ...props.part(`content`, open() && `open`), "data-xui-overlay": `Menu`, "data-open-on": `press` }
            }}
            setContent={(el) => {
              if (!el) return
              panel = el
              presence.ref(el)
              drag.setPanel(el)
            }}
            onDismiss={() => setOpen(false)}
            onInteractOutside={(e) => {
              if (insidePreview(e)) return
              const original = e.detail.originalEvent as PointerEvent
              const ctrlLeftClick = original.button === 0 && original.ctrlKey === true
              if (original.button === 2 || ctrlLeftClick) interactedOutside = true
            }}
            onCloseAutoFocus={(e) => {
              if (!interactedOutside) trigger()?.focus()
              interactedOutside = false
              e.preventDefault()
            }}
          >
            <Show when={sheet()}>
              {(s) => <div {...s()(`handle`)} aria-hidden="true" onPointerDown={drag.onPointerDown} onPointerMove={drag.onPointerMove} onPointerUp={drag.onPointerUp} on:pointercancel={drag.onPointerCancel} />}
            </Show>
            <Show when={sheet() && level().item}>
              <SheetBack root={root} onBack={() => move(untrack(trail).slice(0, -1))} />
            </Show>
            <For each={[level().path]}>
              {(path) => (
                <Show when={untrack(level).item?.searchable} fallback={<MenuEntries items={level().items} raws={level().raws} path={path} />}>
                  <MenuSearch item={untrack(level).item!} i={path.slice(0, -1)} />
                </Show>
              )}
            </For>
          </MenuContent>
        </Show>
      </LayerPortal>
      <Show when={open() && anyPreview(props.items)}>
        <MenuPreviewPanel api={preview} items={props.items} part={props.part} emit={props.emit} />
      </Show>
    </MenuPreviewContext.Provider>
    </MenuRootContext.Provider>
  )
}

function ContextMenuOpening(props: NativeProps): JSX.Element {
  const ctx = useSurfaceContext()
  const part = parts(props)
  const items = () => objects<MenuItem>(props.props.items)
  // #EDE-253: `open` (bindable, like Popover's); an opening with no pointer
  // point (a host's `open`) sits at the area's corner, as the keyboard's.
  const [open, setOpen] = createMenuOpenState(props)
  const [point, setPoint] = createSignal({ x: 0, y: 0 })
  let pointed = false
  createEffect(
    on(open, (o, was) => {
      if (o && !was && !pointed && area) {
        const r = area.getBoundingClientRect()
        setPoint({ x: r.left + 8, y: r.top + 8 })
      }
      pointed = false
    })
  )
  const root = createMenuRoot(props, part, () => setOpen(false), `contextmenu`)
  const preview = createMenuPreview(open)
  const presence = createPresence(open)
  let longPress: ReturnType<typeof setTimeout> | undefined
  const clearLongPress = () => clearTimeout(longPress)
  onCleanup(clearLongPress)
  const openAt = (e: { clientX: number; clientY: number }) => {
    setPoint({ x: e.clientX, y: e.clientY })
    pointed = !untrack(open)
    setOpen(true)
  }
  const anchor: VirtualElement = { getBoundingClientRect: () => DOMRect.fromRect({ width: 0, height: 0, ...point() }) }
  let area: HTMLDivElement | undefined
  closeOnAnchorLost(open, () => area, () => setOpen(false))
  return (
    <MenuRootContext.Provider value={root}>
    <MenuPreviewContext.Provider value={anyPreview(items()) ? preview : null}>
      <div
        {...props.rootProps}
        ref={(el: HTMLDivElement) => (area = el)}
        data-state={open() ? `open` : `closed`}
        on:contextmenu={(e: MouseEvent) => {
          clearLongPress()
          openAt(e)
          e.preventDefault()
        }}
        onPointerDown={(e: PointerEvent) => {
          // #EXP-1945: a long-press on a ready picture is the host's image menu.
          if (e.pointerType === `mouse` || imageMenuOwns(e.target)) return
          clearLongPress()
          longPress = setTimeout(() => openAt(e), 700)
        }}
        onPointerMove={(e: PointerEvent) => e.pointerType !== `mouse` && clearLongPress()}
        on:pointercancel={(e: PointerEvent) => e.pointerType !== `mouse` && clearLongPress()}
        onPointerUp={(e: PointerEvent) => e.pointerType !== `mouse` && clearLongPress()}
        onKeyDown={(e: KeyboardEvent) => {
          if ((e.key === `F10` && e.shiftKey) || e.key === `ContextMenu`) {
            e.preventDefault()
            const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
            e.currentTarget!.dispatchEvent(new MouseEvent(`contextmenu`, { bubbles: true, cancelable: true, clientX: r.left + 8, clientY: r.top + 8 }))
          }
        }}
      >
        {props.children}
      </div>
      <LayerPortal mount={ctx.portal}>
        <Show when={presence.mounted()}>
          <MenuContent
            anchor={anchor}
            side="right"
            align="start"
            sideOffset={2}
            dir={root.dir()}
            kind={menuKind(root)}
            root
            state={() => (open() ? `open` : `closed`)}
            attrs={() => ({ ...part(`content`, open() && `open`), "data-xui-overlay": `Menu`, "data-open-on": `contextmenu` })}
            setContent={(el) => el && presence.ref(el)}
            onDismiss={() => setOpen(false)}
            onInteractOutside={(e) => void insidePreview(e)}
            onCloseAutoFocus={() => undefined}
          >
            <MenuEntries items={items()} raws={objects<Record<string, unknown>>(props.node.props.items)} path="" />
          </MenuContent>
        </Show>
      </LayerPortal>
      <Show when={open() && anyPreview(items())}>
        <MenuPreviewPanel api={preview} items={items()} part={part} emit={props.emit} />
      </Show>
    </MenuPreviewContext.Provider>
    </MenuRootContext.Provider>
  )
}

// ---------------------------------------------------------------------------
// Toast
// ---------------------------------------------------------------------------

/** Toast (contract §3): in the TOAST layer, newest nearest the edge, at most
 *  3 visible (base CSS). The renderer runs `duration` (0 = sticky), PAUSED
 *  while hovered or focused, then writes `open: false` and fires `dismiss`
 *  + `change`. `error` is assertive, the rest polite; never takes focus. */
export function ToastNative(props: NativeProps): JSX.Element {
  const ctx = useSurfaceContext()
  const part = parts(props)
  const [open, setOpenState] = createBoundState(
    () => props.node,
    () => props.scope,
    `open`,
    () => (props.props.open === undefined ? true : bool(props.props.open))
  )
  const [leaving, setLeaving] = createSignal(false)
  const [paused, setPaused] = createSignal(false)
  const duration = () => (props.props.duration === undefined ? 5000 : Math.max(0, num(props.props.duration, 5000)))
  const type = () => str(props.props.type, `info`)
  let remaining = untrack(duration)
  let startedAt = 0
  const close = () => {
    setOpenState(false)
    void props.emit(`dismiss`, undefined, { open: false })
    void props.emit(`change`, { open: false }, { open: false })
  }
  // Exit: keep the element for the motion duration with data-state=closed.
  const [shown, setShown] = createSignal(untrack(open))
  createEffect(
    on(open, (o) => {
      if (o) {
        setShown(true)
        setLeaving(false)
        remaining = untrack(duration)
        return
      }
      if (!untrack(shown)) return
      setLeaving(true)
      const ms = ctx.reducedMotion ? 0 : (ctx.theme.tokens.motion?.standard ?? 180)
      const t = setTimeout(() => {
        setShown(false)
        setLeaving(false)
      }, ms)
      onCleanup(() => clearTimeout(t))
    }, { defer: true })
  )
  createEffect(() => {
    if (!open() || duration() === 0 || paused()) return
    startedAt = Date.now()
    const t = setTimeout(close, remaining)
    onCleanup(() => {
      clearTimeout(t)
      remaining = Math.max(0, remaining - (Date.now() - startedAt))
    })
  })
  const assertive = () => type() === `error`
  return (
    <LayerPortal mount={shown() ? ctx.toastLayer : null}>
      <div
        {...props.rootProps}
        role={assertive() ? `alert` : `status`}
        aria-live={assertive() ? `assertive` : `polite`}
        aria-atomic="true"
        data-state={leaving() ? `closed` : `open`}
        data-xui-overlay="Toast"
        onPointerEnter={() => setPaused(true)}
        onPointerLeave={() => setPaused(false)}
        onFocusIn={() => setPaused(true)}
        onFocusOut={() => setPaused(false)}
        onKeyDown={(e: KeyboardEvent) => {
          if (e.key === `Escape` && props.props.dismissible !== false) {
            e.stopPropagation()
            close()
          }
        }}
      >
        <span {...part(`icon`)}>
          <BuiltinIcon slot={`Toast.icon.${type()}`} />
        </span>
        <div class="xui-toast-text">
          <span {...part(`title`)}>{str(props.props.title)}</span>
          {str(props.props.description) ? <span {...part(`description`)}>{str(props.props.description)}</span> : null}
        </div>
        {str(props.props.actionLabel) ? (
          <button type="button" {...part(`action`)} onClick={() => void props.emit(`action`)}>
            {str(props.props.actionLabel)}
          </button>
        ) : null}
        {props.props.dismissible !== false ? (
          <button type="button" {...part(`close`)} aria-label={ctx.t(`dismiss`)} onClick={close}>
            <BuiltinIcon slot="Toast.close" />
          </button>
        ) : null}
      </div>
    </LayerPortal>
  )
}

export const NATIVES_OVERLAYS: Record<string, Component<NativeProps>> = {
  Dialog: DialogNative,
  Drawer: DrawerNative,
  Popover: PopoverNative,
  Tooltip: TooltipNative,
  Menu: MenuNative,
  Toast: ToastNative,
}
