import { useCallback, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type MouseEvent, type ReactNode } from "react"
import { PLAN_PAGE_COPY, PLAN_PAGE_LAYOUT, PLAN_PAGE_PANEL, PLAN_PAGE_TEST_IDS, PLAN_PAGE_WIDE, planBlocks, type PlanPicture } from "@exp/domain-contract/plan-page"
import { designTokens } from "@exp/design-tokens"
import { decisionCountsLine } from "@exp/domain-contract/decision-card"
import type { SessionChatRow } from "@exp/domain-contract/session-tree"
import { cn } from "./cn"
import {
  DecisionAnnotateHost,
  DecisionDot,
  DecisionFooterBar,
  DecisionStepBody,
  DecisionStrip,
  DecisionStepper,
  decisionTitle,
  useDecision,
  useDecisionDrop,
  useDecisionKeys,
  useDecisionSwipe,
} from "./decision-card"
import { FAB_FOOT_CLASS, FAB_FOOT_INSET_VAR } from "./fab-chrome"
import { ImagePreviewDialog } from "./image-preview-dialog"
import { Mosaic, PictureCarousel } from "./picture-group"
import type { ChatPlanDecision } from "./session-chat-view"

// #EXP-1493 → #EXP-2293: THE plan page ×web (fixtures/plan-page.json +
// decision-card.json; desktop crates/ui plan_page, iOS ExpUI PlanPage,
// Android ui/plan/PlanPage): the plan's pages one step at a time, ending on
// Review. Wide = the outline column beside the step (no Stepper, #EXP-2301);
// narrow and phones = the collapsed Stepper, swipe between steps. Pictures
// open THE lightbox over the step's pictures.

type PlanRow = Extract<SessionChatRow, { type: `plan` }>

const MARKDOWN_PICTURE = /!\[([^\]]*)\]\(([^)\s]+)\)/g

/** Every picture the document shows, in order (groups and inline). */
function documentPictures(blocks: ReturnType<typeof planBlocks>): PlanPicture[] {
  const out: PlanPicture[] = []
  for (const block of blocks) {
    if (block.kind === `pictures`) out.push(...block.pictures)
    else if (block.kind === `markdown`) {
      let fenced = false
      for (const line of block.text.split(`\n`)) {
        if (/^\s*(```|~~~)/.test(line)) fenced = !fenced
        else if (!fenced) for (const match of line.matchAll(MARKDOWN_PICTURE)) out.push({ alt: match[1]!, src: match[2]! })
      }
    }
  }
  // #EXP-2322: a pending picture paints a placeholder, never a lightbox slide.
  return out.filter((picture) => !picture.src.startsWith(`upload:`))
}

export function PlanPage({
  row,
  mobile,
  renderText,
  attachmentSrc = (id) => `/api/attachments/${id}`,
  busy,
  onDecide,
  topInset = 0,
  className,
}: {
  row: PlanRow
  mobile: boolean
  renderText: (text: string) => ReactNode
  attachmentSrc?: (attachmentId: string) => string
  busy: boolean
  onDecide?: (input: ChatPlanDecision) => void
  /** The phone header band over the body. */
  topInset?: number
  /** Kept for the specimens (the paged body has no scroll-spy). */
  initialActive?: string | null
  className?: string
}) {
  // #EXP-2293 (plan-page.json, decision-card.json): THE paged body: the
  // outline (wide) · the step · the footer; narrow = the collapsed Stepper.
  const decision = useDecision(row, busy, { onDecide })
  const { pages, steps, step, setStep } = decision
  const title = decisionTitle(row, pages)
  const counts = decisionCountsLine(pages.map((page) => ({ question: page.question })))
  const waiting = row.decision === null
  const keys = useDecisionKeys(!mobile, decision)
  const drop = useDecisionDrop(decision)
  const swipe = useDecisionSwipe(decision)

  // ── the lightbox over the step's pictures ──
  const current = steps[step]
  const page = current?.kind === `page` ? pages[current.index] : undefined
  const blocks = useMemo(() => (page?.text ? planBlocks(page.text) : []), [page?.text])
  const pictures = useMemo(() => documentPictures(blocks), [blocks])
  const [lightbox, setLightbox] = useState<number | null>(null)
  const shown = lightbox === null ? null : (pictures[lightbox] ?? null)
  const openPicture = useCallback(
    (picture: PlanPicture) => {
      const at = pictures.findIndex((entry) => entry.src === picture.src)
      setLightbox(at >= 0 ? at : null)
    },
    [pictures]
  )
  const openInlinePicture = useCallback(
    (event: MouseEvent<HTMLDivElement>) => {
      const target = event.target
      if (!(target instanceof HTMLImageElement)) return
      const path = (src: string) => new URL(src, window.location.href).pathname
      const at = pictures.findIndex((entry) => path(entry.src) === path(target.currentSrc || target.src))
      if (at < 0) return
      event.preventDefault()
      event.stopPropagation()
      setLightbox(at)
    },
    [pictures]
  )
  // The step's markdown as blocks: picture groups = THE Mosaic (phones THE Carousel).
  const renderPageText = (text: string): ReactNode => (
    <div className="flex flex-col" style={{ gap: PLAN_PAGE_LAYOUT.blockGap }}>
      {planBlocks(text).map((block, at) =>
        block.kind === `pictures` ? (
          mobile ? (
            <PictureCarousel key={at} pictures={block.pictures} onOpen={(index) => openPicture(block.pictures[index]!)} className="-mr-2" />
          ) : (
            <Mosaic key={at} pictures={block.pictures} onOpen={(index) => openPicture(block.pictures[index]!)} />
          )
        ) : block.kind === `markdown` ? (
          <div key={at} className="min-w-0 text-sm" onClickCapture={openInlinePicture}>
            {renderText(block.text)}
          </div>
        ) : block.kind === `section` ? (
          <h3 key={at} className="text-base font-semibold">
            {block.title}
          </h3>
        ) : null
      )}
    </div>
  )

  // The outline column only where the body's own width holds it.
  const root = useRef<HTMLDivElement | null>(null)
  const [width, setWidth] = useState<number | null>(null)
  useLayoutEffect(() => {
    const node = root.current
    if (!node) return
    const measure = () => setWidth(node.getBoundingClientRect().width || null)
    measure()
    if (typeof ResizeObserver === `undefined`) return
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    return () => observer.disconnect()
  }, [])
  const wide = !mobile && (width === null || width >= PLAN_PAGE_LAYOUT.outlineWidth + PLAN_PAGE_LAYOUT.documentMinWidth)
  // #EXP-2771: wide = THE chat column inset by the work gutter, as the chat;
  // phones keep their own column and padding.
  const padding = mobile ? PLAN_PAGE_LAYOUT.columnPadding.phone : PLAN_PAGE_WIDE.gutter
  const columnWidth = mobile ? PLAN_PAGE_LAYOUT.columnMaxWidth : Number(designTokens.chat.columnWidth)
  // The footer's gap to the pane's right edge (the FAB clears what is left).
  const pane = (width ?? 0) - (wide ? PLAN_PAGE_LAYOUT.outlineWidth : 0)
  const footInset = padding + Math.max(0, (pane - 2 * padding - columnWidth) / 2)
  const hasQuestion = Boolean(page?.question)

  return (
    <DecisionAnnotateHost decision={decision}>
    <div
      ref={root}
      data-testid={PLAN_PAGE_TEST_IDS.page}
      data-decision={row.decision ?? undefined}
      tabIndex={-1}
      onKeyDown={keys}
      data-dragover={drop.over || undefined}
      {...drop.props}
      className={cn(`flex h-full min-h-0 outline-none transition-colors data-[dragover]:bg-accent`, className)}
    >
      {wide && (
        <nav
          data-testid={PLAN_PAGE_TEST_IDS.outline}
          className="flex min-h-0 shrink-0 flex-col overflow-y-auto border-r border-border px-3 py-5"
          style={{ width: PLAN_PAGE_LAYOUT.outlineWidth }}
        >
          <div className="px-2 pb-2 text-xs text-muted-foreground">{PLAN_PAGE_COPY.outline}</div>
          {steps.map((s, i) => (
            <button
              key={i}
              type="button"
              aria-current={i === step ? `step` : undefined}
              onClick={() => setStep(i)}
              className={cn(
                `relative flex items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm outline-none hover:bg-muted/60 focus-visible:ring-[3px] focus-visible:ring-ring/50`,
                i === step ? `bg-muted font-medium text-foreground` : `text-muted-foreground`
              )}
              style={{ minHeight: PLAN_PAGE_LAYOUT.outlineRowHeight }}
            >
              {i === step && <span aria-hidden className="absolute inset-y-1.5 left-0 rounded-full bg-foreground" style={{ width: PLAN_PAGE_LAYOUT.outlineActiveBar }} />}
              <span className="w-4 shrink-0 text-xs tabular-nums text-muted-foreground">{s.kind === `review` ? `` : i + 1}</span>
              <span className="line-clamp-2 min-w-0 flex-1 leading-snug">{s.label}</span>
            </button>
          ))}
        </nav>
      )}
      <div className="relative flex min-h-0 min-w-0 flex-1 flex-col" style={{ paddingTop: topInset }}>
        <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain" {...swipe}>
          <div
            data-testid={PLAN_PAGE_TEST_IDS.document}
            className="mx-auto flex w-full min-w-0 flex-col"
            style={{ maxWidth: columnWidth + 2 * padding, padding, gap: PLAN_PAGE_LAYOUT.blockGap + 6 }}
          >
            <header className="flex flex-col gap-1">
              <h1 data-slot="plan-title" className="font-semibold leading-tight" style={{ fontSize: mobile ? 22 : PLAN_PAGE_LAYOUT.titleSize }}>
                {title}
              </h1>
              <div className="flex items-center gap-1.5 text-xs text-muted-foreground">
                {waiting && <DecisionDot />}
                <span>{[waiting ? PLAN_PAGE_COPY.needsYou : null, counts || null].filter(Boolean).join(` · `)}</span>
              </div>
            </header>
            {!wide && <DecisionStepper steps={steps} step={step} />}
            <DecisionStepBody
              decision={decision}
              row={row}
              renderText={renderPageText}
              attachmentSrc={attachmentSrc}
              size="page"
              hideTitle={title}
              part="content"
            />
          </div>
        </div>
        {/* #EXP-2667: THE pinned footer = the page column's width, centred
            under the step (never under the FAB): the step's question and its
            options (at most `panel.maxHeightFraction` tall, scrolling inside),
            then Back · dots · Next / Approve. The hairline spans the pane. */}
        <div className="w-full shrink-0 border-t border-border" style={{ padding: `12px ${padding}px` }}>
          <div
            data-slot="plan-footer"
            className="mx-auto flex w-full min-w-0 flex-col gap-3"
            style={{ maxWidth: columnWidth, [FAB_FOOT_INSET_VAR]: `${footInset}px` } as CSSProperties}
          >
            {hasQuestion && (
              <div
                data-slot="plan-footer-question"
                className="min-h-0 overflow-y-auto overscroll-contain"
                style={{ maxHeight: `${PLAN_PAGE_PANEL.maxHeightFraction * 100}vh` }}
              >
                <DecisionStepBody decision={decision} row={row} renderText={renderText} attachmentSrc={attachmentSrc} size="page" part="question" />
              </div>
            )}
            <DecisionStrip decision={decision} busy={busy} className="py-0" />
            <div className={FAB_FOOT_CLASS}>
              <DecisionFooterBar decision={decision} row={row} busy={busy} />
            </div>
          </div>
        </div>
      </div>
      <ImagePreviewDialog
        open={shown !== null}
        onOpenChange={(open) => (open ? undefined : setLightbox(null))}
        src={shown?.src ?? ``}
        alt={shown?.alt ?? ``}
        label={shown?.alt ?? ``}
        onPrev={lightbox !== null && lightbox > 0 ? () => setLightbox(lightbox - 1) : undefined}
        onNext={lightbox !== null && lightbox < pictures.length - 1 ? () => setLightbox(lightbox + 1) : undefined}
        annotate={shown ? decision.annotateTarget(shown.src) : null}
      />
    </div>
    </DecisionAnnotateHost>
  )
}
