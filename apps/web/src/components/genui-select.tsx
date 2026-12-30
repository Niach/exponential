import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react"
import { createPortal } from "react-dom"
import { cn, useColorMode, type MenuAnchor } from "@exp/ui"
import { DEFAULT_THEME_ID, type NestedNode } from "@exponential_app/eui"
import { ExponentialSurface, useSurface, type HostPlugin, type IconMap } from "@exponential_app/eui-react"
import { exponentialUiIcons } from "@/lib/exponential-ui-icons"

// #EXP-2628: THE app picker on the web = one genUI Select in its own surface
// (the shared picker ×4: search past 8, presets, avatars, sections, the phone
// sheet). A family hands in the Select node's props (built by its pure model)
// and gets the chosen value back. Three ways to show it:
// - its own trigger (`triggerVariant` in `props`);
// - a host's own trigger (`trigger`: a chip, a row): the Select's trigger
//   lies invisible under it, so the popup anchors there;
// - no trigger (`hideTrigger`, a menu item): the popup opens at `anchor`
//   (else where it is mounted), portaled to the document.
// `open: true` opens the popup (a shortcut, a menu item); the host's
// `onOpenChange(false)` follows at once.

export interface GenuiSelectProps {
  /** One per mounted picker kind (the surface's id). */
  surfaceId: string
  /** The Select node's props (`options`, `value`, `multiple`, …). */
  props: Record<string, unknown>
  /** The Select node's style (a flash, a width). */
  style?: Record<string, unknown>
  disabled?: boolean
  /** A pick: the value (a multiple Select: the chosen values). */
  onChange: (value: string | string[]) => void
  /** A host-drawn trigger (see above). */
  trigger?: ReactNode
  hideTrigger?: boolean
  /** `hideTrigger`: where the popup anchors. */
  anchor?: MenuAnchor
  open?: boolean
  onOpenChange?: (open: boolean) => void
  /** The popup closed (picked or dismissed). */
  onClose?: () => void
  /** The options' glyphs (default: the app's icon registry). Stable. */
  icons?: IconMap
  className?: string
}

export function GenuiSelect({ trigger, hideTrigger, anchor, open: controlledOpen, onOpenChange, disabled, className, ...rest }: GenuiSelectProps) {
  const [uncontrolledOpen, setUncontrolledOpen] = useState(false)
  const open = controlledOpen ?? uncontrolledOpen
  const changeOpen = (next: boolean) => (onOpenChange ?? setUncontrolledOpen)(next)
  const hosted = Boolean(trigger) || Boolean(hideTrigger)
  const select = (
    <SelectSurface {...rest} disabled={disabled} hidden={hosted} requestOpen={open && !disabled} onOpened={() => changeOpen(false)} />
  )
  if (trigger) {
    return (
      <div
        className={cn(`relative min-w-0`, className)}
        onClick={() => {
          if (!disabled) changeOpen(true)
        }}
      >
        {trigger}
        <div className="pointer-events-none absolute inset-0">{select}</div>
      </div>
    )
  }
  // Portaled: a blurred header would trap the popup's fixed layer in its box.
  if (hideTrigger) return <HiddenSelect anchor={anchor}>{select}</HiddenSelect>
  return <span className={cn(SELECT_PILL_HUG, className)}>{select}</span>
}

/** #EXP-2663: a surface is an inline-size container with no intrinsic
 *  width, so in a content-sized row (the composer's tools, the draft page's
 *  scope line) a bare pill collapsed to 0 and its trigger painted as an
 *  empty square over its neighbours. Lifted here so the pill hugs its
 *  trigger, capped by the host's max width (`!`: the surface's own
 *  unlayered sheet outranks the utilities layer). */
export const SELECT_PILL_HUG = `inline-flex min-w-0 shrink [&_.xui-surface]:max-w-full [&_.xui-container]:w-max! [&_.xui-container]:max-w-full! [&_.xui-container]:[container-type:normal]!`

/** A Select with no trigger of its own, fixed at `anchor` (else at the spot
 *  it is mounted) on the document's top layer. */
function HiddenSelect({ anchor, children }: { anchor?: MenuAnchor; children: ReactNode }) {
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

const CHANGE = `genui-select-change`

function SelectSurface({
  surfaceId,
  props,
  style,
  disabled,
  hidden,
  requestOpen,
  onOpened,
  onChange,
  onClose,
  icons = exponentialUiIcons,
}: Pick<GenuiSelectProps, `surfaceId` | `props` | `style` | `disabled` | `onChange` | `onClose` | `icons`> & {
  hidden: boolean
  requestOpen: boolean
  onOpened: () => void
}) {
  const tree = useMemo<NestedNode>(
    () => ({
      id: `${surfaceId}-root`,
      component: `Box`,
      style: hidden ? { display: `flex`, width: `100%`, height: `100%` } : { display: `flex`, flexDirection: `row`, minWidth: 0 },
      children: [
        {
          id: surfaceId,
          component: `Select`,
          props: { ...props, open: { "@path": `/open` }, ...(disabled ? { disabled: true } : {}) },
          // Hidden: the trigger only anchors the popup (the host's covers it).
          ...(hidden ? { style: { opacity: 0, width: `100%`, height: `100%`, overflow: `hidden` } } : style ? { style } : {}),
          on: { change: { event: { name: CHANGE } } },
        },
      ],
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [surfaceId, JSON.stringify(props), JSON.stringify(style ?? null), disabled, hidden]
  )
  const surface = useSurface({ surfaceId, initial: tree, data: { open: false } })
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
  const changeRef = useRef(onChange)
  changeRef.current = onChange
  const closeRef = useRef(onClose)
  closeRef.current = onClose
  const host = useMemo<HostPlugin>(
    () => ({
      icons,
      onAction: (event) => {
        if (event.name !== CHANGE) return
        // The popup's open / close fires `change {open}` with no value.
        const payload = event.payload as { value?: unknown; open?: unknown } | undefined
        if (payload?.open === false) closeRef.current?.()
        if (!payload || !(`value` in payload)) return
        const raw = payload.value
        changeRef.current(Array.isArray(raw) ? raw.map(String) : typeof raw === `string` ? raw : ``)
      },
    }),
    [icons]
  )
  return (
    <ExponentialSurface
      surface={surface}
      host={host}
      theme={DEFAULT_THEME_ID}
      mode={useColorMode()}
      width="auto"
      {...(hidden ? { style: { width: `100%`, height: `100%` } } : {})}
    />
  )
}

export interface GenuiSelectAtProps extends Pick<GenuiSelectProps, `surfaceId` | `props` | `onChange` | `onClose` | `icons`> {
  disabled?: boolean
  /** A host-drawn trigger (a chip, a row, an icon button): a press opens the
   *  Select at its box. Without one, the host drives `open` at `anchor`. */
  trigger?: ReactNode
  /** No trigger (a menu item): where the popup anchors. */
  anchor?: MenuAnchor
  open?: boolean
  onOpenChange?: (open: boolean) => void
  className?: string
}

/** #EXP-2628: THE Select mounted only while it shows: a press on the host's
 *  trigger (or the host's `open`, a menu item) mounts it at that box and
 *  opens it; it unmounts when the popup closes. A list of rows (each with a
 *  status and a priority control) pays for no surface until one opens. */
export function GenuiSelectAt({ trigger, anchor, open, onOpenChange, disabled, className, onClose, ...rest }: GenuiSelectAtProps) {
  const [at, setAt] = useState<MenuAnchor | null>(null)
  const [requested, setRequested] = useState(false)
  useEffect(() => {
    if (!open || disabled) return
    setAt(anchor ?? { x: 0, y: 0, width: 0, height: 0 })
    setRequested(true)
    onOpenChange?.(false)
  }, [open, disabled, anchor, onOpenChange])
  const select = at ? (
    <GenuiSelect
      {...rest}
      hideTrigger
      anchor={at}
      open={requested}
      onOpenChange={setRequested}
      onClose={() => {
        setAt(null)
        onClose?.()
      }}
    />
  ) : null
  if (!trigger) return select
  return (
    <span
      className={cn(`inline-flex min-w-0`, className)}
      onClickCapture={(event) => {
        // The popup is portaled: its clicks bubble here through React.
        if (disabled || !event.currentTarget.contains(event.target as Node)) return
        const rect = event.currentTarget.getBoundingClientRect()
        setAt({ x: rect.left, y: rect.top, width: rect.width, height: rect.height })
        setRequested(true)
      }}
    >
      {trigger}
      {select}
    </span>
  )
}
