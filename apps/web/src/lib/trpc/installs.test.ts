import { beforeEach, describe, expect, it, vi } from "vitest"
import { createPublicKey, generateKeyPairSync, randomBytes, sign, verify, type KeyObject } from "node:crypto"

// installs (EXP-1457 / VAPP-37): the eNet install registry. Registration
// needs a fresh ed25519 signature by the install identity over the caller's
// user id; an endpoint belongs to one account; revoked is final; `list` is
// the non-revoked installs of the team's current members, never another
// team's.

vi.mock(`@/db/connection`, () => ({ db: {} }))

let db: FakeDb
vi.mock(`@/lib/auth/access`, () => ({
  resolveTeamAccess: vi.fn(async (userId: string, teamId: string) => {
    const member = db
      .rows(`team_members`)
      .some((row) => row.userId === userId && row.teamId === teamId)
    if (!member) {
      const { TRPCError } = await import(`@trpc/server`)
      throw new TRPCError({ code: `FORBIDDEN`, message: `Not a team member` })
    }
    return { kind: `member` }
  }),
}))

// VAPP-33: forSession reads the session through the visibility helpers.
const SESSIONS: Record<string, { id: string; userId: string; shared: boolean; teamId: string; deviceId: string }> = {}
vi.mock(`@/lib/sessions/access`, () => ({
  loadSessionForUser: vi.fn(async (userId: string, sessionId: string) => {
    const session = SESSIONS[sessionId]
    if (!session || !(session.shared || session.userId === userId)) {
      const { TRPCError } = await import(`@trpc/server`)
      throw new TRPCError({ code: `NOT_FOUND`, message: `Session not found` })
    }
    return session
  }),
  sessionDeviceOwner: vi.fn(async (session: { userId: string }) => session.userId),
}))

import {
  installMessage,
  installsRouter,
  MAX_INSTALLS_PER_USER,
  setTeamlessStarterFloorForTest,
  teamlessStarterEndpoints,
  versionAtLeast,
} from "@/lib/trpc/installs"
import { createFakeDb, type FakeDb } from "@/lib/emcp/upstream/test-db"
import registerFixture from "@exp/domain-contract/fixtures/install-register.json"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))
vi.mock(`@/lib/auth/device-sign-ins`, () => ({ holdSignInInTx: async () => true }))

const TEAM_A = `00000000-0000-4000-8000-00000000000a`
const TEAM_B = `00000000-0000-4000-8000-00000000000b`
const PERSONAL = `00000000-0000-4000-8000-00000000000c`

function caller(userId: string, clientVersion: string | null = null) {
  return installsRouter.createCaller({
    session: {
      user: { id: userId, name: userId, email: `${userId}@example.com` },
      session: { id: `sess-${userId}` },
    },
    db,
    request: new Request(`http://localhost/`, clientVersion ? { headers: { "x-client-version": clientVersion } } : {}),
  } as never)
}

type Identity = { endpointId: string; privateKey: KeyObject }

function identity(): Identity {
  const { publicKey, privateKey } = generateKeyPairSync(`ed25519`)
  const raw = publicKey.export({ format: `der`, type: `spki` }).subarray(12)
  return { endpointId: raw.toString(`hex`), privateKey }
}

const x25519 = () => randomBytes(32).toString(`base64url`)

function registration(
  userId: string,
  id: Identity,
  opts: { signedAt?: string; signFor?: string; x?: string; kind?: `desktop` | `daemon` | `ios` | `android` | `web`; deviceId?: string; label?: string } = {}
) {
  const x25519Public = opts.x ?? x25519()
  const signedAt = opts.signedAt ?? new Date().toISOString()
  const message = installMessage(opts.signFor ?? userId, id.endpointId, x25519Public, signedAt)
  return {
    kind: opts.kind ?? `ios`,
    label: opts.label,
    platform: `iOS 27`,
    deviceId: opts.deviceId,
    endpointId: id.endpointId,
    x25519Public,
    signedAt,
    signature: sign(null, Buffer.from(message, `utf8`), id.privateKey).toString(`base64url`),
  }
}

beforeEach(() => {
  db = createFakeDb({
    teams: [
      { id: TEAM_A, kind: `team` },
      { id: TEAM_B, kind: `team` },
      { id: PERSONAL, kind: `personal`, ownerId: `u1` },
    ],
    team_members: [
      { teamId: TEAM_A, userId: `u1` },
      { teamId: TEAM_A, userId: `u2` },
      { teamId: TEAM_B, userId: `u3` },
    ],
    devices: [
      { id: `11111111-1111-4111-8111-111111111111`, userId: `u1`, deviceId: `mac-1` },
      { id: `22222222-2222-4222-8222-222222222222`, userId: `u2`, deviceId: `mac-2` },
    ],
  })
})

describe(`installs.register`, () => {
  it(`accepts the shared fixture vector every install signs byte-exact`, async () => {
    const fx = registerFixture
    expect(installMessage(fx.userId, fx.endpointId, fx.x25519Public, fx.signedAt)).toBe(fx.message)
    expect(Buffer.from(fx.signature, `base64url`).toString(`hex`)).toBe(fx.signatureHex)
    vi.useFakeTimers({ toFake: [`Date`] })
    vi.setSystemTime(new Date(fx.signedAt))
    try {
      const { installId } = await caller(fx.userId).register({
        kind: `android`,
        endpointId: fx.endpointId,
        x25519Public: fx.x25519Public,
        signedAt: fx.signedAt,
        signature: fx.signature,
      })
      expect(installId).toBeTruthy()
    } finally {
      vi.useRealTimers()
    }
  })

  it(`stores a correctly signed install`, async () => {
    const id = identity()
    const input = registration(`u1`, id, { label: `Danny's phone` })
    const { installId } = await caller(`u1`).register(input)
    expect(db.rows(`installs`)).toMatchObject([
      {
        id: installId,
        userId: `u1`,
        kind: `ios`,
        label: `Danny's phone`,
        platform: `iOS 27`,
        deviceId: null,
        endpointId: id.endpointId,
        x25519Public: input.x25519Public,
      },
    ])
  })

  it(`refuses a bad signature, one for another user, and a malformed one`, async () => {
    const id = identity()
    const other = identity()
    const forged = { ...registration(`u1`, other), endpointId: id.endpointId }
    await expect(caller(`u1`).register(forged)).rejects.toMatchObject({ code: `BAD_REQUEST` })
    await expect(caller(`u1`).register(registration(`u1`, id, { signFor: `u2` }))).rejects.toMatchObject({
      code: `BAD_REQUEST`,
    })
    const tampered = registration(`u1`, id)
    await expect(caller(`u1`).register({ ...tampered, x25519Public: x25519() })).rejects.toMatchObject({
      code: `BAD_REQUEST`,
    })
    await expect(caller(`u1`).register({ ...tampered, signature: `abc` })).rejects.toMatchObject({
      code: `BAD_REQUEST`,
    })
    await expect(
      caller(`u1`).register({ ...tampered, endpointId: id.endpointId.toUpperCase() })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(db.rows(`installs`)).toHaveLength(0)
  })

  it(`refuses a signedAt outside ±10 minutes or not a timestamp`, async () => {
    const id = identity()
    const old = new Date(Date.now() - 11 * 60 * 1000).toISOString()
    const ahead = new Date(Date.now() + 11 * 60 * 1000).toISOString()
    for (const signedAt of [old, ahead, `yesterday`]) {
      await expect(caller(`u1`).register(registration(`u1`, id, { signedAt }))).rejects.toMatchObject({
        code: `BAD_REQUEST`,
      })
    }
    const recent = new Date(Date.now() - 9 * 60 * 1000).toISOString()
    await caller(`u1`).register(registration(`u1`, id, { signedAt: recent }))
    expect(db.rows(`installs`)).toHaveLength(1)
  })

  it(`is an idempotent upsert for the same user + endpoint`, async () => {
    const id = identity()
    const first = await caller(`u1`).register(registration(`u1`, id, { label: `old` }))
    const seen = db.rows(`installs`)[0]!.lastSeenAt
    const x = x25519()
    const again = await caller(`u1`).register(
      registration(`u1`, id, { label: `new`, x, kind: `desktop`, deviceId: `mac-1` })
    )
    expect(again.installId).toBe(first.installId)
    expect(db.rows(`installs`)).toHaveLength(1)
    expect(db.rows(`installs`)[0]).toMatchObject({
      label: `new`,
      x25519Public: x,
      kind: `desktop`,
      deviceId: `11111111-1111-4111-8111-111111111111`,
    })
    expect(db.rows(`installs`)[0]!.lastSeenAt).not.toBe(seen)
  })

  it(`resolves deviceId to the caller's own devices row only, desktop/daemon/phone only`, async () => {
    await expect(
      caller(`u1`).register(registration(`u1`, identity(), { kind: `daemon`, deviceId: `mac-2` }))
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    await expect(
      caller(`u1`).register(registration(`u1`, identity(), { kind: `web`, deviceId: `mac-1` }))
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    await caller(`u1`).register(registration(`u1`, identity(), { kind: `daemon`, deviceId: `mac-1` }))
    expect(db.rows(`installs`)).toMatchObject([
      { kind: `daemon`, deviceId: `11111111-1111-4111-8111-111111111111` },
    ])
  })

  it(`#EXP-2746: binds an ios or android install to the caller's own phone row`, async () => {
    await caller(`u1`).register(registration(`u1`, identity(), { kind: `ios`, deviceId: `mac-1` }))
    await caller(`u1`).register(registration(`u1`, identity(), { kind: `android`, deviceId: `mac-1` }))
    expect(db.rows(`installs`)).toMatchObject([
      { kind: `ios`, deviceId: `11111111-1111-4111-8111-111111111111` },
      { kind: `android`, deviceId: `11111111-1111-4111-8111-111111111111` },
    ])
    await expect(
      caller(`u1`).register(registration(`u1`, identity(), { kind: `android`, deviceId: `mac-2` }))
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  it(`refuses an endpoint another account registered (CONFLICT)`, async () => {
    const id = identity()
    await caller(`u1`).register(registration(`u1`, id))
    await expect(caller(`u2`).register(registration(`u2`, id))).rejects.toMatchObject({ code: `CONFLICT` })
    expect(db.rows(`installs`)).toMatchObject([{ userId: `u1` }])
  })

  it(`refuses a revoked endpoint (FORBIDDEN)`, async () => {
    const id = identity()
    const { installId } = await caller(`u1`).register(registration(`u1`, id))
    await caller(`u1`).revoke({ installId })
    await expect(caller(`u1`).register(registration(`u1`, id))).rejects.toMatchObject({ code: `FORBIDDEN` })
  })

  it(`caps live installs per user; revoking frees a slot`, async () => {
    const ids: string[] = []
    for (let i = 0; i < MAX_INSTALLS_PER_USER; i++) {
      ids.push((await caller(`u1`).register(registration(`u1`, identity()))).installId)
    }
    await expect(caller(`u1`).register(registration(`u1`, identity()))).rejects.toMatchObject({
      code: `BAD_REQUEST`,
    })
    // Re-registering an existing install is no new slot.
    expect(db.rows(`installs`)).toHaveLength(MAX_INSTALLS_PER_USER)
    await caller(`u1`).revoke({ installId: ids[0]! })
    await caller(`u1`).register(registration(`u1`, identity()))
    expect(db.rows(`installs`)).toHaveLength(MAX_INSTALLS_PER_USER + 1)
    // Another user is unaffected.
    await caller(`u2`).register(registration(`u2`, identity()))
  })
})

describe(`the stored registration (#EXP-1950)`, () => {
  it(`keeps the newest registration's signature and signedAt byte for byte, and serves them in list and mine`, async () => {
    const a1 = identity()
    const first = registration(`u1`, a1)
    await caller(`u1`).register(first)
    const again = registration(`u1`, a1, { x: first.x25519Public, signedAt: new Date(Date.now() + 1000).toISOString() })
    await caller(`u1`).register(again)
    const [mine] = await caller(`u1`).mine()
    expect(mine).toMatchObject({ registrationSignature: again.signature, registrationSignedAt: again.signedAt })
    const [listed] = await caller(`u2`).list({ teamId: TEAM_A })
    expect(listed).toMatchObject({ registrationSignature: again.signature, registrationSignedAt: again.signedAt })
    // A client re-checks the binding from what is served.
    const message = installMessage(`u1`, listed!.endpointId, listed!.x25519Public, listed!.registrationSignedAt!)
    const key = createPublicKey({ key: Buffer.concat([Buffer.from(`302a300506032b6570032100`, `hex`), Buffer.from(listed!.endpointId, `hex`)]), format: `der`, type: `spki` })
    expect(verify(null, Buffer.from(message, `utf8`), key, Buffer.from(listed!.registrationSignature!, `base64url`))).toBe(true)
  })
})

describe(`installs.list`, () => {
  it(`returns the team members' live installs, never another team's`, async () => {
    const a1 = identity()
    const a2 = identity()
    const revoked = identity()
    const b3 = identity()
    await caller(`u1`).register(registration(`u1`, a1))
    await caller(`u2`).register(registration(`u2`, a2, { kind: `android` }))
    const { installId } = await caller(`u2`).register(registration(`u2`, revoked))
    await caller(`u2`).revoke({ installId })
    await caller(`u3`).register(registration(`u3`, b3))

    const listed = await caller(`u1`).list({ teamId: TEAM_A })
    expect(listed.map((row) => row.endpointId).sort()).toEqual([a1.endpointId, a2.endpointId].sort())
    expect(listed.find((row) => row.endpointId === a2.endpointId)).toMatchObject({
      userId: `u2`,
      kind: `android`,
      platform: `iOS 27`,
    })
    expect(Object.keys(listed[0]!).sort()).toEqual(
      [`installId`, `userId`, `deviceId`, `kind`, `label`, `platform`, `endpointId`, `x25519Public`, `lastSeenAt`, `registrationSignature`, `registrationSignedAt`].sort()
    )

    expect((await caller(`u3`).list({ teamId: TEAM_B })).map((row) => row.endpointId)).toEqual([b3.endpointId])
  })

  it(`refuses a non-member`, async () => {
    await expect(caller(`u3`).list({ teamId: TEAM_A })).rejects.toMatchObject({ code: `FORBIDDEN` })
    await expect(caller(`u1`).list({ teamId: TEAM_B })).rejects.toMatchObject({ code: `FORBIDDEN` })
  })
})

describe(`installs.forSession (VAPP-33 discovery)`, () => {
  const S1 = `33333333-3333-4333-8333-333333333333`
  const S2 = `44444444-4444-4444-8444-444444444444`
  beforeEach(() => {
    SESSIONS[S1] = { id: S1, userId: `u1`, shared: false, teamId: TEAM_A, deviceId: `mac-1` }
    SESSIONS[S2] = { id: S2, userId: `u1`, shared: true, teamId: TEAM_A, deviceId: `mac-1` }
  })

  it(`returns the live desktop/daemon installs of the running machine, never phones or other machines`, async () => {
    const desktop = identity()
    const daemon = identity()
    const phone = identity()
    const gone = identity()
    const other = identity()
    await caller(`u1`).register(registration(`u1`, desktop, { kind: `desktop`, deviceId: `mac-1` }))
    await caller(`u1`).register(registration(`u1`, daemon, { kind: `daemon`, deviceId: `mac-1` }))
    await caller(`u1`).register(registration(`u1`, phone, { kind: `ios` }))
    const { installId } = await caller(`u1`).register(registration(`u1`, gone, { kind: `desktop`, deviceId: `mac-1` }))
    await caller(`u1`).revoke({ installId })
    await caller(`u2`).register(registration(`u2`, other, { kind: `desktop`, deviceId: `mac-2` }))

    const found = await caller(`u1`).forSession({ sessionId: S1 })
    expect(found.map((row) => row.endpointId).sort()).toEqual([desktop.endpointId, daemon.endpointId].sort())
    expect(Object.keys(found[0]!).sort()).toEqual([`endpointId`, `kind`])
  })

  it(`follows the visibility rule: a teammate sees a shared session's installs, not a private one's`, async () => {
    await caller(`u1`).register(registration(`u1`, identity(), { kind: `desktop`, deviceId: `mac-1` }))
    expect(await caller(`u2`).forSession({ sessionId: S2 })).toHaveLength(1)
    await expect(caller(`u2`).forSession({ sessionId: S1 })).rejects.toMatchObject({ code: `NOT_FOUND` })
  })

  // The released desktop / daemon refuse every eNet viewer of a session whose
  // team is not one of their SYNCED teams (crates/steer `user_in_team`: no
  // registry list for it), and a refused join opens no relay leg. The
  // personal team is never synced, so its sessions name no endpoint: the
  // viewer has no eNet feed and takes the sealed relay tunnel.
  it(`names no endpoint for a session in a personal team (the Assistant's conversation), so viewers take the relay`, async () => {
    const S3 = `55555555-5555-4555-8555-555555555555`
    SESSIONS[S3] = { id: S3, userId: `u1`, shared: false, teamId: PERSONAL, deviceId: `mac-1` }
    await caller(`u1`).register(registration(`u1`, identity(), { kind: `desktop`, deviceId: `mac-1` }))
    expect(await caller(`u1`).forSession({ sessionId: S1 })).toHaveLength(1)
    expect(await caller(`u1`).forSession({ sessionId: S3 })).toEqual([])
    await expect(caller(`u2`).forSession({ sessionId: S3 })).rejects.toMatchObject({ code: `NOT_FOUND` })
  })

  // #EXP-2082: a device that carries the starter rule (steer-enet.json
  // `access`, A TEAM WITHOUT A LIST) serves eNet again. The server knows an
  // install's version from its register's `x-client-version` header.
  it(`names a personal-team session's endpoints again once every install of its machine carries the starter rule`, async () => {
    const S3 = `55555555-5555-4555-8555-555555555555`
    SESSIONS[S3] = { id: S3, userId: `u1`, shared: false, teamId: PERSONAL, deviceId: `mac-1` }
    const [desktop, daemon] = [identity(), identity()]
    const as = (version: string | null) => caller(`u1`, version)
    setTeamlessStarterFloorForTest(`0.14.180`)
    try {
      // An install that never said its version: the relay.
      await as(null).register(registration(`u1`, desktop, { kind: `desktop`, deviceId: `mac-1` }))
      expect(await caller(`u1`).forSession({ sessionId: S3 })).toEqual([])
      // Below the floor: the relay.
      await as(`desktop/0.14.179`).register(registration(`u1`, desktop, { kind: `desktop`, deviceId: `mac-1` }))
      expect(await caller(`u1`).forSession({ sessionId: S3 })).toEqual([])
      // At the floor: named.
      await as(`desktop/0.14.180`).register(registration(`u1`, desktop, { kind: `desktop`, deviceId: `mac-1` }))
      expect((await caller(`u1`).forSession({ sessionId: S3 })).map((row) => row.endpointId)).toEqual([desktop.endpointId])
      // An OLDER daemon on the same machine may be the one running it: none.
      await as(`cli/0.14.171`).register(registration(`u1`, daemon, { kind: `daemon`, deviceId: `mac-1` }))
      expect(await caller(`u1`).forSession({ sessionId: S3 })).toEqual([])
      await as(`cli/0.15.0-staging`).register(registration(`u1`, daemon, { kind: `daemon`, deviceId: `mac-1` }))
      expect((await caller(`u1`).forSession({ sessionId: S3 })).map((row) => row.endpointId).sort()).toEqual(
        [desktop.endpointId, daemon.endpointId].sort()
      )
      // A regular team's session never reads the floor.
      expect(await caller(`u1`).forSession({ sessionId: S1 })).toHaveLength(2)
    } finally {
      setTeamlessStarterFloorForTest(null)
    }
    expect(await caller(`u1`).forSession({ sessionId: S3 })).toEqual([])
  })

  it(`versionAtLeast: numeric per segment, a suffix ignored, unknown = no`, () => {
    expect(versionAtLeast(`0.14.180`, `0.14.180`)).toBe(true)
    expect(versionAtLeast(`0.15.0`, `0.14.180`)).toBe(true)
    expect(versionAtLeast(`0.14.99`, `0.14.180`)).toBe(false)
    expect(versionAtLeast(`0.14.180-staging`, `0.14.180`)).toBe(true)
    expect(versionAtLeast(null, `0.14.180`)).toBe(false)
    expect(versionAtLeast(`dev`, `0.14.180`)).toBe(false)
    expect(versionAtLeast(`9.9.9`, null)).toBe(false)
    expect(teamlessStarterEndpoints([], `0.14.180`)).toEqual([])
  })
})

describe(`installs.mine + revoke`, () => {
  it(`lists the caller's own installs including revoked ones`, async () => {
    const keep = await caller(`u1`).register(registration(`u1`, identity()))
    const gone = await caller(`u1`).register(registration(`u1`, identity()))
    await caller(`u2`).register(registration(`u2`, identity()))
    await caller(`u1`).revoke({ installId: gone.installId })

    const mine = await caller(`u1`).mine()
    expect(mine).toHaveLength(2)
    expect(mine.find((row) => row.installId === keep.installId)!.revokedAt).toBeFalsy()
    expect(mine.find((row) => row.installId === gone.installId)!.revokedAt).toBeInstanceOf(Date)
  })

  it(`revokes only the caller's own installs (NOT_FOUND otherwise)`, async () => {
    const { installId } = await caller(`u1`).register(registration(`u1`, identity()))
    await expect(caller(`u2`).revoke({ installId })).rejects.toMatchObject({ code: `NOT_FOUND` })
    await expect(
      caller(`u1`).revoke({ installId: `99999999-9999-4999-8999-999999999999` })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
    expect(db.rows(`installs`)[0]!.revokedAt).toBeFalsy()
    await caller(`u1`).revoke({ installId })
    expect(db.rows(`installs`)[0]!.revokedAt).toBeInstanceOf(Date)
  })
})

describe(`#EXP-2707 trustAnswer serves member spaces without the client's flag`, () => {
  it(`lists the caller's own space install and its space approval`, async () => {
    const { trustAnswer } = await import(`@/lib/install-approvals`)
    const { SPACE_INSTALL_KIND, SPACE_APPROVAL_KIND } = await import(`@/lib/spaces/grant`)
    const base = { userId: `u1`, x25519Public: `x`, registrationSignature: null, registrationSignedAt: null, approvalRequestedAt: null, label: null, revokedAt: null }
    db = createFakeDb({
      installs: [
        { ...base, id: `i-phone`, endpointId: `e-phone`, kind: `ios`, createdAt: new Date(1) },
        { ...base, id: `i-space`, endpointId: `e-space`, kind: SPACE_INSTALL_KIND, createdAt: new Date(2) },
      ],
      install_approvals: [
        { id: `a1`, kind: SPACE_APPROVAL_KIND, subjectInstallId: `i-space`, subjectEndpointId: `e-space`, approverEndpointId: `e-phone`, signature: `s`, createdAt: new Date(3) },
      ],
    })
    const answer = await trustAnswer(db as never, `u1`, { ownOnly: true })
    expect(answer.installs.map((row) => row.installId)).toEqual([`i-phone`, `i-space`])
    expect(answer.approvals.map((row) => row.kind)).toEqual([SPACE_APPROVAL_KIND])
  })
})
