import { describe, expect, it } from "bun:test"
import { rankSetupPeople } from "./team-setup-people"

const row = (userId: string, name: string, team: string) => ({ userId, name, email: `${userId}@x.io`, image: null, team })

describe(`rankSetupPeople`, () => {
  it(`groups per person, most shared teams first, then by name`, () => {
    const got = rankSetupPeople([row(`b`, `Bo`, `One`), row(`a`, `Al`, `One`), row(`b`, `Bo`, `Two`), row(`c`, `Cy`, `Two`)], new Set())
    expect(got.map((p) => [p.userId, p.teams])).toEqual([
      [`b`, [`One`, `Two`]],
      [`a`, [`One`]],
      [`c`, [`Two`]],
    ])
  })
  it(`drops members and invited addresses`, () => {
    const got = rankSetupPeople([row(`a`, `Al`, `One`), row(`b`, `Bo`, `One`)], new Set([`a`, `b@x.io`]))
    expect(got).toEqual([])
  })
  it(`caps at maxSuggestions`, () => {
    const rows = Array.from({ length: 20 }, (_, i) => row(`u${i}`, `N${String(i).padStart(2, `0`)}`, `T`))
    expect(rankSetupPeople(rows, new Set()).length).toBe(8)
  })
})
