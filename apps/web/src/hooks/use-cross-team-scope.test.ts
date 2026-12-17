import { describe, expect, it } from "vitest"
import type { Team } from "@/db/schema"
import { compareTeams } from "@/hooks/use-cross-team-scope"

const team = (id: string, name: string) => ({ id, name, slug: id }) as Team

describe(`compareTeams`, () => {
  it(`orders by name, then id`, () => {
    expect(compareTeams(team(`a`, `Acme`), team(`b`, `Beta`))).toBeLessThan(0)
    expect(compareTeams(team(`b`, `Same`), team(`a`, `Same`))).toBeGreaterThan(0)
  })
})
