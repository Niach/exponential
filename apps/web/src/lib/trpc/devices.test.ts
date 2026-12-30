import deviceSandboxFixture from "@exp/domain-contract/fixtures/device-sandbox.json" with { type: "json" }
import { describe, expect, it, vi, beforeEach } from "vitest"
import { PgDialect } from "drizzle-orm/pg-core"

const h = vi.hoisted(() => {
  const state = {
    selectRows: [] as unknown[],
    // #FEED-304: the owner's device rows `settleSharedUsage` locks
    // (`.orderBy(...).for(update)`), apart from the select queue.
    usageRows: [] as unknown[],
    // EXP-432: queue for tests exercising MULTIPLE selects in one call
    // (own rows, then the team-shared join, or setShared's row probe).
    // Empty = every select resolves `selectRows` (the legacy single-select
    // behavior the older tests rely on).
    selectQueue: [] as unknown[][],
    inserted: [] as unknown[],
    firstSeen: [] as unknown[],
    upserts: [] as unknown[],
    // EXP-481: rows returned by insert(...).returning() /
    // onConflictDoUpdate(...).returning() — queue like updateReturning.
    insertReturning: [] as unknown[][],
    updates: [] as { set: unknown; returningRows: unknown[] }[],
    updateReturning: [[{ id: `row-1` }]] as unknown[][],
    deletes: 0,
    // FEED-159: rows a delete(...).returning() yields (admin key reset).
    deleteReturning: [] as unknown[][],
    // #AOS-2: what each select picked and filtered on.
    selectFields: [] as unknown[],
    wheres: [] as unknown[],
  }
  const nextSelect = () =>
    state.selectQueue.length > 0 ? state.selectQueue.shift() : state.selectRows
  const selectBuilder = () => {
    // Lazily consuming thenable so `.orderBy(...)` can BOTH terminate a
    // chain (await) and continue into `.limit(...)` without double-spending
    // the select queue (EXP-481: the heartbeat command pickup chains both).
    const lazy = () => {
      let cached: unknown
      let resolved = false
      const get = () => {
        if (!resolved) {
          resolved = true
          cached = nextSelect()
        }
        return cached
      }
      return {
        then: (
          onFulfilled?: (value: unknown) => unknown,
          onRejected?: (reason: unknown) => unknown
        ) => Promise.resolve(get()).then(onFulfilled, onRejected),
        limit: () => Promise.resolve(get()),
        for: () => Promise.resolve(state.usageRows),
      }
    }
    const terminal = {
      // FEED-159: a select awaited right after `.where(...)` (the admin key
      // reset's sharing rows) resolves the next queued result too.
      then: (
        onFulfilled?: (value: unknown) => unknown,
        onRejected?: (reason: unknown) => unknown
      ) => Promise.resolve(nextSelect()).then(onFulfilled, onRejected),
      orderBy: () => lazy(),
      // FEED-159: `.limit(1).for(update)` resolves the same row.
      limit: () => {
        const rows = Promise.resolve(nextSelect())
        return Object.assign(rows, { for: () => rows })
      },
    }
    const b = {
      from: () => b,
      innerJoin: () => b,
      leftJoin: () => b,
      where: (predicate: unknown) => {
        state.wheres.push(predicate)
        return terminal
      },
    }
    return b
  }
  const insertResult = () =>
    Promise.resolve(
      state.insertReturning.shift() ?? [
        { id: `row-1`, launchDefaults: null, launchDefaultsUpdatedAt: null },
      ]
    )
  const db = {
    select: (fields?: unknown) => {
      state.selectFields.push(fields)
      return selectBuilder()
    },
    insert: () => ({
      values: (values: unknown) => {
        state.inserted.push(values)
        return {
          onConflictDoUpdate: (upsert: unknown) => {
            state.upserts.push(upsert)
            return Object.assign(Promise.resolve(), {
              returning: insertResult,
            })
          },
          // FEED-159: `device_first_seen` (insert-or-ignore), kept apart
          // from `inserted` so the devices row stays inserted[0].
          onConflictDoNothing: () => {
            state.inserted.splice(state.inserted.indexOf(values), 1)
            state.firstSeen.push(values)
            return Promise.resolve()
          },
          returning: insertResult,
        }
      },
    }),
    update: () => ({
      set: (set: unknown) => ({
        where: () => {
          const returningRows = state.updateReturning.shift() ?? []
          state.updates.push({ set, returningRows })
          return Object.assign(Promise.resolve(), {
            returning: () => Promise.resolve(returningRows),
          })
        },
      }),
    }),
    delete: () => ({
      where: () => {
        state.deletes += 1
        return Object.assign(Promise.resolve(), {
          returning: () => Promise.resolve(state.deleteReturning.shift() ?? []),
        })
      },
    }),
    // EXP-481: txid-wrapped mutations run their body against the same mock;
    // generateTxId calls tx.execute for pg_current_xact_id.
    transaction: async (fn: (tx: unknown) => Promise<unknown>) =>
      fn(
        Object.assign(Object.create(db), {
          execute: async () => ({ rows: [{ txid: `42` }] }),
        })
      ),
  }
  return {
    state,
    db,
    getSteerRelayConfig: vi.fn(),
    relayPostNudge: vi.fn(async () => ({ delivered: true })),
    assertTeamMember: vi.fn(),
    assertTeamOwner: vi.fn(),
    getTeamMember: vi.fn(async () => ({ role: `member` }) as unknown),
    foreignHostedSessionIds: vi.fn(async (..._args: unknown[]) => [] as string[]),
    endHostedSessions: vi.fn(async (..._args: unknown[]) => [] as string[]),
    pauseDeviceTriggers: vi.fn(async (..._args: unknown[]) => {}),
    stopMeetingUnlessPrivate: vi.fn(async (..._args: unknown[]) => false),
  }
})

vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/auth`, () => ({ auth: {} }))
// NEW-1: the heartbeat restores the watchdog's `device_offline` sessions
// (watchdog.real-db.test.ts covers it against Postgres).
vi.mock(`@/lib/sessions/watchdog`, () => ({
  restoreDeviceSessionsInTx: vi.fn(async () => 0),
  recordSessionActivityInTx: vi.fn(async () => 0),
}))
vi.mock(`@/lib/steer`, () => ({
  relayDisconnect: async () => true,
  getSteerRelayConfig: h.getSteerRelayConfig,
  relayPostNudge: h.relayPostNudge,
}))
vi.mock(`@/lib/team-membership`, () => ({
  assertTeamMember: h.assertTeamMember,
  assertTeamOwner: h.assertTeamOwner,
  getTeamMember: h.getTeamMember,
  getUserTeamIds: vi.fn(async () => []),
}))
// EXP-1291: the agent disarm + the hosted-session end are lifecycle's units.
vi.mock(`@/lib/sessions/lifecycle`, () => ({
  foreignHostedSessionIds: h.foreignHostedSessionIds,
  endHostedSessions: h.endHostedSessions,
  pauseDeviceAgents: h.pauseDeviceTriggers,
}))
// FEED-154: the device owner's notice (notifications tests cover delivery).
const notifyAgentSignOuts = vi.hoisted(() => vi.fn(async (_args: unknown) => {}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  notifyDeviceShareRemoved: vi.fn(async () => {}),
  notifyAgentSignOuts,
}))
// NEW-57: the meeting stop after a share (meeting.real-db.test.ts covers the
// private-agent rule against Postgres).
vi.mock(`@/lib/trpc/voice`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/trpc/voice")>()),
  stopMeetingUnlessPrivate: h.stopMeetingUnlessPrivate,
}))
// #AOS-4: the member's models per job (model-jobs.real-db.test.ts).
const storedModelJobs = vi.hoisted(() => vi.fn(async (..._args: unknown[]) => null as unknown))
vi.mock(`@/lib/trpc/model-jobs`, () => ({ storedModelJobs }))
// #EXP-2363: which cloud device a session's install token belongs to.
const cloud = vi.hoisted(() => ({ ofSession: vi.fn(), link: vi.fn() }))
vi.mock(`@/lib/cloud/devices`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/cloud/devices")>()),
  cloudDeviceOfSession: cloud.ofSession,
  linkCloudDevice: cloud.link,
}))
vi.mock(`@/lib/client-version`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/client-version")>()),
  versionPayload: () => ({
    android: { min: null, latest: null },
    ios: { min: null, latest: null },
    desktop: { min: null, latest: `0.9.0` },
    cli: { min: null, latest: `0.9.0` },
  }),
}))

import {
  AGENT_LONG_LIVED_CLAUDE_ONLY,
  AGENT_LOGIN_CANCELLED,
  clampAgentAccounts,
  clampAgentUsage,
  clearDeviceKey,
  devicesRouter,
  nextSharedTeamIds,
  normalizedSandboxHosts,
} from "@/lib/trpc/devices"
import { notifyDeviceShareRemoved } from "@/lib/integrations/notifications"
import { DEVICE_SANDBOX_COPY, SANDBOX_MAX_HOSTS } from "@exp/domain-contract/device-sandbox"
import { MAX_AGENT_PROFILES, MAX_DEVICE_DOCTOR_ITEMS } from "@/db/schema"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))
// #EXP-2934: against the real database in auth/device-sign-ins.real-db.test.ts.
const signIns = vi.hoisted(() => ({ admit: vi.fn(), cutOff: vi.fn() }))
vi.mock(`@/lib/auth/device-sign-ins`, () => ({
  admitDeviceInTx: signIns.admit,
  cutOffDeviceInTx: signIns.cutOff,
  noteDeviceSignIn: async () => {},
  noteMergedSignInInTx: async () => {},
  lockRemovals: async () => {},
  tieKeyToSignIn: async () => true,
}))
beforeEach(() => {
  signIns.admit.mockReset().mockResolvedValue({ admitted: true, ended: false })
  signIns.cutOff.mockReset().mockResolvedValue(undefined)
})

const caller = devicesRouter.createCaller({
  session: { user: { id: `actor`, name: `Actor`, email: `a@example.com` } },
  db: h.db,
  request: new Request(`http://localhost/`),
} as never)

// What setShared's ownership probe selects (id, kind, shared_team_ids).
// FEED-33: the share is a SET, so the probe seeds any number of teams.
// FEED-154: the row's proven key and the machine's pin ride it (equal = the
// caller holds the box's key and may share it).
const PROVEN_KEY = `ab`.repeat(32)
// Read twice: the second time under the machine's lock.
const sharedProbe = (...sharedTeamIds: string[]) => [
  [{ id: `row-1`, kind: `server`, label: `box`, sharedTeamIds, publicKey: PROVEN_KEY, pinnedKey: PROVEN_KEY }],
  [{ sharedTeamIds }],
]

beforeEach(() => {
  vi.clearAllMocks()
  h.state.selectRows = []
  h.state.selectQueue = []
  h.state.usageRows = []
  h.state.inserted = []
  h.state.firstSeen = []
  h.state.upserts = []
  h.state.insertReturning = []
  h.state.updates = []
  h.state.updateReturning = [[{ id: `row-1` }]]
  h.state.deletes = 0
  h.state.deleteReturning = []
  h.state.selectFields = []
  h.state.wheres = []
  h.getSteerRelayConfig.mockReturnValue({
    url: `ws://relay`,
    secret: `s`,
    enabled: true,
  })
  h.foreignHostedSessionIds.mockResolvedValue([])
  h.endHostedSessions.mockResolvedValue([])
  h.getTeamMember.mockResolvedValue({ role: `member` })
})

// Every register carries the readiness report (required since the 0.14.66
// floor); the doctor-specific suite below asserts its storage.
const DOCTOR = { checkedAt: `2026-10-05T19:00:00.000Z`, items: [] }

describe(`devices.register`, () => {
  it(`upserts on (user, deviceId) with the advertised agents and caps`, async () => {
    const result = await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `buildbox`,
      kind: `server`,
      platform: `linux`,
      agents: [`claude`, `codex`],
      caps: [`actions`],
    })
    expect(result).toMatchObject({ ok: true })
    expect(h.state.inserted).toHaveLength(1)
    expect(h.state.inserted[0]).toMatchObject({
      userId: `actor`,
      deviceId: `dev-1`,
      label: `buildbox`,
      kind: `server`,
      agents: [`claude`, `codex`],
    })
    expect(h.state.upserts).toHaveLength(1)
  })

  it(`#EXP-2746: registers a phone and keeps its local agent`, async () => {
    const result = await caller.register({
      doctor: { checkedAt: DOCTOR.checkedAt, items: [{ key: `local`, group: `phone`, state: `ok`, detail: `Ready` }] },
      deviceId: `phone-1`,
      label: `Danny's iPhone`,
      kind: `phone`,
      platform: `ios`,
      agents: [`local`],
      caps: [`local-model`],
    })
    expect(result).toMatchObject({ ok: true })
    expect(h.state.inserted[0]).toMatchObject({ deviceId: `phone-1`, kind: `phone`, agents: [`local`], caps: [`local-model`] })
    expect(h.state.upserts[0]).toMatchObject({ set: { kind: `phone`, agents: [`local`] } })
  })

  it(`never overwrites an existing row's label — renames must survive re-register`, async () => {
    await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `buildbox`,
      kind: `server`,
    })
    const upsert = h.state.upserts[0] as { set: Record<string, unknown> }
    expect(upsert.set.label).toBeUndefined()
    expect(upsert.set).toMatchObject({ kind: `server` })
  })

  it(`carries the version and consumes a pending update request`, async () => {
    await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `buildbox`,
      kind: `server`,
      version: `0.9.0`,
    })
    const upsert = h.state.upserts[0] as { set: Record<string, unknown> }
    expect(upsert.set.version).toBe(`0.9.0`)
    expect(upsert.set.updateRequestedAt).toBeNull()
  })

  it(`accepts 0.14.10's explicit-null launch-default toggles and strips them (EXP-495)`, async () => {
    // The exact defaults_wire shape 0.14.10 clients sent: capability-masked
    // toggles as explicit null instead of absent. This used to 400 the whole
    // register, leaving the machine invisible with no self-heal path.
    const wire = {
      defaultAgent: `claude`,
      agents: {
        claude: {
          model: `fable`,
          effort: ``,
          ultracode: false,
          planMode: true,
        },
        codex: {
          model: ``,
          effort: ``,
          ultracode: null,
          planMode: null,
        },
        // EXP-849: a retired agent id — the clamp drops it whole.
        pi: {
          model: ``,
          effort: ``,
          ultracode: null,
          planMode: true,
        },
      },
    }
    const result = await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `unraid-runner`,
      kind: `server`,
      launchDefaults: wire,
    })
    expect(result).toMatchObject({ ok: true })
    const seeded = (h.state.inserted[0] as { launchDefaults: unknown })
      .launchDefaults
    // Stored jsonb stays null-free — native clients parse it off the shape.
    expect(JSON.stringify(seeded)).not.toContain(`null`)
    expect(seeded).toEqual({
      defaultAgent: `claude`,
      agents: {
        // #NEW-14: a pre-S-3 device's planMode is stripped (#EXP-2306:
        // ultracode too).
        claude: {
          model: `fable`,
          effort: ``,
        },
        // Every model is explicit: a blank codex model is dropped (it reads
        // as the contract default), a blank effort is still CLI default.
        codex: { effort: `` },
      },
    })
  })

  // EXP-749: `acpAgents` is the subset of the runnable agents this build can
  // drive over ACP, and register is its SOLE writer.
  it(`writes the ACP-capable subset on insert and on the conflict update`, async () => {
    await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `buildbox`,
      kind: `server`,
      agents: [`claude`, `codex`],
      acpAgents: [`claude`, `codex`],
    })
    expect(h.state.inserted[0]).toMatchObject({
      acpAgents: [`claude`, `codex`],
    })
    const upsert = h.state.upserts[0] as { set: Record<string, unknown> }
    expect(upsert.set.acpAgents).toEqual([`claude`, `codex`])
  })

  it(`keeps an empty acpAgents list empty — "none over ACP" is not "unknown"`, async () => {
    await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `buildbox`,
      kind: `server`,
      agents: [`claude`],
      acpAgents: [],
    })
    expect((h.state.inserted[0] as { acpAgents: unknown }).acpAgents).toEqual([])
    const upsert = h.state.upserts[0] as { set: Record<string, unknown> }
    expect(upsert.set.acpAgents).toEqual([])
  })

  it(`resets acpAgents to NULL when a build that omits it re-registers`, async () => {
    // A register without the list returns the row to "unknown" rather than
    // leave a stale list behind.
    await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `buildbox`,
      kind: `server`,
      agents: [`claude`],
    })
    expect((h.state.inserted[0] as { acpAgents: unknown }).acpAgents).toBeNull()
    const upsert = h.state.upserts[0] as { set: Record<string, unknown> }
    expect(upsert.set.acpAgents).toBeNull()
  })
})

describe(`devices.requestUpdate + heartbeat`, () => {
  const behind = [{ id: `row-1`, kind: `server`, version: `0.8.0` }]

  it(`flags the row and the next heartbeat reports it`, async () => {
    h.state.selectQueue = [behind]
    h.state.updateReturning = [
      [{ id: `row-1` }],
      [{ id: `row-1`, updateRequestedAt: new Date() }],
    ]
    expect(await caller.requestUpdate({ deviceId: `dev-1` })).toEqual({
      ok: true,
    })
    expect(
      await caller.heartbeat({
        deviceId: `dev-1`,
        activeSessions: 0,
        defaultsSyncedAt: null,
      })
    ).toMatchObject({
      ok: true,
      updateRequested: true,
    })
  })

  // The plain click queues no command.
  it(`queues nothing without endSessions`, async () => {
    h.state.selectQueue = [behind]
    await caller.requestUpdate({ deviceId: `dev-1` })
    expect(h.state.inserted).toHaveLength(0)
    expect(h.relayPostNudge).not.toHaveBeenCalled()
  })

  // #FEED-186: a click the daemon could only drop answers with the error
  // toast on every client instead of a spinner that silently stops.
  it(`refuses a device already on the latest known build`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, kind: `server`, version: `0.9.0` }]]
    await expect(caller.requestUpdate({ deviceId: `dev-1` })).rejects.toMatchObject({
      code: `PRECONDITION_FAILED`,
      message: `Already up to date: 0.9.0 is the latest`,
    })
    expect(h.state.updates).toHaveLength(0)
  })

  // #EXP-1628: a daemon with the `update-check` cap answers the click: a
  // check that finds nothing installable is the error toast, and the flag
  // is withdrawn.
  it(`turns the daemon's "nothing installable" into the error toast`, async () => {
    const online = [{ id: `row-1`, kind: `server`, version: `0.8.0`, caps: [`update-check`], lastSeenAt: new Date() }]
    h.state.selectQueue = [online, [], [{ status: `failed`, result: `No published build of 0.9.0 for this machine` }]]
    h.state.insertReturning = [[{ id: `cmd-check` }]]
    h.state.updateReturning = [[{ id: `row-1` }], []]
    await expect(caller.requestUpdate({ deviceId: `dev-1` })).rejects.toMatchObject({
      code: `PRECONDITION_FAILED`,
      message: `No published build of 0.9.0 for this machine`,
    })
    expect(h.state.inserted[0]).toMatchObject({ kind: `update_check`, payload: {} })
    expect(h.state.updates[1]?.set).toMatchObject({ updateRequestedAt: null })
  })

  it(`an update the daemon found answers ok and keeps the flag`, async () => {
    const online = [{ id: `row-1`, kind: `server`, version: `0.8.0`, caps: [`update-check`], lastSeenAt: new Date() }]
    h.state.selectQueue = [online, [], [{ status: `done`, result: `Updating to 0.9.0.` }]]
    h.state.insertReturning = [[{ id: `cmd-check` }]]
    expect(await caller.requestUpdate({ deviceId: `dev-1` })).toEqual({ ok: true })
    expect(h.state.updates).toHaveLength(1)
  })

  it(`an offline device or one without the cap is only flagged`, async () => {
    const stale = new Date(Date.now() - 10 * 60_000)
    h.state.updateReturning = [[{ id: `row-1` }], [{ id: `row-1` }]]
    h.state.selectQueue = [[{ id: `row-1`, kind: `server`, version: `0.8.0`, caps: [`update-check`], lastSeenAt: stale }]]
    expect(await caller.requestUpdate({ deviceId: `dev-1` })).toEqual({ ok: true })
    h.state.selectQueue = [[{ id: `row-1`, kind: `server`, version: `0.8.0`, caps: [`update-now`], lastSeenAt: new Date() }]]
    expect(await caller.requestUpdate({ deviceId: `dev-1` })).toEqual({ ok: true })
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`flags a device whose version is unknown`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, kind: `desktop`, version: null }]]
    expect(await caller.requestUpdate({ deviceId: `dev-1` })).toEqual({ ok: true })
  })

  it(`404s a device the caller does not own`, async () => {
    h.state.selectQueue = [[]]
    await expect(caller.requestUpdate({ deviceId: `dev-x` })).rejects.toMatchObject({ code: `NOT_FOUND` })
  })

  // FEED-36: "Update now" = the flag PLUS an `update_now` command the daemon
  // runs by ending every live session and restarting on the new version.
  it(`endSessions: true flags the row and enqueues update_now`, async () => {
    h.state.selectQueue = [behind, []]
    h.state.insertReturning = [[{ id: `cmd-up` }]]
    expect(
      await caller.requestUpdate({ deviceId: `dev-1`, endSessions: true })
    ).toEqual({ ok: true })
    expect(h.state.updates[0]?.set).toMatchObject({
      updateRequestedAt: expect.any(Date),
    })
    expect(h.state.inserted[0]).toMatchObject({
      deviceRowId: `row-1`,
      userId: `actor`,
      kind: `update_now`,
      payload: {},
    })
    expect(h.relayPostNudge).toHaveBeenCalled()
  })

  it(`endSessions: true reuses a pending update_now instead of conflicting`, async () => {
    h.state.selectQueue = [behind, [{ id: `cmd-pending` }]]
    expect(
      await caller.requestUpdate({ deviceId: `dev-1`, endSessions: true })
    ).toEqual({ ok: true })
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`endSessions: true 404s a device the caller does not own`, async () => {
    h.state.selectQueue = [[]]
    await expect(
      caller.requestUpdate({ deviceId: `dev-x`, endSessions: true })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
  })
})

// #EXP-2248: an owner's Models action from another client.
describe(`devices.modelCommand`, () => {
  const report = { dir: `d`, items: [{ id: `ui.2b`, kind: `ui`, role: `ui`, name: `Express 2B`, bytes: 1, state: `absent` }] }
  it(`queues model_download {modelId} for a capable device that reported the model`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, caps: [`models`], models: report }], []]
    h.state.insertReturning = [[{ id: `cmd-m` }]]
    expect(await caller.modelCommand({ deviceId: `dev-1`, action: `download`, modelId: `ui.2b` })).toEqual({ commandId: `cmd-m` })
    expect(h.state.inserted[0]).toMatchObject({ deviceRowId: `row-1`, userId: `actor`, kind: `model_download`, payload: { modelId: `ui.2b` } })
  })
  it(`refuses a build without the cap, an unknown model and another member's device`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, caps: [], models: report }]]
    await expect(caller.modelCommand({ deviceId: `dev-1`, action: `remove`, modelId: `ui.2b` })).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
    h.state.selectQueue = [[{ id: `row-1`, caps: [`models`], models: report }]]
    await expect(caller.modelCommand({ deviceId: `dev-1`, action: `remove`, modelId: `ui.4b` })).rejects.toMatchObject({ code: `NOT_FOUND` })
    h.state.selectQueue = [[]]
    await expect(caller.modelCommand({ deviceId: `dev-x`, action: `remove`, modelId: `ui.2b` })).rejects.toMatchObject({ code: `NOT_FOUND` })
    expect(h.state.inserted).toHaveLength(0)
  })
})

// #EXP-2302 (device-models.json PRIVATE UI MODELS + STORAGE).
describe(`private ui models (#EXP-2302)`, () => {
  const SHA = `9f2c`.padEnd(64, `0`)
  const voice = { id: `voice.stt`, kind: `voice`, role: `stt`, name: `Whisper`, bytes: 600, state: `installed`, active: true }
  const ui = { id: `r6-2b`, kind: `ui`, role: `ui`, name: `Express 2B`, version: `r6`, quant: `Q4_K_M`, bytes: 1310000000, state: `installed`, sha256: SHA.toUpperCase() }
  const report = { dir: `~/models`, freeBytes: 5, items: [ui, voice] }

  it(`register moves every ui item into models_private (insert and upsert alike), the rest stays synced`, async () => {
    await caller.register({ doctor: DOCTOR, deviceId: `dev-1`, label: `mac`, kind: `desktop`, models: report })
    const expected = {
      models: { dir: `~/models`, freeBytes: 5, items: [voice] },
      modelsPrivate: { items: [{ ...ui, sha256: SHA }] },
    }
    expect(h.state.inserted[0]).toMatchObject(expected)
    expect((h.state.upserts[0] as { set: Record<string, unknown> }).set).toMatchObject(expected)
  })

  it(`a heartbeat with a changed report splits it; without one both columns stay`, async () => {
    await caller.heartbeat({ deviceId: `dev-1`, activeSessions: 0, defaultsSyncedAt: null, models: { dir: `d`, items: [voice] } })
    expect(h.state.updates[0]?.set).toMatchObject({ models: { dir: `d`, items: [voice] }, modelsPrivate: { items: [] } })
    h.state.updates = []
    h.state.updateReturning = [[{ id: `row-1` }]]
    await caller.heartbeat({ deviceId: `dev-1`, activeSessions: 0, defaultsSyncedAt: null })
    const set = h.state.updates[0]?.set as Record<string, unknown>
    expect(set).not.toHaveProperty(`models`)
    expect(set).not.toHaveProperty(`modelsPrivate`)
  })

  it(`a malformed sha256 is dropped, never a refused report`, async () => {
    await caller.register({ doctor: DOCTOR, deviceId: `dev-1`, label: `mac`, kind: `desktop`, models: { dir: `d`, items: [{ ...ui, sha256: `nope` }] } })
    expect((h.state.inserted[0] as { modelsPrivate: { items: Record<string, unknown>[] } }).modelsPrivate.items[0]?.sha256).toBeUndefined()
  })

  it(`privateModels answers the caller's own devices that hold private items`, async () => {
    h.state.selectQueue = [[{ deviceId: `dev-1`, modelsPrivate: { items: [ui] } }, { deviceId: `dev-2`, modelsPrivate: null }, { deviceId: `dev-3`, modelsPrivate: { items: [] } }]]
    expect(await caller.privateModels()).toEqual({ devices: [{ deviceId: `dev-1`, items: [ui] }] })
  })

  it(`the devices shape never carries models_private`, async () => {
    const { DEVICE_COLUMNS } = await import(`@/lib/shape-columns`)
    expect(DEVICE_COLUMNS).toContain(`models`)
    expect(DEVICE_COLUMNS).not.toContain(`models_private`)
  })

  it(`a device list (MCP devices_list, elicit) strips models_private and a teammate's ui items`, async () => {
    const { withoutPrivateModels } = await import(`@/lib/trpc/devices`)
    const own = { userId: `actor`, models: { dir: `d`, items: [voice, ui] }, modelsPrivate: { items: [ui] } }
    expect(withoutPrivateModels(own, `actor`)).toEqual({ ...own, modelsPrivate: null })
    expect(withoutPrivateModels({ ...own, userId: `mate` }, `actor`)).toEqual({
      userId: `mate`,
      models: { dir: `d`, items: [voice] },
      modelsPrivate: null,
    })
  })

  it(`remove reaches an imported model listed only in models_private`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, caps: [`models`], models: { dir: `d`, items: [voice] }, modelsPrivate: { items: [ui] } }], []]
    h.state.insertReturning = [[{ id: `cmd-a` }]]
    expect(await caller.modelCommand({ deviceId: `dev-1`, action: `remove`, modelId: `r6-2b` })).toEqual({ commandId: `cmd-a` })
    expect(h.state.inserted[0]).toMatchObject({ kind: `model_remove`, payload: { modelId: `r6-2b` } })
  })

  it(`Make active on an installed ui model = the device's genUI pick: launch defaults saved (fallback kept, stamp bumped), no command`, async () => {
    const stored = { computerUse: true, genuiModel: `haiku`, genuiFallback: `opus` }
    h.state.selectQueue = [[{ id: `row-1`, caps: [`models`], models: { dir: `d`, items: [voice] }, modelsPrivate: { items: [ui] }, launchDefaults: stored }]]
    expect(await caller.modelCommand({ deviceId: `dev-1`, action: `activate`, modelId: `r6-2b` })).toEqual({ commandId: null })
    expect(h.state.inserted).toHaveLength(0)
    expect(h.state.updates[0]?.set).toEqual({
      launchDefaults: { computerUse: true, genuiModel: `local:r6-2b`, genuiFallback: `opus` },
      launchDefaultsUpdatedAt: expect.any(Date),
      updatedAt: expect.any(Date),
    })
    expect(h.relayPostNudge).toHaveBeenCalled()
  })

  it(`Make active on a ui model that is not installed is refused; a voice activate still queues its command`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, caps: [`models`], models: { dir: `d`, items: [voice] }, modelsPrivate: { items: [{ ...ui, state: `downloading` }] }, launchDefaults: null }]]
    await expect(caller.modelCommand({ deviceId: `dev-1`, action: `activate`, modelId: `r6-2b` })).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
    expect(h.state.updates).toHaveLength(0)
    h.state.selectQueue = [[{ id: `row-1`, caps: [`models`], models: { dir: `d`, items: [voice] }, modelsPrivate: null, launchDefaults: null }], []]
    h.state.insertReturning = [[{ id: `cmd-v` }]]
    expect(await caller.modelCommand({ deviceId: `dev-1`, action: `activate`, modelId: `voice.stt` })).toEqual({ commandId: `cmd-v` })
    expect(h.state.inserted[0]).toMatchObject({ kind: `model_activate`, payload: { modelId: `voice.stt` } })
  })

  describe(`modelCommand with fromDeviceId (a peer download, MODEL MODE)`, () => {
    const caps = [`models`, `file-transfer`]
    const target = { deviceId: `dev-mac`, caps, models: { dir: `d`, items: [voice] }, modelsPrivate: null }
    const source = { deviceId: `dev-mint`, caps, models: { dir: `d`, items: [voice] }, modelsPrivate: { items: [{ ...ui, sha256: SHA }] } }
    const transferRows = [
      { id: `row-mint`, deviceId: `dev-mint`, label: `mint`, caps, lastSeenAt: new Date(), sharedTeamIds: [] },
      { id: `row-mac`, deviceId: `dev-mac`, label: `mac`, caps, lastSeenAt: new Date(), sharedTeamIds: [] },
    ]
    const peer = { deviceId: `dev-mac`, action: `download` as const, modelId: `r6-2b`, fromDeviceId: `dev-mint` }

    it(`logs a device_transfers row and queues file_send + file_receive with the server-recorded manifest`, async () => {
      h.state.selectQueue = [
        [target, source],
        transferRows,
        [
          { deviceId: `row-mint`, endpointId: `ep-mint` },
          { deviceId: `row-mac`, endpointId: `ep-mac` },
        ],
        [{ n: 0 }],
      ]
      h.state.insertReturning = [[{ id: `tr-1`, status: `queued`, fromDeviceId: `dev-mint`, toDeviceId: `dev-mac`, srcPath: `model:r6-2b`, destPath: `model:r6-2b` }]]
      expect(await caller.modelCommand(peer)).toEqual({ transferId: `tr-1` })
      expect(h.state.inserted[0]).toMatchObject({ userId: `actor`, fromDeviceId: `dev-mint`, toDeviceId: `dev-mac`, srcPath: `model:r6-2b`, destPath: `model:r6-2b` })
      expect(h.state.inserted[1]).toEqual([
        {
          deviceRowId: `row-mint`,
          userId: `actor`,
          kind: `file_send`,
          payload: { transferId: `tr-1`, modelId: `r6-2b`, peerDeviceId: `dev-mac`, peers: [`ep-mac`] },
        },
        {
          deviceRowId: `row-mac`,
          userId: `actor`,
          kind: `file_receive`,
          payload: {
            transferId: `tr-1`,
            modelId: `r6-2b`,
            sha256: SHA,
            name: `Express 2B`,
            version: `r6`,
            quant: `Q4_K_M`,
            bytes: `1310000000`,
            peerDeviceId: `dev-mint`,
            peers: [`ep-mint`],
          },
        },
      ])
    })

    it(`refuses: not a download, the same device, a device not the caller's, a build without models, a model the target holds, a source without it installed, no file-transfer`, async () => {
      await expect(caller.modelCommand({ ...peer, action: `remove` })).rejects.toMatchObject({ code: `BAD_REQUEST` })
      await expect(caller.modelCommand({ ...peer, fromDeviceId: `dev-mac` })).rejects.toMatchObject({ code: `BAD_REQUEST` })
      h.state.selectQueue = [[target]]
      await expect(caller.modelCommand(peer)).rejects.toMatchObject({ code: `NOT_FOUND` })
      h.state.selectQueue = [[{ ...target, caps: [`file-transfer`] }, source]]
      await expect(caller.modelCommand(peer)).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
      h.state.selectQueue = [[{ ...target, modelsPrivate: { items: [{ ...ui, state: `downloading` }] } }, source]]
      await expect(caller.modelCommand(peer)).rejects.toMatchObject({ code: `CONFLICT` })
      for (const item of [{ ...ui, state: `downloading`, sha256: SHA }, { ...ui, sha256: undefined }, { ...ui, kind: `llm`, sha256: SHA }]) {
        h.state.selectQueue = [[target, { ...source, modelsPrivate: { items: [item] } }]]
        await expect(caller.modelCommand(peer)).rejects.toMatchObject({ code: `NOT_FOUND` })
      }
      // The ui item only in the synced column (never written so) is not a source.
      h.state.selectQueue = [[target, { ...source, models: { dir: `d`, items: [{ ...ui, sha256: SHA }] }, modelsPrivate: null }]]
      await expect(caller.modelCommand(peer)).rejects.toMatchObject({ code: `NOT_FOUND` })
      h.state.selectQueue = [[target, source], transferRows.map((row) => (row.deviceId === `dev-mint` ? { ...row, caps: [`models`] } : row))]
      await expect(caller.modelCommand(peer)).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
      h.state.selectQueue = [[target, source], transferRows, [{ deviceId: `row-mint`, endpointId: `ep-mint` }]]
      await expect(caller.modelCommand(peer)).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
      expect(h.state.inserted).toHaveLength(0)
    })

    it(`a failed earlier pull may be pulled again`, async () => {
      h.state.selectQueue = [
        [{ ...target, modelsPrivate: { items: [{ ...ui, state: `failed`, error: `checksum` }] } }, source],
        transferRows,
        [
          { deviceId: `row-mint`, endpointId: `ep-mint` },
          { deviceId: `row-mac`, endpointId: `ep-mac` },
        ],
        [{ n: 0 }],
      ]
      h.state.insertReturning = [[{ id: `tr-2`, status: `queued` }]]
      expect(await caller.modelCommand(peer)).toEqual({ transferId: `tr-2` })
    })
  })
})

describe(`devices.heartbeat`, () => {
  it(`reports ok: false when the row was removed, so the daemon re-registers`, async () => {
    h.state.updateReturning = [[]]
    const result = await caller.heartbeat({
      deviceId: `dev-gone`,
      activeSessions: 0,
      defaultsSyncedAt: null,
    })
    expect(result).toEqual({ ok: false, updateRequested: false })
  })

  it(`says removed when its owner removed it, so the device stops re-registering (EXP-1417)`, async () => {
    h.state.updateReturning = [[]]
    signIns.admit.mockResolvedValue({ admitted: false, ended: false })
    const result = await caller.heartbeat({
      deviceId: `dev-gone`,
      activeSessions: 0,
      defaultsSyncedAt: null,
    })
    expect(result).toEqual({ ok: false, updateRequested: false, removed: true })
  })

  it(`bumps last_seen_at for a live row`, async () => {
    const result = await caller.heartbeat({
      deviceId: `dev-1`,
      activeSessions: 0,
      defaultsSyncedAt: null,
    })
    expect(result).toMatchObject({ ok: true, updateRequested: false })
    expect(h.state.updates[0]?.set).toMatchObject({
      lastSeenAt: expect.any(Date),
    })
  })

  it(`stores the reported live-session count (EXP-411)`, async () => {
    await caller.heartbeat({
      deviceId: `dev-1`,
      activeSessions: 2,
      defaultsSyncedAt: null,
    })
    expect(h.state.updates[0]?.set).toMatchObject({ activeSessions: 2 })
  })

  it(`rejects a beat omitting the required fields (pre-EXP-481 daemons retired)`, async () => {
    await expect(
      caller.heartbeat({ deviceId: `dev-1` } as never)
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })
})

// #EXP-1534: a login going healthy → signed_out notifies its owner once.
describe(`devices.heartbeat agent sign-outs`, () => {
  const report = (health: string) => ({
    claude: { signedIn: true, email: `d@acme.dev`, profiles: [{ id: `work`, signedIn: true, email: `d@acme.dev`, health }] },
  })
  const stored = (health: string, notified: string[]) => [
    [{ id: `row-1`, label: `mint`, agentAccounts: report(health), notified }],
  ]
  const beat = (health: string) =>
    caller.heartbeat({ deviceId: `dev-1`, activeSessions: 0, defaultsSyncedAt: null, agentAccounts: report(health) })

  beforeEach(() => notifyAgentSignOuts.mockClear())

  it(`notifies once and remembers the login`, async () => {
    h.state.selectQueue = stored(`ok`, [])
    // The settle's own write (the notified keys), then the beat's.
    h.state.updateReturning = [[], [{ id: `row-1` }]]
    await beat(`signed_out`)
    expect(notifyAgentSignOuts).toHaveBeenCalledTimes(1)
    expect(notifyAgentSignOuts.mock.calls[0]![0]).toMatchObject({
      ownerId: `actor`,
      deviceId: `row-1`,
      deviceLabel: `mint`,
      signOuts: [{ key: `claude/work`, health: `signed_out` }],
    })
    expect(h.state.updates.some((u) => JSON.stringify(u.set).includes(`"agentSignOutNotified":["claude/work"]`))).toBe(true)
  })

  it(`never repeats it on the next heartbeats`, async () => {
    h.state.selectQueue = stored(`signed_out`, [`claude/work`])
    await beat(`signed_out`)
    h.state.selectQueue = stored(`signed_out`, [`claude/work`])
    await beat(`needs_relogin`)
    expect(notifyAgentSignOuts).not.toHaveBeenCalled()
  })

  it(`a beat without a report reads nothing`, async () => {
    await caller.heartbeat({ deviceId: `dev-1`, activeSessions: 0, defaultsSyncedAt: null })
    expect(notifyAgentSignOuts).not.toHaveBeenCalled()
  })
})

// #FEED-304: one account reads its newest fetch on every device of its owner.
describe(`devices.heartbeat shared usage`, () => {
  const fresh = new Date(Date.now() - 60_000).toISOString()
  const old = new Date(Date.now() - 21 * 3_600_000).toISOString()
  const reset = new Date(Date.now() + 24 * 3_600_000).toISOString()
  const usage = (fetchedAt: string, percent: number) => ({
    fetchedAt,
    stale: false,
    windows: [{ key: `weekly`, label: `Week`, percent, resetsAt: reset }],
  })
  const accounts = (id: string, fetchedAt: string, percent: number) => ({
    claude: {
      signedIn: true,
      email: `d@acme.dev`,
      profiles: [{ id, signedIn: true, active: true, email: `d@acme.dev`, usage: usage(fetchedAt, percent) }],
    },
  })
  const beat = (report: ReturnType<typeof accounts>) => {
    // The sign-out settle reads no stored row.
    h.state.selectQueue = [[]]
    return caller.heartbeat({ deviceId: `dev-1`, activeSessions: 0, defaultsSyncedAt: null, agentAccounts: report })
  }
  const written = () => h.state.updates.map((update) => update.set as { agentAccounts?: ReturnType<typeof accounts> })

  it(`a device reporting a 21-hour-old read stores the newer one another device holds`, async () => {
    h.state.usageRows = [
      { id: `row-1`, deviceId: `dev-1`, agentAccounts: accounts(`mac`, old, 100), agentUsage: null },
      { id: `row-2`, deviceId: `dev-2`, agentAccounts: accounts(`mint`, fresh, 62), agentUsage: null },
    ]
    await beat(accounts(`mac`, old, 100))
    const own = written().find((set) => set.agentAccounts?.claude.profiles[0]!.id === `mac`)
    expect(own?.agentAccounts?.claude.profiles[0]!.usage).toEqual(usage(fresh, 62))
    // The other device's row already holds it: not rewritten.
    expect(written().some((set) => set.agentAccounts?.claude.profiles[0]!.id === `mint`)).toBe(false)
  })

  it(`a fresh read moves the same account's row on the other device`, async () => {
    h.state.usageRows = [
      { id: `row-1`, deviceId: `dev-1`, agentAccounts: accounts(`mint`, old, 100), agentUsage: null },
      { id: `row-2`, deviceId: `dev-2`, agentAccounts: accounts(`mac`, old, 100), agentUsage: null },
    ]
    // The peer's write, then the beat's own.
    h.state.updateReturning = [[], [{ id: `row-1` }]]
    await beat(accounts(`mint`, fresh, 62))
    const peer = written().find((set) => set.agentAccounts?.claude.profiles[0]!.id === `mac`)
    expect(peer?.agentAccounts?.claude.profiles[0]!.usage).toEqual(usage(fresh, 62))
  })

  it(`with no newer read anywhere, the old numbers are stored stale`, async () => {
    h.state.usageRows = []
    await beat(accounts(`mac`, old, 100))
    const own = written().find((set) => set.agentAccounts)
    expect(own?.agentAccounts?.claude.profiles[0]!.usage).toEqual({ ...usage(old, 100), stale: true })
  })
})

describe(`devices.latestVersions`, () => {
  it(`returns the desktop/cli latest hints`, async () => {
    const result = await caller.latestVersions()
    expect(result).toEqual({ desktop: `0.9.0`, cli: `0.9.0` })
  })
})

describe(`devices.mine (#AOS-2)`, () => {
  const accounts = { claude: { profiles: [] } }

  it(`answers the caller's own rows only, with publicKey and agentAccounts`, async () => {
    // Two users' devices exist; the predicate keeps only the caller's computers (no agent-space rows).
    const all = [
      { userId: `actor`, deviceId: `dev-b`, label: `b-box`, kind: `server`, publicKey: null, agentAccounts: null },
      { userId: `other`, deviceId: `dev-x`, label: `a-theirs`, kind: `desktop`, publicKey: `cd`.repeat(32), agentAccounts: accounts },
      { userId: `actor`, deviceId: `dev-a`, label: `a-mac`, kind: `desktop`, publicKey: PROVEN_KEY, agentAccounts: accounts },
    ]
    const dialect = new PgDialect()
    // A first call captures the router's predicate; the second answers the
    // rows that predicate keeps (in label order, as `orderBy` asks).
    await caller.mine()
    const where = dialect.sqlToQuery(h.state.wheres[0] as never)
    expect(where.sql).toBe(`("devices"."user_id" = $1 and "devices"."space_host_id" is null)`)
    expect(where.params).toEqual([`actor`])
    h.state.selectRows = all
      .filter((row) => row.userId === where.params[0])
      .sort((a, b) => a.label.localeCompare(b.label))
      .map(({ userId: _userId, ...row }) => row)
    expect(await caller.mine()).toEqual([
      { deviceId: `dev-a`, label: `a-mac`, kind: `desktop`, publicKey: PROVEN_KEY, agentAccounts: accounts },
      { deviceId: `dev-b`, label: `b-box`, kind: `server`, publicKey: null, agentAccounts: {} },
    ])
  })

  it(`selects nothing beyond the five fields`, async () => {
    await caller.mine()
    expect(Object.keys(h.state.selectFields[0] as object).sort()).toEqual([`agentAccounts`, `deviceId`, `kind`, `label`, `publicKey`])
  })
})

describe(`devices.remove`, () => {
  const TEAM_A = `11111111-1111-4111-8111-111111111111`
  // FEED-159: ONE read, locked inside the transaction (no probe before it).
  const removeProbe = (...sharedTeamIds: string[]) => [
    [{ id: `row-1`, label: `box`, sharedTeamIds }],
  ]

  it(`deletes the row and records the removal (EXP-1417)`, async () => {
    h.state.selectQueue = removeProbe()
    const result = await caller.remove({ deviceId: `dev-1` })
    expect(result).toMatchObject({ ok: true })
    expect(h.state.deletes).toBe(1)
    expect(h.state.inserted).toEqual([expect.objectContaining({ userId: `actor`, deviceId: `dev-1`, signInRequired: true })])
  })

  it(`404s a device the caller does not have, instead of a silent success (EXP-1417)`, async () => {
    h.state.selectQueue = [[]]
    await expect(caller.remove({ deviceId: `dev-x` })).rejects.toMatchObject({ code: `NOT_FOUND` })
    expect(h.state.deletes).toBe(0)
  })

  it(`clears the voice settings that named it (#NEW-71: no FK)`, async () => {
    h.state.selectQueue = removeProbe()
    h.state.updates = []
    await caller.remove({ deviceId: `dev-1` })
    expect(h.state.updates).toHaveLength(1)
    expect(h.state.updates[0]!.set).toMatchObject({
      voiceDeviceId: null,
      wakeWord: false,
      meetingStartedAt: null,
    })
    // S-3: a bound push-to-talk key stays bound.
    expect(h.state.updates[0]!.set).not.toHaveProperty(`pttShortcut`)
  })

  it(`acts like an unshare: ends the hosted runs after commit and disarms the agents (FEED-155)`, async () => {
    h.state.selectQueue = removeProbe(TEAM_A)
    let deletesWhenEnded = -1
    h.foreignHostedSessionIds.mockResolvedValue([`s-1`])
    h.endHostedSessions.mockImplementation(async () => {
      deletesWhenEnded = h.state.deletes
      return [`s-1`]
    })
    await caller.remove({ deviceId: `dev-1` })
    expect(h.foreignHostedSessionIds).toHaveBeenCalledWith(expect.anything(), `actor`, TEAM_A, [`dev-1`])
    expect(h.pauseDeviceTriggers).toHaveBeenCalledWith(expect.anything(), [TEAM_A], `dev-1`)
    expect(h.endHostedSessions).toHaveBeenCalledWith([`s-1`], {
      actorId: `actor`,
      deviceLabel: `box`,
      cause: `removed`,
    })
    expect(deletesWhenEnded).toBe(1)
  })

  it(`leaves the agents armed in a team the device owner owns`, async () => {
    h.state.selectQueue = removeProbe(TEAM_A)
    h.getTeamMember.mockResolvedValue({ role: `owner` })
    await caller.remove({ deviceId: `dev-1` })
    expect(h.pauseDeviceTriggers).not.toHaveBeenCalled()
  })

  it(`reads the shares it disarms inside the transaction, never before it (FEED-159)`, async () => {
    h.state.selectQueue = removeProbe(TEAM_A)
    const order: string[] = []
    const realSelect = h.db.select
    const realTransaction = h.db.transaction
    h.db.select = (() => {
      order.push(`select`)
      return realSelect()
    }) as typeof h.db.select
    h.db.transaction = (async (fn: (tx: unknown) => Promise<unknown>) => {
      order.push(`transaction`)
      return realTransaction(fn)
    }) as typeof h.db.transaction
    try {
      await caller.remove({ deviceId: `dev-1` })
    } finally {
      h.db.select = realSelect
      h.db.transaction = realTransaction
    }
    expect(order[0]).toBe(`transaction`)
    expect(h.pauseDeviceTriggers).toHaveBeenCalledWith(expect.anything(), [TEAM_A], `dev-1`)
  })
})

describe(`devices.register — the cloud kind (#EXP-2363)`, () => {
  const guest = devicesRouter.createCaller({
    session: { user: { id: `actor`, name: `Actor`, email: `a@example.com` }, session: { id: `sid-1` } },
    db: h.db,
    request: new Request(`http://localhost/`),
  } as never)

  it(`refuses \`cloud\` from a session no cloud device's token made, and writes nothing`, async () => {
    cloud.ofSession.mockResolvedValue(null)
    await expect(
      guest.register({ doctor: DOCTOR, deviceId: `vm-1`, label: `vm`, kind: `cloud` })
    ).rejects.toMatchObject({ code: `FORBIDDEN`, message: `Only a cloud device registers as cloud` })
    expect(cloud.ofSession).toHaveBeenCalledWith(h.db, `actor`, `sid-1`)
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`a cloud token's session registers \`cloud\` whatever it claims and links the cloud device`, async () => {
    cloud.ofSession.mockResolvedValue(`cd-1`)
    h.state.insertReturning = [[{ id: `row-9`, launchDefaults: null, launchDefaultsUpdatedAt: null }]]
    const result = await guest.register({ doctor: DOCTOR, deviceId: `vm-1`, label: `vm`, kind: `server` })
    expect(result).toMatchObject({ ok: true })
    expect(h.state.inserted[0]).toMatchObject({ deviceId: `vm-1`, kind: `cloud` })
    expect(h.state.upserts[0]).toMatchObject({ set: { kind: `cloud` } })
    expect(cloud.link).toHaveBeenCalledWith(h.db, `cd-1`, `row-9`)
  })

  it(`an ordinary sign-in keeps its claimed kind and links nothing`, async () => {
    cloud.ofSession.mockResolvedValue(null)
    await guest.register({ doctor: DOCTOR, deviceId: `box-1`, label: `box`, kind: `server` })
    expect(h.state.inserted[0]).toMatchObject({ kind: `server` })
    expect(cloud.link).not.toHaveBeenCalled()
  })
})

describe(`devices.register — removal + key (EXP-1417, FEED-154)`, () => {
  it(`refuses a non-launch register of a removed machine and writes nothing`, async () => {
    signIns.admit.mockResolvedValue({ admitted: false, ended: false })
    const result = await caller.register({ doctor: DOCTOR, deviceId: `dev-1`, label: `box`, kind: `server` })
    expect(result).toMatchObject({ ok: false, removed: true })
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`a launch register asks as one and registers`, async () => {
    const result = await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `box`,
      kind: `server`,
      launch: true,
    })
    expect(result).toMatchObject({ ok: true, removed: false })
    expect(signIns.admit).toHaveBeenCalledWith(expect.anything(), { userId: `actor`, deviceId: `dev-1` }, undefined, true)
    expect(h.state.inserted).toHaveLength(1)
    // FEED-159: every register records the first-seen account (insert-or-ignore).
    expect(h.state.firstSeen).toEqual([{ deviceId: `dev-1`, userId: `actor` }])
  })

  it(`logs how far the clock of a device whose proof is out of date is off (FEED-159)`, async () => {
    const warn = vi.spyOn(console, `warn`).mockImplementation(() => {})
    try {
      const ahead = new Date(Date.now() + 60 * 60 * 1000).toISOString()
      const result = await caller.register({
        doctor: DOCTOR,
        deviceId: `dev-1`,
        label: `box`,
        kind: `server`,
        key: { publicKey: `ab`.repeat(32), signedAt: ahead, signature: `cd`.repeat(64) },
      })
      expect(result).toMatchObject({ ok: true, keyAccepted: false })
      expect(warn).toHaveBeenCalledWith(expect.stringMatching(/dev-1: its clock is 3[56]\d{5} ms ahead of the server's/))
    } finally {
      warn.mockRestore()
    }
  })

  it(`stores no key for a proof that does not verify`, async () => {
    const result = await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `box`,
      kind: `server`,
      key: { publicKey: `ab`.repeat(32), signedAt: new Date().toISOString(), signature: `cd`.repeat(64) },
    })
    expect(result).toMatchObject({ ok: true, keyAccepted: false })
    expect(h.state.inserted[0]).toMatchObject({ publicKey: null })
  })
})

// EXP-432: sharing a server device with a team.
describe(`devices.setShared`, () => {
  it(`shares an own server device with a team the caller belongs to`, async () => {
    h.state.selectQueue = sharedProbe()
    const result = await caller.setShared({
      deviceId: `dev-1`,
      teamId: `11111111-1111-4111-8111-111111111111`,
      shared: true,
    })
    expect(result).toMatchObject({ ok: true })
    expect(h.assertTeamMember).toHaveBeenCalledWith(
      `actor`,
      `11111111-1111-4111-8111-111111111111`
    )
    expect(h.state.updates[0]?.set).toMatchObject({
      sharedTeamIds: [`11111111-1111-4111-8111-111111111111`],
    })
  })

  it(`a share with ANY team stops a running meeting (meeting.json SHARING); a withdrawal does not`, async () => {
    h.state.selectQueue = sharedProbe()
    await caller.setShared({ deviceId: `dev-1`, teamId: `11111111-1111-4111-8111-111111111111`, shared: true })
    expect(h.stopMeetingUnlessPrivate).toHaveBeenCalledWith(h.db, `actor`)
    h.stopMeetingUnlessPrivate.mockClear()
    h.state.selectQueue = sharedProbe(`11111111-1111-4111-8111-111111111111`)
    await caller.setShared({ deviceId: `dev-1`, teamId: null, shared: false })
    expect(h.stopMeetingUnlessPrivate).not.toHaveBeenCalled()
  })

  it(`writes nothing over a set that changed before the lock (#EXP-2956)`, async () => {
    h.state.selectQueue = [sharedProbe()[0]!, [{ sharedTeamIds: [`22222222-2222-4222-8222-222222222222`] }]]
    await expect(
      caller.setShared({ deviceId: `dev-1`, teamId: `11111111-1111-4111-8111-111111111111`, shared: true })
    ).rejects.toMatchObject({ code: `CONFLICT` })
    expect(h.state.updates).toHaveLength(0)
  })

  it(`clears the share with teamId: null without a membership check`, async () => {
    h.state.selectQueue = sharedProbe()
    const result = await caller.setShared({
      deviceId: `dev-1`,
      teamId: null,
      shared: false,
    })
    expect(result).toMatchObject({ ok: true })
    expect(h.assertTeamMember).not.toHaveBeenCalled()
    expect(h.state.updates[0]?.set).toMatchObject({ sharedTeamIds: [] })
  })

  // #EXP-2305: a desktop app shares like a server; it proves no machine key
  // yet, so a keyless desktop row shares while no CLI key is pinned.
  it(`shares a keyless desktop row (#EXP-2305)`, async () => {
    h.state.selectQueue = [
      [{ id: `row-1`, kind: `desktop`, label: `mint`, sharedTeamIds: [], publicKey: null, pinnedKey: null, sandbox: false, sandboxDecidedAt: null }],
      [{ sharedTeamIds: [] }],
    ]
    await caller
      .setShared({ deviceId: `dev-1`, teamId: `11111111-1111-4111-8111-111111111111`, shared: true })
      .catch(() => null)
    expect(h.state.updates.length).toBeGreaterThan(0)
  })

  it(`refuses a keyless desktop row when a CLI key is pinned for its machine id (#EXP-2305)`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, kind: `desktop`, label: `mint`, sharedTeamIds: [], publicKey: null, pinnedKey: `ab`.repeat(32) }]]
    await expect(
      caller.setShared({ deviceId: `dev-1`, teamId: `11111111-1111-4111-8111-111111111111`, shared: true })
    ).rejects.toMatchObject({ code: `PRECONDITION_FAILED`, message: `Update Exponential on this machine to share it` })
    expect(h.state.updates).toHaveLength(0)
  })

  it(`refuses to share a row that never proved the machine key (FEED-154)`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, kind: `server`, label: `box`, sharedTeamIds: [], publicKey: null, pinnedKey: null }]]
    await expect(
      caller.setShared({ deviceId: `dev-1`, teamId: `11111111-1111-4111-8111-111111111111`, shared: true })
    ).rejects.toMatchObject({ code: `PRECONDITION_FAILED`, message: `Update Exponential on this machine to share it` })
    expect(h.state.updates).toHaveLength(0)
  })

  it(`refuses to share when another account's key is pinned for the machine (FEED-154)`, async () => {
    h.state.selectQueue = [
      [{ id: `row-1`, kind: `server`, label: `box`, sharedTeamIds: [], publicKey: `ab`.repeat(32), pinnedKey: `ef`.repeat(32) }],
    ]
    await expect(
      caller.setShared({ deviceId: `dev-1`, teamId: `11111111-1111-4111-8111-111111111111`, shared: true })
    ).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
    expect(h.state.updates).toHaveLength(0)
  })

  it(`withdraws without a key proof`, async () => {
    h.state.selectQueue = [
      [{ id: `row-1`, kind: `server`, label: `box`, sharedTeamIds: [`11111111-1111-4111-8111-111111111111`], publicKey: null, pinnedKey: null }],
      [{ sharedTeamIds: [`11111111-1111-4111-8111-111111111111`] }],
    ]
    await caller.setShared({ deviceId: `dev-1`, teamId: null, shared: false })
    expect(h.state.updates[0]?.set).toMatchObject({ sharedTeamIds: [] })
  })

  it(`rejects a deviceId the caller does not own`, async () => {
    h.state.selectQueue = [[]]
    await expect(
      caller.setShared({
        deviceId: `foreign-dev`,
        teamId: `11111111-1111-4111-8111-111111111111`,
        shared: true,
      })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
  })
})

// FEED-33: the share is a SET of teams; the toggle form moves one team in or
// out of it and the row write is the sorted, deduped result.
describe(`devices.setShared — toggle form`, () => {
  const TEAM_A = `11111111-1111-4111-8111-111111111111`
  const TEAM_B = `22222222-2222-4222-8222-222222222222`
  const TEAM_C = `33333333-3333-4333-8333-333333333333`

  it(`adds a team to an existing share (membership-checked, sorted, nothing ended)`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_B)
    const result = await caller.setShared({
      deviceId: `dev-1`,
      teamId: TEAM_A,
      shared: true,
    })
    expect(result).toMatchObject({ ok: true })
    expect(h.assertTeamMember).toHaveBeenCalledTimes(1)
    expect(h.assertTeamMember).toHaveBeenCalledWith(`actor`, TEAM_A)
    expect(h.state.updates).toHaveLength(1)
    expect(h.state.updates[0]?.set).toMatchObject({
      sharedTeamIds: [TEAM_A, TEAM_B],
    })
    expect(h.foreignHostedSessionIds).not.toHaveBeenCalled()
  })

  it(`removes ONE team, keeps the others, and ends only that team's hosted runs`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A, TEAM_B, TEAM_C)
    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_B, shared: false })
    expect(h.assertTeamMember).not.toHaveBeenCalled()
    expect(h.state.updates[0]?.set).toMatchObject({
      sharedTeamIds: [TEAM_A, TEAM_C],
    })
    // The revoked team's triggers are paused (device owner is a plain
    // member there), and only its foreign runs on this box die.
    expect(h.getTeamMember).toHaveBeenCalledWith(`actor`, TEAM_B)
    expect(h.pauseDeviceTriggers).toHaveBeenCalledWith(
      expect.anything(),
      [TEAM_B],
      `dev-1`
    )
    expect(h.foreignHostedSessionIds).toHaveBeenCalledTimes(1)
    expect(h.foreignHostedSessionIds).toHaveBeenCalledWith(expect.anything(), `actor`,
      TEAM_B,
      [`dev-1`]
    )
  })

  it(`is idempotent: re-adding a shared team or removing an unshared one changes nothing`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A)
    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_A, shared: true })
    expect(h.state.updates[0]?.set).toMatchObject({ sharedTeamIds: [TEAM_A] })
    expect(h.assertTeamMember).not.toHaveBeenCalled()
    expect(h.foreignHostedSessionIds).not.toHaveBeenCalled()

    h.state.updates.length = 0
    h.state.selectQueue = sharedProbe(TEAM_A)
    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_B, shared: false })
    expect(h.state.updates[0]?.set).toMatchObject({ sharedTeamIds: [TEAM_A] })
    expect(h.foreignHostedSessionIds).not.toHaveBeenCalled()
  })

  it(`rejects the toggle form without a teamId`, async () => {
    await expect(
      caller.setShared({ deviceId: `dev-1`, teamId: null, shared: true })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(h.state.updates).toHaveLength(0)
  })

  it(`clears the whole set and ends every dropped team's runs`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A, TEAM_B)
    await caller.setShared({ deviceId: `dev-1`, teamId: null, shared: false })
    expect(h.state.updates[0]?.set).toMatchObject({ sharedTeamIds: [] })
    expect(h.foreignHostedSessionIds).toHaveBeenCalledTimes(2)
    expect(h.foreignHostedSessionIds).toHaveBeenCalledWith(expect.anything(), `actor`, TEAM_A, [`dev-1`])
    expect(h.foreignHostedSessionIds).toHaveBeenCalledWith(expect.anything(), `actor`, TEAM_B, [`dev-1`])
  })
})

describe(`nextSharedTeamIds`, () => {
  it(`sorts and dedupes both directions`, () => {
    expect(nextSharedTeamIds([`b`, `a`], { teamId: `c`, shared: true })).toEqual([`a`, `b`, `c`])
    expect(nextSharedTeamIds([`b`, `a`, `a`], { teamId: `a`, shared: true })).toEqual([`a`, `b`])
    expect(nextSharedTeamIds([`b`, `a`, `a`], { teamId: `a`, shared: false })).toEqual([`b`])
    expect(nextSharedTeamIds([`b`, `a`], { teamId: null, shared: false })).toEqual([])
  })
})

// EXP-622: the caller's default machine — at most one true row per user.
describe(`devices.setDefault`, () => {
  it(`clears the caller's other defaults before flagging this row`, async () => {
    h.state.selectQueue = [[{ id: `row-1` }]]
    const result = await caller.setDefault({
      deviceId: `dev-1`,
      isDefault: true,
    })
    expect(result).toMatchObject({ ok: true })
    expect(h.state.updates).toHaveLength(2)
    expect(h.state.updates[0]?.set).toMatchObject({ isDefault: false })
    expect(h.state.updates[1]?.set).toMatchObject({ isDefault: true })
  })

  it(`clearing touches only this row`, async () => {
    h.state.selectQueue = [[{ id: `row-1` }]]
    const result = await caller.setDefault({
      deviceId: `dev-1`,
      isDefault: false,
    })
    expect(result).toMatchObject({ ok: true })
    expect(h.state.updates).toHaveLength(1)
    expect(h.state.updates[0]?.set).toMatchObject({ isDefault: false })
  })

  it(`rejects a deviceId the caller does not own`, async () => {
    h.state.selectQueue = [[]]
    await expect(
      caller.setDefault({ deviceId: `foreign-dev`, isDefault: true })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
    expect(h.state.updates).toHaveLength(0)
  })
})

// EXP-924: the owner-picked display icon, from the device set only.
describe(`devices.setIcon`, () => {
  it(`stores a device-set icon and resets with null`, async () => {
    await caller.setIcon({ deviceId: `dev-1`, icon: `os-linux` })
    await caller.setIcon({ deviceId: `dev-1`, icon: null })
    expect(h.state.updates.map((u) => u.set)).toMatchObject([
      { icon: `os-linux` },
      { icon: null },
    ])
  })

  it(`rejects a board-set icon`, async () => {
    await expect(
      // @ts-expect-error — `rocket` is a board icon, not a device icon.
      caller.setIcon({ deviceId: `dev-1`, icon: `rocket` })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(h.state.updates).toHaveLength(0)
  })
})

// EXP-445: withdrawing a share ends the teammate runs it was the consent for.
describe(`devices.setShared — kill fan-out`, () => {
  const TEAM_A = `11111111-1111-4111-8111-111111111111`
  const TEAM_B = `22222222-2222-4222-8222-222222222222`

  it(`reads the hosted set BEFORE the write and ends it after commit (FEED-149)`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A)
    // The set is read in the share write's transaction, under the machine's
    // lock and before shared_team_ids moves, so no other account's share can
    // change who hosts it in between; the end runs after the write and the
    // agent pause have committed.
    let updatesWhenRead = -1
    let updatesWhenEnded = -1
    let pausesWhenEnded = -1
    h.foreignHostedSessionIds.mockImplementation(async () => {
      updatesWhenRead = h.state.updates.length
      return [`s-1`]
    })
    h.endHostedSessions.mockImplementation(async () => {
      updatesWhenEnded = h.state.updates.length
      pausesWhenEnded = h.pauseDeviceTriggers.mock.calls.length
      return []
    })

    await caller.setShared({ deviceId: `dev-1`, teamId: null, shared: false })

    expect(h.foreignHostedSessionIds).toHaveBeenCalledWith(expect.anything(), `actor`, TEAM_A, [`dev-1`])
    expect(h.endHostedSessions).toHaveBeenCalledWith([`s-1`], {
      actorId: `actor`,
      deviceLabel: `box`,
      cause: `unshared`,
    })
    expect(updatesWhenRead).toBe(0)
    expect(updatesWhenEnded).toBe(1)
    expect(pausesWhenEnded).toBe(1)
  })

  it(`ends the OLD team's sessions when its share is withdrawn (toggle form)`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A, TEAM_B)

    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_A, shared: false })

    expect(h.state.updates[0]?.set).toMatchObject({ sharedTeamIds: [TEAM_B] })
    // Device-scoped since EXP-560 — only this machine's foreign runs die.
    expect(h.foreignHostedSessionIds).toHaveBeenCalledWith(expect.anything(), `actor`,
      TEAM_A,
      [`dev-1`]
    )
  })

  // Adding a team never revokes one, so the other teams' runs live on.
  it(`adding another team ends nothing`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A)

    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_B, shared: true })

    expect(h.state.updates[0]?.set).toMatchObject({
      sharedTeamIds: [TEAM_A, TEAM_B],
    })
    expect(h.foreignHostedSessionIds).not.toHaveBeenCalled()
  })

  it(`ends nothing on a first share (private → team)`, async () => {
    h.state.selectQueue = sharedProbe()

    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_A, shared: true })

    expect(h.foreignHostedSessionIds).not.toHaveBeenCalled()
  })

  it(`ends nothing on a same-team re-share`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A)

    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_A, shared: true })

    expect(h.foreignHostedSessionIds).not.toHaveBeenCalled()
  })
})

// EXP-530 follow-up: withdrawing a share must also stop the teammate-created
// triggers bound to this device — the device self-selects triggers off
// Electric, and the toggle is owner-only.
describe(`devices.setShared — trigger pause`, () => {
  const TEAM_A = `11111111-1111-4111-8111-111111111111`
  const TEAM_B = `22222222-2222-4222-8222-222222222222`

  it(`pauses the old team's triggers when the share is cleared`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A)

    await caller.setShared({ deviceId: `dev-1`, teamId: null, shared: false })

    expect(h.getTeamMember).toHaveBeenCalledWith(`actor`, TEAM_A)
    expect(h.pauseDeviceTriggers).toHaveBeenCalledWith(
      expect.anything(),
      [TEAM_A],
      `dev-1`
    )
  })

  it(`pauses the old team's triggers when its share is withdrawn (toggle form)`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A, TEAM_B)

    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_A, shared: false })

    expect(h.getTeamMember).toHaveBeenCalledWith(`actor`, TEAM_A)
    expect(h.pauseDeviceTriggers).toHaveBeenCalledWith(
      expect.anything(),
      [TEAM_A],
      `dev-1`
    )
  })

  // Adding a team revokes none, so no trigger is disarmed.
  it(`leaves triggers alone when another team is added`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A)

    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_B, shared: true })

    expect(h.getTeamMember).not.toHaveBeenCalled()
    expect(h.state.updates).toHaveLength(1)
    expect(h.pauseDeviceTriggers).not.toHaveBeenCalled()
    expect(h.state.updates[0]?.set).toMatchObject({
      sharedTeamIds: [TEAM_A, TEAM_B],
    })
  })

  it(`leaves triggers alone when the device owner OWNS the old team`, async () => {
    h.state.selectQueue = sharedProbe(TEAM_A)
    h.getTeamMember.mockResolvedValue({ role: `owner` })

    await caller.setShared({ deviceId: `dev-1`, teamId: null, shared: false })

    expect(h.state.updates).toHaveLength(1)
    expect(h.pauseDeviceTriggers).not.toHaveBeenCalled()
  })

  it(`touches nothing on a first share or a same-team re-share`, async () => {
    h.state.selectQueue = sharedProbe()
    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_A, shared: true })
    expect(h.state.updates).toHaveLength(1)
    expect(h.pauseDeviceTriggers).not.toHaveBeenCalled()

    h.state.updates = []
    h.state.updateReturning = [[{ id: `row-1` }]]
    h.state.selectQueue = sharedProbe(TEAM_A)
    await caller.setShared({ deviceId: `dev-1`, teamId: TEAM_A, shared: true })
    expect(h.state.updates).toHaveLength(1)
    expect(h.pauseDeviceTriggers).not.toHaveBeenCalled()
    expect(h.getTeamMember).not.toHaveBeenCalled()
  })
})

// EXP-481: server-authoritative launch defaults.
describe(`devices.setLaunchDefaults`, () => {
  const deviceRow = (over: Record<string, unknown> = {}) => [
    [
      {
        id: `row-1`,
        caps: [`actions`, `worktrees`, `launch-defaults`, `resume`],
        launchDefaults: null,
        launchDefaultsUpdatedAt: null,
        ...over,
      },
    ],
  ]

  it(`404s an unknown device`, async () => {
    h.state.selectQueue = [[]]
    await expect(
      caller.setLaunchDefaults({
        deviceId: `dev-x`,
        launchDefaults: { defaultAgent: `claude` },
      })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
  })

  it(`UI edit (no expectedUpdatedAt) writes unconditionally, clamps vocab, nudges`, async () => {
    h.state.selectQueue = deviceRow()
    const wire = {
      defaultAgent: `codex`,
      agents: {
        claude: { model: `fable`, ultracode: true },
        // Invalid model + unsupported toggle are dropped FIELD-wise; the
        // valid effort survives.
        codex: {
          model: `not-a-model`,
          effort: `high`,
          ultracode: true,
        },
      },
    }
    const result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: wire,
    })
    expect(result.ok).toBe(true)
    expect(result.conflict).toBeUndefined()
    expect(result.launchDefaults).toEqual({
      defaultAgent: `codex`,
      agents: {
        // #EXP-2306: an old client's ultracode is stripped, never stored.
        claude: { model: `fable` },
        codex: { effort: `high` },
      },
    })
    expect(result.launchDefaultsUpdatedAt).toEqual(expect.any(String))
    expect(result.txid).toBe(42)
    expect(h.state.updates[0]?.set).toMatchObject({
      launchDefaults: result.launchDefaults,
    })
    expect(h.relayPostNudge).toHaveBeenCalledWith(
      expect.anything(),
      `actor`,
      `dev-1`
    )
  })

  // #EXP-1899: a build without the `computer-use-switch` cap lets a session's
  // row win over its switch, so switching off clears its live sessions; a
  // build with the cap applies the gate itself and its rows stay.
  it(`switching computer use off clears the live sessions of a build without the gate`, async () => {
    const dropped = () => h.state.updates.filter((update) => (update.set as { computerUse?: boolean }).computerUse === false)
    h.state.selectQueue = [[{ id: `row-1`, caps: [], launchDefaults: { computerUse: true }, launchDefaultsUpdatedAt: null }]]
    await caller.setLaunchDefaults({ deviceId: `dev-1`, launchDefaults: { computerUse: false } })
    expect(dropped()).toHaveLength(1)

    h.state.updates.length = 0
    h.state.selectQueue = [[{ id: `row-1`, caps: [], launchDefaults: { computerUse: false }, launchDefaultsUpdatedAt: null }]]
    await caller.setLaunchDefaults({ deviceId: `dev-1`, launchDefaults: { computerUse: true } })
    expect(dropped()).toHaveLength(0)

    h.state.updates.length = 0
    h.state.selectQueue = [
      [{ id: `row-1`, caps: [`computer-use-switch`], launchDefaults: { computerUse: true }, launchDefaultsUpdatedAt: null }],
    ]
    await caller.setLaunchDefaults({ deviceId: `dev-1`, launchDefaults: { computerUse: false } })
    expect(dropped()).toHaveLength(0)
  })

  // NEW-67: `voice` left launch_defaults for user_voice_settings; an older
  // client that still sends it has the key dropped, never a 400.
  it(`drops a voice key an older client still sends`, async () => {
    h.state.selectQueue = deviceRow()
    const result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, voice: { speakReplies: true } } as never,
    })
    expect(result.launchDefaults).toEqual({ computerUse: true })
  })

  it(`device push with a stale stamp gets conflict + the server copy`, async () => {
    const serverCopy = { defaultAgent: `claude` }
    h.state.selectQueue = deviceRow({
      launchDefaults: serverCopy,
      launchDefaultsUpdatedAt: new Date(`2026-08-10T10:00:00Z`),
    })
    const result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { defaultAgent: `codex` },
      expectedUpdatedAt: null,
    })
    expect(result).toMatchObject({
      ok: false,
      conflict: true,
      launchDefaults: serverCopy,
      launchDefaultsUpdatedAt: `2026-08-10T10:00:00.000Z`,
    })
    expect(h.state.updates).toHaveLength(0)
    expect(h.relayPostNudge).not.toHaveBeenCalled()
  })

  it(`device push with the matching stamp wins`, async () => {
    h.state.selectQueue = deviceRow({
      launchDefaults: { defaultAgent: `claude` },
      launchDefaultsUpdatedAt: new Date(`2026-08-10T10:00:00Z`),
    })
    const result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { defaultAgent: `codex` },
      expectedUpdatedAt: `2026-08-10T10:00:00.000Z`,
    })
    expect(result.ok).toBe(true)
    expect(result.launchDefaults).toEqual({ defaultAgent: `codex` })
  })

  it(`tolerates 0.14.10's explicit-null toggles on a device push (EXP-495)`, async () => {
    h.state.selectQueue = deviceRow()
    const wire = {
      defaultAgent: `codex`,
      agents: {
        codex: { model: ``, effort: ``, ultracode: null, planMode: false },
      },
    }
    const result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: wire,
      expectedUpdatedAt: null,
    })
    expect(result.ok).toBe(true)
    expect(JSON.stringify(result.launchDefaults)).not.toContain(`null`)
    expect(result.launchDefaults).toEqual({
      defaultAgent: `codex`,
      agents: { codex: { effort: `` } },
    })
  })

  // EXP-1082 §6: the auto-rotate seam — a boolean passes, an absent key or
  // an explicit null clears it (compat round 26: nothing is carried).
  it(`passes autoRotateAccounts through and clears it when the save omits the KEY`, async () => {
    h.state.selectQueue = deviceRow()
    let result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { agents: { claude: { model: `fable`, autoRotateAccounts: true } } },
    })
    expect(result.launchDefaults).toEqual({
      agents: { claude: { model: `fable`, autoRotateAccounts: true } },
    })

    const stored = { agents: { claude: { model: `fable`, autoRotateAccounts: true } } }
    h.state.selectQueue = deviceRow({ launchDefaults: stored })
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { agents: { claude: { model: `opus` } } },
    })
    expect(result.launchDefaults).toEqual({ agents: { claude: { model: `opus` } } })

    h.state.selectQueue = deviceRow({ launchDefaults: stored })
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { agents: { claude: { model: `opus`, autoRotateAccounts: false } } },
    })
    expect(result.launchDefaults).toEqual({
      agents: { claude: { model: `opus`, autoRotateAccounts: false } },
    })

    h.state.selectQueue = deviceRow({ launchDefaults: stored })
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { agents: { claude: { model: `opus`, autoRotateAccounts: null } } },
    })
    expect(result.launchDefaults).toEqual({ agents: { claude: { model: `opus` } } })
  })

  // Compat round 26: a save REPLACES the stored object. Every client at the
  // version floors sends every key it knows, so an ABSENT key is a clear —
  // nothing stored rides along any more (subagentModel, autoRotateAccounts,
  // a legacy `workflow` key) — except `defaultAgent` (EXP-1158, below).
  it(`carries nothing stored forward when the save omits a KEY`, async () => {
    h.state.selectQueue = deviceRow({
      launchDefaults: {
        defaultAgent: `claude`,
        agents: { claude: { model: `fable`, subagentModel: `sonnet`, autoRotateAccounts: false } },
        workflow: { model: `opus`, strongModel: `fable` },
      },
      launchDefaultsUpdatedAt: new Date(`2026-09-18T10:00:00Z`),
    })
    const result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: {
        defaultAgent: `claude`,
        agents: { claude: { model: `opus`, effort: `high` } },
      },
    })
    expect(result.ok).toBe(true)
    expect(result.launchDefaults).toEqual({
      defaultAgent: `claude`,
      agents: { claude: { model: `opus`, effort: `high` } },
    })
    expect(h.state.updates[0]?.set).toMatchObject({
      launchDefaults: result.launchDefaults,
    })
  })

  // #EXP-1734: the thread and subagent model settings are gone; a shipped
  // device still sending them keeps working, the keys are dropped.
  it(`ignores an old device's subagentModel and threadModel`, async () => {
    h.state.selectQueue = deviceRow()
    const result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: {
        agents: {
          claude: { model: `opus`, subagentModel: `haiku`, threadModel: `haiku` },
          codex: { model: `gpt-6-luna`, threadModel: `gpt-5.6-luna` },
        },
      } as never,
    })
    expect(result.launchDefaults).toEqual({
      agents: { claude: { model: `opus` }, codex: { model: `gpt-6-luna` } },
    })
  })

  it(`clamps the genUI model + fallback (genui-model.json) and clears them on omission`, async () => {
    h.state.selectQueue = deviceRow()
    let result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { genuiModel: `opus`, genuiFallback: `off` },
    })
    expect(result.launchDefaults).toEqual({ genuiModel: `opus`, genuiFallback: `off` })

    h.state.selectQueue = deviceRow()
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { genuiModel: `off`, genuiFallback: `fable` },
    })
    expect(result.launchDefaults).toEqual({})

    h.state.selectQueue = deviceRow()
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { genuiModel: `local:ui.2b` },
    })
    expect(result.launchDefaults).toEqual({ genuiModel: `local:ui.2b` })

    h.state.selectQueue = deviceRow({ launchDefaults: { genuiModel: `haiku`, genuiFallback: `opus` } })
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true },
    })
    expect(result.launchDefaults).toEqual({ computerUse: true })
  })

  // Owner 2026-12-21: an old client still offering Sonnet saves Opus (5.6).
  it(`saves a retired sonnet pick in every model key as opus`, async () => {
    h.state.selectQueue = deviceRow()
    const result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: {
        computerUse: true,
        computerUseModel: `sonnet`,
        genuiModel: `sonnet`,
        genuiFallback: `sonnet`,
        agents: { claude: { model: `sonnet`, effort: `high` } },
      },
    })
    expect(result.launchDefaults).toEqual({
      computerUse: true,
      computerUseModel: `opus`,
      genuiModel: `opus`,
      genuiFallback: `opus`,
      agents: { claude: { model: `opus`, effort: `high` } },
    })
  })

  it(`clamps computerUseModel to the contract and clears it on omission`, async () => {
    h.state.selectQueue = deviceRow()
    let result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, computerUseModel: `opus` },
    })
    expect(result.launchDefaults).toEqual({
      computerUse: true,
      computerUseModel: `opus`,
    })

    h.state.selectQueue = deviceRow()
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, computerUseModel: `gpt-5.6-sol` },
    })
    expect(result.launchDefaults).toEqual({ computerUse: true })

    // THE model vocabulary (codingModel) includes haiku, the default.
    h.state.selectQueue = deviceRow()
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, computerUseModel: `haiku` },
    })
    expect(result.launchDefaults).toEqual({ computerUse: true, computerUseModel: `haiku` })

    const stored = { computerUse: true, computerUseModel: `opus` }
    h.state.selectQueue = deviceRow({ launchDefaults: stored })
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { agents: { claude: { model: `fable` } } },
    })
    expect(result.launchDefaults).toEqual({
      agents: { claude: { model: `fable` } },
    })

    h.state.selectQueue = deviceRow({ launchDefaults: stored })
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, computerUseModel: null },
    })
    expect(result.launchDefaults).toEqual({ computerUse: true })
    expect(JSON.stringify(result.launchDefaults)).not.toContain(`null`)
  })

  it(`carries the work screen forward: absent keeps, null clears (NEW-59, #FEED-161)`, async () => {
    const uuid = `37D8832A-2D66-02CA-B9F7-8F30A301B230`
    h.state.selectQueue = deviceRow()
    let result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, computerUseDisplayId: uuid },
    })
    expect(result.launchDefaults).toEqual({ computerUse: true, computerUseDisplayId: uuid })

    // #FEED-164: the length counts code points like the device's Rust
    // (`chars()`): 128 astral characters (256 UTF-16 units) fit.
    const astral = `𝔸`.repeat(128)
    h.state.selectQueue = deviceRow()
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, computerUseDisplayId: astral },
    })
    expect(result.launchDefaults).toEqual({ computerUse: true, computerUseDisplayId: astral })

    // Outside 1..128 code points = a bad request, never a stored value.
    for (const bad of [``, `x`.repeat(129), `𝔸`.repeat(129)]) {
      h.state.selectQueue = deviceRow()
      await expect(
        caller.setLaunchDefaults({
          deviceId: `dev-1`,
          launchDefaults: { computerUse: true, computerUseDisplayId: bad },
        })
      ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    }

    // The number key of #1295 is gone: it is dropped, never stored.
    h.state.selectQueue = deviceRow()
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, computerUseDisplay: 2 } as never,
    })
    expect(result.launchDefaults).toEqual({ computerUse: true })

    const stored = { computerUse: true, computerUseDisplayId: `edid:0123456789abcdef` }
    h.state.selectQueue = deviceRow({ launchDefaults: stored })
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, computerUseModel: `opus` },
    })
    expect(result.launchDefaults).toEqual({
      computerUse: true,
      computerUseModel: `opus`,
      computerUseDisplayId: `edid:0123456789abcdef`,
    })

    // A new pick replaces the stored one.
    h.state.selectQueue = deviceRow({ launchDefaults: stored })
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, computerUseDisplayId: uuid },
    })
    expect(result.launchDefaults).toEqual({ computerUse: true, computerUseDisplayId: uuid })

    // An explicit null clears to Auto: the stored row carries no key.
    h.state.selectQueue = deviceRow({ launchDefaults: stored })
    result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { computerUse: true, computerUseDisplayId: null },
    })
    expect(result.launchDefaults).toEqual({ computerUse: true })
    expect(result.launchDefaults).not.toHaveProperty(`computerUseDisplayId`)
    expect(JSON.stringify(result.launchDefaults)).not.toContain(`null`)
  })

  it(`nudges regardless of registered caps (pre-EXP-481 frame parsers retired)`, async () => {
    h.state.selectQueue = deviceRow({ caps: [`actions`] })
    const result = await caller.setLaunchDefaults({
      deviceId: `dev-1`,
      launchDefaults: { defaultAgent: `claude` },
    })
    expect(result.ok).toBe(true)
    expect(h.relayPostNudge).toHaveBeenCalled()
  })
})

// EXP-481: worktree inventory reporting.
describe(`devices.reportWorktrees`, () => {
  const wt = (branch: string, over: Record<string, unknown> = {}) => ({
    repoFullName: `acme/api`,
    branch,
    dirty: `clean` as const,
    busy: false,
    ...over,
  })

  it(`404s an unregistered device`, async () => {
    h.state.selectQueue = [[]]
    await expect(
      caller.reportWorktrees({ deviceId: `dev-x`, worktrees: [] })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
  })

  it(`dedupes, upserts sorted, and deletes rows missing from the report`, async () => {
    h.state.selectQueue = [[{ id: `row-1` }]]
    const result = await caller.reportWorktrees({
      deviceId: `dev-1`,
      worktrees: [
        wt(`exp/EXP-2`, { issueIdentifier: `EXP-2`, agents: [`claude`] }),
        wt(`exp/EXP-1`),
        // Duplicate key — last one wins, single upsert.
        wt(`exp/EXP-2`, { dirty: `tracked`, busy: true }),
      ],
    })
    expect(result).toEqual({ ok: true })
    expect(h.state.inserted).toHaveLength(2)
    // Sorted by (repo, branch): EXP-1 before EXP-2.
    expect(h.state.inserted[0]).toMatchObject({ branch: `exp/EXP-1` })
    expect(h.state.inserted[1]).toMatchObject({
      branch: `exp/EXP-2`,
      dirty: `tracked`,
      busy: true,
    })
    // The not-in-report delete ran.
    expect(h.state.deletes).toBe(1)
  })

  it(`an empty report clears the device's rows`, async () => {
    h.state.selectQueue = [[{ id: `row-1` }]]
    await caller.reportWorktrees({ deviceId: `dev-1`, worktrees: [] })
    expect(h.state.inserted).toHaveLength(0)
    expect(h.state.deletes).toBe(1)
  })

  // EXP-849: same ALWAYS-CLAMP contract as `register` — a machine below the
  // version floor keeps reporting the retired `pi`, and the synced worktree
  // row must never carry an id the clients have no vocabulary for.
  it(`clamps a worktree's agents to the contract and keeps absent NULL`, async () => {
    h.state.selectQueue = [[{ id: `row-1` }]]
    await caller.reportWorktrees({
      deviceId: `dev-1`,
      worktrees: [
        wt(`exp/EXP-1`, { agents: [`claude`, `pi`] }),
        // Only the retired one: an EMPTY list, not a NULL (that means
        // "pre-marker worktree, any agent may resume").
        wt(`exp/EXP-2`, { agents: [`pi`] }),
        wt(`exp/EXP-3`),
      ],
    })
    expect(h.state.inserted[0]).toMatchObject({ agents: [`claude`] })
    expect(h.state.inserted[1]).toMatchObject({ agents: [] })
    expect(h.state.inserted[2]).toMatchObject({ agents: null })
  })

  it(`bounds the report at 256 rows`, async () => {
    const rows = Array.from({ length: 257 }, (_, i) => wt(`exp/EXP-${i}`))
    await expect(
      caller.reportWorktrees({ deviceId: `dev-1`, worktrees: rows })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })
})

// EXP-481: the owner→device command queue.
describe(`devices.createCommand / completeCommand / getCommand`, () => {
  const deviceProbe = () => [
    [{ id: `row-1`, caps: [`worktrees`, `launch-defaults`, `resume`] }],
  ]

  it(`queues a command, nudges, and returns the id`, async () => {
    h.state.selectQueue = [...deviceProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-9` }]]
    const result = await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_update`,
      agent: `claude`,
    })
    expect(result).toEqual({ id: `cmd-9` })
    expect(h.state.inserted[0]).toMatchObject({
      deviceRowId: `row-1`,
      userId: `actor`,
      kind: `agent_update`,
      payload: { agent: `claude` },
    })
    expect(h.relayPostNudge).toHaveBeenCalled()
  })

  // EXP-1060 (compat round 26): the remote worktree kinds are retired.
  it(`refuses the retired worktree kinds`, async () => {
    for (const kind of [`worktree_remove`, `worktree_prune`]) {
      h.state.selectQueue = deviceProbe()
      await expect(
        caller.createCommand({ deviceId: `dev-1`, kind } as never)
      ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    }
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`refuses a duplicate pending command that is an ACT`, async () => {
    h.state.selectQueue = [
      [{ id: `row-1`, caps: [`agent-login`] }],
      [{ id: `dup-1` }],
    ]
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login`,
        agent: `claude`,
      })
    ).rejects.toMatchObject({ code: `CONFLICT` })
    expect(h.state.inserted).toHaveLength(0)
  })

  // EXP-862: an agent update is a WISH — clicking it twice asks for the same
  // end state, so the pending row is reused instead of failing the mutation.
  it(`reuses the pending row for a duplicate agent update`, async () => {
    h.state.selectQueue = [...deviceProbe(), [{ id: `dup-1` }]]
    await expect(
      caller.createCommand({ deviceId: `dev-1`, kind: `agent_update`, agent: `claude` })
    ).resolves.toEqual({ id: `dup-1` })
    expect(h.state.inserted).toHaveLength(0)
  })

  // FEED-36: `update_now` rides the same queue.
  it(`queues update_now with an empty payload`, async () => {
    h.state.selectQueue = [[{ id: `row-1` }], []]
    h.state.insertReturning = [[{ id: `cmd-up` }]]
    const result = await caller.createCommand({
      deviceId: `dev-1`,
      kind: `update_now`,
    })
    expect(result).toEqual({ id: `cmd-up` })
    expect(h.state.inserted[0]).toMatchObject({
      deviceRowId: `row-1`,
      kind: `update_now`,
      payload: {},
    })
    expect(h.relayPostNudge).toHaveBeenCalled()
  })

  // `agent_update`: the agent CLI's own self-updater, run on the machine —
  // the payload names the agent, a repeat reuses the row. No cap: the
  // release min-version gate retires builds that cannot run it.
  it(`queues agent_update with the agent`, async () => {
    h.state.selectQueue = [...deviceProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-au` }]]
    const result = await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_update`,
      agent: `claude`,
    })
    expect(result).toEqual({ id: `cmd-au` })
    expect(h.state.inserted[0]).toMatchObject({
      deviceRowId: `row-1`,
      kind: `agent_update`,
      payload: { agent: `claude` },
    })
    expect(h.relayPostNudge).toHaveBeenCalled()
  })

  it(`agent_update needs an agent`, async () => {
    h.state.selectQueue = deviceProbe()
    await expect(
      caller.createCommand({ deviceId: `dev-1`, kind: `agent_update` })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`reuses the pending row for a duplicate agent_update`, async () => {
    h.state.selectQueue = [...deviceProbe(), [{ id: `dup-au` }]]
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_update`,
        agent: `claude`,
      })
    ).resolves.toEqual({ id: `dup-au` })
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`completeCommand transitions pending → done once; duplicates are tolerated`, async () => {
    h.state.updateReturning = [[{ id: `cmd-9` }], []]
    const first = await caller.completeCommand({
      commandId: `33333333-3333-4333-8333-333333333333`,
      ok: true,
      message: `Removed exp/EXP-1`,
    })
    expect(first).toEqual({ ok: true })
    expect(h.state.updates[0]?.set).toMatchObject({
      status: `done`,
      result: `Removed exp/EXP-1`,
    })
    // Redelivery races the first completion — second write finds no pending
    // row and reports ok:false instead of erroring.
    const second = await caller.completeCommand({
      commandId: `33333333-3333-4333-8333-333333333333`,
      ok: false,
    })
    expect(second).toEqual({ ok: false })
  })

  it(`getCommand is an owner-scoped point read`, async () => {
    h.state.selectQueue = [
      [
        {
          id: `cmd-9`,
          kind: `agent_update`,
          payload: { agent: `claude` },
          status: `done`,
          result: `Updated claude`,
          completedAt: new Date(`2026-08-11T10:00:00Z`),
          createdAt: new Date(`2026-08-11T09:59:00Z`),
        },
      ],
    ]
    const command = await caller.getCommand({
      commandId: `33333333-3333-4333-8333-333333333333`,
    })
    expect(command).toMatchObject({ id: `cmd-9`, status: `done` })

    h.state.selectQueue = [[]]
    await expect(
      caller.getCommand({ commandId: `33333333-3333-4333-8333-333333333333` })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
  })
})

// EXP-481: the heartbeat is the device's work pull.
describe(`devices.heartbeat — work pull (EXP-481)`, () => {
  const heartbeatRow = (over: Record<string, unknown> = {}) => [
    [
      {
        id: `row-1`,
        updateRequestedAt: null,
        launchDefaults: { defaultAgent: `codex` },
        launchDefaultsUpdatedAt: new Date(`2026-08-10T10:00:00Z`),
        ...over,
      },
    ],
  ]
  // The live-row response arm (the gone-row arm carries neither commands nor
  // defaults) — narrows the union for direct property assertions.
  type WorkPull = Extract<
    Awaited<ReturnType<typeof caller.heartbeat>>,
    { commands: unknown }
  >

  it(`carries the member's models per job, null without a row (#AOS-4)`, async () => {
    const beat = () => caller.heartbeat({ deviceId: `dev-1`, activeSessions: 0, defaultsSyncedAt: null })
    h.state.updateReturning = heartbeatRow()
    expect(await beat()).toMatchObject({ modelJobs: null })
    const row = { jobs: { interface: { kind: `off` } }, updatedAt: `2026-12-28T10:00:00.000Z` }
    storedModelJobs.mockResolvedValueOnce(row)
    h.state.updateReturning = heartbeatRow()
    expect(await beat()).toMatchObject({ modelJobs: row })
  })

  it(`delivers pending commands with every beat`, async () => {
    h.state.updateReturning = heartbeatRow()
    h.state.selectRows = [
      { id: `cmd-1`, kind: `agent_update`, payload: { agent: `claude` } },
    ]
    const result = (await caller.heartbeat({
      deviceId: `dev-1`,
      activeSessions: 0,
      defaultsSyncedAt: `2026-08-10T10:00:00.000Z`,
    })) as WorkPull
    expect(result.ok).toBe(true)
    expect(result.commands).toEqual([
      { id: `cmd-1`, kind: `agent_update`, payload: { agent: `claude` } },
    ])
  })

  it(`includes launch defaults ONLY when the device's stamp differs`, async () => {
    // Stale device stamp (null = never converged) → defaults included.
    h.state.updateReturning = heartbeatRow()
    const stale = (await caller.heartbeat({
      deviceId: `dev-1`,
      activeSessions: 0,
      defaultsSyncedAt: null,
    })) as WorkPull
    expect(stale.launchDefaults).toEqual({ defaultAgent: `codex` })
    expect(stale.launchDefaultsUpdatedAt).toBe(`2026-08-10T10:00:00.000Z`)

    // Converged stamp → steady-state response stays tiny.
    h.state.updateReturning = heartbeatRow()
    const converged = await caller.heartbeat({
      deviceId: `dev-1`,
      activeSessions: 0,
      defaultsSyncedAt: `2026-08-10T10:00:00.000Z`,
    })
    expect(converged).not.toHaveProperty(`launchDefaults`)
  })
})

// EXP-484: the machine's read-only per-agent auth + usage status.
describe(`agent status clamps (EXP-484)`, () => {
  const NOW = new Date(`2026-08-28T12:00:00.000Z`)

  it(`clamps accounts to contract agents and strips nulls`, () => {
    const out = clampAgentAccounts({
      claude: {
        signedIn: true,
        email: `danny@example.com`,
        plan: `Max`,
        checkedAt: `2026-08-28T11:59:00Z`,
      },
      // Explicit nulls (the EXP-495 shape) degrade field-wise.
      codex: { signedIn: false, email: null, plan: null, checkedAt: null },
      // Not a contract agent — dropped whole.
      aider: { signedIn: true, email: `x@y.z` },
    })
    expect(out).toEqual({
      claude: {
        signedIn: true,
        email: `danny@example.com`,
        plan: `Max`,
        checkedAt: `2026-08-28T11:59:00.000Z`,
      },
      codex: { signedIn: false },
    })
    expect(JSON.stringify(out)).not.toContain(`null`)
  })

  it(`drops an unparsable checkedAt instead of failing the write`, () => {
    expect(
      clampAgentAccounts({ codex: { signedIn: true, checkedAt: `yesterday` } })
    ).toEqual({ codex: { signedIn: true } })
  })

  // The install's CLI version rides the top-level row (the device settings'
  // per-agent Update control reads it); blank means absent, long is cut.
  it(`keeps the agent CLI version on the top-level row`, () => {
    expect(
      clampAgentAccounts({
        claude: { signedIn: true, version: `2.1.281` },
        codex: { signedIn: true, version: `` },
      })
    ).toEqual({
      claude: { signedIn: true, version: `2.1.281` },
      codex: { signedIn: true },
    })
    const long = clampAgentAccounts({
      claude: { signedIn: true, version: `9`.repeat(64) },
    })
    expect(long.claude?.version).toHaveLength(64)
  })

  // EXP-849: an agent outside contract `codingAgent` (a retired `pi` report
  // from an old build) is dropped, never stored.
  it(`drops an unknown agent`, () => {
    expect(clampAgentAccounts({ pi: { signedIn: true } })).toEqual({})
  })

  it(`rounds and clamps percent, caps windows, truncates key and label`, () => {
    const out = clampAgentUsage(
      {
        claude: {
          fetchedAt: `2026-08-28T11:55:00Z`,
          stale: null,
          windows: [
            { key: `session`, label: `5h`, percent: 41.6, resetsAt: null },
            { key: `weekly`, label: `Week`, percent: 137 },
            { key: `credits`, label: `Credits`, percent: -3 },
            { key: `x`.repeat(80), label: `y`.repeat(50), percent: 1 },
            // No key and no label — nothing to render.
            { percent: 5 },
            ...Array.from({ length: 12 }, (_, i) => ({
              key: `w${i}`,
              label: `W${i}`,
              percent: i,
            })),
          ],
        },
      },
      NOW
    )
    const windows = out.claude.windows
    expect(windows).toHaveLength(10)
    expect(windows[0]).toEqual({
      key: `session`,
      label: `5h`,
      percent: 42,
      resetsAt: null,
    })
    expect(windows[1].percent).toBe(100)
    expect(windows[2].percent).toBe(0)
    expect(windows[3].key).toHaveLength(64)
    expect(windows[3].label).toHaveLength(32)
    expect(out.claude.fetchedAt).toBe(`2026-08-28T11:55:00.000Z`)
    expect(out.claude.stale).toBe(false)
  })

  it(`falls back to the write time when the device sends no fetchedAt`, () => {
    const out = clampAgentUsage({ codex: { windows: [] } }, NOW)
    expect(out.codex.fetchedAt).toBe(NOW.toISOString())
  })

  it(`drops agents outside the contract`, () => {
    expect(clampAgentUsage({ aider: { windows: [] } }, NOW)).toEqual({})
  })
})

describe(`devices.register / heartbeat agent status (EXP-484)`, () => {
  const heartbeatRow = () => [
    [
      {
        id: `row-1`,
        updateRequestedAt: null,
        launchDefaults: null,
        launchDefaultsUpdatedAt: null,
      },
    ],
  ]

  it(`register stores the reported accounts`, async () => {
    await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `buildbox`,
      kind: `desktop`,
      agentAccounts: { claude: { signedIn: true, plan: `Max` } },
    })
    expect(h.state.inserted[0]).toMatchObject({
      agentAccounts: { claude: { signedIn: true, plan: `Max` } },
    })
    const upsert = h.state.upserts[0] as { set: Record<string, unknown> }
    expect(upsert.set.agentAccounts).toEqual({
      claude: { signedIn: true, plan: `Max` },
    })
  })

  it(`a register without accounts leaves the column untouched`, async () => {
    await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `buildbox`,
      kind: `desktop`,
    })
    const upsert = h.state.upserts[0] as { set: Record<string, unknown> }
    expect(upsert.set).not.toHaveProperty(`agentAccounts`)
  })

  it(`heartbeat writes usage plus its stamp`, async () => {
    h.state.updateReturning = heartbeatRow()
    await caller.heartbeat({
      deviceId: `dev-1`,
      activeSessions: 0,
      defaultsSyncedAt: null,
      agentAccounts: { codex: { signedIn: false } },
      agentUsage: {
        codex: {
          fetchedAt: `2026-08-28T11:55:00Z`,
          windows: [{ key: `session`, label: `5h`, percent: 12 }],
        },
      },
    })
    const set = h.state.updates[0]?.set as Record<string, unknown>
    expect(set.agentAccounts).toEqual({ codex: { signedIn: false } })
    expect(set.agentUsage).toMatchObject({
      codex: { windows: [{ key: `session`, label: `5h`, percent: 12 }] },
    })
    expect(set.agentUsageAt).toBeInstanceOf(Date)
  })

  it(`a heartbeat without agent status touches neither column`, async () => {
    h.state.updateReturning = heartbeatRow()
    await caller.heartbeat({
      deviceId: `dev-1`,
      activeSessions: 0,
      defaultsSyncedAt: null,
    })
    const set = h.state.updates[0]?.set as Record<string, unknown>
    expect(set).not.toHaveProperty(`agentAccounts`)
    expect(set).not.toHaveProperty(`agentUsage`)
    expect(set).not.toHaveProperty(`agentUsageAt`)
  })
})

// EXP-1196: the readiness report rides register + heartbeat.
describe(`devices.register / heartbeat doctor (EXP-1196)`, () => {
  const heartbeatRow = () => [
    [
      {
        id: `row-1`,
        updateRequestedAt: null,
        launchDefaults: null,
        launchDefaultsUpdatedAt: null,
      },
    ],
  ]
  const doctor = {
    checkedAt: `2026-10-05T19:00:00.000Z`,
    items: [
      { key: `git`, group: `required`, state: `ok`, detail: `2.55.0` },
      {
        key: `claude`,
        group: `agents`,
        state: `action`,
        detail: `Signed out`,
        action: `sign_in`,
        import: `dev@acme.test`,
      },
      {
        key: `accessibility`,
        group: `computer_use`,
        parent: `computer_use`,
        state: `ok`,
        detail: null,
        action: null,
        import: null,
      },
    ],
  }

  it(`register stores the report on insert and on conflict`, async () => {
    await caller.register({
      deviceId: `dev-1`,
      label: `buildbox`,
      kind: `desktop`,
      doctor,
    })
    const stored = {
      checkedAt: `2026-10-05T19:00:00.000Z`,
      items: [
        { key: `git`, group: `required`, state: `ok`, detail: `2.55.0` },
        // EXP-1532: an old device's `import` is dropped.
        {
          key: `claude`,
          group: `agents`,
          state: `action`,
          detail: `Signed out`,
          action: `sign_in`,
        },
        {
          key: `accessibility`,
          group: `computer_use`,
          parent: `computer_use`,
          state: `ok`,
        },
      ],
    }
    expect((h.state.inserted[0] as Record<string, unknown>).doctor).toEqual(
      stored
    )
    const upsert = h.state.upserts[0] as { set: Record<string, unknown> }
    expect(upsert.set.doctor).toEqual(stored)
  })

  it(`refuses a register without a report`, async () => {
    await expect(
      caller.register({ deviceId: `dev-1`, label: `b`, kind: `desktop` } as never)
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`parses leniently: unknown vocabulary survives, long lines truncate, extra items drop`, async () => {
    await caller.register({
      deviceId: `dev-1`,
      label: `b`,
      kind: `desktop`,
      doctor: {
        checkedAt: `2026-10-05T19:00:00.000Z`,
        items: Array.from({ length: 40 }, (_, i) => ({
          key: i === 0 ? `future_thing` : `git`,
          group: i === 0 ? `future_group` : `required`,
          state: i === 0 ? `degraded` : `ok`,
          detail: `x`.repeat(300),
          action: i === 0 ? `repair` : undefined,
        })),
      },
    })
    const upsert = h.state.upserts[0] as {
      set: { doctor: { items: Record<string, string>[] } }
    }
    expect(upsert.set.doctor.items).toHaveLength(MAX_DEVICE_DOCTOR_ITEMS)
    expect(upsert.set.doctor.items[0]).toMatchObject({
      key: `future_thing`,
      group: `future_group`,
      state: `degraded`,
      action: `repair`,
    })
    expect(upsert.set.doctor.items[0]?.detail).toHaveLength(120)
  })

  it(`stores the reported displays and drops a null list (NEW-59)`, async () => {
    const displays = [
      { id: `uuid-a`, number: 1, width: 2560, height: 1440, primary: false },
      { id: `uuid-b`, number: 2, width: 3024, height: 1964, primary: true },
    ]
    await caller.register({
      deviceId: `dev-1`,
      label: `b`,
      kind: `desktop`,
      doctor: { ...doctor, displays },
    })
    let upsert = h.state.upserts[0] as { set: { doctor: Record<string, unknown> } }
    expect(upsert.set.doctor.displays).toEqual(displays)

    h.state.upserts = []
    await caller.register({
      deviceId: `dev-1`,
      label: `b`,
      kind: `desktop`,
      doctor: { ...doctor, displays: null },
    })
    upsert = h.state.upserts[0] as { set: { doctor: Record<string, unknown> } }
    expect(upsert.set.doctor).not.toHaveProperty(`displays`)
  })

  it(`drops a display without a usable id, never the report (#FEED-161)`, async () => {
    const kept = { id: `uuid-b`, number: 2, width: 3024, height: 1964, primary: true }
    // #FEED-164: 128 code points fit however many UTF-16 units they take.
    const astral = { id: `𝔸`.repeat(128), number: 5, width: 1920, height: 1080, primary: false }
    await caller.register({
      deviceId: `dev-1`,
      label: `b`,
      kind: `desktop`,
      doctor: {
        ...doctor,
        displays: [
          { number: 1, width: 2560, height: 1440, primary: false },
          { id: ``, number: 3, width: 1920, height: 1080, primary: false },
          { id: `x`.repeat(129), number: 4, width: 1920, height: 1080, primary: false },
          { id: `𝔸`.repeat(129), number: 6, width: 1920, height: 1080, primary: false },
          kept,
          astral,
        ] as never,
      },
    })
    const upsert = h.state.upserts[0] as { set: { doctor: Record<string, unknown> } }
    expect(upsert.set.doctor.displays).toEqual([kept, astral])
  })

  it(`stores the desktop audio report leniently and drops a null one (NEW-57)`, async () => {
    const apps = Array.from({ length: 40 }, (_, i) => ({ id: `app.${i}`, name: `App ${i}` }))
    await caller.register({
      deviceId: `dev-1`,
      label: `b`,
      kind: `desktop`,
      doctor: {
        ...doctor,
        items: [{ key: `desktop_audio`, group: `voice`, state: `ok`, detail: `Per app` }],
        desktopAudio: { capability: `per_app`, apps: [{ id: `us.zoom.xos`, name: `z`.repeat(80) }, ...apps] },
      },
    })
    let upsert = h.state.upserts[0] as {
      set: { doctor: { items: unknown[]; desktopAudio: { capability: string; apps: { id: string; name: string }[] } } }
    }
    expect(upsert.set.doctor.items[0]).toMatchObject({ key: `desktop_audio`, group: `voice` })
    expect(upsert.set.doctor.desktopAudio.capability).toBe(`per_app`)
    expect(upsert.set.doctor.desktopAudio.apps).toHaveLength(32)
    expect(upsert.set.doctor.desktopAudio.apps[0]).toEqual({ id: `us.zoom.xos`, name: `z`.repeat(64) })

    // An unknown capability survives as a string (clients read it as none).
    h.state.upserts = []
    await caller.register({
      deviceId: `dev-1`,
      label: `b`,
      kind: `desktop`,
      doctor: { ...doctor, desktopAudio: { capability: `future`, apps: [] } },
    })
    upsert = h.state.upserts[0] as typeof upsert
    expect(upsert.set.doctor.desktopAudio).toEqual({ capability: `future`, apps: [] })

    h.state.upserts = []
    await caller.register({
      deviceId: `dev-1`,
      label: `b`,
      kind: `desktop`,
      doctor: { ...doctor, desktopAudio: null },
    })
    upsert = h.state.upserts[0] as typeof upsert
    expect(upsert.set.doctor).not.toHaveProperty(`desktopAudio`)
  })

  it(`heartbeat writes the report only when present`, async () => {
    h.state.updateReturning = heartbeatRow()
    await caller.heartbeat({
      deviceId: `dev-1`,
      activeSessions: 0,
      defaultsSyncedAt: null,
      doctor,
    })
    const set = h.state.updates[0]?.set as Record<string, unknown>
    expect(set.doctor).toMatchObject({ checkedAt: doctor.checkedAt })
    h.state.updates = []
    h.state.updateReturning = heartbeatRow()
    await caller.heartbeat({
      deviceId: `dev-1`,
      activeSessions: 0,
      defaultsSyncedAt: null,
    })
    expect(h.state.updates[0]?.set).not.toHaveProperty(`doctor`)
  })
})

// EXP-849 retired `pi` from contract `codingAgent`, but the fleet below the
// version floor keeps reporting it on EVERY field of its register and
// heartbeat. The writes must still land (an old daemon that cannot register
// is an invisible daemon) with the retired id stripped everywhere — the
// stored row is what the four clients render pickers, chips and tabs from.
describe(`retired agent ids (EXP-849)`, () => {
  const heartbeatRow = () => [
    [
      {
        id: `row-1`,
        updateRequestedAt: null,
        launchDefaults: null,
        launchDefaultsUpdatedAt: null,
      },
    ],
  ]

  it(`register drops pi from every agent list it writes`, async () => {
    const result = await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `unraid-runner`,
      kind: `server`,
      agents: [`claude`, `codex`, `pi`],
      acpAgents: [`claude`, `pi`],
      unauthedAgents: [`pi`],
      caps: [`actions`, `agent-login`],
      agentAccounts: {
        claude: { signedIn: true },
        pi: { signedIn: true, email: `danny@example.com` },
      },
      launchDefaults: {
        defaultAgent: `pi`,
        agents: { pi: { model: `` }, claude: { model: `fable` } },
      },
    })
    expect(result).toMatchObject({ ok: true })
    const inserted = h.state.inserted[0] as Record<string, unknown>
    expect(inserted).toMatchObject({
      agents: [`claude`, `codex`],
      acpAgents: [`claude`],
      unauthedAgents: [],
      // Caps are free executor strings, not agent ids — untouched.
      caps: [`actions`, `agent-login`],
      agentAccounts: { claude: { signedIn: true } },
      launchDefaults: { agents: { claude: { model: `fable` } } },
    })
    // A retired default agent leaves the row with NO default, not with `pi`.
    expect(inserted.launchDefaults).not.toHaveProperty(`defaultAgent`)
    expect(JSON.stringify(inserted)).not.toContain(`pi`)
    const upsert = h.state.upserts[0] as { set: Record<string, unknown> }
    expect(upsert.set.agents).toEqual([`claude`, `codex`])
    expect(upsert.set.acpAgents).toEqual([`claude`])
    expect(upsert.set.unauthedAgents).toEqual([])
    expect(upsert.set.agentAccounts).toEqual({ claude: { signedIn: true } })
  })

  it(`a register reporting ONLY pi lands as a machine that runs nothing`, async () => {
    await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `unraid-runner`,
      kind: `server`,
      agents: [`pi`],
      acpAgents: [`pi`],
    })
    const inserted = h.state.inserted[0] as Record<string, unknown>
    // Empty, never null: `acpAgents: []` is "nothing over ACP", and null
    // would read as the pre-EXP-749 "unknown, assume everything".
    expect(inserted.agents).toEqual([])
    expect(inserted.acpAgents).toEqual([])
  })

  it(`heartbeat drops pi from the accounts and the usage map`, async () => {
    h.state.updateReturning = heartbeatRow()
    const result = await caller.heartbeat({
      deviceId: `dev-1`,
      activeSessions: 0,
      defaultsSyncedAt: null,
      agentAccounts: {
        claude: { signedIn: true, plan: `Max` },
        pi: {
          signedIn: true,
          email: `danny@example.com`,
          profiles: [{ id: `p1`, signedIn: true, active: true }],
        },
      },
      agentUsage: {
        claude: {
          fetchedAt: `2026-09-12T11:55:00Z`,
          windows: [{ key: `session`, label: `5h`, percent: 12 }],
        },
        pi: {
          fetchedAt: `2026-09-12T11:55:00Z`,
          windows: [{ key: `session`, label: `5h`, percent: 99 }],
        },
      },
    })
    expect(result).toMatchObject({ ok: true })
    const set = h.state.updates[0]?.set as Record<string, unknown>
    expect(set.agentAccounts).toEqual({ claude: { signedIn: true, plan: `Max` } })
    expect(Object.keys(set.agentUsage as object)).toEqual([`claude`])
    expect(JSON.stringify(set)).not.toContain(`pi`)
  })
})

// EXP-484: the remote sign-in command.
describe(`devices.createCommand — agent_login`, () => {
  const capableProbe = () => [
    [{ id: `row-1`, caps: [`worktrees`, `agent-login`] }],
  ]

  it(`queues the agent and the switch flag as strings`, async () => {
    h.state.selectQueue = [...capableProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-1` }]]
    const result = await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_login`,
      agent: `claude`,
      switch: true,
    })
    expect(result).toEqual({ id: `cmd-1` })
    expect(h.state.inserted[0]).toMatchObject({
      deviceRowId: `row-1`,
      kind: `agent_login`,
      payload: { agent: `claude`, switch: `true` },
    })
    expect(h.relayPostNudge).toHaveBeenCalled()
  })

  it(`defaults switch to false`, async () => {
    h.state.selectQueue = [...capableProbe(), []]
    await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_login`,
      agent: `codex`,
    })
    expect(h.state.inserted[0]).toMatchObject({
      payload: { agent: `codex`, switch: `false` },
    })
  })

  it(`needs an agent`, async () => {
    h.state.selectQueue = capableProbe()
    await expect(
      caller.createCommand({ deviceId: `dev-1`, kind: `agent_login` })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  // No build cap gates it: every daemon at the client floor runs it.
  it(`queues on a machine whatever caps it advertises`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, caps: [`worktrees`] }], []]
    h.state.insertReturning = [[{ id: `cmd-1` }]]
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login`,
        agent: `claude`,
      })
    ).resolves.toEqual({ id: `cmd-1` })
  })

  it(`dedupes a second identical login while one is pending`, async () => {
    h.state.selectQueue = [...capableProbe(), [{ id: `cmd-1` }]]
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login`,
        agent: `claude`,
      })
    ).rejects.toMatchObject({ code: `CONFLICT` })
  })

  // EXP-827: multi-account — a login into an existing profile, or into a
  // profile the machine creates first.
  it(`carries profileId for an existing profile`, async () => {
    h.state.selectQueue = [...capableProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-1` }]]
    await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_login`,
      agent: `claude`,
      profileId: `p-work`,
    })
    expect(h.state.inserted[0]).toMatchObject({
      payload: { agent: `claude`, switch: `false`, profileId: `p-work` },
    })
  })

  // EXP-849: the per-profile "Sign in again" a Devices account chip issues —
  // the SWITCH flag (sign the ambient account out first) and the profile ride
  // the same row, so the device re-logs into THAT profile rather than the
  // machine's active one.
  it(`carries profileId together with the switch flag`, async () => {
    h.state.selectQueue = [...capableProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-2` }]]
    await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_login`,
      agent: `claude`,
      switch: true,
      profileId: `p-work`,
    })
    expect(h.state.inserted[0]).toMatchObject({
      kind: `agent_login`,
      payload: { agent: `claude`, switch: `true`, profileId: `p-work` },
    })
  })

  // EXP-1533: "Keep signed in" — a long-lived claude login for one profile.
  it(`carries longLived for a claude profile`, async () => {
    h.state.selectQueue = [...capableProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-ll` }]]
    await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_login`,
      agent: `claude`,
      profileId: `p-work`,
      longLived: true,
    })
    expect(h.state.inserted[0]).toMatchObject({
      kind: `agent_login`,
      payload: {
        agent: `claude`,
        switch: `false`,
        profileId: `p-work`,
        longLived: `true`,
      },
    })
  })

  // EXP-1600: Keep signed in is the default claude sign-in, an Add too.
  it(`carries longLived for a claude Add account (no profile)`, async () => {
    h.state.selectQueue = [...capableProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-ll-add` }]]
    await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_login`,
      agent: `claude`,
      longLived: true,
    })
    expect(h.state.inserted[0]).toMatchObject({
      kind: `agent_login`,
      payload: { agent: `claude`, switch: `false`, longLived: `true` },
    })
    expect((h.state.inserted[0] as { payload: object }).payload).not.toHaveProperty(`profileId`)
  })

  it(`refuses a long-lived login for any agent but claude`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, caps: [`agent-login`] }]]
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login`,
        agent: `codex`,
        profileId: `p-work`,
        longLived: true,
      } as never)
    ).rejects.toMatchObject({
      code: `BAD_REQUEST`,
      message: AGENT_LONG_LIVED_CLAUDE_ONLY,
    })
    expect(h.state.inserted).toHaveLength(0)
  })
})

// EXP-1626: a long-lived Add names its new profile; a sign-in the requester
// walked away from is cancelled.
describe(`devices.createCommand — EXP-1626 names and cancel`, () => {
  const capableProbe = () => [[{ id: `row-1`, caps: [`agent-login`] }]]

  it(`drops an older client's name: profiles are named by their login`, async () => {
    h.state.selectQueue = [...capableProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-named` }]]
    await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_login`,
      agent: `claude`,
      profileId: `p-work`,
      longLived: true,
      name: `Work`,
    } as never)
    expect(h.state.inserted[0]).toMatchObject({
      payload: { agent: `claude`, switch: `false`, profileId: `p-work`, longLived: `true` },
    })
    expect((h.state.inserted[0] as { payload: object }).payload).not.toHaveProperty(`name`)
  })

  it(`fails a still-pending login row and queues the cancel for the machine`, async () => {
    const login = `11111111-1111-4111-8111-111111111111`
    h.state.selectQueue = [...capableProbe(), []]
    h.state.updateReturning = [[]]
    h.state.insertReturning = [[{ id: `cmd-cancel` }]]
    await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_login_cancel`,
      agent: `claude`,
      loginCommandId: login,
    })
    expect(h.state.updates.at(-1)?.set).toMatchObject({
      status: `failed`,
      result: AGENT_LOGIN_CANCELLED,
    })
    expect(h.state.inserted[0]).toMatchObject({
      kind: `agent_login_cancel`,
      payload: { agent: `claude`, loginCommandId: login },
    })
  })

  it(`refuses a cancel without the login it stops`, async () => {
    h.state.selectQueue = [...capableProbe()]
    await expect(
      caller.createCommand({ deviceId: `dev-1`, kind: `agent_login_cancel`, agent: `claude` })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(h.state.inserted).toHaveLength(0)
  })
})

// EXP-765: handing claude's authorization code back to the waiting login.
describe(`devices.createCommand — agent_login_code`, () => {
  const codeCapableProbe = () => [[{ id: `row-1`, caps: [`agent-login`] }]]

  it(`queues the agent and the trimmed code`, async () => {
    h.state.selectQueue = [...codeCapableProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-2` }]]
    const result = await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_login_code`,
      agent: `claude`,
      code: `  abc123#state456  `,
    })
    expect(result).toEqual({ id: `cmd-2` })
    expect(h.state.inserted[0]).toMatchObject({
      deviceRowId: `row-1`,
      kind: `agent_login_code`,
      payload: { agent: `claude`, code: `abc123#state456` },
    })
    expect(h.relayPostNudge).toHaveBeenCalled()
  })

  it(`needs an agent and a code`, async () => {
    h.state.selectQueue = codeCapableProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login_code`,
        agent: `claude`,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    h.state.selectQueue = codeCapableProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login_code`,
        code: `abc`,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  it(`refuses a blank or multi-line code`, async () => {
    h.state.selectQueue = codeCapableProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login_code`,
        agent: `claude`,
        code: `   `,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    h.state.selectQueue = codeCapableProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login_code`,
        agent: `claude`,
        code: `abc\nrm -rf /`,
      })
    ).rejects.toMatchObject({
      code: `BAD_REQUEST`,
      message: `The code must be a single line of printable characters`,
    })
    expect(h.state.inserted).toHaveLength(0)
  })

  // A cursor-up would confuse the waiting login while the command still
  // completed as CODE_ENTERED, so escapes are refused like newlines are.
  it(`refuses a code carrying an escape sequence`, async () => {
    h.state.selectQueue = codeCapableProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login_code`,
        agent: `claude`,
        code: `abc\x1b[A`,
      })
    ).rejects.toMatchObject({
      code: `BAD_REQUEST`,
      message: `The code must be a single line of printable characters`,
    })
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`refuses a code past the cap`, async () => {
    h.state.selectQueue = codeCapableProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login_code`,
        agent: `claude`,
        code: `a`.repeat(513),
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(h.state.inserted).toHaveLength(0)
  })

})

// EXP-792: MCP server support on the devices router — the two new caps, the
// agent_usage_refresh command, the completeCommand flow hook, the heartbeat
// readiness field and the agent-account profiles clamp.
describe(`devices.register — EXP-792 caps`, () => {
  it(`stores the mcp and agent-usage-refresh caps like any other`, async () => {
    await caller.register({
      doctor: DOCTOR,
      deviceId: `dev-1`,
      label: `MacBook`,
      kind: `desktop`,
      caps: [`resume`, `agent-login`, `mcp`, `agent-usage-refresh`],
    })
    expect(h.state.inserted[0]).toMatchObject({
      caps: [`resume`, `agent-login`, `mcp`, `agent-usage-refresh`],
    })
  })

  // FEED-36/EXP-862: the daemon advertises 18 caps today (11 build + 7
  // action), so the ceiling moved off the exact count to 24 — a new cap must
  // not 400 every register.
  it(`accepts 16 caps and keeps the 24-cap ceiling`, async () => {
    await expect(
      caller.register({
        doctor: DOCTOR,
        deviceId: `dev-1`,
        label: `MacBook`,
        kind: `desktop`,
        caps: Array.from({ length: 16 }, (_, i) => `cap-${i}`),
      })
    ).resolves.toMatchObject({ ok: true })
    await expect(
      caller.register({
        doctor: DOCTOR,
        deviceId: `dev-1`,
        label: `MacBook`,
        kind: `desktop`,
        caps: Array.from({ length: 25 }, (_, i) => `cap-${i}`),
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })
})

describe(`devices.createCommand — agent_usage_refresh (EXP-747 C4)`, () => {
  const capableProbe = () => [
    [
      {
        id: `row-1`,
        caps: [`agent-login`],
      },
    ],
  ]

  // EXP-862: the removal additionally reads the machine's REPORTED accounts —
  // its target has to be a login the requester could actually see.
  const reportedAccounts = () => ({
    claude: {
      signedIn: true,
      profiles: [
        { id: `home`, signedIn: true, active: true },
        { id: `work`, signedIn: true },
      ],
    },
  })
  const removeProbe = () => [
    [
      {
        id: `row-1`,
        caps: [`agent-login`],
        agentAccounts: reportedAccounts(),
      },
    ],
  ]
  const signOutProbe = (
    agentAccounts: Record<string, unknown> = reportedAccounts()
  ) => [
    [
      {
        id: `row-1`,
        caps: [`agent-login`],
        agentAccounts,
      },
    ],
  ]

  it(`queues the agent and the profile id`, async () => {
    h.state.selectQueue = [...capableProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-7` }]]
    const result = await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_usage_refresh`,
      agent: `claude`,
      profileId: `home`,
    })
    expect(result).toEqual({ id: `cmd-7` })
    expect(h.state.inserted[0]).toMatchObject({
      deviceRowId: `row-1`,
      kind: `agent_usage_refresh`,
      payload: { agent: `claude`, profileId: `home` },
    })
    expect(h.relayPostNudge).toHaveBeenCalled()
  })

  it(`needs an agent and a profile id`, async () => {
    h.state.selectQueue = capableProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_usage_refresh`,
        agent: `claude`,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    h.state.selectQueue = capableProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_usage_refresh`,
        profileId: `home`,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  // EXP-862: "Remove account" — the machine deletes its own copy of a login.
  // Same payload again, refused for a profile the machine never reported.
  it(`queues agent_profile_remove for a login the machine reported`, async () => {
    h.state.selectQueue = [...removeProbe(), []]
    h.state.insertReturning = [[{ id: `cmd-11` }]]
    const result = await caller.createCommand({
      deviceId: `dev-1`,
      kind: `agent_profile_remove`,
      agent: `claude`,
      profileId: `work`,
    })
    expect(result).toEqual({ id: `cmd-11` })
    expect(h.state.inserted[0]).toMatchObject({
      deviceRowId: `row-1`,
      kind: `agent_profile_remove`,
      payload: { agent: `claude`, profileId: `work` },
    })
  })

  // #FEED-363: an online machine's refusal is the click's error, in the
  // machine's own words, instead of "will remove this login" and nothing.
  it(`turns an online machine's refusal into the error`, async () => {
    for (const kind of [`agent_profile_remove`, `agent_profile_sign_out`] as const) {
      h.state.selectQueue = [
        [{ id: `row-1`, agentAccounts: reportedAccounts(), lastSeenAt: new Date() }],
        [],
        [{ status: `failed`, result: `A live session on this machine still uses that account. End it first.` }],
      ]
      h.state.insertReturning = [[{ id: `cmd-15` }]]
      await expect(
        caller.createCommand({ deviceId: `dev-1`, kind, agent: `claude`, profileId: `work` })
      ).rejects.toMatchObject({
        code: `PRECONDITION_FAILED`,
        message: `A live session on this machine still uses that account. End it first.`,
      })
    }
  })

  it(`an online machine that removed the login answers ok`, async () => {
    h.state.selectQueue = [
      [{ id: `row-1`, agentAccounts: reportedAccounts(), lastSeenAt: new Date() }],
      [],
      [{ status: `done`, result: `The claude account was removed from this machine.` }],
    ]
    h.state.insertReturning = [[{ id: `cmd-16` }]]
    await expect(
      caller.createCommand({ deviceId: `dev-1`, kind: `agent_profile_remove`, agent: `claude`, profileId: `work` })
    ).resolves.toEqual({ id: `cmd-16` })
  })

  // The CLI's ambient login is never a row, so `system` is a miss like any
  // id the machine never reported, whatever caps it has.
  it(`refuses the retired system id as unreported`, async () => {
    for (const kind of [`agent_profile_remove`, `agent_profile_sign_out`] as const) {
      h.state.selectQueue = signOutProbe()
      await expect(
        caller.createCommand({
          deviceId: `dev-1`,
          kind,
          agent: `claude`,
          profileId: `system`,
        })
      ).rejects.toMatchObject({ code: `NOT_FOUND` })
    }
    expect(h.state.inserted).toHaveLength(0)
  })

  // No build cap gates it: every daemon at the client floor runs it.
  it(`queues agent_profile_remove whatever caps the machine declares`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, agentAccounts: reportedAccounts() }], []]
    h.state.insertReturning = [[{ id: `cmd-14` }]]
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_profile_remove`,
        agent: `claude`,
        profileId: `work`,
      })
    ).resolves.toEqual({ id: `cmd-14` })
  })

  it(`refuses a profile the device never reported`, async () => {
    h.state.selectQueue = removeProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_profile_remove`,
        agent: `claude`,
        profileId: `gone`,
      })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
    // Another agent's profile id is just as much a miss.
    h.state.selectQueue = removeProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_profile_remove`,
        agent: `codex`,
        profileId: `work`,
      })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`needs an agent and a profile id`, async () => {
    h.state.selectQueue = removeProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_profile_remove`,
        agent: `claude`,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(h.state.inserted).toHaveLength(0)
  })

  // EXP-862: asking twice for an idempotent command asks for the same end
  // state — the pending row is reused instead of failing the mutation with
  // "That command is already queued".
  // EXP-1137: "Sign out" — one login signed out on the machine, its row
  // kept. Gate: a reported login.
  it(`queues agent_profile_sign_out for a reported login`, async () => {
    for (const profileId of [`work`, `home`]) {
      h.state.inserted.length = 0
      h.state.selectQueue = [...signOutProbe(), []]
      h.state.insertReturning = [[{ id: `cmd-13` }]]
      await expect(
        caller.createCommand({
          deviceId: `dev-1`,
          kind: `agent_profile_sign_out`,
          agent: `claude`,
          profileId,
        })
      ).resolves.toEqual({ id: `cmd-13` })
      expect(h.state.inserted[0]).toMatchObject({
        deviceRowId: `row-1`,
        kind: `agent_profile_sign_out`,
        payload: { agent: `claude`, profileId },
      })
    }
  })

  it(`refuses a profile-less report: there is no login to address`, async () => {
    h.state.selectQueue = signOutProbe({ codex: { signedIn: true } })
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_profile_sign_out`,
        agent: `codex`,
        profileId: `work`,
      })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
  })

  // No build cap gates it: every daemon at the client floor runs it.
  it(`queues agent_profile_sign_out whatever caps the machine declares`, async () => {
    h.state.selectQueue = [[{ id: `row-1`, agentAccounts: reportedAccounts() }], []]
    h.state.insertReturning = [[{ id: `cmd-14` }]]
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_profile_sign_out`,
        agent: `claude`,
        profileId: `work`,
      })
    ).resolves.toEqual({ id: `cmd-14` })
  })

  it(`sign-out needs an agent and a profile id`, async () => {
    h.state.selectQueue = signOutProbe()
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_profile_sign_out`,
        agent: `claude`,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`reuses the pending row for an idempotent kind`, async () => {
    for (const kind of [
      `agent_usage_refresh`,
      `agent_profile_remove`,
      `agent_profile_sign_out`,
    ] as const) {
      h.state.inserted.length = 0
      h.state.selectQueue = [...signOutProbe(), [{ id: `cmd-pending` }]]
      await expect(
        caller.createCommand({
          deviceId: `dev-1`,
          kind,
          agent: `claude`,
          profileId: `work`,
        })
      ).resolves.toEqual({ id: `cmd-pending` })
      expect(h.state.inserted).toHaveLength(0)
    }
  })

  // A sign-in is an ACT, not a wish: a second one while the first is still
  // pending says something the requester needs to hear.
  it(`still conflicts on a duplicate agent_login`, async () => {
    h.state.selectQueue = [...removeProbe(), [{ id: `cmd-pending` }]]
    await expect(
      caller.createCommand({
        deviceId: `dev-1`,
        kind: `agent_login`,
        agent: `claude`,
      })
    ).rejects.toMatchObject({ code: `CONFLICT` })
    expect(h.state.inserted).toHaveLength(0)
  })

  it(`never accepts the internal mcp_oauth_* kinds`, async () => {
    for (const kind of [`mcp_oauth_start`, `mcp_oauth_code`]) {
      h.state.selectQueue = capableProbe()
      await expect(
        caller.createCommand({ deviceId: `dev-1`, kind } as never)
      ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    }
    expect(h.state.inserted).toHaveLength(0)
  })
})

describe(`devices.completeCommand`, () => {
  const COMMAND = `33333333-3333-4333-8333-333333333333`

  it(`closes a pending command once; a duplicate completion answers ok:false`, async () => {
    h.state.updateReturning = [[{ id: `cmd-3` }], []]
    await expect(
      caller.completeCommand({ commandId: COMMAND, ok: true })
    ).resolves.toEqual({ ok: true })
    await expect(
      caller.completeCommand({ commandId: COMMAND, ok: true })
    ).resolves.toEqual({ ok: false })
  })
})

describe(`clampAgentAccounts — profiles (EXP-792)`, () => {
  it(`keeps at most MAX_AGENT_PROFILES profiles, clamps every field and stays null-free`, () => {
    const out = clampAgentAccounts({
      claude: {
        signedIn: true,
        email: `danny@example.com`,
        profiles: [
          {
            id: `home`,
            signedIn: true,
            email: `danny@example.com`,
            plan: `Max`,
            active: true,
            checkedAt: `2026-09-09T11:59:00Z`,
            lastLoginAt: `2026-09-09T11:00:00Z`,
            usage: {
              fetchedAt: `2026-09-09T11:58:00Z`,
              windows: [
                { key: `session`, label: `5h`, percent: 137.4 },
                { key: ``, label: `dropped` },
                null,
              ],
            },
          },
          // Explicit nulls (the EXP-495 shape) degrade field-wise; a legacy
          // `label` is dropped (profiles carry no names).
          {
            id: `work`,
            label: `Claude account 2`,
            signedIn: null,
            email: null,
            plan: null,
            lastLoginAt: `not a date`,
          } as never,
          // No id: nothing could address it — dropped.
          { signedIn: true } as never,
          null,
          // Fills the cap to its edge and one past it — `home` + `work`
          // already took two slots, so the last two of these are dropped.
          ...Array.from({ length: MAX_AGENT_PROFILES }, (_, index) => ({
            id: `p${index + 3}`,
            signedIn: false,
          })),
          { id: `x`.repeat(80), signedIn: false },
        ],
      },
    })
    expect(out.claude).toMatchObject({ signedIn: true, email: `danny@example.com` })
    expect(out.claude!.profiles).toHaveLength(MAX_AGENT_PROFILES)
    expect(out.claude!.profiles![0]).toEqual({
      id: `home`,
      signedIn: true,
      email: `danny@example.com`,
      plan: `Max`,
      active: true,
      checkedAt: `2026-09-09T11:59:00.000Z`,
      lastLoginAt: `2026-09-09T11:00:00.000Z`,
      usage: {
        fetchedAt: `2026-09-09T11:58:00.000Z`,
        stale: false,
        windows: [{ key: `session`, label: `5h`, percent: 100, resetsAt: null }],
      },
    })
    expect(out.claude!.profiles![1]).toEqual({ id: `work`, signedIn: false })
    expect(out.claude!.profiles!.map((p) => p.id)).toEqual([
      `home`,
      `work`,
      ...Array.from({ length: MAX_AGENT_PROFILES - 2 }, (_, i) => `p${i + 3}`),
    ])
    // Null-free apart from the usage windows' `resetsAt`, which the EXP-484
    // window shape carries as an explicit null on every client.
    expect(JSON.stringify(out).replace(/"resetsAt":null/g, ``)).not.toContain(
      `null`
    )
  })

  it(`omits the profiles key when the device reports none`, () => {
    expect(clampAgentAccounts({ codex: { signedIn: true, profiles: [] } })).toEqual(
      { codex: { signedIn: true } }
    )
  })

  // EXP-1532: an old device's `importable` (the retired import offer) is
  // dropped.
  it(`drops the retired importable ambient login`, () => {
    expect(
      clampAgentAccounts({
        claude: {
          signedIn: false,
          importable: { email: `dev@acme.test`, plan: null },
        },
        codex: { signedIn: false, importable: null },
      } as never)
    ).toEqual({
      claude: { signedIn: false },
      codex: { signedIn: false },
    })
  })

  // EXP-849: `health` is the device's probe verdict. The clamp keeps the four
  // contract values on the account AND on every profile, and DROPS anything
  // else — a machine reporting a health word this build has no name for keeps
  // its heartbeat (the clients then derive health from `signedIn`).
  it(`keeps the four health values and drops any other`, () => {
    const out = clampAgentAccounts({
      claude: {
        signedIn: true,
        health: `needs_relogin`,
        profiles: [
          { id: `home`, signedIn: true, health: `ok`, active: true },
          { id: `work`, signedIn: true, health: `needs_relogin` },
          { id: `old`, signedIn: false, health: `signed_out` },
          { id: `probe`, signedIn: true, health: `unknown` },
          { id: `future`, signedIn: true, health: `revoked_upstream` },
        ],
      },
      codex: { signedIn: true, health: null },
    })
    expect(out.claude!.health).toBe(`needs_relogin`)
    expect(out.claude!.profiles!.map((p) => p.health)).toEqual([
      `ok`,
      `needs_relogin`,
      `signed_out`,
      `unknown`,
      undefined,
    ])
    expect(out.codex).toEqual({ signedIn: true })
  })

  // EXP-849: a login past the device's usage-probe cap ships its identity with
  // `unmonitored: true` and no usage. The clamp keeps the flag (the clients
  // caption the row instead of drawing absent bars as 0%) and, like every
  // other boolean here, stores `false` as absence.
  it(`keeps unmonitored profiles and drops the false flag`, () => {
    const out = clampAgentAccounts({
      claude: {
        signedIn: true,
        profiles: [
          { id: `home`, signedIn: true, active: true, unmonitored: false },
          { id: `spare`, signedIn: true, unmonitored: true },
          { id: `nothing-said`, signedIn: true, unmonitored: null },
        ],
      },
    })
    expect(out.claude!.profiles!.map((p) => p.unmonitored)).toEqual([
      undefined,
      true,
      undefined,
    ])
  })

  // EXP-1533: the long-lived claude login's expiry survives as ISO; junk is
  // dropped rather than failing the heartbeat.
  it(`keeps a profile's tokenExpiresAt`, () => {
    const out = clampAgentAccounts({
      claude: {
        signedIn: true,
        profiles: [
          { id: `home`, signedIn: true, tokenExpiresAt: `2027-11-01T00:00:00Z` },
          { id: `work`, signedIn: true, tokenExpiresAt: `someday` },
          { id: `spare`, signedIn: true },
        ],
      },
    })
    expect(out.claude!.profiles!.map((p) => p.tokenExpiresAt)).toEqual([
      `2027-11-01T00:00:00.000Z`,
      undefined,
      undefined,
    ])
  })

  // EXP-1626: a persisted login's usage source survives as `token` only.
  it(`keeps a profile's usageSource`, () => {
    const out = clampAgentAccounts({
      claude: {
        signedIn: true,
        profiles: [
          { id: `home`, signedIn: true, usageSource: `token` },
          { id: `work`, signedIn: true, usageSource: `browser` },
          { id: `spare`, signedIn: true },
        ],
      },
    })
    expect(out.claude!.profiles!.map((p) => p.usageSource)).toEqual([`token`, undefined, undefined])
  })
})

// FEED-159: the instance admin's key reset runs under the pin lock and
// withdraws every row's share of the machine (no row holds a pinned key any
// more): the hosted runs end after commit, each owner is told.
describe(`clearDeviceKey`, () => {
  const TEAM_A = `11111111-1111-4111-8111-111111111111`
  const TEAM_B = `22222222-2222-4222-8222-222222222222`

  it(`clears the pin, withdraws every sharing row and ends what they hosted`, async () => {
    h.state.deleteReturning = [[{ deviceId: `dev-1` }]]
    h.state.selectQueue = [
      [
        { id: `row-a`, userId: `owner-a`, deviceId: `dev-1`, label: `box`, sharedTeamIds: [TEAM_A] },
        { id: `row-b`, userId: `owner-b`, deviceId: `dev-1`, label: `box`, sharedTeamIds: [TEAM_B] },
      ],
    ]
    h.foreignHostedSessionIds.mockImplementation(async (...args: unknown[]) => (args[2] === TEAM_A ? [`s-a`] : [`s-b`]))
    h.endHostedSessions.mockImplementation(async (...args: unknown[]) => args[0] as string[])
    const result = await clearDeviceKey(h.db as never, { deviceId: `dev-1`, actorId: `admin` })
    expect(result).toMatchObject({ ok: true })
    expect(h.state.deletes).toBe(1)
    // One share withdrawal per row (the update mock records every write).
    expect(h.state.updates.filter((u) => `sharedTeamIds` in (u.set as object))).toHaveLength(2)
    expect(h.endHostedSessions).toHaveBeenCalledWith([`s-a`], { actorId: `admin`, deviceLabel: `box`, cause: `admin` })
    expect(h.endHostedSessions).toHaveBeenCalledWith([`s-b`], { actorId: `admin`, deviceLabel: `box`, cause: `admin` })
    expect(notifyDeviceShareRemoved).toHaveBeenCalledWith(
      expect.objectContaining({ ownerId: `owner-a`, actorId: `admin`, teamId: TEAM_A, endedCount: 1, cause: `admin` })
    )
    expect(notifyDeviceShareRemoved).toHaveBeenCalledWith(
      expect.objectContaining({ ownerId: `owner-b`, actorId: `admin`, teamId: TEAM_B, endedCount: 1, cause: `admin` })
    )
  })

  it(`pinTo makes that account the first-seen one, pinned or not`, async () => {
    h.state.selectQueue = [[{ id: `row-a` }], []]
    await clearDeviceKey(h.db as never, { deviceId: `dev-1`, actorId: `admin`, pinTo: `owner-a` })
    expect(h.state.upserts).toEqual([
      expect.objectContaining({ target: expect.anything(), set: expect.objectContaining({ userId: `owner-a` }) }),
    ])
  })

  it(`pinTo 404s an account without a row for the machine`, async () => {
    h.state.selectQueue = [[]]
    await expect(
      clearDeviceKey(h.db as never, { deviceId: `dev-1`, actorId: `admin`, pinTo: `stranger` })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
    expect(h.state.upserts).toHaveLength(0)
    expect(h.state.deletes).toBe(0)
  })

  it(`404s a machine with no pin and withdraws nothing`, async () => {
    await expect(clearDeviceKey(h.db as never, { deviceId: `dev-1`, actorId: `admin` })).rejects.toMatchObject({
      code: `NOT_FOUND`,
    })
    expect(h.state.updates).toHaveLength(0)
    expect(h.endHostedSessions).not.toHaveBeenCalled()
  })
})

// GHSA-q84f-53jg-9ppm: /auth/device names the asking client from the
// claimed `device_codes` row, never the URL.
describe(`devices.pendingLogin`, () => {
  const future = () => new Date(Date.now() + 60_000)

  it(`names an allow-listed client of the caller's claimed, pending code`, async () => {
    h.state.selectRows = [
      { userCode: `ABCD1234`, clientId: `exponential-cli`, status: `pending`, expiresAt: future() },
    ]
    await expect(caller.pendingLogin({ userCode: `ABCD-1234` })).resolves.toEqual({
      clientName: `Exponential desktop or CLI`,
    })
  })

  it(`answers null for a client outside the allow-list`, async () => {
    h.state.selectRows = [
      { userCode: `ABCD1234`, clientId: `evil-client`, status: `pending`, expiresAt: future() },
    ]
    await expect(caller.pendingLogin({ userCode: `ABCD-1234` })).resolves.toEqual({
      clientName: null,
    })
  })

  it(`NOT_FOUND for an unclaimed, decided or expired code`, async () => {
    h.state.selectRows = []
    await expect(caller.pendingLogin({ userCode: `ABCD-1234` })).rejects.toMatchObject({
      code: `NOT_FOUND`,
    })
    h.state.selectRows = [
      { userCode: `ABCD1234`, clientId: `exponential-cli`, status: `approved`, expiresAt: future() },
    ]
    await expect(caller.pendingLogin({ userCode: `ABCD-1234` })).rejects.toMatchObject({
      code: `NOT_FOUND`,
    })
    h.state.selectRows = [
      {
        userCode: `ABCD1234`,
        clientId: `exponential-cli`,
        status: `pending`,
        expiresAt: new Date(Date.now() - 1000),
      },
    ]
    await expect(caller.pendingLogin({ userCode: `ABCD-1234` })).rejects.toMatchObject({
      code: `NOT_FOUND`,
    })
  })
})

// #EXP-2231 (device-sandbox.json `hostCases`): what `devices.setSandboxHosts` stores.
describe(`normalizedSandboxHosts`, () => {
  it.each(deviceSandboxFixture.hostCases)(`$name`, (c) => {
    const entry = c as { host: string; expected: boolean; stored?: string }
    if (entry.expected) expect(normalizedSandboxHosts([entry.host])).toEqual([entry.stored ?? entry.host.trim().toLowerCase()])
    else expect(() => normalizedSandboxHosts([entry.host])).toThrow(DEVICE_SANDBOX_COPY.hostInvalid)
  })
  it(`dedupes in input order after normalising`, () => {
    expect(normalizedSandboxHosts([`b.lan:1`, `A.lan:2`, `B.LAN:1`, `a.lan:2`])).toEqual([`b.lan:1`, `a.lan:2`])
  })
  it(`refuses more than maxHosts`, () => {
    const many = Array.from({ length: SANDBOX_MAX_HOSTS + 1 }, (_, i) => `h${i}.lan:80`)
    expect(normalizedSandboxHosts(many.slice(0, SANDBOX_MAX_HOSTS))).toHaveLength(SANDBOX_MAX_HOSTS)
    expect(() => normalizedSandboxHosts(many)).toThrow(String(SANDBOX_MAX_HOSTS))
  })
})
