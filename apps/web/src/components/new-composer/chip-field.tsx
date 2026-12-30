import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  type ComponentProps,
  type ComponentType,
  type KeyboardEvent,
  type SVGProps,
} from "react"
import { ICON_COMPONENTS, useInk } from "@exp/ui"
import type { IconName } from "@exp/icons"
import type { User } from "@/db/schema"
import { MentionTextarea, type MentionTextareaHandle } from "@/components/mention-textarea"
import { useIssueRefs } from "@/components/issue-ref-provider"
import { cn } from "@/lib/utils"
import {
  CHIP_GLYPH_SLOT,
  chipAround,
  chipDisplay,
  displayChipBackspace,
  displayOffsetToGfm,
  displayToGfm,
  gfmOffsetToDisplay,
  readComposerCaret,
  writeComposerCaret,
  type ChipDisplay,
} from "@/components/new-composer/new-composer-model"

// #EXP-2696 (new-composer.json TEXT): THE one field of the New composer.
// Issues and people are INLINE CHIPS anywhere in the text, stored as the
// GFM the server reads (`#IDENT`, `@<email>`): the field stays the mention
// textarea (`@` members, `#` issues, `:` emoji), its own text transparent,
// and a mirror BEHIND it paints the text with every token as a chip (same
// font, padding and wrapping), so the chips flow with the prose. An issue
// chip reads like the mockup: its status glyph, the identifier (muted), the
// title (cut): the field holds that DISPLAY text (`chipDisplay`), the draft
// the GFM; offsets map between the two. The caret never rests inside a
// chip, and Backspace right behind one takes it whole. The caret and the
// scroll are kept per draft key on this device (`readComposerCaret`) and
// come back on the next mount.

/** Shared by the field and its mirror: they must wrap identically. */
const TEXT = `px-0 py-0 text-[15px] leading-6 md:text-[15px] whitespace-pre-wrap break-words`
const CHIP = `rounded-[5px] bg-accent shadow-[0_0_0_2px_var(--color-accent)] ring-1 ring-glass-stroke-card`

type Glyph = ComponentType<SVGProps<SVGSVGElement>>

export interface ChipFieldProps extends Omit<ComponentProps<typeof MentionTextarea>, `value` | `onValueChange`> {
  value: string
  onValueChange: (next: string) => void
  users: User[]
  /** The draft key the caret and scroll are kept under (null = none). */
  caretKey?: string | null
}

export const ChipField = forwardRef<MentionTextareaHandle, ChipFieldProps>(function ChipField(
  { value, onValueChange, users, caretKey = null, className, onKeyDown, ...props },
  ref
) {
  const inner = useRef<MentionTextareaHandle>(null)
  const wrap = useRef<HTMLDivElement>(null)
  const mirror = useRef<HTMLDivElement>(null)
  const field = () => wrap.current?.querySelector(`textarea`) ?? null
  const issueRefs = useIssueRefs()
  const ink = useInk()
  const view = useMemo<ChipDisplay>(
    () => chipDisplay(value, (identifier) => issueRefs?.resolve(identifier)?.title ?? null),
    [value, issueRefs]
  )
  const viewRef = useRef(view)
  viewRef.current = view

  // The host speaks GFM offsets; the textarea holds the display text.
  const pendingCaret = useRef<number | null>(null)
  useImperativeHandle(
    ref,
    () => ({
      insertText: (text, caretOffset) => inner.current?.insertText(text, caretOffset),
      charBeforeCaret: () => inner.current?.charBeforeCaret(),
      caret: () => displayOffsetToGfm(viewRef.current, inner.current?.caret() ?? viewRef.current.display.length),
      // Applied once the value the host just committed is shown.
      setCaret: (position) => {
        pendingCaret.current = position
      },
    }),
    []
  )
  useLayoutEffect(() => {
    if (pendingCaret.current === null) return
    const at = gfmOffsetToDisplay(view, pendingCaret.current)
    pendingCaret.current = null
    inner.current?.setCaret(at)
  })

  // A chip that just expanded (a `#` pick, a typed space after `#IDENT`)
  // grows the text BEFORE the caret: the caret keeps its distance from the
  // end. `typed` = the change came from the keyboard (the caret is known),
  // else the textarea's own insert puts it, maybe a little later (the `#`
  // search returns the focus): the first caret inside a chip is moved on.
  const typed = useRef(false)
  const regrow = useRef<{ from: number; to: number; until: number } | null>(null)
  const handleDisplayChange = useCallback(
    (nextDisplay: string) => {
      const el = field()
      const before = viewRef.current
      const gfm = displayToGfm(nextDisplay, before)
      onValueChange(gfm)
      const caretThen = typed.current && el ? el.selectionStart : null
      typed.current = false
      // What the field will show for it.
      const shown = chipDisplay(gfm, (identifier) => issueRefs?.resolve(identifier)?.title ?? null).display
      if (shown === nextDisplay || !el) return
      regrow.current = { from: nextDisplay.length, to: shown.length, until: performance.now() + 1500 }
      if (caretThen !== null) {
        const at = Math.max(0, shown.length - (nextDisplay.length - caretThen))
        requestAnimationFrame(() => el.setSelectionRange(at, at))
        regrow.current = null
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [onValueChange, issueRefs]
  )
  const lastCaret = useRef(0)
  const keepCaretOutOfChips = () => {
    const el = field()
    if (!el || el.selectionStart !== el.selectionEnd) return
    const caret = el.selectionStart
    const chip = chipAround(viewRef.current, caret)
    const previous = lastCaret.current
    lastCaret.current = caret
    if (!chip) return
    const grow = regrow.current
    regrow.current = null
    // Arrowing left steps over the chip to its start; anything else lands
    // behind it (a click inside, a regrown chip's caret, arrowing right).
    let at = caret < previous && previous <= chip.end ? chip.start : chip.end
    if (grow && performance.now() < grow.until) at = Math.max(chip.end, Math.min(viewRef.current.display.length, grow.to - (grow.from - caret)))
    lastCaret.current = at
    el.setSelectionRange(at, at)
  }

  // Restore the caret and scroll this device kept for the key.
  useLayoutEffect(() => {
    if (!caretKey) return
    const kept = readComposerCaret(caretKey)
    const el = field()
    if (!kept || !el) return
    const end = Math.min(kept.end, el.value.length)
    el.setSelectionRange(Math.min(kept.start, end), end)
    el.scrollTop = kept.scroll
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [caretKey])
  // …and keep it on the way out.
  useEffect(() => {
    if (!caretKey) return
    const el = field()
    return () => {
      if (!el) return
      writeComposerCaret(caretKey, { start: el.selectionStart, end: el.selectionEnd, scroll: el.scrollTop })
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [caretKey])

  const syncScroll = () => {
    const el = field()
    if (el && mirror.current) mirror.current.scrollTop = el.scrollTop
  }

  const handleKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === `Backspace` && !event.nativeEvent.isComposing) {
      const el = event.currentTarget
      const next = displayChipBackspace(view, el.selectionStart, el.selectionEnd)
      if (next) {
        event.preventDefault()
        onValueChange(displayToGfm(next.display, view))
        pendingCaret.current = displayOffsetToGfm(view, next.caret)
        return
      }
    }
    onKeyDown?.(event)
  }

  return (
    <div
      ref={wrap}
      className="relative min-w-0"
      onScrollCapture={syncScroll}
      onInputCapture={(event) => {
        // The field's own keystrokes only (not the `#` search's input).
        typed.current = event.target instanceof HTMLTextAreaElement
      }}
      onSelectCapture={keepCaretOutOfChips}
      onKeyUpCapture={keepCaretOutOfChips}
      onMouseUpCapture={keepCaretOutOfChips}
    >
      <div
        ref={mirror}
        aria-hidden
        data-testid="new-composer-chips"
        className={cn(TEXT, `pointer-events-none absolute inset-0 overflow-hidden text-foreground`)}
      >
        {view.segments.map((segment, index) => {
          if (!segment.chip) return <span key={index}>{segment.text}</span>
          if (!segment.issue) {
            return (
              <span key={index} data-chip={segment.chip} className={CHIP}>
                {segment.text}
              </span>
            )
          }
          const ref = issueRefs?.resolve(segment.issue)
          const Icon = ref ? (ICON_COMPONENTS[ref.statusIcon as IconName] as Glyph | undefined) : undefined
          const rest = segment.text.slice(CHIP_GLYPH_SLOT.length + segment.issue.length)
          return (
            <span key={index} data-chip="issue" data-issue={segment.issue} className={CHIP}>
              <span className="relative">
                <span className="text-transparent">{CHIP_GLYPH_SLOT}</span>
                {Icon && (
                  <Icon
                    aria-hidden
                    className="absolute top-1/2 left-0.5 size-3.5 -translate-y-1/2"
                    style={{ color: ink(ref?.statusColor) }}
                  />
                )}
              </span>
              <span className="text-muted-foreground">{segment.text.slice(CHIP_GLYPH_SLOT.length, CHIP_GLYPH_SLOT.length + segment.issue.length)}</span>
              {rest}
            </span>
          )
        })}
        {`\u200b`}
      </div>
      <MentionTextarea
        ref={inner}
        value={view.display}
        onValueChange={handleDisplayChange}
        users={users}
        onKeyDown={handleKeyDown}
        className={cn(
          TEXT,
          `relative min-h-0 resize-none rounded-none border-0 bg-transparent text-transparent caret-foreground shadow-none selection:bg-primary/25 focus-visible:ring-0 dark:bg-transparent`,
          className
        )}
        {...props}
      />
    </div>
  )
})
