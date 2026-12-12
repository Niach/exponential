import { describe, expect, it } from "vitest"
import { CI_JOB_SYNC_VALUE_MAX, capCiJobsShapeBody, capJsonArray, capStoredSteps } from "@/lib/ci/sync-cap"

const step = (i: number, name = `step ${i}`) => ({ name, status: `completed`, conclusion: `success`, startedAt: 1, completedAt: 2 })
const encode = (value: unknown) => {
  const bytes = new TextEncoder().encode(JSON.stringify(value))
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer
}
const decode = (body: ArrayBuffer) => JSON.parse(new TextDecoder().decode(body))

// #ERR-52: a 2 MB+ ci_jobs row crashed Android's run page.
describe(`ci-jobs shape cap`, () => {
  it(`keeps the leading steps of an oversized steps value, as JSON text`, () => {
    const huge = Array.from({ length: 9000 }, (_, i) => step(i, `${`x`.repeat(255)} ${i}`))
    const messages = [
      { headers: { operation: `insert` }, key: `"public"."ci_jobs"/"big"`, value: { id: `big`, steps: JSON.stringify(huge), needs: `[]`, matrix: `{}` } },
      { headers: { operation: `insert` }, key: `"public"."ci_jobs"/"small"`, value: { id: `small`, steps: JSON.stringify([step(1)]) } },
      { headers: { control: `up-to-date` } },
    ]
    const before = encode(messages)
    expect(before.byteLength).toBeGreaterThan(2_000_000)
    const out = decode(capCiJobsShapeBody(before))
    const steps = JSON.parse(out[0].value.steps)
    expect(new TextEncoder().encode(out[0].value.steps).byteLength).toBeLessThanOrEqual(CI_JOB_SYNC_VALUE_MAX)
    expect(steps.length).toBeGreaterThan(100)
    expect(steps).toEqual(huge.slice(0, steps.length))
    expect(out[0].value.needs).toBe(`[]`)
    expect(out[1]).toEqual(messages[1])
    expect(out[2]).toEqual(messages[2])
  })

  it(`caps needs/runs_on arrays and reads an oversized matrix as {}`, () => {
    const big = Array.from({ length: 5000 }, (_, i) => `label-${i}-${`y`.repeat(20)}`)
    const matrix = Object.fromEntries(big.map((v, i) => [`k${i}`, v]))
    const out = decode(capCiJobsShapeBody(encode([{ value: { id: `a`, runs_on: JSON.stringify(big), needs: JSON.stringify(big), matrix: JSON.stringify(matrix) } }])))
    expect(JSON.parse(out[0].value.runs_on)).toEqual(big.slice(0, JSON.parse(out[0].value.runs_on).length))
    expect(out[0].value.runs_on.length).toBeLessThanOrEqual(CI_JOB_SYNC_VALUE_MAX)
    expect(out[0].value.matrix).toBe(`{}`)
  })

  it(`passes small bodies, foreign bodies and fitting rows through untouched`, () => {
    const small = encode([{ value: { id: `a`, steps: JSON.stringify([step(1)]) } }])
    expect(capCiJobsShapeBody(small)).toBe(small)
    const fitting = encode(Array.from({ length: 200 }, (_, i) => ({ value: { id: `${i}`, steps: JSON.stringify(Array.from({ length: 20 }, (_, j) => step(j))) } })))
    expect(fitting.byteLength).toBeGreaterThan(CI_JOB_SYNC_VALUE_MAX)
    expect(capCiJobsShapeBody(fitting)).toBe(fitting)
    const notJson = new TextEncoder().encode(`x`.repeat(CI_JOB_SYNC_VALUE_MAX + 1)).buffer as ArrayBuffer
    expect(capCiJobsShapeBody(notJson)).toBe(notJson)
  })

  it(`an unparsable oversized array reads as none`, () => {
    const out = decode(capCiJobsShapeBody(encode([{ value: { id: `a`, steps: `[` + `x`.repeat(CI_JOB_SYNC_VALUE_MAX) } }])))
    expect(out[0].value.steps).toBe(`[]`)
  })

  it(`capJsonArray keeps everything that fits`, () => {
    expect(capJsonArray([1, 2, 3], 7)).toEqual([1, 2, 3])
    expect(capJsonArray([1, 2, 3], 6)).toEqual([1, 2])
  })

  it(`the planner's stored steps follow the runner's caps`, () => {
    const steps = Array.from({ length: 300 }, (_, i) => ({ name: `n`.repeat(400), status: `queued` as const, conclusion: null, startedAt: null, completedAt: i }))
    const capped = capStoredSteps(steps)
    expect(capped).toHaveLength(256)
    expect(capped[0]!.name).toHaveLength(255)
  })
})
