// #EXP-2742: THE tokenizer replay (fixtures/inline-refs.json); desktop
// `domain::inline_refs`, iOS `InlineRefsTests` and Android `InlineRefsTest`
// run the same cases.
import { describe, expect, it } from "vitest"
import fixture from "@exp/domain-contract/fixtures/inline-refs.json"
import { inlineAppUrls, inlineRefs, inlineRefSegments, inlineRefTokens, type CiStatus, type InlineRefWorld } from "./inline-refs"

type World = typeof fixture.world

function worldOf(w: World): InlineRefWorld {
  return {
    issue: (identifier) => {
      const title = (w.issues as Record<string, string>)[identifier]
      return title === undefined ? null : { identifier, title }
    },
    member: (email) => {
      const name = (w.members as Record<string, string>)[email]
      return name === undefined ? null : { name }
    },
    session: (id) => {
      const title = (w.sessions as Record<string, string>)[id]
      return title === undefined ? null : { title }
    },
    board: (slug) => {
      const name = (w.boards as Record<string, string>)[slug]
      return name === undefined ? null : { name }
    },
    agent: (id) => {
      const name = (w.agents as Record<string, string>)[id]
      return name === undefined ? null : { name }
    },
    repos: () => w.repos,
    boardPrefixes: () => w.boardPrefixes,
    pull: (repo, number) => w.pulls.find((pr) => pr.repo === repo.slug && pr.number === number),
    ciRun: (id) => {
      const run = (w.ciRuns as Record<string, { name: string; number: number; status: string }>)[id]
      return run ? { ...run, status: run.status as CiStatus } : null
    },
    ciJob: (id) => {
      const job = (w.ciJobs as Record<string, { runId: string; name: string; status: string }>)[id]
      return job ? { ...job, status: job.status as CiStatus } : null
    },
  }
}

const world = worldOf(fixture.world)
const teamOf = (c: { team?: string | null }) => (c.team === undefined ? fixture.team : c.team)

describe(`inline-refs.json`, () => {
  for (const c of fixture.cases as { name: string; text: string; team?: string | null; bare?: boolean; tokens: unknown[] }[]) {
    it(c.name, () => {
      const options = { origin: fixture.origin, team: teamOf(c), bare: c.bare ?? false }
      expect(inlineRefTokens(c.text, options)).toEqual(c.tokens)
      expect(inlineRefs(c.text, options).map((segment) => segment.text).join(``)).toBe(c.text)
    })
  }
  for (const c of fixture.chipCases as { name: string; text: string; team?: string | null; bare?: boolean; segments: unknown[] }[]) {
    it(`chip: ${c.name}`, () => {
      expect(inlineRefSegments(c.text, { origin: fixture.origin, team: teamOf(c), bare: c.bare ?? false }, world)).toEqual(c.segments)
    })
  }
  for (const c of fixture.proseCases as { name: string; text: string; team?: string | null; out: string }[]) {
    it(`prose: ${c.name}`, () => {
      expect(inlineAppUrls(c.text, fixture.origin, teamOf(c), world)).toBe(c.out)
    })
  }
})
