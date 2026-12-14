// #EXP-2740 (fixtures/annotation.json): annotate a picture of an answerable
// card ×4. ONE model (normalised marks on a source picture) and ONE
// transport (a flattened PNG in the answer's attachments + `annotations`).
// TS reference; desktop `domain::annotation`, iOS ExpCore `Annotation.swift`
// and Android `domain/Annotation.kt` replay the fixture's cases.

import fixture from "../fixtures-runtime/annotation.json" with { type: "json" }

export const ANNOTATION_COPY = fixture.copy
export const ANNOTATION_ICONS = fixture.icons
export const ANNOTATION_TEST_IDS = fixture.testIds
export const ANNOTATION_LIMITS = fixture.limits
export const ANNOTATION_LAYOUT = fixture.layout
export const ANNOTATION_GEOMETRY = fixture.geometry
export const ANNOTATION_TOOLS = fixture.tools as AnnotationTool[]
export const ANNOTATION_SWATCHES = fixture.swatches
export const ANNOTATION_ANSWER_TEXT = fixture.answerText

export type AnnotationTool = `pen` | `arrow` | `box` | `note`
export type Point = [number, number]

export type AnnotationMark =
  | { kind: `pen`; color: string; points: Point[] }
  | { kind: `arrow` | `box`; color: string; from: Point; to: Point }
  | { kind: `note`; color: string; n: number; at: Point; text: string }

export interface AnnotationSource {
  attachmentId: string
  label: string | null
}

/** One annotated picture as sent and stored (`answerAnnotations`). */
export interface Annotation {
  /** The flattened PNG: one of the answer's `attachmentIds`. */
  attachmentId: string
  source: AnnotationSource
  /** The source picture's pixels. */
  width: number
  height: number
  marks: AnnotationMark[]
}

export interface AnnotationGeometry {
  stroke: number
  head: number
  pin: number
  font: number
  labelPad: number
  labelGap: number
  labelRadius: number
}

/** Round half up (every client agrees on non-negative values). */
const roundHalfUp = (value: number) => Math.floor(value + 0.5)

export const pct = (value: number) => roundHalfUp(value * 100)

/** A coordinate clamped to the picture, `limits.decimals` places. */
export function quantize(value: number): number {
  const scale = 10 ** fixture.limits.decimals
  const clamped = Math.min(1, Math.max(0, value))
  return roundHalfUp(clamped * scale) / scale
}

export function swatch(color: string) {
  return fixture.swatches.find((s) => s.name === color) ?? fixture.swatches[0]!
}

function segmentDistance(p: Point, a: Point, b: Point): number {
  const dx = b[0] - a[0]
  const dy = b[1] - a[1]
  const length = Math.sqrt(dx * dx + dy * dy)
  if (length === 0) return Math.sqrt((p[0] - a[0]) ** 2 + (p[1] - a[1]) ** 2)
  return Math.abs(dx * (a[1] - p[1]) - (a[0] - p[0]) * dy) / length
}

/** Ramer–Douglas–Peucker, then at most `max` points evenly sampled. */
export function simplifyPoints(
  points: readonly Point[],
  tolerance: number = fixture.limits.simplifyTolerance,
  max: number = fixture.limits.maxPoints
): Point[] {
  if (points.length < 3) return points.map((p) => [p[0], p[1]])
  const keep = new Array<boolean>(points.length).fill(false)
  keep[0] = true
  keep[points.length - 1] = true
  const stack: Array<[number, number]> = [[0, points.length - 1]]
  while (stack.length > 0) {
    const [start, end] = stack.pop()!
    let farthest = -1
    let distance = 0
    for (let i = start + 1; i < end; i++) {
      const d = segmentDistance(points[i]!, points[start]!, points[end]!)
      if (d > distance) {
        distance = d
        farthest = i
      }
    }
    if (farthest >= 0 && distance > tolerance) {
      keep[farthest] = true
      stack.push([start, farthest], [farthest, end])
    }
  }
  const kept = points.filter((_, i) => keep[i]).map((p): Point => [p[0], p[1]])
  if (kept.length <= max) return kept
  const n = kept.length
  return Array.from({ length: max }, (_, i) => kept[Math.floor((i * (n - 1)) / (max - 1))]!)
}

function markPoints(mark: AnnotationMark): Point[] {
  if (mark.kind === `pen`) return mark.points
  if (mark.kind === `note`) return [mark.at]
  return [mark.from, mark.to]
}

/** [x0, y0, x1, y1] of a mark's points. */
export function markBounds(mark: AnnotationMark): [number, number, number, number] {
  const points = markPoints(mark)
  const xs = points.map((p) => p[0])
  const ys = points.map((p) => p[1])
  return [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)]
}

export function isDegenerate(mark: AnnotationMark): boolean {
  if (mark.kind === `note`) return false
  if (mark.kind === `pen` && mark.points.length < 2) return true
  const [x0, y0, x1, y1] = markBounds(mark)
  return Math.max(x1 - x0, y1 - y0) < fixture.limits.minExtent
}

/** Stroke, arrow head, pin and label sizes in pixels of the FLATTENED size. */
export function geometry(width: number, height: number): AnnotationGeometry {
  const g = fixture.geometry
  const short = Math.min(width, height)
  const stroke = Math.max(g.minStroke, roundHalfUp(short * g.strokeFraction))
  const pin = Math.max(g.minPin, roundHalfUp(short * g.pinFraction))
  return {
    stroke,
    head: roundHalfUp(Math.max(stroke * g.headStrokes, short * g.headFraction)),
    pin,
    font: roundHalfUp(pin * g.fontScale),
    labelPad: roundHalfUp(pin * g.labelPadFraction),
    labelGap: roundHalfUp(pin * g.labelGapFraction),
    labelRadius: roundHalfUp(pin * g.labelRadiusFraction),
  }
}

/** The PNG's size: the source scaled so its long side ≤ `maxLongSide`. */
export function flattenSize(width: number, height: number): [number, number] {
  const scale = Math.min(1, fixture.limits.maxLongSide / Math.max(width, height))
  return [roundHalfUp(width * scale), roundHalfUp(height * scale)]
}

/** The arrow head's two line ends (pixels), the `+headAngle` one first. */
export function arrowHead(from: Point, to: Point, head: number): [Point, Point] {
  const theta = Math.atan2(to[1] - from[1], to[0] - from[0])
  const a = (fixture.geometry.headAngle * Math.PI) / 180
  const end = (angle: number): Point => [to[0] - head * Math.cos(angle), to[1] - head * Math.sin(angle)]
  return [end(theta + a), end(theta - a)]
}

export interface Rect {
  x: number
  y: number
  width: number
  height: number
}

/** Where a note's burned-in label goes (pixels): right of its pin, else
 *  left, else right clamped inside; vertically centred, clamped inside. */
export function labelRect(
  pin: Point,
  text: [number, number],
  picture: [number, number],
  g: Pick<AnnotationGeometry, `pin` | `labelPad` | `labelGap`>
): Rect {
  const width = text[0] + 2 * g.labelPad
  const height = Math.max(text[1] + 2 * g.labelPad, g.pin)
  const right = pin[0] + g.pin / 2 + g.labelGap
  const left = pin[0] - g.pin / 2 - g.labelGap - width
  const x =
    right + width <= picture[0] ? right : left >= 0 ? left : Math.min(Math.max(right, 0), Math.max(0, picture[0] - width))
  const y = Math.min(Math.max(pin[1] - height / 2, 0), Math.max(0, picture[1] - height))
  return { x, y, width, height }
}

export function nextNote(marks: readonly AnnotationMark[]): number {
  return marks.reduce((max, mark) => (mark.kind === `note` ? Math.max(max, mark.n) : max), 0) + 1
}

/** Note `n` removed; the later notes renumber down by one. */
export function removeNote(marks: readonly AnnotationMark[], n: number): AnnotationMark[] {
  return marks
    .filter((mark) => !(mark.kind === `note` && mark.n === n))
    .map((mark) => (mark.kind === `note` && mark.n > n ? { ...mark, n: mark.n - 1 } : mark))
}

/** The note whose pin a press at `point` hits (radius in picture pixels). */
export function noteAt(
  marks: readonly AnnotationMark[],
  point: Point,
  picture: [number, number],
  radius: number
): number | null {
  let best: { n: number; d: number } | null = null
  for (const mark of marks) {
    if (mark.kind !== `note`) continue
    const d = Math.hypot((mark.at[0] - point[0]) * picture[0], (mark.at[1] - point[1]) * picture[1])
    if (d > radius) continue
    if (!best || d < best.d || (d === best.d && mark.n > best.n)) best = { n: mark.n, d }
  }
  return best?.n ?? null
}

/** The marks as sent: degenerate marks and blank notes dropped, note texts
 *  trimmed, notes renumbered 1… in order. */
export function finalMarks(marks: readonly AnnotationMark[]): AnnotationMark[] {
  let n = 0
  const out: AnnotationMark[] = []
  for (const mark of marks) {
    if (isDegenerate(mark)) continue
    if (mark.kind === `note`) {
      const text = mark.text.trim()
      if (!text) continue
      n += 1
      out.push({ ...mark, n, text })
    } else {
      out.push(mark)
    }
  }
  return out
}

/** One mark as the agent reads it. */
export function markText(mark: AnnotationMark): string {
  const t = fixture.answerText
  if (mark.kind === `note`) {
    return t.note
      .replace(`{n}`, String(mark.n))
      .replace(`{x}`, String(pct(mark.at[0])))
      .replace(`{y}`, String(pct(mark.at[1])))
      .replace(`{text}`, () => mark.text.trim().replace(/\s+/g, ` `))
  }
  if (mark.kind === `arrow`) {
    return t.arrow
      .replace(`{color}`, mark.color)
      .replace(`{x0}`, String(pct(mark.from[0])))
      .replace(`{y0}`, String(pct(mark.from[1])))
      .replace(`{x1}`, String(pct(mark.to[0])))
      .replace(`{y1}`, String(pct(mark.to[1])))
  }
  const [x0, y0, x1, y1] = markBounds(mark)
  return t[mark.kind]
    .replace(`{color}`, mark.color)
    .replace(`{x0}`, String(pct(x0)))
    .replace(`{x1}`, String(pct(x1)))
    .replace(`{y0}`, String(pct(y0)))
    .replace(`{y1}`, String(pct(y1)))
}

export interface AnnotationAttachmentRef {
  id: string
  image: boolean
}

/** The answer text's `Annotations:` paragraph ("" = none). `Image #n` = the
 *  PNG's 1-based place among the answer's images. */
export function annotationsParagraph(
  annotations: readonly Annotation[] | null | undefined,
  attachments: readonly AnnotationAttachmentRef[] | null | undefined
): string {
  const t = fixture.answerText
  const images = (attachments ?? []).filter((a) => a.image).map((a) => a.id)
  const blocks: string[] = []
  for (const annotation of annotations ?? []) {
    const index = images.indexOf(annotation.attachmentId)
    if (index < 0 || annotation.marks.length === 0) continue
    const count = annotation.marks.length === 1 ? t.markOne : t.markMany.replace(`{n}`, String(annotation.marks.length))
    const head = (annotation.source.label ? t.pictureLabeled : t.pictureUnlabeled)
      .replace(`{n}`, String(index + 1))
      .replace(`{label}`, () => annotation.source.label ?? ``)
      .replace(`{source}`, annotation.source.attachmentId)
      .replace(`{count}`, count)
    blocks.push([head, ...annotation.marks.map((mark) => t.markLine.replace(`{mark}`, () => markText(mark)))].join(`\n`))
  }
  return blocks.length > 0 ? [t.header, ...blocks].join(`\n`) : ``
}

export type AnnotationIssue =
  | `tooMany`
  | `unknownAttachment`
  | `duplicate`
  | `empty`
  | `tooManyMarks`
  | `badColor`
  | `outOfRange`
  | `tooManyPoints`
  | `noteTooLong`
  | `badSize`

const inRange = (p: Point) => p.every((v) => Number.isFinite(v) && v >= 0 && v <= 1)

/** Why the server refuses an answer's annotations (null = fine). */
export function annotationIssue(annotations: readonly Annotation[], attachmentIds: readonly string[]): AnnotationIssue | null {
  const l = fixture.limits
  if (annotations.length > l.maxAnnotations) return `tooMany`
  const seen = new Set<string>()
  for (const annotation of annotations) {
    if (!attachmentIds.includes(annotation.attachmentId)) return `unknownAttachment`
    if (seen.has(annotation.attachmentId)) return `duplicate`
    seen.add(annotation.attachmentId)
    if (!(annotation.width > 0 && annotation.height > 0)) return `badSize`
    if (annotation.marks.length === 0) return `empty`
    if (annotation.marks.length > l.maxMarks) return `tooManyMarks`
    for (const mark of annotation.marks) {
      if (!fixture.swatches.some((s) => s.name === mark.color)) return `badColor`
      if (mark.kind === `pen` && (mark.points.length === 0 || mark.points.length > l.maxPoints)) return `tooManyPoints`
      if (!markPoints(mark).every(inRange)) return `outOfRange`
      if (mark.kind === `note` && mark.text.length > l.maxNoteChars) return `noteTooLong`
    }
  }
  return null
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === `object` && v !== null && !Array.isArray(v)
const num = (v: unknown): v is number => typeof v === `number` && Number.isFinite(v)
const point = (v: unknown): Point | null => (Array.isArray(v) && v.length === 2 && num(v[0]) && num(v[1]) ? [v[0], v[1]] : null)

function readMark(raw: unknown): AnnotationMark | null {
  if (!isObject(raw) || typeof raw.color !== `string`) return null
  const color = raw.color
  switch (raw.kind) {
    case `pen`: {
      const points = Array.isArray(raw.points) ? raw.points.map(point).filter((p): p is Point => p !== null) : []
      return points.length > 0 ? { kind: `pen`, color, points } : null
    }
    case `arrow`:
    case `box`: {
      const from = point(raw.from)
      const to = point(raw.to)
      return from && to ? { kind: raw.kind, color, from, to } : null
    }
    case `note`: {
      const at = point(raw.at)
      return at && num(raw.n) && typeof raw.text === `string` ? { kind: `note`, color, n: raw.n, at, text: raw.text } : null
    }
    default:
      return null
  }
}

/** A stored card's `answerAnnotations`, read tolerantly. */
export function readAnnotations(value: unknown): Annotation[] {
  if (!Array.isArray(value)) return []
  const out: Annotation[] = []
  for (const raw of value) {
    if (!isObject(raw) || typeof raw.attachmentId !== `string` || !isObject(raw.source)) continue
    const source = raw.source
    if (typeof source.attachmentId !== `string` || !num(raw.width) || !num(raw.height)) continue
    out.push({
      attachmentId: raw.attachmentId,
      source: { attachmentId: source.attachmentId, label: typeof source.label === `string` ? source.label : null },
      width: raw.width,
      height: raw.height,
      marks: Array.isArray(raw.marks) ? raw.marks.map(readMark).filter((m): m is AnnotationMark => m !== null) : [],
    })
  }
  return out
}
export const ANNOTATION_SPECIMEN = fixture.specimen
