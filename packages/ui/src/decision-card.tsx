import { useCallback, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react"
import { PLAN_OPTIONS } from "@exp/domain-contract/ask-dock"
import {
  collectedRow,
  DECISION_CARD_COPY,
  DECISION_CARD_LAYOUT,
  DECISION_CARD_TEST_IDS,
  decisionCounter,
  decisionCountsLine,
  decisionFooter,
  decisionHeadline,
  decisionSteps,
  planCardTitle,
  reviewRows,
  type DecisionStep,
} from "@exp/domain-contract/decision-card"
import { answerIssue, joinAnswers, optionRows, PLAN_CARD_COPY, type CardSurface } from "@exp/domain-contract/plan-card"
import type { ChatPlanQuestion, ChatQuestionOption, SessionChatRow } from "@exp/domain-contract/session-tree"
import { Button } from "./button"
import { useComposerFileDrop } from "./composer"
import {
  DecisionAttachButton,
  DecisionAttachmentStrip,
  dropDecisionFile,
  stageDecisionFiles,
  useDecisionAttachHost,
  type DecisionAttachment,
} from "./decision-attach"
import { annotationSourceId, AnnotateHostProvider, type AnnotateResult, type AnnotateTarget } from "./annotator"
import { ImagePreviewDialog } from "./image-preview-dialog"
import { readAnnotations, type AnnotationSource } from "@exp/domain-contract/annotation"
import type { DockRow } from "@exp/domain-contract/dock"
import { CheckboxMark } from "./checkbox"
import { ChoiceTiles } from "./choice-tiles"
import { CHOICE_TILES_CLASSES } from "@exponential_app/eui/web/primitives"
import { AttachmentImage } from "./attachment-source"
import { cn } from "./cn"
import { FilesRefusedLine } from "./message-files"
import { Textarea } from "./textarea"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "./dropdown-menu"
import { conceptIcon } from "./icons.generated"
import { PlanCardSurface, questionAnswer, stripPendingUploads, togglePick, useSurfaceDataRef } from "./plan-card"
import { Tooltip, TooltipContent, TooltipTrigger } from "./tooltip"
import type { ChatPlanDecision, ChatQuestionAnswer } from "./session-chat-view"

// #EXP-2293: THE decision card ×web (fixtures/decision-card.json; desktop
// crates/ui decision_card, iOS ExpUI DecisionCard, Android
// ui/components/DecisionCard): a waiting plan or question pinned in THE
// Dock band over the composer, one step per page (a plan ends on Review),
// folding to the one-row DockCard. THE plan page steps through the same
// pages at full size (`DecisionPager` with `size="page"`).

export type DecisionRow = Extract<SessionChatRow, { type: `plan` | `question` }>
type PlanRow = Extract<SessionChatRow, { type: `plan` }>

/** One page with the question in its row form. */
export interface DecisionCardPage {
  title: string | null
  text: string | null
  /** #EXP-2374: the page's own genUI view (plan-card.json `pages`). */
  surface?: CardSurface | null
  question: ChatPlanQuestion | null
}

const H1_LINE = /^#\s+(.+?)\s*#*\s*$/

/** A card's pages = the row's `pages` (planPages, #EXP-2294; their pictures
 *  as markdown images); a question card = ONE page holding its question. decision-card.json: an untitled
 *  FIRST page opening with an h1 takes it as its title. */
export function decisionPagesOf(row: DecisionRow): DecisionCardPage[] {
  if (row.type === `question`) {
    return [
      {
        title: null,
        // #EXP-2326: the whole question is the card's headline, never repeated here.
        text: null,
        question: { id: `question`, prompt: row.question, multi: row.multi, custom: row.custom, options: row.options },
      },
    ]
  }
  const byId = new Map(row.questions.map((question) => [question.id, question]))
  const pages: DecisionCardPage[] = row.pages.map((page) => {
    const pictures = page.pictures.map(
      (picture) => `![${picture.label}](${picture.attachmentId ? `/api/attachments/${picture.attachmentId}` : `upload:${picture.label}`})`
    )
    const text = [page.text, ...pictures].filter(Boolean).join(`\n\n`)
    return {
      title: page.title,
      text: text === `` ? null : text,
      surface: page.surface ?? null,
      question: page.questionId ? (byId.get(page.questionId) ?? null) : null,
    }
  })
  const first = pages[0]
  if (first && !first.title && first.text) {
    const [head, ...rest] = first.text.split(`\n`)
    const h1 = H1_LINE.exec(head ?? ``)
    if (h1) {
      const text = rest.join(`\n`).trim()
      pages[0] = { ...first, title: h1[1]!.trim(), text: text === `` ? null : text }
    }
  }
  return pages.filter((page) => page.title || page.text || page.surface || page.question)
}

/** The card's title: the plan's title, or the question's first line. */
export function decisionTitle(row: DecisionRow, pages: readonly DecisionCardPage[]): string {
  return decisionHeadline(row.type, decisionFullTitle(row, pages), true).text
}

/** #EXP-2326: the headline's whole title: the plan's title, or the WHOLE
 *  question (the open card wraps it, `decisionHeadline`). */
export function decisionFullTitle(row: DecisionRow, pages: readonly DecisionCardPage[]): string {
  if (row.type === `question`) return stripPendingUploads(row.question)
  // The card's own title, else the plan's h1, else the first page's title.
  return planCardTitle(row.title, pages)
}

// ── THE draft: picks, free text and notes per card, shared by the band's
// card and the plan page on this client, never synced. ─────────────────────

export interface DecisionDraft {
  picks: Record<string, string[]>
  custom: Record<string, string>
  notes: string
  step: number
  /** #EXP-2324: the answer's ONE strip (decision-card.json ATTACH). */
  attachments: DecisionAttachment[]
}
const EMPTY_DRAFT: DecisionDraft = { picks: {}, custom: {}, notes: ``, step: 0, attachments: [] }

/** #EXP-2324: an answer text field: a question's free-text row or Review's notes. */
export type DecisionField = { kind: `custom`; questionId: string } | { kind: `notes` }
const fieldText = (draft: DecisionDraft, field: DecisionField) =>
  field.kind === `notes` ? draft.notes : (draft.custom[field.questionId] ?? ``)
const withFieldText = (draft: DecisionDraft, field: DecisionField, text: string): DecisionDraft =>
  field.kind === `notes` ? { ...draft, notes: text } : { ...draft, custom: { ...draft.custom, [field.questionId]: text } }
const drafts = new Map<string, DecisionDraft>()
const listeners = new Set<() => void>()
function setDraft(id: string, update: (draft: DecisionDraft) => DecisionDraft) {
  drafts.set(id, update(drafts.get(id) ?? EMPTY_DRAFT))
  for (const listener of listeners) listener()
}
const subscribe = (listener: () => void) => {
  listeners.add(listener)
  return () => void listeners.delete(listener)
}
/** Tests: forget every draft. */
export function resetDecisionDrafts() {
  drafts.clear()
  for (const listener of listeners) listener()
}
/** #EXP-2974 (decisionArrivals `editing`): the card is being filled in: its
 *  draft holds something, or one of its fields has the focus. */
export function decisionEditing(id: string): boolean {
  const draft = drafts.get(id)
  if (
    draft &&
    (draft.notes.trim() !== `` ||
      draft.attachments.length > 0 ||
      Object.values(draft.picks).some((picks) => picks.length > 0) ||
      Object.values(draft.custom).some((text) => text.trim() !== ``))
  ) {
    return true
  }
  const field = typeof document === `undefined` ? null : document.activeElement
  if (!field?.matches(`textarea, input, [contenteditable="true"]`)) return false
  return field.closest<HTMLElement>(`[data-card-id]`)?.dataset.cardId === id
}
export function useDecisionDraft(id: string) {
  const read = () => drafts.get(id) ?? EMPTY_DRAFT
  const draft = useSyncExternalStore(subscribe, read, read)
  const update = useCallback((fn: (draft: DecisionDraft) => DecisionDraft) => setDraft(id, fn), [id])
  return [draft, update] as const
}

/** The pager's state + the decision, for the card and the plan page. */
export function useDecision(row: DecisionRow, busy: boolean, handlers: DecisionHandlers) {
  const pages = useMemo(() => decisionPagesOf(row), [row])
  const steps = useMemo(
    () => decisionSteps(row.type, pages.map((page) => ({ title: page.title, text: page.text, question: page.question }))),
    [row.type, pages]
  )
  const [draft, update] = useDecisionDraft(row.id)
  const surfaceData = useSurfaceDataRef()
  const decided = row.type === `plan` ? row.decision !== null : row.answered
  const interactive = !decided && !busy && (row.type === `plan` ? !!handlers.onDecide : !!handlers.onAnswer)
  const step = Math.max(0, Math.min(draft.step, steps.length - 1))
  const setStep = useCallback((next: number) => update((d) => ({ ...d, step: Math.max(0, next) })), [update])
  const answers = useMemo(() => {
    const out: Record<string, string[]> = {}
    for (const page of pages) {
      const question = page.question
      if (!question) continue
      const picked = decided
        ? row.type === `plan`
          ? (row.answers?.[question.id] ?? [])
          : (row.answers ?? (row.answer ? [row.answer] : []))
        : questionAnswer(draft.picks[question.id] ?? [], draft.custom[question.id] ?? ``, question.multi)
      if (picked.length > 0) out[question.id] = picked
    }
    return out
  }, [pages, draft.picks, draft.custom, decided, row])
  const approveIssue =
    row.type === `plan`
      ? answerIssue({ kind: `plan`, pages: row.questions.map((question) => ({ question })) }, { decision: `approved`, answers })
      : answerIssue(
          { kind: `question`, question: row.question, options: row.options.map((o) => o.label), multi: row.multi, custom: row.custom },
          { answers: answers.question ?? [] }
        )
  // #EXP-2324 (decision-card.json ATTACH): the answer's strip, staged
  // like THE composer's into the field the files came from.
  const attachHost = useDecisionAttachHost()
  const canAttach = interactive && attachHost !== null
  const files = draft.attachments.map((entry) => entry.file)
  /** Stage `files` with their markers at `caret` of `field` (null = no
   *  marker); returns the caret behind the last marker. */
  const attach = (picked: File[], field: DecisionField | null, caret?: number): number | null => {
    if (!canAttach || !attachHost) return null
    let landed: number | null = null
    update((d) => {
      const text = field ? fieldText(d, field) : ``
      const staged = stageDecisionFiles(attachHost, d.attachments, picked, text, caret ?? text.length)
      if (!staged) return d
      landed = staged.caret
      const next = { ...d, attachments: staged.attachments }
      return field ? withFieldText(next, field, staged.text) : next
    })
    return landed
  }
  const detach = (url: string) => {
    update((d) => {
      const texts: Record<string, string> = { notes: d.notes }
      for (const [id, text] of Object.entries(d.custom)) texts[`custom:${id}`] = text
      const dropped = dropDecisionFile(d.attachments, url, texts)
      if (!dropped) return d
      if (typeof URL.revokeObjectURL === `function`) URL.revokeObjectURL(url)
      const custom: Record<string, string> = {}
      for (const id of Object.keys(d.custom)) custom[id] = dropped.texts[`custom:${id}`] ?? ``
      return { ...d, attachments: dropped.attachments, notes: dropped.texts.notes ?? ``, custom }
    })
  }
  /** The field a drop on the card lands in: the step's own. */
  const stepField = (): DecisionField | null => {
    const current = steps[step]
    if (!current) return null
    if (current.kind === `review`) return { kind: `notes` }
    const question = pages[current.index]?.question
    return question?.custom ? { kind: `custom`, questionId: question.id } : null
  }

  // #EXP-2740 (annotation.json): a drawing on one of the card's pictures
  // joins the strip as its flattened PNG; the same source again replaces it.
  const annotated = (result: AnnotateResult, source: AnnotationSource, src: string) => {
    if (!attachHost) return
    const annotation = { source, src, width: result.width, height: result.height, marks: result.marks }
    update((d) => {
      const at = d.attachments.findIndex((entry) => entry.annotation?.source.attachmentId === source.attachmentId)
      if (at >= 0) {
        const old = d.attachments[at]!
        if (typeof URL.revokeObjectURL === `function`) URL.revokeObjectURL(old.url)
        const url = (attachHost.createUrl ?? ((file: File) => URL.createObjectURL(file)))(result.file)
        const attachments = d.attachments.map((entry, i) => (i === at ? { ...entry, file: result.file, url, annotation } : entry))
        return { ...d, attachments }
      }
      const field = stepField()
      const text = field ? fieldText(d, field) : ``
      const staged = stageDecisionFiles(attachHost, d.attachments, [result.file], text, text.length)
      if (!staged || staged.attachments.length === d.attachments.length) return d
      const attachments = staged.attachments.map((entry, i) => (i === staged.attachments.length - 1 ? { ...entry, annotation } : entry))
      const next = { ...d, attachments }
      return field ? withFieldText(next, field, staged.text) : next
    })
  }
  const labelOf = (attachmentId: string): string | null => {
    for (const page of row.type === `plan` ? row.pages : []) {
      const hit = page.pictures.find((picture) => picture.attachmentId === attachmentId)
      if (hit) return hit.label
    }
    return null
  }
  /** The annotate target of a card picture at `src` (null = not answerable now). */
  const annotateTarget = (src: string): AnnotateTarget | null => {
    if (!canAttach) return null
    const id = annotationSourceId(src)
    if (!id) return null
    const label = labelOf(id)
    const staged = draft.attachments.find((entry) => entry.annotation?.source.attachmentId === id)
    return {
      marks: staged?.annotation?.marks ?? null,
      name: `annotated-${label ?? id.slice(0, 8)}`,
      onDone: (result) => annotated(result, { attachmentId: id, label }, src),
    }
  }
  /** #EXP-2740: the strip's drawings as the answer's `annotations` (`file:<i>` until uploaded). */
  const annotations = draft.attachments.flatMap((entry, index) =>
    entry.annotation
      ? [{ attachmentId: `file:${index}`, source: entry.annotation.source, width: entry.annotation.width, height: entry.annotation.height, marks: entry.annotation.marks }]
      : []
  )

  const decide = (decision: `approved` | `rejected`, fresh = false) => {
    if (!interactive || row.type !== `plan`) return
    if (decision === `approved` && approveIssue) return
    const note = draft.notes.trim()
    handlers.onDecide?.({
      decision,
      ...(decision === `approved` && fresh ? { fresh: true } : {}),
      ...(note ? { feedback: note } : {}),
      ...(files.length > 0 ? { files } : {}),
      ...(annotations.length > 0 ? { annotations } : {}),
      ...(Object.keys(answers).length > 0 ? { answers } : {}),
      ...(row.surface && surfaceData.current ? { surfaceData: surfaceData.current } : {}),
    })
  }
  const answer = () => {
    if (!interactive || row.type !== `question` || approveIssue) return
    const labels = answers.question ?? []
    handlers.onAnswer?.({
      answer: joinAnswers(labels),
      answers: labels,
      ...(files.length > 0 ? { files } : {}),
      ...(annotations.length > 0 ? { annotations } : {}),
      ...(row.surface && surfaceData.current ? { surfaceData: surfaceData.current } : {}),
    })
  }
  return {
    pages,
    steps,
    step,
    setStep,
    draft,
    update,
    decided,
    interactive,
    answers,
    approveIssue,
    decide,
    answer,
    surfaceData,
    canAttach,
    attach,
    detach,
    stepField,
    annotateTarget,
    annotated,
  }
}

/** #EXP-2740: the card's pictures take Annotate while it waits. */
export function DecisionAnnotateHost({ decision, children }: { decision: ReturnType<typeof useDecision>; children: ReactNode }) {
  const { annotateTarget, canAttach } = decision
  return <AnnotateHostProvider value={canAttach ? { targetFor: annotateTarget } : null}>{children}</AnnotateHostProvider>
}

export interface DecisionHandlers {
  onDecide?: (input: ChatPlanDecision) => void
  onAnswer?: (input: ChatQuestionAnswer) => void
  onDismiss?: () => void
}

// ── Pieces ──────────────────────────────────────────────────────────────────

const FoldIcon = conceptIcon(`ui-chevron-down`)
const OpenFullIcon = conceptIcon(`ui-fullscreen`)
const OpenChatIcon = conceptIcon(`action-chat`)
const AnsweredIcon = conceptIcon(`ui-check`)
const UnansweredIcon = conceptIcon(`ui-minus`)
const ChevronDownIcon = conceptIcon(`ui-chevron-down`)

/** THE status dot: the card's ONLY colour. */
export function DecisionDot({ className }: { className?: string }) {
  return (
    <span
      aria-hidden="true"
      className={cn(`inline-block shrink-0 rounded-full bg-yellow-400`, className)}
      style={{ width: DECISION_CARD_LAYOUT.statusDot, height: DECISION_CARD_LAYOUT.statusDot }}
    />
  )
}

/** THE radio: a ring, picked = a solid filled dot inside it. */
function Radio({ checked }: { checked: boolean }) {
  return (
    <span
      aria-hidden="true"
      className={cn(`flex shrink-0 items-center justify-center rounded-full border-[1.5px]`, checked ? `border-foreground` : `border-muted-foreground`)}
      style={{ width: DECISION_CARD_LAYOUT.radio, height: DECISION_CARD_LAYOUT.radio }}
    >
      {checked && (
        <span
          data-slot="radio-dot"
          className="rounded-full bg-foreground"
          style={{ width: DECISION_CARD_LAYOUT.radioDot, height: DECISION_CARD_LAYOUT.radioDot }}
        />
      )}
    </span>
  )
}

const [ROW_PY, ROW_PX] = DECISION_CARD_LAYOUT.optionRowPadding as [number, number]

/** The quiet option rows (or plan-card.json's tiles once any option has a picture). */
export function DecisionOptions({
  options,
  multi,
  picked,
  onPick,
  attachmentSrc,
  label,
}: {
  options: readonly ChatQuestionOption[]
  multi: boolean
  picked: readonly string[]
  onPick?: (next: string[]) => void
  attachmentSrc: (attachmentId: string) => string
  label: string
}) {
  const order = useMemo(() => options.map((option) => option.label), [options])
  if (options.length === 0) return null
  if (optionRows(options) === `tiles`) {
    return (
      <ChoiceTiles
        aria-label={label}
        columns={2}
        multiple={multi}
        renderImage={(src, label) => <AttachmentImage src={src} alt={label} loading="lazy" decoding="async" className={CHOICE_TILES_CLASSES.image} />}
        value={multi ? picked : (picked[0] ?? null)}
        options={options.map((option) => ({
          value: option.label,
          label: option.label,
          description: option.description,
          image: option.attachmentId ? attachmentSrc(option.attachmentId) : null,
          disabled: onPick ? false : !picked.includes(option.label),
        }))}
        onChange={(value) => onPick?.(Array.isArray(value) ? value : value ? [value] : [])}
      />
    )
  }
  return (
    <div role={multi ? `group` : `radiogroup`} aria-label={label} className="flex flex-col" style={{ gap: DECISION_CARD_LAYOUT.optionGap }}>
      {options.map((option) => {
        const selected = picked.includes(option.label)
        return (
          <button
            key={option.label}
            type="button"
            role={multi ? `checkbox` : `radio`}
            aria-checked={selected}
            disabled={!onPick}
            data-testid={DECISION_CARD_TEST_IDS.option}
            data-picked={selected || undefined}
            onClick={() => onPick?.(togglePick(picked, option.label, multi, order))}
            className={cn(
              `flex w-full items-start gap-2.5 text-left text-sm outline-none transition-colors duration-fast focus-visible:ring-[3px] focus-visible:ring-ring/50`,
              selected ? `bg-muted text-foreground` : `text-foreground/90 enabled:hover:bg-muted/60`,
              !onPick && !selected && `opacity-60`
            )}
            style={{ borderRadius: DECISION_CARD_LAYOUT.optionRowRadius, padding: `${ROW_PY}px ${ROW_PX}px` }}
          >
            <span className="flex h-5 items-center">{multi ? <CheckboxMark checked={selected} /> : <Radio checked={selected} />}</span>
            <span className="flex min-w-0 flex-1 flex-col">
              <span>{option.label}</span>
              {option.description && <span className="text-xs text-muted-foreground">{option.description}</span>}
            </span>
          </button>
        )
      })}
    </div>
  )
}

/** THE page dots: the current one a capsule; a press jumps. */
export function DecisionDots({ steps, step, onStep }: { steps: readonly DecisionStep[]; step: number; onStep?: (step: number) => void }) {
  if (steps.length <= 1) return null
  const { pageDot, pageDotCurrent, pageDotGap } = DECISION_CARD_LAYOUT
  return (
    <div data-testid={DECISION_CARD_TEST_IDS.dots} role="tablist" className="flex items-center" style={{ gap: pageDotGap }}>
      {steps.map((s, i) => (
        <button
          key={i}
          type="button"
          role="tab"
          aria-selected={i === step}
          aria-label={s.label}
          onClick={() => onStep?.(i)}
          className={cn(`rounded-full transition-all duration-fast`, i === step ? `bg-foreground` : `bg-border hover:bg-muted-foreground`)}
          style={{ height: pageDot, width: i === step ? pageDotCurrent : pageDot }}
        />
      ))}
    </div>
  )
}

/** One step's body: a page (title, text, question) or Review. */
export function DecisionStepBody({
  decision,
  row,
  renderText,
  attachmentSrc,
  hideTitle,
  size = `card`,
  part = `all`,
}: {
  decision: ReturnType<typeof useDecision>
  row: DecisionRow
  renderText: (text: string) => ReactNode
  attachmentSrc: (attachmentId: string) => string
  /** The card's own title (a page with the same title omits it). */
  hideTitle?: string
  size?: `card` | `page`
  /** #EXP-2667: the plan page draws a page's question in its pinned footer:
   *  `content` = the step without its question, `question` = only that. */
  part?: `all` | `content` | `question`
}) {
  const { steps, step, pages, draft, update, interactive, answers, decided, setStep, surfaceData, canAttach, attach, decide, answer } = decision
  // #EXP-2550 (decision-card.json INLINE ANSWER FIELD): the card's answer
  // fields are typed in the card; Mod+Enter = the step's primary.
  const primary = () => {
    const footer = decisionFooter(row.type, step, steps.length)
    if (footer.primary === `next`) setStep(step + 1)
    else if (footer.primary === `approve`) decide(`approved`)
    else answer()
  }
  const fieldProps = (field: DecisionField) => ({
    text: fieldText(draft, field),
    onChange: (text: string) => update((d) => withFieldText(d, field, text)),
    onAttach: canAttach ? (files: File[], caret: number) => attach(files, field, caret) : undefined,
    onSubmit: primary,
  })
  const current = steps[step]
  if (!current) return null
  if (current.kind === `review`) {
    if (part === `question`) return null
    const rows = reviewRows(
      pages.map((page) => ({ question: page.question })),
      answers
    )
    return (
      <div className="flex flex-col gap-3" data-testid={DECISION_CARD_TEST_IDS.step} data-step="review">
        <div className={cn(`font-semibold`, size === `page` ? `text-lg` : `text-sm`)}>{DECISION_CARD_COPY.review}</div>
        {rows.length > 0 && (
          <div className="flex flex-col divide-y divide-border">
            {rows.map((r) => {
              const Lead = r.answer ? AnsweredIcon : UnansweredIcon
              return (
                <button
                  key={r.questionId}
                  type="button"
                  data-testid={DECISION_CARD_TEST_IDS.reviewRow}
                  onClick={() => setStep(r.step)}
                  className="flex w-full items-start gap-2.5 py-2 text-left outline-none hover:bg-muted/40 focus-visible:ring-[3px] focus-visible:ring-ring/50"
                >
                  <Lead className={cn(`mt-0.5 size-4 shrink-0`, r.answer ? `text-foreground` : `text-muted-foreground`)} />
                  <span className="flex min-w-0 flex-1 flex-col">
                    <span className="text-sm">{r.prompt}</span>
                    <span className="text-xs text-muted-foreground">{r.answer ?? DECISION_CARD_COPY.notAnswered}</span>
                  </span>
                </button>
              )
            })}
          </div>
        )}
        {decided && row.type === `plan` ? (
          <>
            {row.feedback ? <div className="text-xs text-muted-foreground">{PLAN_CARD_COPY.feedbackLine.replace(`{feedback}`, () => row.feedback ?? ``)}</div> : null}
            <AnsweredAttachments row={row} attachmentSrc={attachmentSrc} />
          </>
        ) : (
          <div className="flex flex-col gap-1.5">
            <span className="text-xs text-muted-foreground">{DECISION_CARD_COPY.notes}</span>
            <AnswerField
              key={`${row.id}:notes`}
              {...fieldProps({ kind: `notes` })}
              placeholder={DECISION_CARD_COPY.notesPlaceholder}
              label={DECISION_CARD_COPY.notes}
              disabled={!interactive}
              testId={DECISION_CARD_TEST_IDS.notes}
            />
          </div>
        )}
      </div>
    )
  }
  const page = pages[current.index]!
  const question = page.question
  const picked = question
    ? decided
      ? (answers[question.id] ?? [])
      : (draft.picks[question.id] ?? [])
    : []
  const showTitle = page.title && page.title !== hideTitle
  const questionBlock = question ? (
    <div className="flex flex-col gap-1.5" data-question={question.id}>
      {row.type === `plan` && <div className="text-xs font-semibold">{question.prompt}</div>}
      <DecisionOptions
        options={question.options}
        multi={question.multi}
        picked={picked}
        onPick={interactive ? (next) => update((d) => ({ ...d, picks: { ...d.picks, [question.id]: next } })) : undefined}
        attachmentSrc={attachmentSrc}
        label={question.prompt}
      />
      {interactive && question.custom && (
        <AnswerField
          key={`${row.id}:${question.id}`}
          {...fieldProps({ kind: `custom`, questionId: question.id })}
          placeholder={PLAN_CARD_COPY.custom}
          label={`${question.prompt}: ${PLAN_CARD_COPY.custom}`}
        />
      )}
      {decided && row.type === `question` && <AnsweredAttachments row={row} attachmentSrc={attachmentSrc} />}
    </div>
  ) : null
  if (part === `question`) return questionBlock
  return (
    <div className="flex flex-col gap-3" data-testid={DECISION_CARD_TEST_IDS.step} data-step={step}>
      {(showTitle || page.text) && (
        <div className="flex flex-col gap-1">
          {showTitle && <div className={cn(`font-semibold`, size === `page` ? `text-lg` : `text-sm`)}>{page.title}</div>}
          {page.text && <div className={cn(`text-sm`, size === `card` && `text-muted-foreground`)}>{renderText(page.text)}</div>}
        </div>
      )}
      {step === 0 && row.filesRefused && <FilesRefusedLine />}
      {/* The card's inline surface sits under its first page. */}
      {step === 0 && row.surface && (
        <PlanCardSurface
          surface={row.surface}
          data={decided ? row.surfaceData : null}
          disabled={!interactive}
          dataRef={surfaceData}
          testKey={row.id}
          designSystem={row.designSystem}
        />
      )}
      {/* #EXP-2374: the page's own view, live but never answered. */}
      {page.surface && (
        <PlanCardSurface
          key={`page-${step}`}
          surface={page.surface}
          disabled={!interactive}
          testKey={`${row.id}-page-${step}`}
          designSystem={row.designSystem}
        />
      )}
      {part === `all` && questionBlock}
    </div>
  )
}

const AnswerFieldIcon = conceptIcon(`ui-edit`)
const { fieldMinLines, fieldMaxLines, fieldExpandMs } = DECISION_CARD_LAYOUT
/** The field's one line (`text-sm`'s 20px line height). */
const FIELD_LINE = 20

/** The field's height for its text: `fieldMinLines`..`fieldMaxLines` lines, then it scrolls. */
function fieldHeight(content: number): number {
  return Math.min(Math.max(content, fieldMinLines * FIELD_LINE), fieldMaxLines * FIELD_LINE)
}

/** #EXP-2550 (decision-card.json INLINE ANSWER FIELD): an answer text field
 *  INSIDE the card. At rest = ONE row in the option row's look (the edit
 *  glyph, the text on one line, else the placeholder); a tap or keyboard
 *  focus expands it in place to THE Textarea (`fieldMinLines`..`fieldMaxLines`,
 *  its height animated over `fieldExpandMs`), muted fill, the ring while
 *  focused, the attach button bottom-right. An empty field collapses on
 *  blur. Enter = newline, Mod+Enter = the step's primary, Escape = blur. */
export function AnswerField({
  text,
  onChange,
  placeholder,
  label,
  disabled = false,
  testId = DECISION_CARD_TEST_IDS.answerField,
  onAttach,
  onSubmit,
}: {
  text: string
  onChange: (text: string) => void
  placeholder: string
  label: string
  disabled?: boolean
  testId?: string
  /** Stage files with their markers at `caret`; returns the caret behind them (null = refused). Absent = no attach. */
  onAttach?: (files: File[], caret: number) => number | null
  /** Mod+Enter: the step's primary. */
  onSubmit?: () => void
}) {
  const [expanded, setExpanded] = useState(false)
  const fieldRef = useRef<HTMLTextAreaElement | null>(null)
  const boxRef = useRef<HTMLDivElement | null>(null)
  const [py, px] = DECISION_CARD_LAYOUT.optionRowPadding as [number, number]
  // Expanding: from one line to the text's height (animated), the caret at
  // the end, the field kept in view (the keyboard comes up with it).
  useLayoutEffect(() => {
    const node = fieldRef.current
    if (!expanded || !node) return
    node.style.height = `${FIELD_LINE}px`
    node.focus()
    node.setSelectionRange(node.value.length, node.value.length)
    const frame = requestAnimationFrame(() => {
      node.style.height = `${fieldHeight(node.scrollHeight)}px`
    })
    const scroll = setTimeout(() => boxRef.current?.scrollIntoView?.({ block: `nearest` }), fieldExpandMs)
    return () => {
      cancelAnimationFrame(frame)
      clearTimeout(scroll)
    }
  }, [expanded])
  // Typing: the height follows the text (no animation needed).
  const fit = () => {
    const node = fieldRef.current
    if (!node) return
    node.style.transition = `none`
    node.style.height = `auto`
    node.style.height = `${fieldHeight(node.scrollHeight)}px`
    node.style.transition = ``
  }
  useLayoutEffect(() => {
    if (expanded && fieldRef.current && fieldRef.current.style.height !== `${FIELD_LINE}px`) fit()
  }, [text, expanded])
  const stage = (files: File[]) => {
    const node = fieldRef.current
    const at = onAttach?.(files, node?.selectionStart ?? text.length)
    if (at === null || at === undefined || !node) return
    requestAnimationFrame(() => {
      node.focus()
      node.setSelectionRange(at, at)
    })
  }
  const box = {
    borderRadius: DECISION_CARD_LAYOUT.optionRowRadius,
    padding: `${py}px ${px}px`,
  }
  if (!expanded) {
    return (
      <button
        type="button"
        data-testid={testId}
        aria-label={label}
        disabled={disabled}
        onClick={() => setExpanded(true)}
        onFocus={(event) => {
          // Keyboard focus expands too (a click expands through onClick).
          let keyboard = false
          try {
            keyboard = event.currentTarget.matches(`:focus-visible`)
          } catch {
            keyboard = false
          }
          if (keyboard) setExpanded(true)
        }}
        className="flex w-full min-w-0 items-center gap-2.5 border border-transparent text-left text-sm outline-none hover:bg-muted/60 focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:opacity-50"
        style={box}
      >
        <AnswerFieldIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
        <span className={cn(`min-w-0 flex-1 truncate`, !text && `text-muted-foreground`)}>{text || placeholder}</span>
      </button>
    )
  }
  return (
    <div
      ref={boxRef}
      data-testid={testId}
      data-expanded=""
      className="flex w-full min-w-0 items-start gap-2.5 border border-glass-stroke-card bg-muted text-sm transition-colors duration-fast focus-within:border-ring"
      style={box}
    >
      <span className="flex h-5 shrink-0 items-center">
        <AnswerFieldIcon aria-hidden="true" className="size-4 text-muted-foreground" />
      </span>
      <Textarea
        ref={fieldRef}
        value={text}
        rows={1}
        aria-label={label}
        placeholder={placeholder}
        disabled={disabled}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return
          if (event.key === `Escape`) {
            event.preventDefault()
            event.stopPropagation()
            event.currentTarget.blur()
          } else if (event.key === `Enter` && (event.metaKey || event.ctrlKey)) {
            event.preventDefault()
            onSubmit?.()
          }
        }}
        onBlur={(event) => {
          // A blur because the window went away (the file picker) keeps it open.
          if (event.currentTarget.value === `` && document.hasFocus()) setExpanded(false)
        }}
        onPaste={(event) => {
          const files = Array.from(event.clipboardData?.files ?? [])
          if (!onAttach || files.length === 0) return
          event.preventDefault()
          stage(files)
        }}
        className="min-h-0 flex-1 resize-none overflow-y-auto rounded-none border-0 bg-transparent p-0 text-sm leading-5 shadow-none [field-sizing:fixed] placeholder:text-muted-foreground focus-visible:border-0 md:text-sm transition-[height] ease-out motion-reduce:transition-none [@supports(field-sizing:content)]:resize-none"
        style={{ transitionDuration: `${fieldExpandMs}ms` }}
      />
      {onAttach && (
        <span className="flex shrink-0 self-end">
          <DecisionAttachButton onFiles={stage} disabled={disabled} />
        </span>
      )}
    </div>
  )
}

/** THE footer: Back + the secondary · the dots · the primary. */
export function DecisionFooterBar({
  decision,
  row,
  busy,
  onDismiss,
  list = false,
}: {
  decision: ReturnType<typeof useDecision>
  row: DecisionRow
  busy: boolean
  onDismiss?: () => void
  /** #EXP-2779: a plan in THE Needs you list dismisses from its first step. */
  list?: boolean
}) {
  const { steps, step, setStep, interactive, approveIssue, decide, answer, decided } = decision
  const footer = decisionFooter(row.type, step, steps.length, list)
  const fresh = PLAN_OPTIONS.find((o) => o.key === `approve-fresh`)
  const primaryBlocked = approveIssue !== null || busy || !interactive
  const approveButton = (
    <span className="inline-flex" data-testid={DECISION_CARD_TEST_IDS.approve}>
      <Button type="button" size="sm" className={fresh ? `rounded-r-none` : undefined} disabled={primaryBlocked} onClick={() => decide(`approved`)}>
        <AnsweredIcon className="size-3.5" />
        {DECISION_CARD_COPY.approve}
      </Button>
      {fresh && (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              type="button"
              size="sm"
              className="-ml-px rounded-l-none border-l border-primary-foreground/20 px-1.5"
              aria-label={DECISION_CARD_COPY.approveFresh}
              disabled={primaryBlocked}
            >
              <ChevronDownIcon className="size-3.5" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem onSelect={() => decide(`approved`, true)}>{DECISION_CARD_COPY.approveFresh}</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      )}
    </span>
  )
  const primary =
    footer.primary === `next` ? (
      <Button type="button" size="sm" data-testid={DECISION_CARD_TEST_IDS.next} onClick={() => setStep(step + 1)}>
        {DECISION_CARD_COPY.next}
      </Button>
    ) : decided ? null : footer.primary === `approve` ? (
      approveIssue && interactive ? (
        <Tooltip>
          <TooltipTrigger asChild>{approveButton}</TooltipTrigger>
          <TooltipContent>{PLAN_CARD_COPY.answerIssues[approveIssue]}</TooltipContent>
        </Tooltip>
      ) : (
        approveButton
      )
    ) : (
      <Button type="button" size="sm" data-testid={DECISION_CARD_TEST_IDS.answer} disabled={primaryBlocked} onClick={answer}>
        {DECISION_CARD_COPY.answer}
      </Button>
    )
  return (
    <div className="flex items-center gap-2">
      <div className="flex min-w-0 flex-1 basis-0 items-center gap-1">
        {footer.back && (
          <Button type="button" size="sm" variant="ghost" data-testid={DECISION_CARD_TEST_IDS.back} onClick={() => setStep(step - 1)}>
            {DECISION_CARD_COPY.back}
          </Button>
        )}
        {!decided && footer.secondary === `requestChanges` && (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            data-testid={DECISION_CARD_TEST_IDS.requestChanges}
            disabled={busy || !interactive}
            onClick={() => decide(`rejected`)}
          >
            {DECISION_CARD_COPY.requestChanges}
          </Button>
        )}
        {!decided && footer.secondary === `dismiss` && onDismiss && (
          <Button type="button" size="sm" variant="ghost" data-testid={DECISION_CARD_TEST_IDS.dismiss} disabled={busy} onClick={onDismiss}>
            {DECISION_CARD_COPY.dismiss}
          </Button>
        )}
      </div>
      {/* Phones: Review's row needs the room; the counter still says where. */}
      {steps.length > 1 ? (
        <div className={cn(`flex shrink-0 justify-center`, decisionFooter(row.type, step, steps.length).secondary && `max-sm:hidden`)}>
          <DecisionDots steps={steps} step={step} onStep={setStep} />
        </div>
      ) : null}
      <div className="flex flex-1 basis-0 justify-end">{primary}</div>
    </div>
  )
}

/** The arrows move a step (wide, outside a field); phones swipe. */
function useStepKeys(enabled: boolean, decision: ReturnType<typeof useDecision>) {
  const { step, steps, setStep } = decision
  return useCallback(
    (event: React.KeyboardEvent) => {
      if (!enabled) return
      const target = event.target as HTMLElement
      if (target.closest(`input, textarea, [contenteditable="true"]`)) return
      if (event.key === `ArrowRight` && step < steps.length - 1) setStep(step + 1)
      else if (event.key === `ArrowLeft` && step > 0) setStep(step - 1)
    },
    [enabled, step, steps.length, setStep]
  )
}

function useSwipe(decision: ReturnType<typeof useDecision>) {
  const [start, setStart] = useState<{ x: number; y: number } | null>(null)
  const { step, steps, setStep } = decision
  return {
    onTouchStart: (event: React.TouchEvent) => setStart({ x: event.touches[0]!.clientX, y: event.touches[0]!.clientY }),
    onTouchEnd: (event: React.TouchEvent) => {
      if (!start) return
      const dx = event.changedTouches[0]!.clientX - start.x
      const dy = event.changedTouches[0]!.clientY - start.y
      setStart(null)
      if (Math.abs(dx) < 48 || Math.abs(dx) < Math.abs(dy) * 1.5) return
      if (dx < 0 && step < steps.length - 1) setStep(step + 1)
      else if (dx > 0 && step > 0) setStep(step - 1)
    },
  }
}

/** #EXP-2779: the card as one entry of THE Needs you list (decision-card.json
 *  IN THE NEEDS YOU LIST): its age, its team's mark, a question's way to the
 *  chat that asked. */
export interface DecisionListEntry {
  age: string
  lead?: ReactNode
  onOpenChat?: () => void
}

/** THE card's header: the caption row (counter, corner buttons) and the headline. */
export function DecisionCardHeader({
  kind,
  title,
  sessionName = null,
  counter = null,
  list,
  renderText,
  onOpenFull,
  onFold,
}: {
  kind: DecisionRow[`type`]
  title: string
  sessionName?: string | null
  counter?: string | null
  list?: DecisionListEntry
  renderText: (text: string) => ReactNode
  onOpenFull?: () => void
  onFold?: () => void
}) {
  const headline = decisionHeadline(kind, title, false)
  const caption = [list ? null : DECISION_CARD_COPY.needsYou, kind === `plan` ? DECISION_CARD_COPY.plan : DECISION_CARD_COPY.question, sessionName]
    .filter(Boolean)
    .join(DECISION_CARD_COPY.separator)
  const { headerGap } = DECISION_CARD_LAYOUT
  return (
    <header className="flex flex-col" style={{ gap: 2 }}>
      <div className="flex items-center" style={{ gap: headerGap }}>
        {list?.lead ?? <DecisionDot />}
        <span className="flex min-w-0 flex-1 text-xs text-muted-foreground">
          <span className="truncate">{caption}</span>
          {list && <span className="shrink-0 whitespace-pre">{`${DECISION_CARD_COPY.separator}${list.age}`}</span>}
        </span>
        {counter && (
          <span data-testid={DECISION_CARD_TEST_IDS.counter} className="shrink-0 text-xs text-muted-foreground tabular-nums">
            {counter}
          </span>
        )}
        {kind === `question` && list?.onOpenChat && (
          <Button type="button" variant="ghost" size="icon-xs" aria-label={DECISION_CARD_COPY.openChat} data-testid={DECISION_CARD_TEST_IDS.openChat} onClick={list.onOpenChat}>
            <OpenChatIcon className="size-3.5 text-muted-foreground" />
          </Button>
        )}
        {kind === `plan` && onOpenFull && (
          <Button type="button" variant="ghost" size="icon-xs" aria-label={DECISION_CARD_COPY.openFull} data-testid={DECISION_CARD_TEST_IDS.openFull} onClick={onOpenFull}>
            <OpenFullIcon className="size-3.5 text-muted-foreground" />
          </Button>
        )}
        {onFold && (
          <Button type="button" variant="ghost" size="icon-xs" aria-label={DECISION_CARD_COPY.fold} data-testid={DECISION_CARD_TEST_IDS.fold} onClick={onFold}>
            <FoldIcon className="size-3.5 text-muted-foreground" />
          </Button>
        )}
      </div>
      {/* #EXP-2326: the whole title, wrapped (a question as markdown),
          scrolling inside its cap so the options below stay in view. */}
      <div
        data-slot="decision-card-headline"
        className={cn(`min-h-0 overflow-y-auto overscroll-contain text-sm break-words [overflow-wrap:anywhere]`, !headline.markdown && `font-semibold`)}
        style={{ maxHeight: headline.maxHeight ?? undefined }}
      >
        {headline.markdown ? renderText(headline.text) : headline.text}
      </div>
    </header>
  )
}

/** THE decision card (unfolded): header, the step, the footer. */
export function DecisionCard({
  row,
  sessionName = null,
  renderText,
  attachmentSrc,
  busy = false,
  onDecide,
  onAnswer,
  onDismiss,
  onOpenFull,
  onFold,
  list,
  initialDraft,
  className,
}: {
  row: DecisionRow
  /** The specimens' state (a step, picks): seeds an empty draft once. */
  initialDraft?: Partial<DecisionDraft>
  /** A child session's ask names its session. */
  sessionName?: string | null
  list?: DecisionListEntry
  renderText: (text: string) => ReactNode
  attachmentSrc: (attachmentId: string) => string
  busy?: boolean
  onOpenFull?: () => void
  onFold?: () => void
  className?: string
} & DecisionHandlers) {
  useState(() => {
    if (initialDraft && !drafts.has(row.id)) drafts.set(row.id, { ...EMPTY_DRAFT, ...initialDraft })
    return null
  })
  const decision = useDecision(row, busy, { onDecide, onAnswer, onDismiss })
  const title = decisionTitle(row, decision.pages)
  const keys = useStepKeys(true, decision)
  const swipe = useSwipe(decision)
  const { radius, padding, gap, maxBodyFraction } = DECISION_CARD_LAYOUT
  const drop = useDecisionDrop(decision)
  return (
    <section
      data-testid={DECISION_CARD_TEST_IDS.card}
      data-kind={row.type}
      data-card-id={row.id}
      aria-label={title}
      tabIndex={-1}
      onKeyDown={keys}
      data-dragover={drop.over || undefined}
      {...drop.props}
      /* #EXP-2326: THE one gray of the band (dock.json): the DockCards' and the desktop card's surface. */
      className={cn(
        `pointer-events-auto flex min-h-0 min-w-0 flex-col border border-glass-stroke-card bg-glass-card-opaque text-card-foreground outline-none transition-colors`,
        `data-[dragover]:border-ring data-[dragover]:bg-accent`,
        className
      )}
      style={{ borderRadius: radius, padding, gap }}
    >
      <DecisionCardHeader
        kind={row.type}
        title={decisionFullTitle(row, decision.pages)}
        sessionName={sessionName}
        counter={decisionCounter(decision.step, decision.steps.length)}
        list={list}
        renderText={renderText}
        onOpenFull={onOpenFull}
        onFold={onFold}
      />
      <div className={cn(`min-h-0 overflow-y-auto`, !list && `overscroll-contain`)} style={{ maxHeight: `${maxBodyFraction * 100}vh` }} {...swipe}>
        <DecisionAnnotateHost decision={decision}>
          <DecisionStepBody decision={decision} row={row} renderText={renderText} attachmentSrc={attachmentSrc} hideTitle={title} />
        </DecisionAnnotateHost>
      </div>
      <DecisionStrip decision={decision} busy={busy} />
      <DecisionFooterBar decision={decision} row={row} busy={busy} onDismiss={onDismiss} list={list !== undefined} />
    </section>
  )
}

/** #EXP-2324: a drag carrying files over the card paints THE composer
 *  card's drop state; a drop stages them into the step's field. */
export function useDecisionDrop(decision: ReturnType<typeof useDecision>) {
  const { canAttach, attach, stepField } = decision
  return useComposerFileDrop(canAttach ? (files) => void attach(files, stepField()) : undefined, {})
}

/** #EXP-2324: the card's pending strip (absent while empty). */
export function DecisionStrip({ decision, busy, className }: { decision: ReturnType<typeof useDecision>; busy: boolean; className?: string }) {
  const { draft, detach, interactive, annotated } = decision
  // #EXP-2740: a thumbnail opens the viewer; a drawing reopens in annotate mode.
  const [opened, setOpened] = useState<DecisionAttachment | null>(null)
  if (!interactive || draft.attachments.length === 0) return null
  const drawing = opened?.annotation
  return (
    <>
      <DecisionAttachmentStrip
        className={className}
        entries={draft.attachments.map((entry) => ({
          key: entry.url,
          kind: entry.kind,
          src: entry.url,
          name: entry.file.name,
          annotated: entry.annotation !== undefined,
        }))}
        onRemove={detach}
        onOpen={(key) => setOpened(draft.attachments.find((entry) => entry.url === key) ?? null)}
        disabled={busy}
      />
      <ImagePreviewDialog
        open={opened !== null}
        onOpenChange={(open) => (open ? undefined : setOpened(null))}
        src={drawing ? drawing.src : (opened?.url ?? ``)}
        alt={opened?.file.name ?? ``}
        label={opened?.file.name ?? ``}
        annotate={
          drawing
            ? { marks: drawing.marks, start: true, name: opened!.file.name.replace(/\.png$/, ``), onDone: (result) => annotated(result, drawing.source, drawing.src) }
            : null
        }
      />
    </>
  )
}

/** #EXP-2324: a closed card's answer pictures and files, read-only. */
export function AnsweredAttachments({ row, attachmentSrc }: { row: DecisionRow; attachmentSrc: (attachmentId: string) => string }) {
  const list = row.answerAttachments ?? []
  // #EXP-2740: an annotated picture wears the badge, its notes beside it; a press opens the viewer.
  const drawings = readAnnotations(row.answerAnnotations)
  const [opened, setOpened] = useState<{ id: string; name: string } | null>(null)
  return (
    <>
      <DecisionAttachmentStrip
        entries={list.map((entry) => {
          const drawing = drawings.find((annotation) => annotation.attachmentId === entry.id)
          return {
            key: entry.id,
            kind: entry.image ? `image` : `file`,
            src: entry.image ? attachmentSrc(entry.id) : null,
            name: entry.name,
            annotated: drawing !== undefined,
            notes: drawing?.marks,
          }
        })}
        onOpen={(key) => {
          const entry = list.find((candidate) => candidate.id === key)
          if (entry?.image) setOpened({ id: entry.id, name: entry.name })
        }}
      />
      <ImagePreviewDialog
        open={opened !== null}
        onOpenChange={(open) => (open ? undefined : setOpened(null))}
        src={opened ? attachmentSrc(opened.id) : ``}
        alt={opened?.name ?? ``}
        label={opened?.name ?? ``}
      />
    </>
  )
}

/** The folded card's DockRow words (decision-card.json FOLD). */
export function foldedDecisionRow<T extends { label: string; tint: string; meta: string | null; caption: string | null; title: string }>(
  row: T,
  card: DecisionRow
): T {
  const pages = decisionPagesOf(card)
  const meta = card.type === `plan` ? decisionCountsLine(pages) : ``
  return {
    ...row,
    tint: `muted`,
    label: [DECISION_CARD_COPY.needsYou, card.type === `plan` ? DECISION_CARD_COPY.plan : DECISION_CARD_COPY.question].join(DECISION_CARD_COPY.separator),
    title: decisionTitle(card, pages),
    meta: meta === `` ? null : meta,
  }
}

/** #EXP-2974: THE collected row (decision-card.json ARRIVALS WHILE READING):
 *  the asks that arrived while the reader was off the tail, as one banner
 *  DockCard whose `Review` opens the newest. */
export const COLLECTED_ROW_ID = `collected`
export function collectedDockRow(cards: readonly DecisionRow[]): DockRow | null {
  const row = collectedRow(cards.map((card) => ({ kind: card.type, title: decisionFullTitle(card, decisionPagesOf(card)) })))
  if (!row) return null
  return {
    id: COLLECTED_ROW_ID,
    kind: `banner`,
    tint: `warning`,
    icon: row.icon,
    label: row.label,
    caption: null,
    meta: null,
    title: row.title,
    expandable: false,
    action: DECISION_CARD_COPY.review,
  }
}

/** The collected row's action. */
export function CollectedReviewButton({ onReview }: { onReview: () => void }) {
  return (
    <Button
      variant="outline"
      size="xs"
      data-testid={DECISION_CARD_TEST_IDS.collected}
      onClick={(event) => {
        event.stopPropagation()
        onReview()
      }}
    >
      {DECISION_CARD_COPY.review}
    </Button>
  )
}

/** The counts line of a plan row (Needs you, inbox, the plan page). */
export function planCountsLine(row: PlanRow): string {
  return decisionCountsLine(decisionPagesOf(row))
}

/** THE Stepper collapsed (genUI `Stepper`, `collapse: always`): `Step n of
 *  m · label`, narrow and phones only (#EXP-2301: wide reads the outline). */
export function DecisionStepper({ steps, step }: { steps: readonly DecisionStep[]; step: number }) {
  const current = steps[step]
  return (
    <div className="text-xs text-muted-foreground" data-slot="decision-stepper">
      {DECISION_CARD_COPY.stepCompact.replace(`{n}`, String(step + 1)).replace(`{m}`, String(steps.length)).replace(`{label}`, () => current?.label ?? ``)}
    </div>
  )
}

export { useStepKeys as useDecisionKeys, useSwipe as useDecisionSwipe }
