// EXP-1280 custom plan mode: THE plan / question card's behaviour ×4 (the
// render rules live in fixtures/plan-card.json's $comment). TS reference;
// desktop `domain::plan_card`, iOS ExpCore `PlanCard.swift`, Android
// `domain/PlanCard.kt` replay the fixture's cases.

import fixture from "../fixtures-runtime/plan-card.json" with { type: "json" }
import contractJson from "../contract.json" with { type: "json" }
import { annotationsParagraph, readAnnotations } from "./annotation"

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
  /** #EXP-2374: the page's own genUI view (painted under its text and
   *  pictures), null = none. The card's `surface` is not folded in. */
  surface: CardSurface | null
  question: PlanPageQuestion | null
}

/** A page as stored: `surface` only when set (#EXP-2374). */
export type StoredPlanPage = Omit<PlanPage, `surface`> & { surface?: CardSurface }

/** A page's question, normalized (`multi`/`custom` and every option field set). */
export interface PlanPageQuestion {
  id: string
  prompt: string
  multi: boolean
  custom: boolean
  options: { label: string; description: string | null; picture: string | null }[]
}

/** The `plan` card as stored: `title` + `pages` (#EXP-2296: pages only). */
export interface PlanCardLike {
  kind: `plan`
  title?: string | null
  pages?: unknown[] | null
  pictures?: PlanCardPicture[] | null
  /** #EXP-2296 SEALED FALLBACK (permanent): a SEALED card from before
   *  #EXP-2294 holds only the markdown `plan` + `questions`; the server
   *  cannot rewrite ciphertext, so `planPages` splits it at read time. A
   *  plaintext card never carries them (backfilled to `pages`). */
  plan?: string | null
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

export type AskCardLike = (PlanCardLike | QuestionCardLike) & {
  answerAttachments?: AnswerAttachment[] | null
  /** #EXP-2740 (annotation.json): the answer's annotated pictures. */
  answerAnnotations?: unknown
  /** #EXP-2331: the design system version its surfaces paint with. */
  designSystem?: unknown
}

/** #EXP-2331 (plan-card.json `designSystem`): a card's pinned design system
 *  version, stamped by the server when the card was posted. */
export interface CardDesignSystem {
  id: string
  name: string | null
  version: number
}

/** #EXP-2331 (`designSystem.cases`): the card's pin, null = the default theme. */
export function cardDesignSystem(card: { designSystem?: unknown }): CardDesignSystem | null {
  const value = card.designSystem
  if (!isObject(value) || typeof value.id !== `string` || value.id === ``) return null
  const version = value.version
  if (typeof version !== `number` || !Number.isInteger(version) || version < 1) return null
  return { id: value.id, name: typeof value.name === `string` && value.name !== `` ? value.name : null, version }
}

/** #EXP-2331 (`designSystem.captionCases`): the caption above a card's surface. */
export function surfaceCaption(pin: CardDesignSystem | null | undefined): string {
  if (!pin?.name) return fixture.copy.surface
  return fixture.copy.surfaceWith.replace(`{name}`, pin.name).replace(`{version}`, String(pin.version))
}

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
    const questions = planQuestions(card)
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
      parts.push(card.fresh === true ? t.approvedFresh.replace(`{plan}`, () => planMarkdown(card)) : t.approved)
    } else {
      parts.push(t.rejected)
    }
    const answers = card.answers ?? {}
    const lines = planQuestions(card)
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
  // #EXP-2740: the annotated pictures' marks, before the files they name.
  const annotations = annotationsParagraph(readAnnotations(card.answerAnnotations), card.answerAttachments)
  if (annotations) parts.push(annotations)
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
    // Every page's text (#EXP-2294).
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
  return planQuestions(card).length >= fixture.stepper.minQuestions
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

/** The card as pages: stored `pages`; a question card = one page. #EXP-2296
 *  SEALED FALLBACK (permanent): a plan without pages (a sealed card from
 *  before #EXP-2294) = its `plan` split at its `## ` headings, then one page
 *  per question.
 *  #EXP-2374: a declared picture no page shows (`placedLabels`) joins the
 *  FIRST page's pictures, so it never vanishes. */
export function planPages(card: AskCardLike): PlanPage[] {
  const pages = readPages(card)
  const placed = placedLabels(card, pages)
  const unplaced = (card.pictures ?? []).flatMap((picture) =>
    isObject(picture) && typeof picture.label === `string` && !placed.has(picture.label) ? [picture.label] : []
  )
  const once = unplaced.filter((label, index) => unplaced.indexOf(label) === index)
  if (once.length === 0) return pages
  if (pages.length === 0) return [{ title: null, text: null, pictures: once, surface: null, question: null }]
  const [first, ...rest] = pages
  return [{ ...first!, pictures: [...first!.pictures, ...once] }, ...rest]
}

/** #EXP-2374: the labels some page already shows: a page picture, an option
 *  picture, or an embed in a page's text (`upload:<label>` or, once
 *  uploaded, `/api/attachments/<its id>`). */
function placedLabels(card: AskCardLike, pages: readonly PlanPage[]): Set<string> {
  const placed = new Set<string>()
  const texts = pages.map((page) => page.text ?? ``).join(`\n`)
  for (const page of pages) {
    for (const label of page.pictures) placed.add(label)
    for (const option of page.question?.options ?? []) if (option.picture) placed.add(option.picture)
  }
  for (const picture of card.pictures ?? []) {
    if (!isObject(picture) || typeof picture.label !== `string`) continue
    if (texts.includes(`](${fixture.uploadScheme}${picture.label})`)) placed.add(picture.label)
    if (typeof picture.attachmentId === `string` && texts.includes(`](/api/attachments/${picture.attachmentId})`)) placed.add(picture.label)
  }
  return placed
}

function pageSurface(raw: unknown): CardSurface | null {
  return isObject(raw) && `root` in raw ? (raw as unknown as CardSurface) : null
}

function readPages(card: AskCardLike): PlanPage[] {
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
    return [{ title: null, text: trimmedOrNull(card.text), pictures: labelsOf(card.textPictures), surface: null, question }]
  }
  if (Array.isArray(card.pages) && card.pages.length > 0) {
    return card.pages.flatMap((raw) => {
      if (!isObject(raw)) return []
      const page: PlanPage = {
        title: trimmedOrNull(raw.title),
        text: trimmedOrNull(raw.text),
        pictures: labelsOf(raw.pictures),
        surface: pageSurface(raw.surface),
        question: pageQuestion(raw.question),
      }
      return page.title || page.text || page.pictures.length > 0 || page.surface || page.question ? [page] : []
    })
  }
  const pages: PlanPage[] = []
  let title: string | null = null
  let lines: string[] = []
  let headed = false
  let fenced = false
  const flush = () => {
    const text = trimmedOrNull(lines.join(`\n`))
    if (headed || text) pages.push({ title, text, pictures: [], surface: null, question: null })
  }
  for (const line of (card.plan ?? ``).split(`\n`)) {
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
    if (question) pages.push({ title: null, text: null, pictures: [], surface: null, question })
  }
  return pages
}

function labelsOf(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((label): label is string => typeof label === `string`) : []
}

/** The questions of a plan in page order (a question card's: its one
 *  question as a page question). What answers are keyed by. */
export function planQuestions(card: AskCardLike): PlanPageQuestion[] {
  return planPages(card).flatMap((page) => (page.question ? [page.question] : []))
}

/** #EXP-2296: a plan's one-line-preview source: a DIGEST card's cut `plan`
 *  (chats.json digest: no pages ride a digest), else `planMarkdown(card)`. */
export function planPreviewText(card: { kind?: unknown; plan?: unknown; pages?: unknown }): string {
  if (typeof card.plan === `string` && !Array.isArray(card.pages)) return card.plan
  return planMarkdown({ ...card, kind: `plan` } as AskCardLike)
}

/** #EXP-2296: the plan as ONE markdown text (`planMarkdownCases`): what a
 *  fresh approval carries (`answerText`) and every one-line preview reads.
 *  Each page of `planPages` gives its blocks `## {title}`, the text and one
 *  picture embed per picture (`![{label}](/api/attachments/{id})` once
 *  uploaded, else `![{label}](upload:{label})`); blocks and pages join by a
 *  blank line (a question-only page adds nothing); nothing at all = the
 *  card's title, else "". */
export function planMarkdown(card: AskCardLike): string {
  if (card.kind !== `plan`) return ``
  const pictures = card.pictures ?? []
  const embed = (label: string) => {
    const id = pictureFor(pictures, label)
    return `![${label}](${id ? `/api/attachments/${id}` : `${fixture.uploadScheme}${label}`})`
  }
  const texts = planPages(card).flatMap((page) => {
    const blocks = [...(page.title ? [`## ${page.title}`] : []), ...(page.text ? [page.text] : []), ...page.pictures.map(embed)]
    return blocks.length > 0 ? [blocks.join(`\n\n`)] : []
  })
  return texts.join(`\n\n`) || (typeof card.title === `string` ? card.title.trim() : ``)
}
