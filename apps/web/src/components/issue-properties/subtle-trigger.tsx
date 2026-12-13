import type { ComponentProps } from "react"
import { cn, conceptIcon } from "@exp/ui"

const ChevronGlyph = conceptIcon(`ui-chevron-down`)

/** #EXP-2696 (new-composer.json `bottomRow.issue`): a host-drawn trigger in
 *  THE genUI Select's `subtle` look (the theme recipe `Select.trigger`
 *  `triggerVariant: subtle`: 24 tall, 6px sides, 4px gap, no border or fill,
 *  muted 13pt text, ghost hover, a 12pt muted chevron; rem, as the
 *  surface scales its points with the root font) for the pickers that
 *  are not the Select (assignee, labels), so the New composer's Issue row
 *  reads like its agent/device values. */
export function SubtleTrigger({ className, children, ...props }: ComponentProps<`button`>) {
  return (
    <button
      type="button"
      data-trigger-variant="subtle"
      className={cn(
        `inline-flex h-6 min-w-0 max-w-[200px] shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-md px-1.5 text-[0.8125rem] leading-[1.125rem] font-normal text-muted-foreground outline-none transition-colors hover:bg-white/[0.055] hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 data-[state=open]:bg-white/[0.055] data-[state=open]:text-foreground [&_svg]:shrink-0`,
        className
      )}
      {...props}
    >
      {children}
      <ChevronGlyph aria-hidden className="size-3 opacity-80" />
    </button>
  )
}
