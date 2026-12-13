// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/repo-page.json" with { type: "json" }
import { pullLinkRepo, repoBranches, repoChecksRollup, repoPrTree, repoSyncModes, repoSyncNeedsToken, repoTab, type PullLinkRepo, type RepoPr, type RepoSyncMode } from "./repo-page"

describe(`repoPrTree`, () => {
  for (const entry of fixture.treeCases) {
    test(entry.name, () => expect(repoPrTree(entry.prs as RepoPr[])).toEqual(entry.expected as never))
  }
})

describe(`repoBranches`, () => {
  for (const entry of fixture.branchCases) {
    test(entry.name, () => expect(repoBranches(entry.branches, entry.defaultBranch, entry.prs as RepoPr[])).toEqual(entry.expected as never))
  }
})

describe(`repoChecksRollup`, () => {
  for (const entry of fixture.rollupCases) {
    test(entry.name, () => expect(repoChecksRollup(entry.prs as RepoPr[])).toBe(entry.expected))
  }
})

describe(`repoTab`, () => {
  for (const entry of fixture.tabCases) {
    test(`${entry.param} ${entry.hasCommits}`, () => expect(repoTab(entry.param, entry.hasCommits)).toBe(entry.expected as never))
  }
})

describe(`repoSyncModes + repoSyncNeedsToken (#EXP-2176)`, () => {
  for (const entry of fixture.syncCases) {
    test(entry.name, () =>
      expect({ modes: repoSyncModes({ mode: entry.mode as RepoSyncMode, empty: entry.empty }), token: repoSyncNeedsToken(entry.url) }).toEqual(entry.expected as never)
    )
  }
})

describe(`pullLinkRepo (#EXP-2738)`, () => {
  for (const entry of fixture.pullLinkCases) {
    test(entry.name, () =>
      expect(pullLinkRepo(entry.repos as PullLinkRepo[], entry.teamSlug, entry.linkName)?.slug ?? null).toBe(entry.expected)
    )
  }
})
