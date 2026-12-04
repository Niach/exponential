import { useEffect, useRef, useState, type ReactNode } from "react"
import { cn } from "./cn"
import { useAnswerTarget } from "./decision-card"
import { MobileWorkBar, MobileWorkCapsule } from "./mobile-work-bar"

// EXP-1316: THE phone reply box ×3 (iOS `FloatingComposer`, Android
// `FloatingComposer.kt`): the chat conversation AND the session view on a
// phone. Collapsed = the floating bar's capsule reading the placeholder
// (`MobileWorkBar` / `MobileWorkCapsule`, over the content above the bottom
// edge fade, never pushing it); a tap expands it into THE Composer card the
// host hands in (text, + images/files, send, Stop while busy); a press
// outside the card (or Tab / Escape leaving it) collapses it. The card stays MOUNTED while collapsed, so a draft
// survives (the capsule then reads the draft instead of the placeholder).
// Web md+ keeps the in-flow Composer box.

/** The scroll clearance a conversation reserves under the capsule. */
export { MOBILE_WORK_BAR_CLEARANCE as FLOATING_COMPOSER_CLEARANCE } from "./mobile-work-bar"

/** A popover or sheet the card opened, portalled out of it. */
const POPUP_SELECTOR = `[data-radix-popper-content-wrapper], [role="dialog"]`

export function FloatingComposer({
  placeholder,
  children,
  defaultExpanded = false,
  hidden = false,
  testId = `floating-composer`,
  above,
}: {
  /** The capsule's words while collapsed (`Reply…`). */
  placeholder: string
  /** THE Composer card (the app's `SessionComposer`). */
  children: ReactNode
  defaultExpanded?: boolean
  /** Another bottom-edge owner is up (a card took the composer's place). */
  hidden?: boolean
  testId?: string
  /** EXP-1211: shown over the capsule AND the card (the quick replies). */
  above?: ReactNode
}) {
  const [expanded, setExpanded] = useState(defaultExpanded)
  const [draft, setDraft] = useState(``)
  const cardRef = useRef<HTMLDivElement | null>(null)
  const aboveRef = useRef<HTMLDivElement | null>(null)

  // #EXP-2370: what rides over the capsule (the quick replies, the weekly
  // limit Alert) is published as `--phone-composer-above`, so the Dock band's
  // phone clearance grows with it and no card runs under it.
  useEffect(() => {
    const node = aboveRef.current
    const root = document.documentElement
    if (!node || typeof ResizeObserver === `undefined`) return
    const publish = () => root.style.setProperty(`--phone-composer-above`, `${node.offsetHeight}px`)
    publish()
    const observer = new ResizeObserver(publish)
    observer.observe(node)
    return () => {
      observer.disconnect()
      root.style.removeProperty(`--phone-composer-above`)
    }
  }, [above])

  // #EXP-2382 (decision-card.json ANSWER MODE): a card's answer row opens
  // the card at once, its field focused (the keyboard comes up with it).
  const answerTarget = useAnswerTarget()
  useEffect(() => {
    if (answerTarget) setExpanded(true)
  }, [answerTarget])

  // #EXP-2382: the OPEN card is taller than the capsule; its extra height is
  // published as `--phone-composer-open`, so the Dock band (the waiting
  // card) stays above it and never runs under it.
  const capsuleHeight = useRef(0)
  useEffect(() => {
    const node = cardRef.current
    const root = document.documentElement
    if (!expanded || !node || typeof ResizeObserver === `undefined`) {
      root.style.removeProperty(`--phone-composer-open`)
      return
    }
    const publish = () =>
      root.style.setProperty(`--phone-composer-open`, `${Math.max(0, node.offsetHeight - (capsuleHeight.current || 48))}px`)
    publish()
    const observer = new ResizeObserver(publish)
    observer.observe(node)
    return () => {
      observer.disconnect()
      root.style.removeProperty(`--phone-composer-open`)
    }
  }, [expanded])

  // Expanding hands the field the focus (the keyboard comes up with it).
  useEffect(() => {
    if (!expanded) return
    cardRef.current?.querySelector<HTMLElement>(`textarea, [contenteditable="true"]`)?.focus()
  }, [expanded])

  const collapse = () => {
    const field = cardRef.current?.querySelector<HTMLTextAreaElement>(`textarea`)
    setDraft(field?.value.trim() ?? ``)
    setExpanded(false)
  }
  const collapseRef = useRef(collapse)
  collapseRef.current = collapse

  // A press OUTSIDE the card collapses it — from a document `pointerdown`,
  // not the field's blur: Safari (iOS and macOS) does not focus buttons on
  // tap, so a tap on Send or the file picker blurred the textarea with
  // relatedTarget null and the card went display:none between pointerdown
  // and click, swallowing the click. A press inside the card, or in a popover
  // / dialog it opened (portalled out of it), keeps it open.
  useEffect(() => {
    if (!expanded) return
    const onPointerDown = (event: Event) => {
      const card = cardRef.current
      const target = event.target
      if (!card || !(target instanceof Node)) return
      if (card.contains(target)) return
      if (
        target instanceof Element &&
        target.closest(POPUP_SELECTOR)
      ) {
        return
      }
      collapseRef.current()
    }
    document.addEventListener(`pointerdown`, onPointerDown, true)
    return () => document.removeEventListener(`pointerdown`, onPointerDown, true)
  }, [expanded])

  return (
    <MobileWorkBar
      hidden={hidden}
      expanded={
        <div data-testid={testId} data-expanded={expanded}>
          {above && (
            <div ref={aboveRef} className="pb-2 empty:hidden">
              {above}
            </div>
          )}
          {!expanded && (
            <MobileWorkCapsule
              ref={(node: HTMLButtonElement | null) => {
                if (node) capsuleHeight.current = node.offsetHeight
              }}
              className={cn(`w-full`, draft && `text-foreground`)}
              data-testid={`${testId}-capsule`}
              onClick={() => setExpanded(true)}
            >
              <span className="min-w-0 truncate">{draft || placeholder}</span>
            </MobileWorkCapsule>
          )}
          <div
            ref={cardRef}
            className={cn(!expanded && `hidden`)}
            onBlur={(event) => {
              // Keyboard dismissal only (Tab leaving the card): a blur with
              // no relatedTarget is a Safari tap or the window losing focus,
              // and the pointerdown listener above owns taps.
              const next = event.relatedTarget as Node | null
              if (!next || event.currentTarget.contains(next)) return
              // The card's own popups (the model pin's sheet, the ring's
              // usage sheet) portal out of it: focus moving there stays in.
              if (next instanceof Element && next.closest(POPUP_SELECTOR)) return
              collapse()
            }}
            onKeyDown={(event) => {
              // An Escape the field's own menu (`/`, `@`) consumed is not
              // the reader leaving the card.
              if (event.key === `Escape` && !event.defaultPrevented) collapse()
            }}
          >
            {children}
          </div>
        </div>
      }
    />
  )
}
