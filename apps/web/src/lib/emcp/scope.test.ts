import { describe, expect, it } from "vitest"
import {
  buildMcpAccess,
  clampMcpAccessToTeam,
  FULL_ACCESS,
  NO_ACCESS,
  assertFullAccess,
  assertBoardGranted,
  assertTeamFullyGranted,
  assertTeamVisible,
  filterVisibleTeamIds,
  isBoardGranted,
  isTeamFullyGranted,
  isTeamVisible,
  reporterFallbackAllowed,
  reporterReplyAllowed,
  assertTransfersAllowed,
  clampMcpAccessToTeams,
  markOwnChatAccess,
} from "@/lib/emcp/scope"

// #FEED-347 (Danny, option a): transfers between the member's own machines
// are open to a plain chat on the member's own full key; #FEED-385: one their
// own Assistant started is such a chat too (tree kind `chat`). Team-agent
// trees, the Assistant's conversation, scoped API keys and OAuth stay refused.
describe(`transfers access (#FEED-347)`, () => {
  const chatClamp = (base = FULL_ACCESS) => clampMcpAccessToTeams(base, [`ws-a`], new Map(), `session`)

  it(`allows a chat session on the member's own full key`, () => {
    const access = markOwnChatAccess(chatClamp(), FULL_ACCESS, `chat`, true)
    expect(access.ownChat).toBe(true)
    expect(access.full).toBe(false)
    expect(() => assertTransfersAllowed(access)).not.toThrow()
    // Still confined to its tree everywhere else.
    expect(() => assertFullAccess(access)).toThrow(/not granted access/)
    expect(isTeamVisible(access, `ws-b`)).toBe(false)
  })

  it(`still allows full access outside any session`, () => {
    expect(() => assertTransfersAllowed(FULL_ACCESS)).not.toThrow()
  })

  it(`refuses a team agent's tree and the Assistant's conversation`, () => {
    const agentTree = clampMcpAccessToTeams(FULL_ACCESS, [`ws-a`], new Map(), `agent`)
    expect(markOwnChatAccess(agentTree, FULL_ACCESS, `agent`, true).ownChat).toBeUndefined()
    // A root a team agent started is the agent's tree, whatever its clamp says.
    const startedByAgent = markOwnChatAccess(chatClamp(), FULL_ACCESS, `agent`, true)
    expect(startedByAgent.ownChat).toBeUndefined()
    expect(() => assertTransfersAllowed(startedByAgent)).toThrow(/not granted access/)
    const assistant = markOwnChatAccess(chatClamp(), FULL_ACCESS, `assistant`, true)
    expect(() => assertTransfersAllowed(assistant)).toThrow(/not granted access/)
    // No tree resolved: nothing to mark.
    expect(markOwnChatAccess(chatClamp(), FULL_ACCESS, null, true).ownChat).toBeUndefined()
  })

  it(`refuses a chat on a team's agent key (#FEED-385: the key, not the header, decides)`, () => {
    // An Assistant-started chat still live on the device's agent key of its
    // team: that key is shared with the team agents' trees, so it never
    // carries a chat's rights, whichever session its header names.
    const teamKey = buildMcpAccess({ allTeams: false, teamIds: [`ws-a`], boardIds: [] }, new Map(), `agent`)
    const onTeamKey = markOwnChatAccess(chatClamp(teamKey), teamKey, `chat`, false)
    expect(() => assertTransfersAllowed(onTeamKey)).toThrow(/This session was not granted access/)
  })

  it(`refuses a scoped API key`, () => {
    const key = buildMcpAccess({ allTeams: false, teamIds: [`ws-a`], boardIds: [] }, new Map(), `apiKey`)
    expect(() => assertTransfersAllowed(key)).toThrow(/API key.*not granted access/)
    const inChat = markOwnChatAccess(chatClamp(key), key, `chat`, false)
    expect(() => assertTransfersAllowed(inChat)).toThrow(/not granted access/)
  })

  it(`refuses OAuth, even an all-teams grant speaking for a chat`, () => {
    const oauth = buildMcpAccess({ allTeams: false, teamIds: [`ws-a`], boardIds: [] }, new Map())
    expect(() => assertTransfersAllowed(oauth)).toThrow(/MCP connection was not granted access/)
    const allTeamsInChat = markOwnChatAccess(chatClamp(), FULL_ACCESS, `chat`, false)
    expect(() => assertTransfersAllowed(allTeamsInChat)).toThrow(/not granted access/)
  })
})

// FEED-76: the same confinement behind a scoped API key picks its own
// denial wording; both keep "not granted access".
describe(`origin (FEED-76)`, () => {
  const grant = { allTeams: false, teamIds: [`ws-a`], boardIds: [] }

  it(`stamps the origin, keeping FULL_ACCESS identity for allTeams`, () => {
    expect(buildMcpAccess(grant, new Map(), `apiKey`).origin).toBe(`apiKey`)
    expect(buildMcpAccess(grant, new Map()).origin).toBe(`oauth`)
    expect(
      buildMcpAccess({ allTeams: true, teamIds: [], boardIds: [] }, new Map(), `apiKey`)
    ).toBe(FULL_ACCESS)
  })

  it(`an api-key denial points at a new key, an OAuth one at re-consenting`, () => {
    const key = buildMcpAccess(grant, new Map(), `apiKey`)
    expect(() => assertTeamVisible(key, `ws-x`)).toThrow(
      /This API key was not granted access to this team.*Settings → Security/
    )
    expect(() => assertFullAccess(key)).toThrow(/API key.*not granted access/)
    const oauth = buildMcpAccess(grant, new Map())
    expect(() => assertTeamVisible(oauth, `ws-x`)).toThrow(
      /This MCP connection was not granted access.*consent screen/
    )
  })
})

const WS_A = `ws-a`
const WS_B = `ws-b`
const PROJ_A1 = `proj-a1`
const PROJ_B1 = `proj-b1`
const PROJ_B2 = `proj-b2`

// Grant: all of team A, plus a single board inside team B.
const access = buildMcpAccess(
  { allTeams: false, teamIds: [WS_A], boardIds: [PROJ_B1] },
  new Map([[PROJ_B1, WS_B]])
)

describe(`buildMcpAccess`, () => {
  it(`allTeams collapses to FULL_ACCESS`, () => {
    expect(
      buildMcpAccess(
        { allTeams: true, teamIds: [], boardIds: [] },
        new Map()
      )
    ).toBe(FULL_ACCESS)
  })

  it(`derives visibility from team and board grants`, () => {
    expect(access.full).toBe(false)
    expect([...access.fullTeamIds]).toEqual([WS_A])
    expect([...access.grantedBoardIds]).toEqual([PROJ_B1])
    expect([...access.visibleTeamIds].sort()).toEqual([WS_A, WS_B])
  })

  it(`ignores granted boards whose team can't be resolved`, () => {
    const orphan = buildMcpAccess(
      { allTeams: false, teamIds: [], boardIds: [`gone`] },
      new Map()
    )
    expect(orphan.visibleTeamIds.size).toBe(0)
  })
})

describe(`predicates`, () => {
  it(`team visibility: full grant or granted-board host`, () => {
    expect(isTeamVisible(access, WS_A)).toBe(true)
    expect(isTeamVisible(access, WS_B)).toBe(true)
    expect(isTeamVisible(access, `ws-other`)).toBe(false)
  })

  it(`team-level mutations need the whole-team grant`, () => {
    expect(isTeamFullyGranted(access, WS_A)).toBe(true)
    expect(isTeamFullyGranted(access, WS_B)).toBe(false)
  })

  it(`board grants: direct, via team, and denied siblings`, () => {
    expect(isBoardGranted(access, PROJ_A1, WS_A)).toBe(true) // via team
    expect(isBoardGranted(access, PROJ_B1, WS_B)).toBe(true) // direct
    expect(isBoardGranted(access, PROJ_B2, WS_B)).toBe(false) // sibling
  })

  it(`FULL_ACCESS passes everything, NO_ACCESS nothing`, () => {
    expect(isBoardGranted(FULL_ACCESS, `x`, `y`)).toBe(true)
    expect(isTeamFullyGranted(FULL_ACCESS, `y`)).toBe(true)
    expect(isBoardGranted(NO_ACCESS, PROJ_B1, WS_B)).toBe(false)
    expect(isTeamVisible(NO_ACCESS, WS_A)).toBe(false)
  })
})

describe(`assertions`, () => {
  it(`throw actionable errors outside the grant`, () => {
    expect(() => assertTeamVisible(access, `ws-other`)).toThrow(
      /not granted access/
    )
    expect(() => assertTeamFullyGranted(access, WS_B)).toThrow(
      /not granted access/
    )
    expect(() => assertBoardGranted(access, PROJ_B2, WS_B)).toThrow(
      /not granted access/
    )
    expect(() => assertFullAccess(access)).toThrow(/not granted access/)
  })

  it(`pass inside the grant`, () => {
    expect(() => assertTeamVisible(access, WS_B)).not.toThrow()
    expect(() => assertTeamFullyGranted(access, WS_A)).not.toThrow()
    expect(() => assertBoardGranted(access, PROJ_B1, WS_B)).not.toThrow()
    expect(() => assertFullAccess(FULL_ACCESS)).not.toThrow()
  })
})

describe(`filterVisibleTeamIds`, () => {
  it(`intersects with the visible set, passthrough on full`, () => {
    expect(filterVisibleTeamIds(access, [WS_A, WS_B, `ws-x`])).toEqual([
      WS_A,
      WS_B,
    ])
    expect(filterVisibleTeamIds(FULL_ACCESS, [`a`, `b`])).toEqual([
      `a`,
      `b`,
    ])
  })
})

// #EXP-1383: an agent-tree session is confined to its own team.
describe(`clampMcpAccessToTeam`, () => {
  it(`turns full access into the one team, worded for the agent`, () => {
    const clamped = clampMcpAccessToTeam(FULL_ACCESS, `ws-a`)
    expect(clamped.full).toBe(false)
    expect(isTeamFullyGranted(clamped, `ws-a`)).toBe(true)
    expect(isTeamVisible(clamped, `ws-b`)).toBe(false)
    expect(isBoardGranted(clamped, `b-1`, `ws-a`)).toBe(true)
    expect(isBoardGranted(clamped, `b-2`, `ws-b`)).toBe(false)
    expect(() => assertTeamVisible(clamped, `ws-b`)).toThrow(/agent session was not granted access/)
    expect(() => assertFullAccess(clamped)).toThrow(/not granted access/)
  })

  it(`keeps only what a confined grant held inside the team`, () => {
    const access = buildMcpAccess(
      { allTeams: false, teamIds: [`ws-b`], boardIds: [`b-a`, `b-c`] },
      new Map([
        [`b-a`, `ws-a`],
        [`b-c`, `ws-c`],
      ])
    )
    const clamped = clampMcpAccessToTeam(access, `ws-a`, new Map([[`b-a`, `ws-a`], [`b-c`, `ws-c`]]))
    expect([...clamped.fullTeamIds]).toEqual([])
    expect([...clamped.grantedBoardIds]).toEqual([`b-a`])
    expect([...clamped.visibleTeamIds]).toEqual([`ws-a`])
    expect(isTeamFullyGranted(clamped, `ws-b`)).toBe(false)
    expect(isBoardGranted(clamped, `b-c`, `ws-c`)).toBe(false)
    // A grant that never reached the team reaches nothing there.
    const none = clampMcpAccessToTeam(buildMcpAccess({ allTeams: false, teamIds: [`ws-b`], boardIds: [] }, new Map()), `ws-a`)
    expect(isTeamVisible(none, `ws-a`)).toBe(false)
  })
})

// NEW-85: the widget reporter fallback sits outside every team/board
// selection, so only the person's own full-access credential in an attended
// session (or no session header at all) may take it.
describe(`reporterFallbackAllowed (NEW-85)`, () => {
  const boardOnly = buildMcpAccess(
    { allTeams: false, teamIds: [], boardIds: [`b-1`] },
    new Map([[`b-1`, `ws-a`]])
  )
  const scopedKey = buildMcpAccess(
    { allTeams: false, teamIds: [`ws-a`], boardIds: [] },
    new Map(),
    `apiKey`
  )
  const agent = clampMcpAccessToTeam(FULL_ACCESS, `ws-a`)

  it(`allows full access with no session or an attended one`, () => {
    expect(reporterFallbackAllowed(FULL_ACCESS, null)).toBe(true)
    expect(reporterFallbackAllowed(FULL_ACCESS, { unattended: false })).toBe(true)
  })

  it(`refuses an unattended run even on full access`, () => {
    expect(reporterFallbackAllowed(FULL_ACCESS, { unattended: true })).toBe(false)
  })

  it(`refuses every confined credential`, () => {
    for (const access of [boardOnly, scopedKey, agent, NO_ACCESS]) {
      expect(reporterFallbackAllowed(access, null)).toBe(false)
      expect(reporterFallbackAllowed(access, { unattended: false })).toBe(false)
    }
  })
})

// #FEED-382: a reporter reply needs full access, or member rights over the
// issue's whole team (the Assistant, a team agent); a grant never.
describe(`reporterReplyAllowed (FEED-382)`, () => {
  const assistant = { ...clampMcpAccessToTeams(FULL_ACCESS, [`ws-a`, `ws-b`], new Map(), `session`), memberRights: true }
  it(`allows full access anywhere and member rights on a covered team`, () => {
    expect(reporterReplyAllowed(FULL_ACCESS, `ws-z`)).toBe(true)
    expect(reporterReplyAllowed(assistant, `ws-a`)).toBe(true)
    expect(reporterReplyAllowed(assistant, `ws-b`)).toBe(true)
  })
  it(`refuses member rights outside its teams and grants without them`, () => {
    expect(reporterReplyAllowed(assistant, `ws-c`)).toBe(false)
    const grant = buildMcpAccess({ allTeams: false, teamIds: [`ws-a`], boardIds: [] }, new Map())
    expect(reporterReplyAllowed(grant, `ws-a`)).toBe(false)
    const boardOnly = { ...buildMcpAccess({ allTeams: false, teamIds: [], boardIds: [`b-1`] }, new Map([[`b-1`, `ws-a`]])), memberRights: true }
    expect(reporterReplyAllowed(boardOnly, `ws-a`)).toBe(false)
  })
})
