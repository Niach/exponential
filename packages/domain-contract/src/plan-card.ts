// EXP-1280 custom plan mode: THE plan / question card's behaviour ×4 (the
// render rules live in fixtures/plan-card.json's $comment). TS reference;
// desktop `domain::plan_card`, iOS ExpCore `PlanCard.swift`, Android
// `domain/PlanCard.kt` replay the fixture's cases.

import fixture from "../fixtures/plan-card.json" with { type: "json" }
import contractJson from "../contract.json" with { type: "json" }

export const PLAN_CARD_COPY = fixture.copy
export const PLAN_CARD_TEST_IDS = fixture.testIds
export const PLAN_CARD_TILES = fixture.tiles
/** EXP-1280 one look ×4: the card's geometry beyond the tiles (`card`). */
export const PLAN_CARD_GEOMETRY = fixture.card
export const PLAN_CARD_ANSWER_TEXT = fixture.answerText
export const PLAN_CARD_UPLOAD_SCHEME = fixture.uploadScheme
export const PLAN_CARD_CAPS = contractJson.planCard
/** NEW-6 (N-1): the question stepper (`stepper`: `minQuestions`, `buttonGap`). */
export const PLAN_CARD_STEPPER = fixture.stepper

export interface PlanCardPicture {
  label: string
  attachmentId: string | null
  width: number | null
  height: number | null
  caption?: string | null
}

export interface PlanCardOption {
  label: string
  description?: string | null
  /** The picture's LABEL in `pictures` (resolved through `pictureFor`). */
  picture?: string | null
}

export interface PlanCardQuestion {
  id: string
  prompt: string
  multi?: boolean | null
  /** Free text allowed (default true). */
  custom?: boolean | null
  options: PlanCardOption[]
}

/** The surface an agent authored: an Exponential UI core NestedNode + data. */
export interface CardSurface {
  /** Round 9 §13: `"1.0"`; anything else does not paint (`surfaceReadable`). */
  version?: string
  root: unknown
  data?: Record<string, unknown> | null
}

/** `surfaceReadableCases`: only A2UI `"1.0"` paints; any other card shows THE
 *  inline marker (chat-express.json `copy.blockFailed`) in its surface's place. */
export function surfaceReadable(surface: CardSurface): boolean {
  return surface.version === `1.0`
}

export type PlanDecision = `approved` | `rejected`

/** #EXP-2294: one page of a paged plan as stored and as `planPages` reads
 *  it (every field spelled out; `pictures` = labels in the card's `pictures`). */
export interface PlanPage {
  title: string | null
  text: string | null
  pictures: string[]
  question: PlanPageQuestion | null
  /** #EXP-2331: a genui page (absent on a plain page): the draft + its pin. */
  type?: `genui`
  surface?: GenuiPageSurface
  designSystem?: GenuiPagePin | null
}

/** #EXP-2331: a genui page's surface as `planPages` reads it. */
export interface GenuiPageSurface {
  version: string | null
  root: Record<string, unknown>
  data: Record<string, unknown> | null
}

/** #EXP-2331: the design system version a genui page renders with, pinned
 *  when the card was posted. */
export interface GenuiPagePin {
  id: string
  name: string | null
  version: number
}

/** A page's question, normalized (`multi`/`custom` and every option field set). */
export interface PlanPageQuestion {
  id: string
  prompt: string
  multi: boolean
  custom: boolean
  options: { label: string; description: string | null; picture: string | null }[]
}

/** The `plan` card as stored (additive on the EXP-1291 shape). */
export interface PlanCardLike {
  kind: `plan`
  /** #EXP-2294: the legacy markdown, `legacyPlan(title, pages)` on a paged card. */
  plan: string
  /** #EXP-2294: the plan's title and pages (absent on a legacy card). */
  title?: string | null
  pages?: unknown[] | null
  pictures?: PlanCardPicture[] | null
  questions?: PlanCardQuestion[] | null
  surface?: CardSurface | null
  /** FEED-140 `superseded` / #EXP-1561 `dismissed` are the server's. */
  decision?: PlanDecision | `superseded` | `dismissed` | null
  fresh?: boolean | null
  feedback?: string | null
  answers?: Record<string, string[]> | null
  surfaceData?: Record<string, unknown> | null
  /** #EXP-1561: a person dismissed it (waiting-cards.json). */
  dismissed?: boolean | null
}

/** The `question` card as stored (additive on the EXP-1322 shape). */
export interface QuestionCardLike {
  kind: `question`
  question: string
  /** #EXP-2294: GFM above the question + its picture labels. */
  text?: string | null
  textPictures?: string[] | null
  options?: string[] | null
  optionDescriptions?: (string | null)[] | null
  /** Picture LABELS parallel to `options` (null = none). */
  optionPictures?: (string | null)[] | null
  pictures?: PlanCardPicture[] | null
  multi?: boolean | null
  custom?: boolean | null
  surface?: CardSurface | null
  /** Compat: the labels joined by `answerText.joiner`, or free text. */
  answer?: string | null
  answers?: string[] | null
  surfaceData?: Record<string, unknown> | null
  /** #EXP-1561: a person dismissed it (waiting-cards.json). */
  dismissed?: boolean | null
}

/** #EXP-2324: one attachment an answer carries (server-stamped from the
 *  stored row: `image` = an inline image type). */
export interface AnswerAttachment {
  id: string
  name: string
  image: boolean
}

export type AskCardLike = (PlanCardLike | QuestionCardLike) & { answerAttachments?: AnswerAttachment[] | null }

/** #EXP-2324: the answer strip's caps (composer-attachments.json's). */
export const ANSWER_ATTACHMENT_CAPS = { images: fixture.answerAttachmentsCaps.images, files: fixture.answerAttachmentsCaps.files }

/** #EXP-2324: the steered message's attachment block of an answer: every
 *  image (in order) as `attachmentImage`, then every file as
 *  `attachmentFile` (`]` and `\` backslash-escaped), one per line; ``
 *  for none. */
export function answerAttachmentBlock(attachments: readonly AnswerAttachment[] | null | undefined): string {
  const t = fixture.answerText
  const list = attachments ?? []
  const images = list.filter((a) => a.image).map((a) => t.attachmentImage.replace(`{id}`, a.id))
  const files = list
    .filter((a) => !a.image)
    .map((a) => t.attachmentFile.replace(`{id}`, a.id).replace(`{name}`, () => a.name.replace(/[\\\]]/g, (ch) => `\\${ch}`)))
  return [...images, ...files].join(`\n`)
}

export interface CardAnswerInput {
  answer?: string | null
  answers?: Record<string, string[]> | string[] | null
  decision?: PlanDecision | null
  fresh?: boolean | null
  feedback?: string | null
  surfaceData?: Record<string, unknown> | null
}

export type AnswerIssue = keyof typeof fixture.copy.answerIssues

/** Why an answer cannot be sent (null = fine). A plan needs a decision;
 *  approving needs every question answered; a single-choice question takes
 *  one answer; without `custom` every answer must be an option's label. A
 *  question card needs one answer (`answers`, else `answer`). */
export function answerIssue(card: AskCardLike, input: CardAnswerInput): AnswerIssue | null {
  if (card.kind === `plan`) {
    if (input.decision !== `approved` && input.decision !== `rejected`) return `decision`
    const answers = isRecord(input.answers) ? input.answers : {}
    const questions = card.questions ?? []
    for (const id of Object.keys(answers)) {
      if (!questions.some((question) => question.id === id)) return `unknown`
    }
    for (const question of questions) {
      const picked = (answers[question.id] ?? []).map((label) => label.trim()).filter(Boolean)
      if (picked.length === 0) {
        if (input.decision === `approved`) return `missing`
        continue
      }
      const issue = optionIssue(question.options.map((option) => option.label), question.multi === true, question.custom !== false, picked)
      if (issue) return issue
    }
    return null
  }
  const picked = Array.isArray(input.answers)
    ? input.answers.map((label) => label.trim()).filter(Boolean)
    : input.answer?.trim()
      ? [input.answer.trim()]
      : []
  if (picked.length === 0) return `missing`
  return optionIssue(card.options ?? [], card.multi === true, card.custom !== false, picked)
}

function optionIssue(labels: string[], multi: boolean, custom: boolean, picked: string[]): AnswerIssue | null {
  if (!multi && picked.length > 1) return `multi`
  if (!custom && picked.some((label) => !labels.some((option) => option.trim() === label))) return `unknown`
  return null
}

function isRecord(value: unknown): value is Record<string, string[]> {
  return typeof value === `object` && value !== null && !Array.isArray(value)
}

/** The text the agent reads as its next message once the card is answered:
 *  the decision line (a fresh approval carries the plan), the answers block
 *  (answered questions only, card order), the surface's data model as
 *  compact JSON with sorted keys, the feedback. Paragraphs joined by a blank
 *  line. */
export function answerText(card: AskCardLike): string {
  const t = fixture.answerText
  // #EXP-1561: a dismissed card answers only that it was dismissed.
  if (card.dismissed === true || (card.kind === `plan` && card.decision === `dismissed`)) {
    return card.kind === `plan` ? t.dismissedPlan : t.dismissedQuestion.replace(`{question}`, card.question)
  }
  const parts: string[] = []
  if (card.kind === `plan`) {
    if (card.decision === `approved`) {
      parts.push(card.fresh === true ? t.approvedFresh.replace(`{plan}`, card.plan) : t.approved)
    } else {
      parts.push(t.rejected)
    }
    const answers = card.answers ?? {}
    const lines = (card.questions ?? [])
      .filter((question) => (answers[question.id] ?? []).length > 0)
      .map((question) =>
        t.answerLine.replace(`{prompt}`, question.prompt).replace(`{answer}`, (answers[question.id] ?? []).join(t.joiner))
      )
    if (lines.length > 0) parts.push([t.answers, ...lines].join(`\n`))
  } else {
    const picked = card.answers && card.answers.length > 0 ? card.answers.join(t.joiner) : (card.answer ?? ``)
    parts.push(t.question.replace(`{question}`, card.question).replace(`{answer}`, picked))
  }
  if (card.surfaceData && typeof card.surfaceData === `object`) {
    parts.push(t.surfaceData.replace(`{json}`, stableJson(card.surfaceData)))
  }
  if (card.kind === `plan` && card.feedback?.trim()) {
    parts.push(t.feedback.replace(`{feedback}`, card.feedback.trim()))
  }
  // #EXP-2324: the answer's pictures and files, localized by the device.
  const block = answerAttachmentBlock(card.answerAttachments)
  if (block) parts.push(block)
  return parts.join(`\n\n`)
}

/** JSON with object keys sorted at every depth (one byte sequence ×4). */
export function stableJson(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(stableJson).join(`,`)}]`
  if (value && typeof value === `object`) {
    const entries = Object.entries(value as Record<string, unknown>).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    return `{${entries.map(([key, inner]) => `${JSON.stringify(key)}:${stableJson(inner)}`).join(`,`)}}`
  }
  return JSON.stringify(value) ?? `null`
}

export interface ResolvedUpload {
  label: string
  attachmentId: string
  width: number | null
  height: number | null
}

/** The card once `label`'s upload landed: its `pictures` entry filled and,
 *  on a plan, every `](upload:<label>)` embed pointed at the attachment.
 *  An unknown label changes nothing. */
export function resolveUpload<T extends AskCardLike>(card: T, upload: ResolvedUpload): T {
  const pictures = card.pictures ?? []
  if (!pictures.some((picture) => picture.label === upload.label)) return card
  const next: AskCardLike = {
    ...card,
    pictures: pictures.map((picture) =>
      picture.label === upload.label
        ? { ...picture, attachmentId: upload.attachmentId, width: upload.width, height: upload.height }
        : picture
    ),
  }
  const embed = (text: string) =>
    text.split(`](${fixture.uploadScheme}${upload.label})`).join(`](/api/attachments/${upload.attachmentId})`)
  if (next.kind === `plan`) {
    next.plan = embed(next.plan)
    // #EXP-2294: every page's text too.
    if (Array.isArray(next.pages)) {
      next.pages = next.pages.map((page) =>
        isObject(page) && typeof page.text === `string` ? { ...page, text: embed(page.text) } : page
      )
    }
  } else if (typeof next.text === `string`) {
    next.text = embed(next.text)
  }
  return next as T
}

/** The attachment a picture label resolved to (null = none / not yet). */
export function pictureFor(pictures: PlanCardPicture[] | null | undefined, label: string | null | undefined): string | null {
  if (!label || !pictures) return null
  return pictures.find((picture) => picture.label === label)?.attachmentId ?? null
}

export type OptionRows = `list` | `tiles`

/** Text-only options = THE option list; any option with a picture = tiles. */
export function optionRows(options: readonly { attachmentId?: string | null }[]): OptionRows {
  return options.some((option) => option.attachmentId) ? `tiles` : `list`
}

/** The question card's compat `answer` string for a list of picks. */
export function joinAnswers(answers: readonly string[]): string {
  return answers.join(fixture.answerText.joiner)
}

/** NEW-6 (N-1): whether a card shows its questions one at a time: a PENDING
 *  plan (no decision yet) with `stepper.minQuestions` or more questions. A
 *  question card, a decided plan and a plan with fewer questions never do. */
export function stepperApplies(card: AskCardLike): boolean {
  if (card.kind !== `plan`) return false
  if (card.decision === `approved` || card.decision === `rejected`) return false
  return (card.questions ?? []).length >= fixture.stepper.minQuestions
}

/** The step line `copy.stepLabel`: `step` 1-based of `count`. */
export function stepLabel(step: number, count: number): string {
  return fixture.copy.stepLabel.replace(`{n}`, String(step)).replace(`{m}`, String(count))
}

// ── #EXP-2294: paged plans (plan-card.json `pages`) ──────────────────────────

export const PLAN_PAGES = fixture.pages

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === `object` && value !== null && !Array.isArray(value)
}

function trimmedOrNull(value: unknown): string | null {
  return typeof value === `string` && value.trim() ? value.trim() : null
}

function stringOrNull(value: unknown): string | null {
  return typeof value === `string` && value ? value : null
}

/** A question in the page form; one without a string id/prompt = null. */
export function pageQuestion(raw: unknown): PlanPageQuestion | null {
  if (!isObject(raw) || typeof raw.id !== `string` || typeof raw.prompt !== `string`) return null
  const options = Array.isArray(raw.options) ? raw.options : []
  return {
    id: raw.id,
    prompt: raw.prompt,
    multi: raw.multi === true,
    custom: raw.custom !== false,
    options: options.flatMap((option) =>
      isObject(option) && typeof option.label === `string`
        ? [{ label: option.label, description: stringOrNull(option.description), picture: stringOrNull(option.picture) }]
        : []
    ),
  }
}

const FENCE = /^ {0,3}(```|~~~)/
const HEADING = /^## /

/** The card as pages: stored `pages`, else the legacy `plan` split at its
 *  `## ` headings then one page per question; a question card = one page. */
export function planPages(card: AskCardLike): PlanPage[] {
  if (card.kind === `question`) {
    const labels = card.options ?? []
    const question: PlanPageQuestion = {
      id: fixture.pages.questionId,
      prompt: card.question,
      multi: card.multi === true,
      custom: card.custom !== false,
      options: labels.map((label, index) => ({
        label,
        description: stringOrNull(card.optionDescriptions?.[index]),
        picture: stringOrNull(card.optionPictures?.[index]),
      })),
    }
    return [{ title: null, text: trimmedOrNull(card.text), pictures: labelsOf(card.textPictures), question }]
  }
  if (Array.isArray(card.pages) && card.pages.length > 0) {
    return card.pages.flatMap((raw) => {
      if (!isObject(raw)) return []
      const surface = genuiSurface(raw)
      const page: PlanPage = {
        title: trimmedOrNull(raw.title),
        text: surface ? trimmedOrNull(withoutGenuiFallback(trimmedOrNull(raw.text) ?? ``)) : trimmedOrNull(raw.text),
        pictures: labelsOf(raw.pictures),
        question: pageQuestion(raw.question),
      }
      if (surface) return [{ ...page, type: `genui` as const, surface, designSystem: genuiPin(raw.designSystem) }]
      return page.title || page.text || page.pictures.length > 0 || page.question ? [page] : []
    })
  }
  const pages: PlanPage[] = []
  let title: string | null = null
  let lines: string[] = []
  let headed = false
  let fenced = false
  const flush = () => {
    const text = trimmedOrNull(lines.join(`\n`))
    if (headed || text) pages.push({ title, text, pictures: [], question: null })
  }
  for (const line of card.plan.split(`\n`)) {
    if (FENCE.test(line)) fenced = !fenced
    if (!fenced && HEADING.test(line)) {
      flush()
      title = trimmedOrNull(line.slice(3))
      lines = []
      headed = true
      continue
    }
    lines.push(line)
  }
  flush()
  for (const raw of card.questions ?? []) {
    const question = pageQuestion(raw)
    if (question) pages.push({ title: null, text: null, pictures: [], question })
  }
  return pages
}

/** #EXP-2331: a stored genui page's surface (`type` genui, an object
 *  `surface` with an object `root`), else null (a plain page). */
function genuiSurface(raw: Record<string, unknown>): GenuiPageSurface | null {
  if (raw.type !== `genui` || !isObject(raw.surface) || !isObject(raw.surface.root)) return null
  return {
    version: typeof raw.surface.version === `string` ? raw.surface.version : null,
    root: raw.surface.root,
    data: isObject(raw.surface.data) ? raw.surface.data : null,
  }
}

function genuiPin(value: unknown): GenuiPagePin | null {
  if (!isObject(value) || typeof value.id !== `string` || !value.id) return null
  const version = value.version
  if (typeof version !== `number` || !Number.isInteger(version) || version < 1) return null
  return { id: value.id, name: typeof value.name === `string` && value.name ? value.name : null, version }
}

/** #EXP-2331 (`fallbackCases`): the text without the older clients'
 *  `copy.genuiFallback` paragraphs (a genui page's text, a closed card's
 *  legacy `plan`). */
export function withoutGenuiFallback(text: string): string {
  return text
    .split(`\n\n`)
    .filter((part) => part.trim() !== fixture.copy.genuiFallback)
    .join(`\n\n`)
}

/** #EXP-2331: the stored text of a genui page: the text, then the notice. */
export function genuiStoredText(text: string | null): string {
  return [text, fixture.copy.genuiFallback].filter(Boolean).join(`\n\n`)
}

/** #EXP-2331 (`genuiLabelCases`): the draft frame's caption. */
export function genuiLabel(pin: GenuiPagePin | null | undefined): string {
  if (!pin?.name) return fixture.copy.genuiDraft
  return fixture.copy.genuiDraftWith.replace(`{name}`, pin.name).replace(`{version}`, String(pin.version))
}

function labelsOf(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((label): label is string => typeof label === `string`) : []
}

/** The legacy fields a paged plan keeps writing for old clients (server +
 *  desktop gateway): the joined markdown and the questions in page order. */
export function legacyPlan(title: string | null, pages: readonly PlanPage[]): { plan: string; questions: PlanPageQuestion[] } {
  const texts = pages.flatMap((page) => {
    const blocks = [
      ...(page.title ? [`## ${page.title}`] : []),
      ...(page.text ? [page.text] : []),
      ...page.pictures.map((label) => `![${label}](${fixture.uploadScheme}${label})`),
      ...(page.type === `genui` ? [fixture.copy.genuiFallback] : []),
    ]
    return blocks.length > 0 ? [blocks.join(`\n\n`)] : []
  })
  return {
    plan: texts.join(`\n\n`) || title?.trim() || ``,
    questions: pages.flatMap((page) => (page.question ? [page.question] : [])),
  }
}
