// #EDE-358: fixtures/diff.json replays (eui-core, Swift and Kotlin replay the
// same file); the geometry equals catalog/style.json diff; the rows agree with
// the app's model (packages/domain-contract parsePatch, EXP-895).

import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/diff.json"
import styleJson from "../catalog/style.json" with { type: "json" }
import { parsePatch, unchangedBefore, unchangedBetween } from "../../domain-contract/src/diff"
import { DIFF_VIEW, diffCountLabels, diffModel, diffNote, diffPathParts } from "./diff"

const plain = (v: unknown) => JSON.parse(JSON.stringify(v))

describe(`fixtures/diff.json`, () => {
  test(`the geometry is style.json diff`, () => {
    const { $comment: _, ...geometry } = styleJson.diff
    expect(plain(DIFF_VIEW)).toEqual(geometry)
    expect(fixture.geometry).toEqual(geometry)
  })

  test(`every case: model, note, path, labels`, () => {
    expect(fixture.cases.length).toBeGreaterThan(8)
    for (const c of fixture.cases) {
      const model = diffModel(c.patch)
      expect(plain(model), c.name).toEqual(c.model)
      expect(diffNote(model, c.status ?? undefined), c.name).toBe(c.note as never)
      expect(diffPathParts(c.pathInput), c.name).toEqual(c.path)
      expect(diffCountLabels(model), c.name).toEqual(c.labels)
    }
  })
})

describe(`diffModel = the app's parsePatch`, () => {
  test(`every string case: the same lines, numbers, counts and gaps`, () => {
    for (const c of fixture.cases) {
      if (typeof c.patch !== `string`) continue
      const file = parsePatch(`x`, `modified`, c.patch)
      const model = diffModel(c.patch)
      expect(model.additions, c.name).toBe(file.additions)
      expect(model.deletions, c.name).toBe(file.deletions)
      expect(model.binary, c.name).toBe(file.binary)
      const expected: unknown[] = []
      file.hunks.forEach((hunk, h) => {
        const skipped = h === 0 ? unchangedBefore(hunk) : unchangedBetween(file.hunks[h - 1], hunk)
        if (skipped > 0) expected.push({ kind: `gap`, old: null, new: null, text: ``, count: skipped })
        expected.push({ kind: `hunk`, old: null, new: null, text: hunk.header, count: 0 })
        for (const line of hunk.lines) expected.push({ kind: line.kind, old: line.oldNo ?? null, new: line.newNo ?? null, text: line.text, count: 0 })
      })
      expect(plain(model.rows), c.name).toEqual(expected)
    }
  })
})
