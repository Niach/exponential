// #EXP-2172: what packages/domain-contract/fixtures/ci-page-view.json pins,
// computed by the web reference from each case's inputs. Its test replays
// the fixture; `scripts/bless-ci-page-view.ts` rewrites the trees after a
// deliberate change.
import pageFixture from "@exp/domain-contract/fixtures-runtime/ci-page.json"
import type { CiPageInput, CiRunsFilter } from "@exp/domain-contract/ci-page"
import { ciRunsTree } from "@/lib/ci-page-view"

type Json = Record<string, unknown>

/** A case's world: ci-page.json's `scenario`, or `empty` (no rows at all). */
export function ciPageWorld(world: string): CiPageInput {
  const scenario = pageFixture.scenario as unknown as CiPageInput
  if (world === `empty`) return { ...scenario, runs: [], jobs: [], pullRequests: [], trains: [], trainEvents: [] }
  return scenario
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
