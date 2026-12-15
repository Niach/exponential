import { describe, expect, it } from "bun:test"
import { validatePipeline } from "../../packages/ecode/src/pipeline"
import ci from "../../.exponential/ci.json" with { type: "json" }

// #EXP-2787: this repo's own pipeline file parses as eCode CI reads it. A
// step name over PIPELINE_NAME_MAX (64) made the hosted pipeline of #233 fail
// with no job at all (`/jobs/desktop-domain/steps/1/name: invalid_value`).
describe(`.exponential/ci.json`, () => {
  it(`is a valid eCode pipeline`, () => {
    expect(validatePipeline(ci as never)).toEqual([])
  })
})
