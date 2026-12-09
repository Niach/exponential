// #EXP-2172: what packages/domain-contract/fixtures/ci-page-view.json pins,
// computed by the web reference from each case's inputs. Its test replays
// the fixture; `scripts/bless-ci-page-view.ts` rewrites the trees after a
// deliberate change.
import pageFixture from "@exp/domain-contract/fixtures-runtime/ci-page.json"
import type { CiKindFilter, CiPageInput, CiRunFilter, CiRunsFilter, CiTab } from "@exp/domain-contract/ci-page"
import type { CiRepoTab } from "@/lib/ci-page-view"
import { ciPageTree, ciRepoRunsTree, ciRunsTree } from "@/lib/ci-page-view"

type Json = Record<string, unknown>

/** A case's world: ci-page.json's `scenario`, `empty` (no rows at all) or
 *  `quiet` (#EXP-2247). */
export function ciPageWorld(world: string): CiPageInput {
  const scenario = pageFixture.scenario as unknown as CiPageInput
  if (world === `empty`) return { ...scenario, runs: [], jobs: [], pullRequests: [], runners: [], trains: [], trainEvents: [] }
  // #EXP-2247: `quiet` = nothing live in the merge queue: the finished
  // trains, the PRs without a queue state, the landed events only.
  if (world === `quiet`) {
    return {
      ...scenario,
      trains: scenario.trains.filter((t) => t.finishedAt !== null),
      pullRequests: scenario.pullRequests.map((pr) => (pr.state === `open` ? { ...pr, mergeState: null, mergeWait: null, mergeHold: null } : pr)),
      trainEvents: scenario.trainEvents.filter((e) => e.kind === `landed`),
    }
  }
  return scenario
}

export function replayCiPage(c: Json): unknown {
  // #EXP-2580: a `flakeCases` case adds the flake registry to its world.
  const world = { ...ciPageWorld(c.world as string), ...(Array.isArray(c.flakes) ? { flakes: c.flakes as CiPageInput[`flakes`] } : {}) }
  // A `repositoryId` case is the repo page's Runs tab (#EXP-2169).
  if (typeof c.repositoryId === `string`) return ciRepoRunsTree(world, c.repositoryId, (c.tab as CiRepoTab | undefined) ?? `overview`, c.phone === true)
  return ciPageTree(world, {
    tab: c.tab as CiTab,
    filter: c.filter as CiRunFilter,
    kind: (c.kind as CiKindFilter | undefined) ?? `all`,
    phone: c.phone === true,
  })
}

/** #EXP-2665: a `runsCases` case (the runs list; `repositoryId` = the repo
 *  page's CI tab). */
export function replayCiRuns(c: Json): unknown {
  return ciRunsTree(ciPageWorld(c.world as string), {
    filter: c.filter as CiRunsFilter,
    phone: c.phone === true,
    repositoryId: typeof c.repositoryId === `string` ? c.repositoryId : null,
  })
}
