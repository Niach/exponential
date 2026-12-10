import { forwardRef, useEffect, useImperativeHandle, useLayoutEffect, useRef, type ComponentProps, type KeyboardEvent } from "react"
import type { User } from "@/db/schema"
import { MentionTextarea, type MentionTextareaHandle } from "@/components/mention-textarea"
import { cn } from "@/lib/utils"
import {
  chipBackspace,
  chipSegments,
  readComposerCaret,
  writeComposerCaret,
} from "@/components/new-composer/new-composer-model"

// #EXP-2696 (new-composer.json TEXT): THE one field of the New composer.
// Issues and people are INLINE CHIPS anywhere in the text, stored as the
// GFM the server reads (`#IDENT`, `@<email>`): the field stays the mention
// textarea (`@` members, `#` issues, `:` emoji) and a mirror BEHIND it
// paints every token as a chip (same font, padding and wrapping, the text
// itself transparent there), so the chips flow with the prose. Backspace
// right behind a chip takes the whole chip. The caret and the scroll are
// kept per draft key on this device (`readComposerCaret`) and come back on
// the next mount.

/** Shared by the field and its mirror: they must wrap identically. */
const TEXT = `px-0 py-0 text-[15px] leading-6 md:text-[15px] whitespace-pre-wrap break-words`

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
  useImperativeHandle(ref, () => inner.current!, [])
  const field = () => wrap.current?.querySelector(`textarea`) ?? null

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
      const next = chipBackspace(value, el.selectionStart, el.selectionEnd)
      if (next) {
        event.preventDefault()
        onValueChange(next.text)
        inner.current?.setCaret(next.caret)
        return
      }
    }
    onKeyDown?.(event)
  }

  return (
    <div ref={wrap} className="relative min-w-0" onScrollCapture={syncScroll}>
      <div
        ref={mirror}
        aria-hidden
        data-testid="new-composer-chips"
        className={cn(TEXT, `pointer-events-none absolute inset-0 overflow-hidden text-transparent`)}
      >
        {chipSegments(value).map((segment, index) =>
          segment.chip ? (
            <span
              key={index}
              data-chip={segment.chip}
              className="rounded-[5px] bg-accent shadow-[0_0_0_2px_var(--color-accent)] ring-1 ring-glass-stroke-card"
            >
              {segment.text}
            </span>
          ) : (
            <span key={index}>{segment.text}</span>
          )
        )}
        {`​`}
      </div>
      <MentionTextarea
        ref={inner}
        value={value}
        onValueChange={onValueChange}
        users={users}
        onKeyDown={handleKeyDown}
        className={cn(
          TEXT,
          `relative min-h-0 resize-none rounded-none border-0 bg-transparent shadow-none focus-visible:ring-0 dark:bg-transparent`,
          className
        )}
        {...props}
      />
    </div>
  )
})
