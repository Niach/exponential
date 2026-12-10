// #EXP-2172: write fixtures/ci-page.json's cases from the TS reference
// (src/ci-page.ts). Run after a deliberate rule change and REVIEW the diff:
//   bun packages/domain-contract/scripts/bless-ci-page.ts
// #EXP-2214: the scenario (the demo team: runs of every kind, the merge
// queue's trains and history) is authored IN the fixture (`scenario`); this
// writes only the expectations.
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { ciRunContext, ciRunKind, type CiPageInput, type CiPageRun } from "../src/ci-page"

const path = join(import.meta.dir, `../fixtures/ci-page.json`)
const fixture = JSON.parse(readFileSync(path, `utf8`))

export const SCENARIO: CiPageInput = fixture.scenario

// #EXP-2214: what every scenario run is for, plus the edges.
const kindRepos = [{ id: `repo-x`, fullName: `acme/x`, defaultBranch: `master` }]
const kindRun = (r: Partial<CiPageRun>) => ({ trigger: `push`, mergeTrainId: null, ref: `master`, pullRequestId: null, repositoryId: `repo-x`, ...r })
fixture.kindCases = [
  ...SCENARIO.runs.map((r) => ({ name: `scenario ${r.id}`, run: { trigger: r.trigger, mergeTrainId: r.mergeTrainId, ref: r.ref, pullRequestId: r.pullRequestId, repositoryId: r.repositoryId }, repos: SCENARIO.repos })),
  { name: `a push to the default branch (master) is a release`, run: kindRun({}), repos: kindRepos },
  { name: `a push to main where master is the default is a branch run`, run: kindRun({ ref: `main` }), repos: kindRepos },
  { name: `an unknown repository's default is main`, run: kindRun({ ref: `main`, repositoryId: `repo-gone` }), repos: kindRepos },
  { name: `a push to an exp-train ref is the merge queue's (GitHub)`, run: kindRun({ ref: `exp-train/0b6c2a1e-5f1d-4d55-9d43-1b1b1b1b1b1b` }), repos: kindRepos },
  { name: `a manual run on a branch is a release run`, run: kindRun({ trigger: `manual`, ref: `exp/APP-9` }), repos: kindRepos },
  { name: `a push with a pull request is the PR's`, run: kindRun({ ref: `exp/APP-9`, pullRequestId: `pr-1` }), repos: kindRepos },
  { name: `a bare commit (no ref) push is a branch run`, run: kindRun({ ref: null }), repos: kindRepos },
].map((c) => ({ ...c, expected: ciRunKind(c.run as CiPageRun, c.repos) }))
fixture.runContextCases = [`r91`, `r90`, `r87`, `r483`, `g1207`, `r479`, `g1206`].map((id) => ({
  run: id,
  expected: ciRunContext(SCENARIO.runs.find((r) => r.id === id)!, SCENARIO),
}))
writeFileSync(path, `${JSON.stringify(fixture, null, 2)}\n`)
console.log(`wrote ${path}`)
