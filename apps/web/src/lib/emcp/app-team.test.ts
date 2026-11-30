import { describe, expect, it, vi } from "vitest"
import { z } from "zod"

vi.mock(`@/db/connection`, () => ({ db: {} }))

const { defaultsToAppTeam, withAppTeam } = await import(`./app-team`)
const { requestViaApp } = await import(`./via-app`)

// #FEED-334: an app-run exponential_* call defaults a missing teamId to the
// app's team where a session's call would default it to its own team.
const APP = `11111111-1111-4111-8111-111111111111`
const APP_TEAM = `22222222-2222-4222-8222-222222222222`
const OTHER_TEAM = `33333333-3333-4333-8333-333333333333`
const optional = z.strictObject({ teamId: z.string().optional(), name: z.string().optional() })
const required = z.strictObject({ teamId: z.string() })

describe(`defaultsToAppTeam`, () => {
  it(`a new root defaults; a send to a target never does`, () => {
    expect(defaultsToAppTeam(`sessions_send`, undefined, { deviceId: `d`, promptId: `p` }, false)).toBe(true)
    expect(defaultsToAppTeam(`sessions_send`, undefined, { sessionId: `s`, text: `hi` }, false)).toBe(false)
    expect(defaultsToAppTeam(`sessions_send`, undefined, { parentId: `s` }, false)).toBe(false)
    expect(defaultsToAppTeam(`sessions_send`, undefined, { agentId: `a` }, false)).toBe(false)
    expect(defaultsToAppTeam(`sessions_send`, undefined, { appId: `a` }, false)).toBe(false)
  })

  it(`an explicit teamId always wins`, () => {
    expect(defaultsToAppTeam(`sessions_send`, undefined, { teamId: OTHER_TEAM }, false)).toBe(false)
    expect(defaultsToAppTeam(`people_list`, required, { teamId: OTHER_TEAM }, false)).toBe(false)
  })

  it(`a required teamId and the "your session's team" ops default; cross-team filters do not`, () => {
    expect(defaultsToAppTeam(`people_list`, required, {}, false)).toBe(true)
    expect(defaultsToAppTeam(`events_emit`, optional, { name: `x` }, false)).toBe(true)
    expect(defaultsToAppTeam(`events_list`, optional, {}, false)).toBe(true)
    expect(defaultsToAppTeam(`devices_list`, optional, {}, false)).toBe(true)
    expect(defaultsToAppTeam(`apps_records_list`, optional, {}, false)).toBe(true)
    expect(defaultsToAppTeam(`repositories_runs`, optional, {}, false)).toBe(true)
    expect(defaultsToAppTeam(`repositories_runs`, optional, { repositoryId: `r` }, false)).toBe(false)
    expect(defaultsToAppTeam(`sessions_list`, optional, {}, false)).toBe(false)
    expect(defaultsToAppTeam(`sessions_list`, optional, {}, true)).toBe(true)
    expect(defaultsToAppTeam(`issues_show`, optional, {}, false)).toBe(false)
    expect(defaultsToAppTeam(`boards_list`, optional, {}, false)).toBe(false)
    expect(defaultsToAppTeam(`issues_get`, z.strictObject({ id: z.string() }), { id: `EXP-1` }, false)).toBe(false)
  })
})

describe(`withAppTeam`, () => {
  const teamOf = async (appId: string) => (appId === APP ? APP_TEAM : null)

  it(`fills the app's team only on a request that runs for an app`, async () => {
    const plain = new Request(`https://x.test/api/mcp`)
    const viaApp = requestViaApp(plain, APP)
    const start = { deviceId: `d`, promptId: `p`, mcpServerIds: [`m`] }
    expect(await withAppTeam(viaApp, `sessions_send`, undefined, start, false, teamOf)).toEqual({ ...start, teamId: APP_TEAM })
    expect(await withAppTeam(plain, `sessions_send`, undefined, start, false, teamOf)).toBe(start)
    expect(await withAppTeam(viaApp, `sessions_send`, undefined, { ...start, teamId: OTHER_TEAM }, false, teamOf)).toEqual({ ...start, teamId: OTHER_TEAM })
  })

  it(`a deleted app fills nothing (the op's own error stands)`, async () => {
    const viaApp = requestViaApp(new Request(`https://x.test/api/mcp`), `44444444-4444-4444-8444-444444444444`)
    expect(await withAppTeam(viaApp, `sessions_send`, undefined, { text: `hi` }, false, teamOf)).toEqual({ text: `hi` })
  })
})
