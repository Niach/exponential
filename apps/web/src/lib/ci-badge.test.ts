// #EXP-2423: the badge's narrow read (hooks/use-ci-badge.ts) counts what
// the full model counts, over every Needs you and badge case of ci-page.json.
import { describe, expect, it } from "vitest"
import fixture from "@exp/domain-contract/fixtures/ci-page.json"
import { ciBadge, ciNeedsYou, type CiPageInput } from "@exp/domain-contract/ci-page"
import { ciBadgeDecidingRuns, RELEASE_TRIGGERS } from "./ci-badge"

type BadgeInput = Pick<CiPageInput, `runs` | `jobs` | `pullRequests` | `sessions` | `viewerId` | `repos` | `trainEvents`>

/** What the hook's live queries hand `ciBadge`. */
function narrow(input: BadgeInput): BadgeInput {
  const mine = new Set(input.sessions.filter((s) => s.userId === input.viewerId).map((s) => s.id))
  const pullRequests = input.pullRequests.filter(
    (pr) => (pr.state === `open` || pr.state === `draft`) && pr.rootSessionId !== null && mine.has(pr.rootSessionId)
  )
  const prIds = new Set(pullRequests.map((pr) => pr.id))
  const candidates = input.runs.filter(
    (run) => (RELEASE_TRIGGERS as readonly string[]).includes(run.trigger) || (run.pullRequestId !== null && prIds.has(run.pullRequestId))
  )
  const runs = ciBadgeDecidingRuns(candidates, prIds, input.repos)
  const runIds = new Set(runs.map((run) => run.id))
  return {
    viewerId: input.viewerId,
    repos: input.repos,
    pullRequests,
    sessions: [...mine].map((id) => ({ id, userId: input.viewerId })),
    trainEvents: input.trainEvents.filter((e) => prIds.has(e.pullRequestId) && [`conflict`, `held`, `failing`].includes(e.kind)),
    runs,
    jobs: input.jobs.filter((job) => runIds.has(job.runId)),
  }
}

const cases = [...fixture.badgeCases, ...fixture.needsCases] as unknown as Array<{ name: string; input: BadgeInput }>

describe(`the CI badge's narrow read`, () => {
  it.each(cases)(`$name`, (c) => {
    expect(ciBadge(narrow(c.input)).count).toBe(ciNeedsYou(c.input).length)
  })
})
