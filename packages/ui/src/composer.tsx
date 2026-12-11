import * as React from "react"

import { cn } from "./cn"
import { CircleArrowUp, CircleStop } from "lucide-react"
import { Button } from "@exponential_app/eui-react/primitives/button"

// EXP-790: the send glyph is ONE concept everywhere a composer renders —
// comments, support replies, steering, the chat launcher — and a working
// agent swaps it for the stop glyph (`ui-stop`). Both resolve through the
// shared registry (packages/icons/icons.json), so the natives draw the same.
const UiSubmitIcon = CircleArrowUp
const UiStopIcon = CircleStop

// EXP-698 — the ONE composer card. Comments, agent steering and support
// replies are the same object: a 16-radius glass card laid out as a COLUMN —
// an optional leading row (the support Reply/Note toggle), an optional strip
// (pending attachments / images), the field itself, then the tool row with the
// submit glyph pushed to the far right. It owns CHROME AND LAYOUT ONLY; every
// caller keeps its own field, upload and send logic.
//
// `opaque` is for a composer that FLOATS over content (a popover, a sheet):
// the card fill composited over the solid popover surface instead of over
// whatever scrolls behind it, under the stronger hairline.

interface ComposerProps extends React.ComponentProps<`div`> {
  /** Floating over content: solid card composite + the strong hairline. */
  opaque?: boolean
  /** A row above the field — the support composer's Reply/Note pills. */
  leading?: React.ReactNode
  /** Pending attachments / images, above the field. */
  strip?: React.ReactNode
  /** The left tool cluster (`ComposerTool` buttons). */
  tools?: React.ReactNode
  /** The right cluster — the round submit glyph, and an inline Cancel. */
  submit?: React.ReactNode
  /** The field. */
  children?: React.ReactNode
  /** EXP-877: the steer card — the round submit sits ON the field's row
   *  (bottom-aligned, so it stays put while the one-row field grows) instead
   *  of a tool row under it. Mirrors the IDE's `GlassComposer::inline_tools`. */
  inline?: boolean
  /** #EXP-1762: the FLAT one-line card (the session screen's reply box):
   *  `tools` sit LEFT of the field, `submit` RIGHT, all bottom-aligned on
   *  the field's row, so the card starts as one line and grows upward with
   *  the input. */
  flat?: boolean
  /** #EXP-2253 (composer-attachments.json DROP STATE): files dropped on the
   *  card, in drop order. Set = the card is a drop target: while a drag
   *  carrying files hovers it, it paints the drop state (the `ring` hairline
   *  over the `accent` fill, genUI Composer `dragover`); text drags stay the
   *  field's own. */
  onFiles?: (files: File[]) => void
}

const dragHasFiles = (event: React.DragEvent) =>
  Array.from(event.dataTransfer?.types ?? []).includes(`Files`)

/** #EXP-2253: the card's drop target. The depth counter keeps the state
 *  while the drag crosses the card's own children (each fires enter/leave). */
function useFileDrop(
  onFiles: ((files: File[]) => void) | undefined,
  handlers: Pick<React.ComponentProps<`div`>, `onDragEnter` | `onDragOver` | `onDragLeave` | `onDrop`>
) {
  const [over, setOver] = React.useState(false)
  const depth = React.useRef(0)
  if (!onFiles) return { over: false, props: handlers }
  const take = (event: React.DragEvent) => {
    if (!dragHasFiles(event)) return false
    event.preventDefault()
    event.dataTransfer.dropEffect = `copy`
    return true
  }
  return {
    over,
    props: {
      onDragEnter: (event: React.DragEvent<HTMLDivElement>) => {
        handlers.onDragEnter?.(event)
        if (!take(event)) return
        depth.current += 1
        setOver(true)
      },
      onDragOver: (event: React.DragEvent<HTMLDivElement>) => {
        handlers.onDragOver?.(event)
        if (take(event) && !over) setOver(true)
      },
      onDragLeave: (event: React.DragEvent<HTMLDivElement>) => {
        handlers.onDragLeave?.(event)
        if (!over) return
        depth.current = Math.max(0, depth.current - 1)
        const next = event.relatedTarget
        // Safari reports no relatedTarget: then the depth alone decides.
        if (depth.current === 0 || (next instanceof Node && !event.currentTarget.contains(next))) {
          depth.current = 0
          setOver(false)
        }
      },
      onDrop: (event: React.DragEvent<HTMLDivElement>) => {
        handlers.onDrop?.(event)
        depth.current = 0
        setOver(false)
        const files = Array.from(event.dataTransfer?.files ?? [])
        if (files.length === 0) return
        event.preventDefault()
        onFiles(files)
      },
    },
  }
}

function Composer({
  opaque = false,
  leading,
  strip,
  tools,
  submit,
  inline = false,
  flat = false,
  onFiles,
  className,
  children,
  onDragEnter,
  onDragOver,
  onDragLeave,
  onDrop,
  ...props
}: ComposerProps) {
  const drop = useFileDrop(onFiles, { onDragEnter, onDragOver, onDragLeave, onDrop })
  return (
    <div
      data-slot="composer"
      // N-12: ONE gray ×4: the card composite under the card hairline,
      // floating or not (`opaque` keeps its API; the look is one).
      data-opaque={opaque || undefined}
      data-dragover={drop.over || undefined}
      className={cn(
        `flex flex-col rounded-xl border border-glass-stroke-card bg-glass-card-opaque transition-colors`,
        `data-[dragover]:border-ring data-[dragover]:bg-accent`,
        className
      )}
      {...props}
      {...drop.props}
    >
      {leading && (
        <div className="flex flex-wrap items-center gap-1 px-1.5 pt-1.5">
          {leading}
        </div>
      )}
      {strip}
      {flat ? (
        // #EXP-2696: one line while the text keeps 10rem beside the values
        // and actions; a narrower card (a side pane) wraps them under the
        // text, right-aligned, where the values ellipsize before `+` / send.
        <div data-layout="flat" className="flex flex-wrap items-end gap-x-1 px-1.5">
          <div className="flex shrink-0 items-center gap-0.5 pb-1.5">{tools}</div>
          <div className="min-w-0 flex-1 basis-40">{children}</div>
          <div className="ml-auto flex min-w-0 max-w-full items-center gap-1 pb-1">{submit}</div>
        </div>
      ) : inline ? (
        <div className="flex items-end gap-1">
          <div className="min-w-0 flex-1">{children}</div>
          <div className="flex shrink-0 items-center gap-1 pr-1.5 pb-1.5">
            {tools}
            {submit}
          </div>
        </div>
      ) : (
        <>
          {children}
          <div className="flex items-center gap-0.5 px-1.5 pb-1.5">
            {tools}
            <div className="ml-auto flex items-center gap-1">{submit}</div>
          </div>
        </>
      )}
    </div>
  )
}

/** One 24px tool button in the composer's tool row. */
function ComposerTool({
  className,
  ...props
}: React.ComponentProps<typeof Button>) {
  return (
    <Button
      type="button"
      variant="ghost"
      size="icon-xs"
      className={cn(`text-muted-foreground`, className)}
      {...props}
    />
  )
}

interface ComposerSubmitProps extends React.ComponentProps<typeof Button> {
  /** EXP-790: the agent is working and there is nothing to send — the glyph
   *  is Stop (`ui-stop`) and the click interrupts the turn. */
  stop?: boolean
}

/** The round send glyph. `ui-submit` is itself a circled arrow — a filled
 *  button around it would draw a second ring, so the chrome stays a ghost
 *  circle and the glyph carries the tint. The glyph is the component's own
 *  (`ui-submit`, or `ui-stop` with `stop`); `children` overrides it for a
 *  caller's transient state, like the chat launcher's spinner. */
function ComposerSubmit({
  stop = false,
  className,
  children,
  ...props
}: ComposerSubmitProps) {
  return (
    <Button
      type="button"
      variant="ghost"
      size="icon"
      aria-label={stop ? `Stop` : `Send`}
      title={stop ? `Stop` : `Send`}
      className={cn(
        `shrink-0 rounded-full disabled:opacity-40`,
        stop
          ? `text-foreground hover:text-foreground`
          : `text-primary hover:text-primary`,
        className
      )}
      {...props}
    >
      {children ??
        (stop ? (
          <UiStopIcon className="!size-6" />
        ) : (
          <UiSubmitIcon className="!size-6" />
        ))}
    </Button>
  )
}

export { Composer, ComposerSubmit, ComposerTool, useFileDrop as useComposerFileDrop }
export type { ComposerProps, ComposerSubmitProps }
