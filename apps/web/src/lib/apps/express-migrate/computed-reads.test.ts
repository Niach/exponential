import { expect, test } from "vitest"
import { computedReads } from "@/lib/apps/express-migrate"
test(`computedReads`, () => {
  const env = { body: { records: { Entry: { fields: { hours: { type: `Dec` }, minutes: { type: `Dec`, computed: `hours * 60` } } } }, actions: { a: { steps: [{ op: `require`, expr: `e.minutes > 0` }] } } } }
  expect(computedReads(env)).toEqual([`minutes`])
  expect(computedReads({ ...env, body: { ...env.body, actions: {} } })).toEqual([])
})
