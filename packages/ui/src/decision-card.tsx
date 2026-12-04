import { useCallback, useEffect, useLayoutEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from "react"
import { askDockTitle, PLAN_OPTIONS } from "@exp/domain-contract/ask-dock"
import {
  DECISION_CARD_COPY,
  DECISION_CARD_LAYOUT,
  DECISION_CARD_TEST_IDS,
  decisionCounter,
  decisionCountsLine,
  decisionFooter,
  decisionHeadline,
  decisionSteps,
  planTitle,
  reviewRows,
  type DecisionStep,
} from "@exp/domain-contract/decision-card"
import { answerIssue, joinAnswers, optionRows, PLAN_CARD_COPY, planPages, type CardSurface } from "@exp/domain-contract/plan-card"
import type { ChatPlanQuestion, ChatQuestionOption, SessionChatRow } from "@exp/domain-contract/session-tree"
import { Button } from "./button"
import { useComposerFileDrop } from "./composer"
import {
  DecisionAttachmentStrip,
  dropDecisionFile,
  stageDecisionFiles,
  useDecisionAttachHost,
  type DecisionAttachment,
} from "./decision-attach"
import { CheckboxMark } from "./checkbox"
import { ChoiceTiles } from "./choice-tiles"
import { cn } from "./cn"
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

/** A card's pages = planPages(card) (#EXP-2294, plan-card.ts): a paged
 *  card's stored pages (their pictures as markdown images), else the legacy
 *  plan cut at its `## ` headings, then one page per question; a question
 *  card = ONE page holding its question. decision-card.json: an untitled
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
  const raw: { title: string | null; text: string | null; surface?: CardSurface | null; questionId: string | null }[] = row.pages
    ? row.pages.map((page) => {
        const pictures = page.pictures.map(
          (picture) => `![${picture.label}](${picture.attachmentId ? `/api/attachments/${picture.attachmentId}` : `upload:${picture.label}`})`
        )
        const text = [page.text, ...pictures].filter(Boolean).join(`\n\n`)
        return { title: page.title, text: text === `` ? null : text, surface: page.surface ?? null, questionId: page.questionId }
      })
    : planPages({ kind: `plan`, plan: stripPendingUploads(row.plan), questions: [] }).map((page) => ({
        title: page.title,
        text: page.text,
        questionId: null,
      }))
  const pages: DecisionCardPage[] = raw.map((page) => ({
    title: page.title,
    text: page.text,
    surface: page.surface ?? null,
    question: page.questionId ? (byId.get(page.questionId) ?? null) : null,
  }))
  if (!row.pages) for (const question of row.questions) pages.push({ title: null, text: null, question })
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
  return row.title?.trim() || askDockTitle(row.plan) || planTitle(pages, row.plan)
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
  leaveAnswer()
  for (const listener of listeners) listener()
}
export function useDecisionDraft(id: string) {
  const read = () => drafts.get(id) ?? EMPTY_DRAFT
  const draft = useSyncExternalStore(subscribe, read, read)
  const update = useCallback((fn: (draft: DecisionDraft) => DecisionDraft) => setDraft(id, fn), [id])
  return [draft, update] as const
}

// ── #EXP-2382 (decision-card.json ANSWER MODE): a card's answer text is
// typed in THE session composer. The target (which card's which field) is
// set by the card's tap row; the band's mounted card publishes the binding
// the composer drives (text, attach, strip, send). Host state, never synced.

export interface AnswerTarget {
  rowId: string
  field: DecisionField
}

export interface AnswerBinding extends AnswerTarget {
  /** `copy.answering`'s label: the question prompt, else the plan title. */
  label: string
  text: string
  setText: (text: string) => void
  /** Stage files into the card's strip (markers at `caret`), null = cannot. */
  attach: ((files: File[], caret?: number) => number | null) | null
  /** The card's strip (THE composer strip's look), null while empty. */
  strip: ReactNode
  /** The field's step action (question: answer; plan question: Next; notes: leave). */
  send: () => void
  sendDisabled: boolean
}

let answerTarget: AnswerTarget | null = null
let answerBinding: AnswerBinding | null = null
const answerListeners = new Set<() => void>()
const emitAnswer = () => {
  for (const listener of answerListeners) listener()
}
const subscribeAnswer = (listener: () => void) => {
  answerListeners.add(listener)
  return () => void answerListeners.delete(listener)
}
const sameField = (a: DecisionField, b: DecisionField) =>
  a.kind === b.kind && (a.kind === `notes` || a.questionId === (b as { questionId: string }).questionId)

/** A tap on an answer row: the composer types this field now. */
export function startAnswer(rowId: string, field: DecisionField) {
  if (answerTarget && answerTarget.rowId === rowId && sameField(answerTarget.field, field)) return
  answerTarget = { rowId, field }
  answerBinding = null
  emitAnswer()
}

/** Leave answer mode (only `rowId`'s, when given); the text stays in the draft. */
export function leaveAnswer(rowId?: string) {
  if (!answerTarget || (rowId !== undefined && answerTarget.rowId !== rowId)) return
  answerTarget = null
  answerBinding = null
  emitAnswer()
}

export function useAnswerTarget(): AnswerTarget | null {
  return useSyncExternalStore(subscribeAnswer, () => answerTarget, () => null)
}

/** THE composer's side: the binding while a card field is being answered. */
export function useAnswerBinding(): AnswerBinding | null {
  return useSyncExternalStore(subscribeAnswer, () => answerBinding, () => null)
}

function publishAnswerBinding(binding: AnswerBinding) {
  if (!answerTarget || answerTarget.rowId !== binding.rowId || !sameField(answerTarget.field, binding.field)) return
  answerBinding = binding
  emitAnswer()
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
      ? answerIssue({ kind: `plan`, plan: row.plan, questions: row.questions }, { decision: `approved`, answers })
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

  const decide = (decision: `approved` | `rejected`, fresh = false) => {
    if (!interactive || row.type !== `plan`) return
    if (decision === `approved` && approveIssue) return
    const note = draft.notes.trim()
    handlers.onDecide?.({
      decision,
      ...(decision === `approved` && fresh ? { fresh: true } : {}),
      ...(note ? { feedback: note } : {}),
      ...(files.length > 0 ? { files } : {}),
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
  }
}

export interface DecisionHandlers {
  onDecide?: (input: ChatPlanDecision) => void
  onAnswer?: (input: ChatQuestionAnswer) => void
  onDismiss?: () => void
}

// ── Pieces ──────────────────────────────────────────────────────────────────

const FoldIcon = conceptIcon(`ui-chevron-down`)
const OpenFullIcon = conceptIcon(`ui-fullscreen`)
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
  onAnswerField,
}: {
  decision: ReturnType<typeof useDecision>
  row: DecisionRow
  renderText: (text: string) => ReactNode
  attachmentSrc: (attachmentId: string) => string
  /** The card's own title (a page with the same title omits it). */
  hideTitle?: string
  size?: `card` | `page`
  /** #EXP-2382: a tap on an answer row (the plan page returns to the chat). */
  onAnswerField?: (field: DecisionField) => void
}) {
  const { steps, step, pages, draft, update, interactive, answers, decided, setStep, surfaceData } = decision
  // #EXP-2382: an answer row opens THE composer on its field.
  const target = useAnswerTarget()
  const openField = (field: DecisionField) => (onAnswerField ? onAnswerField(field) : startAnswer(row.id, field))
  const answering = (field: DecisionField) => target !== null && target.rowId === row.id && sameField(target.field, field)
  const current = steps[step]
  if (!current) return null
  if (current.kind === `review`) {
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
            <AnswerFieldRow
              text={draft.notes}
              placeholder={DECISION_CARD_COPY.notesPlaceholder}
              label={DECISION_CARD_COPY.notes}
              active={answering({ kind: `notes` })}
              disabled={!interactive}
              testId={DECISION_CARD_TEST_IDS.notes}
              onOpen={() => openField({ kind: `notes` })}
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
  return (
    <div className="flex flex-col gap-3" data-testid={DECISION_CARD_TEST_IDS.step} data-step={step}>
      {(showTitle || page.text) && (
        <div className="flex flex-col gap-1">
          {showTitle && <div className={cn(`font-semibold`, size === `page` ? `text-lg` : `text-sm`)}>{page.title}</div>}
          {page.text && <div className={cn(`text-sm`, size === `card` && `text-muted-foreground`)}>{renderText(page.text)}</div>}
        </div>
      )}
      {/* The card's inline surface sits under its first page. */}
      {step === 0 && row.surface && (
        <PlanCardSurface
          surface={row.surface}
          data={decided ? row.surfaceData : null}
          disabled={!interactive}
          dataRef={surfaceData}
          testKey={row.id}
        />
      )}
      {/* #EXP-2374: the page's own view, live but never answered. */}
      {page.surface && <PlanCardSurface key={`page-${step}`} surface={page.surface} disabled={!interactive} testKey={`${row.id}-page-${step}`} />}
      {question && (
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
            <AnswerFieldRow
              text={draft.custom[question.id] ?? ``}
              placeholder={PLAN_CARD_COPY.custom}
              label={`${question.prompt}: ${PLAN_CARD_COPY.custom}`}
              active={answering({ kind: `custom`, questionId: question.id })}
              onOpen={() => openField({ kind: `custom`, questionId: question.id })}
            />
          )}
          {decided && row.type === `question` && <AnsweredAttachments row={row} attachmentSrc={attachmentSrc} />}
        </div>
      )}
    </div>
  )
}

const AnswerFieldIcon = conceptIcon(`ui-edit`)

/** #EXP-2382: an answer text field in the card = ONE tap row (the option
 *  row's look): the typed text on one line, else the placeholder; a tap
 *  types it in THE composer (answer mode). */
export function AnswerFieldRow({
  text,
  placeholder,
  label,
  active,
  disabled = false,
  testId = DECISION_CARD_TEST_IDS.answerField,
  onOpen,
}: {
  text: string
  placeholder: string
  label: string
  active: boolean
  disabled?: boolean
  testId?: string
  onOpen: () => void
}) {
  const [py, px] = DECISION_CARD_LAYOUT.optionRowPadding as [number, number]
  return (
    <button
      type="button"
      data-testid={testId}
      data-active={active || undefined}
      aria-label={label}
      disabled={disabled}
      onClick={onOpen}
      className={cn(
        `flex w-full min-w-0 items-center gap-2.5 border border-input text-left text-sm outline-none hover:bg-muted/60 focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:opacity-50`,
        active && `border-ring bg-muted`
      )}
      style={{ borderRadius: DECISION_CARD_LAYOUT.optionRowRadius, padding: `${py}px ${px}px` }}
    >
      <AnswerFieldIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
      <span className={cn(`min-w-0 flex-1 truncate`, !text && `text-muted-foreground`)}>{text || placeholder}</span>
    </button>
  )
}

/** THE footer: Back + the secondary · the dots · the primary. */
export function DecisionFooterBar({
  decision,
  row,
  busy,
  onDismiss,
}: {
  decision: ReturnType<typeof useDecision>
  row: DecisionRow
  busy: boolean
  onDismiss?: () => void
}) {
  const { steps, step, setStep, interactive, approveIssue, decide, answer, decided } = decision
  const footer = decisionFooter(row.type, step, steps.length)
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
        <div className={cn(`flex shrink-0 justify-center`, footer.secondary && `max-sm:hidden`)}>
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
  initialDraft,
  className,
}: {
  row: DecisionRow
  /** The specimens' state (a step, picks): seeds an empty draft once. */
  initialDraft?: Partial<DecisionDraft>
  /** A child session's ask names its session. */
  sessionName?: string | null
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
  const headline = decisionHeadline(row.type, decisionFullTitle(row, decision.pages), false)
  const counter = decisionCounter(decision.step, decision.steps.length)
  const keys = useStepKeys(true, decision)
  const swipe = useSwipe(decision)
  const caption = [DECISION_CARD_COPY.needsYou, row.type === `plan` ? DECISION_CARD_COPY.plan : DECISION_CARD_COPY.question, sessionName]
    .filter(Boolean)
    .join(DECISION_CARD_COPY.separator)
  const { radius, padding, gap, headerGap, maxBodyFraction } = DECISION_CARD_LAYOUT
  const drop = useDecisionDrop(decision)
  const answeringHere = useAnswerPublisher(row, decision, busy, title)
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
        `pointer-events-auto flex min-w-0 flex-col border border-glass-stroke-card bg-glass-card-opaque text-card-foreground outline-none transition-colors`,
        `data-[dragover]:border-ring data-[dragover]:bg-accent`,
        className
      )}
      style={{ borderRadius: radius, padding, gap }}
    >
      <header className="flex flex-col" style={{ gap: 2 }}>
        <div className="flex items-center" style={{ gap: headerGap }}>
          <DecisionDot />
          <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">{caption}</span>
          {counter && (
            <span data-testid={DECISION_CARD_TEST_IDS.counter} className="shrink-0 text-xs text-muted-foreground tabular-nums">
              {counter}
            </span>
          )}
          {row.type === `plan` && onOpenFull && (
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
      <div className="min-h-0 overflow-y-auto overscroll-contain" style={{ maxHeight: `${maxBodyFraction * 100}vh` }} {...swipe}>
        <DecisionStepBody decision={decision} row={row} renderText={renderText} attachmentSrc={attachmentSrc} hideTitle={title} />
      </div>
      {/* #EXP-2382: while the composer answers this card, the strip is the composer's. */}
      {!answeringHere && <DecisionStrip decision={decision} busy={busy} />}
      <DecisionFooterBar decision={decision} row={row} busy={busy} onDismiss={onDismiss} />
    </section>
  )
}

/** #EXP-2382: the band's card publishes what THE composer drives while it
 *  answers one of its fields; it leaves answer mode when the card goes. */
function useAnswerPublisher(row: DecisionRow, decision: ReturnType<typeof useDecision>, busy: boolean, title: string): boolean {
  const target = useAnswerTarget()
  const field = target && target.rowId === row.id ? target.field : null
  const { draft, update, steps, step, setStep, interactive, attach, answer, approveIssue, pages } = decision
  useEffect(() => () => leaveAnswer(row.id), [row.id])
  useEffect(() => {
    if (field && !interactive) leaveAnswer(row.id)
  }, [field, interactive, row.id])
  const text = field ? fieldText(draft, field) : ``
  const label =
    field?.kind === `custom` ? (pages.find((page) => page.question?.id === field.questionId)?.question?.prompt ?? title) : title
  useLayoutEffect(() => {
    if (!field || !interactive) return
    const send = () => {
      if (row.type === `question`) {
        answer()
        return
      }
      if (field.kind === `custom` && step < steps.length - 1) setStep(step + 1)
      leaveAnswer(row.id)
    }
    publishAnswerBinding({
      rowId: row.id,
      field,
      label,
      text,
      setText: (next) => update((d) => withFieldText(d, field, next)),
      attach: decision.canAttach ? (files, caret) => attach(files, field, caret) : null,
      strip: <DecisionStrip decision={decision} busy={busy} />,
      send,
      sendDisabled: busy || (row.type === `question` && approveIssue !== null),
    })
  })
  return field !== null
}

/** #EXP-2324: a drag carrying files over the card paints THE composer
 *  card's drop state; a drop stages them into the step's field. */
export function useDecisionDrop(decision: ReturnType<typeof useDecision>) {
  const { canAttach, attach, stepField } = decision
  return useComposerFileDrop(canAttach ? (files) => void attach(files, stepField()) : undefined, {})
}

/** #EXP-2324: the card's pending strip (absent while empty). */
export function DecisionStrip({ decision, busy, className }: { decision: ReturnType<typeof useDecision>; busy: boolean; className?: string }) {
  const { draft, detach, interactive } = decision
  if (!interactive || draft.attachments.length === 0) return null
  return (
    <DecisionAttachmentStrip
      className={className}
      entries={draft.attachments.map((entry) => ({ key: entry.url, kind: entry.kind, src: entry.url, name: entry.file.name }))}
      onRemove={detach}
      disabled={busy}
    />
  )
}

/** #EXP-2324: a closed card's answer pictures and files, read-only. */
export function AnsweredAttachments({ row, attachmentSrc }: { row: DecisionRow; attachmentSrc: (attachmentId: string) => string }) {
  const list = row.answerAttachments ?? []
  return (
    <DecisionAttachmentStrip
      entries={list.map((entry) => ({ key: entry.id, kind: entry.image ? `image` : `file`, src: entry.image ? attachmentSrc(entry.id) : null, name: entry.name }))}
    />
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
