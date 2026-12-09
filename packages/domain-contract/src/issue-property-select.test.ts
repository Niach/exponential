import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/issue-property-select.json" with { type: "json" }
import { estimateSelectChange, estimateSelectProps, prioritySelectProps, statusSelectProps } from "./issue-property-select"

describe(`#EXP-2628 issue-property-select`, () => {
  test(`statusCases`, () => {
    for (const c of fixture.statusCases) expect(statusSelectProps(c.input as never), c.name).toEqual(c.expected as never)
  })
  test(`priorityCases`, () => {
    for (const c of fixture.priorityCases) expect(prioritySelectProps(c.input as never), c.name).toEqual(c.expected as never)
  })
  test(`estimateCases`, () => {
    for (const c of fixture.estimateCases) expect(estimateSelectProps(c.input as never), c.name).toEqual(c.expected as never)
  })
  test(`estimateChangeCases`, () => {
    for (const c of fixture.estimateChangeCases) expect(estimateSelectChange(c.value), c.value).toBe(c.expected)
  })
})
