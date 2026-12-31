import { expect, test } from "bun:test"

import contract from "../contract.json" with { type: "json" }
import fixture from "../fixtures/model-jobs.json" with { type: "json" }
import {
  ACCOUNT_MODELS,
  clampModelJobs,
  modelAnswered,
  MODEL_JOBS,
  modelChain,
  modelJobsData,
  modelJobsFleet,
  modelJobsFromLegacy,
  modelJobsTree,
  modelJobsView,
  modelSaves,
  pickModel,
  shownModelJobs,
  type ModelJob,
  type ModelJobs,
  type ModelPick,
} from "./model-jobs"

const same = (actual: unknown, expected: unknown) => expect(actual).toEqual(expected as never)

for (const c of fixture.clampCases) test(`clamp: ${c.name}`, () => same(clampModelJobs(c.input), c.expect))
for (const c of fixture.viewCases) test(`view: ${c.name}`, () => same(modelJobsView(c.ctx), c.expect))
for (const c of fixture.fleetCases) test(`fleet: ${c.name}`, () => same(modelJobsFleet(c.devices), c.expect))
for (const c of fixture.treeCases) {
  const rows = modelJobsView(c.ctx)
  test(`tree: ${c.name}`, () => same({ tree: modelJobsTree(rows), data: modelJobsData(rows) }, c.expect))
}
for (const c of fixture.chainCases) {
  test(`chain: ${c.name}`, () => same(modelChain(c.jobs, c.job as ModelJob, c.availability), c.expect))
}
for (const c of fixture.legacyCases) test(`legacy: ${c.name}`, () => same(modelJobsFromLegacy(c.old, c.email), c.expect))

type SaveStep = { pick?: { job: ModelJob; pick: ModelPick }; saved?: number; failed?: number }
for (const c of fixture.saveCases) {
  const after = (c.steps as SaveStep[]).reduce(
    (saves, { pick, saved, failed }) =>
      pick ? pickModel(saves, pick.job, pick.pick) : modelAnswered(saves, (saved ?? failed)!, saved !== undefined),
    modelSaves(c.saved as ModelJobs)
  )
  test(`save: ${c.name}`, () => same(shownModelJobs(after), c.expect))
}

test(`the models are THE Claude vocabulary, in its order`, () => {
  expect(ACCOUNT_MODELS.map((entry) => entry.model)).toEqual(contract.codingModel.values)
})
test(`every preset passes the clamp`, () => {
  const presets = Object.fromEntries(MODEL_JOBS.map((spec) => [spec.job, spec.preset]))
  same(clampModelJobs(presets), presets)
})
