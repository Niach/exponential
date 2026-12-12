import { describe, expect, it } from "vitest"
import icons from "../../icons/icons.json" with { type: "json" }
import fixture from "../fixtures/annotation.json" with { type: "json" }
import {
  annotationIssue,
  annotationsParagraph,
  arrowHead,
  finalMarks,
  flattenSize,
  geometry,
  isDegenerate,
  labelRect,
  markText,
  nextNote,
  noteAt,
  quantize,
  readAnnotations,
  removeNote,
  simplifyPoints,
  type Annotation,
  type AnnotationMark,
  type Point,
} from "./annotation"

describe(`annotation.json`, () => {
  it(`names only known icon concepts`, () => {
    for (const concept of Object.values(fixture.icons)) expect(icons.semantic).toHaveProperty(concept)
  })
  for (const c of fixture.quantizeCases) it(`quantize ${c.value}`, () => expect(quantize(c.value)).toBe(c.expected))
  for (const c of fixture.simplifyCases) {
    it(`simplifyPoints: ${c.name}`, () => expect(simplifyPoints(c.points as Point[], c.tolerance, c.max)).toEqual(c.expected))
  }
  for (const c of fixture.degenerateCases) {
    it(`isDegenerate ${JSON.stringify(c.mark)}`, () => expect(isDegenerate(c.mark as AnnotationMark)).toBe(c.expected))
  }
  for (const c of fixture.geometryCases) {
    it(`geometry ${c.width}x${c.height}`, () => expect(geometry(c.width, c.height)).toEqual(c.expected))
  }
  for (const c of fixture.flattenSizeCases) {
    it(`flattenSize ${c.width}x${c.height}`, () => expect(flattenSize(c.width, c.height)).toEqual(c.expected))
  }
  for (const c of fixture.arrowHeadCases) {
    it(`arrowHead: ${c.name}`, () => {
      const got = arrowHead(c.from as Point, c.to as Point, c.head)
      got.forEach((p, i) => p.forEach((v, j) => expect(v).toBeCloseTo(c.expected[i]![j]!, 2)))
    })
  }
  for (const c of fixture.labelRectCases) {
    it(`labelRect: ${c.name}`, () =>
      expect(labelRect(c.pin as Point, c.text as [number, number], c.picture as [number, number], c.geometry)).toEqual(c.expected))
  }
  for (const c of fixture.noteCases) {
    it(`notes: ${c.name}`, () => {
      const marks = c.marks as AnnotationMark[]
      if (c.op === `next`) expect(nextNote(marks)).toBe(c.expected)
      else if (c.op === `remove`) expect(removeNote(marks, c.n!)).toEqual(c.expected)
      else if (c.op === `at`) expect(noteAt(marks, c.point as Point, c.picture as [number, number], c.radius!)).toBe(c.expected)
      else expect(finalMarks(marks)).toEqual(c.expected)
    })
  }
  for (const c of fixture.markTextCases) {
    it(`markText ${c.mark.kind}`, () => expect(markText(c.mark as AnnotationMark)).toBe(c.expected))
  }
  for (const c of fixture.paragraphCases) {
    it(`annotationsParagraph: ${c.name}`, () =>
      expect(annotationsParagraph(c.annotations as Annotation[], c.attachments)).toBe(c.expected))
  }
  for (const c of fixture.issueCases) {
    it(`annotationIssue: ${c.name}`, () => {
      const annotations = JSON.parse(JSON.stringify(c.annotations).replace(`"@501"`, JSON.stringify(`x`.repeat(501))))
      expect(annotationIssue(annotations, c.attachmentIds)).toBe(c.expected)
    })
  }
  for (const c of fixture.readCases) {
    it(`readAnnotations: ${c.name}`, () => expect(readAnnotations(c.value)).toEqual(c.expected))
  }
})
