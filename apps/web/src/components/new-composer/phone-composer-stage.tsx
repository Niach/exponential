import { useLayoutEffect, useRef, useState, type ReactNode } from "react"
import { NEW_COMPOSER } from "@exp/domain-contract/new-composer"
import { cn } from "@exp/ui"

// #EXP-2696 plan v4 (new-composer.json PRESENTATION): a phone docks the
// composer as a SHEET (bottom-anchored, rounded top, as tall as its
// content) for a chat tab, and grows it into the FULL-SCREEN page for the
// Issue tab, and back: the panel eases its height and corners over
// `motion.presentMs` on one spring-like curve; reduced motion = instant.
// The stage fills its parent; the panel stands on the stage's bottom edge
// (the host lifts the stage onto the keyboard).

/** The shared spring ×4, as a CSS curve (a soft overshoot-free settle). */
export const PRESENT_EASE = `cubic-bezier(0.32, 0.72, 0, 1)`

export function PhoneComposerStage({
  full,
  header,
  className,
  panelClassName,
  children,
}: {
  /** The Issue tab: the panel fills the stage. */
  full: boolean
  /** Full screen only: the page's top bar (Back). */
  header?: ReactNode
  className?: string
  panelClassName?: string
  children: ReactNode
}) {
  const contentRef = useRef<HTMLDivElement>(null)
  const [natural, setNatural] = useState<number | null>(null)
  // Opened full screen (the Issue tab), the sheet has no height yet: it
  // starts from the page's while measured, so the first shrink animates too.
  const [startedFull] = useState(full)

  // The sheet is as tall as its content: measured while docked (the
  // content is not stretched then), kept while full screen.
  useLayoutEffect(() => {
    const node = contentRef.current
    if (full || !node) return
    const measure = () => setNatural(node.getBoundingClientRect().height)
    measure()
    if (typeof ResizeObserver === `undefined`) return
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    return () => observer.disconnect()
  }, [full])

  return (
    <div data-testid="phone-composer-stage" className={cn(`relative min-h-0 flex-1`, className)}>
      <div
        data-testid="phone-composer-panel"
        data-presentation={full ? `fullscreen` : `sheet`}
        className={cn(
          // Reduced motion: no transition (the inline style sets only the
          // duration and curve, never the property).
          `absolute inset-x-0 bottom-0 flex flex-col overflow-hidden bg-background transition-[height,border-radius] motion-reduce:transition-none`,
          // #EXP-2425: the `/` and `@` menus open above the field, past the
          // sheet's top edge: the sheet must not clip one while it is open.
          `has-[[data-slot=typeahead-menu]]:overflow-visible`,
          full ? `rounded-t-none` : `rounded-t-2xl border-t border-glass-stroke-card shadow-[0_-8px_32px_var(--glass-shadow)]`,
          panelClassName
        )}
        style={{
          height: full ? `100%` : natural === null ? (startedFull ? `100%` : `auto`) : natural,
          transitionDuration: `${NEW_COMPOSER.motion.presentMs}ms`,
          transitionTimingFunction: PRESENT_EASE,
        }}
      >
        <div ref={contentRef} className={cn(`flex min-h-0 flex-col`, full ? `h-full` : `flex-none`)}>
          {full ? (
            header ? <div className="shrink-0">{header}</div> : null
          ) : (
            <div aria-hidden className="mx-auto mt-2 mb-1 h-1 w-9 shrink-0 rounded-full bg-muted-foreground/30" />
          )}
          {children}
        </div>
      </div>
    </div>
  )
}
