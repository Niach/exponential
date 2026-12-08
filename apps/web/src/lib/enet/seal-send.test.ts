// @vitest-environment node
import { describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/sealed-content.json"
import { b64urlEncode, openBody, openCard, pushPublicKey, unwrapTreeKey } from "@exp/domain-contract/sealed-content"
import { KeyHolder, type SessionKeysApi } from "./key-holder"
import { NoKeyError, sealAnswerInput, sealSendInput, cardInTree, sendSealed, sendSealedAction, type ActionCard, type InstallRow, type SealDeps, type SealSessionRow } from "./seal-send"
import { memoryTreeKeyStore } from "./tree-key-store"
import { answeredCard } from "@/lib/sessions/card-answer"

// EXP-1459: what the web sends (contract addenda 1+2 of #EXP-1458):
// sealed text, `seal` inline for a root the send creates, `sealedName`,
// `mentionUserIds`, `sealedCard` for an answer to a sealed card.

const hex = (text: string) => Uint8Array.from(text.match(/../g)!.map((b) => parseInt(b, 16)))
const ME = `u-me`
const INSTALL = `00000000-0000-4000-8000-0000000000aa`
const PHONE = `00000000-0000-4000-8000-0000000000bb`
const DEVICE_INSTALL = `00000000-0000-4000-8000-0000000000cc`
const OTHER_INSTALL = `00000000-0000-4000-8000-0000000000dd`
const phoneSecret = hex(`33`.repeat(32))
const deviceSecret = hex(`44`.repeat(32))
const pub = (secret: Uint8Array) => b64urlEncode(pushPublicKey(secret))

function holderWith(api: Partial<SessionKeysApi> = {}) {
  const full: SessionKeysApi = {
    mine: async () => [],
    pending: async () => [],
    wrap: async () => ({}),
    create: vi.fn(async () => ({})),
    due: async () => [],
    ...api,
  }
  return { holder: new KeyHolder(ME, INSTALL, hex(fixture.install.secret), { api: full, store: memoryTreeKeyStore() }), api: full }
}

function deps(holder: KeyHolder | undefined, rows: SealSessionRow[] = []): SealDeps {
  const mine: InstallRow[] = [
    { installId: INSTALL, x25519Public: fixture.install.x25519Public },
    { installId: PHONE, x25519Public: pub(phoneSecret) },
    { installId: `revoked`, x25519Public: pub(phoneSecret), revokedAt: `2026-10-01` },
  ]
  const team: InstallRow[] = [
    ...mine,
    { installId: DEVICE_INSTALL, x25519Public: pub(deviceSecret), deviceId: `dev-row-1`, userId: `u-host` },
    { installId: OTHER_INSTALL, x25519Public: pub(hex(`55`.repeat(32))), userId: `u-other` },
  ]
  return {
    holder,
    me: ME,
    session: (id) => rows.find((row) => row.id === id),
    sessions: () => rows,
    deviceRowIds: (machine) => (machine === `machine-1` ? [`dev-row-1`] : []),
    myInstalls: async () => mine,
    teamInstalls: async () => team,
    userIdsByEmail: (emails) => emails.flatMap((email) => (email === `dana@acme.dev` ? [`u-dana`] : [])),
    issueIdsByIdentifier: (_team, identifiers) => identifiers.flatMap((id) => (id === `EXP-12` ? [`i-12`] : [])),
    sendTarget: async () => ({ rootId: null, epoch: null, publicKey: null }),
    publicKey: async () => undefined,
  }
}

const keyedRoot: SealSessionRow = {
  id: `r1`,
  rootId: `r1`,
  parentId: null,
  teamId: `t1`,
  userId: ME,
  deviceId: `machine-1`,
  shared: false,
  sealPublicKey: fixture.tree.publicKey,
  sealEpoch: 1,
}

describe(`sealSendInput`, () => {
  it(`a new chat carries its first key inline, wrapped for my installs and the target device`, async () => {
    const { holder } = holderWith()
    const sealed = await sealSendInput(
      { teamId: `t1`, deviceId: `machine-1`, text: `Ship it @dana@acme.dev #EXP-12 #NOPE-1`, name: `Launch` },
      deps(holder)
    )
    const { seal, text, sealedName, mentionUserIds, refIssueIds } = sealed.input
    expect(sealed.input.name).toBeUndefined()
    expect(mentionUserIds).toEqual([`u-dana`])
    expect(refIssueIds).toEqual([`i-12`])
    expect(seal?.installId).toBe(INSTALL)
    expect(seal?.epoch).toBe(1)
    expect(seal?.wraps.map((w) => w.installId).sort()).toEqual([INSTALL, PHONE, DEVICE_INSTALL].sort())
    const deviceWrap = seal!.wraps.find((w) => w.installId === DEVICE_INSTALL)!
    const secret = unwrapTreeKey(deviceSecret, deviceWrap.wrapped)
    const keys = new Map([[1, secret]])
    expect(openBody(text!, keys)).toEqual({ status: `opened`, epoch: 1, text: `Ship it @dana@acme.dev #EXP-12 #NOPE-1` })
    expect(openBody(sealedName!, keys).text).toBe(`Launch`)
    // The send's result names the new root: this install keeps the key.
    await sealed.after({ sessionId: `new-root` })
    expect(holder.current(`new-root`)?.publicKey).toBe(seal!.publicKey)
  })

  it(`a message into a keyed tree seals to the root's synced public key`, async () => {
    const child = { ...keyedRoot, id: `c1`, parentId: `r1`, sealPublicKey: null, sealEpoch: null }
    const sealed = await sealSendInput({ sessionId: `c1`, text: `next` }, deps(holderWith().holder, [keyedRoot, child]))
    expect(sealed.input.seal).toBeUndefined()
    expect(openBody(sealed.input.text!, new Map([[1, hex(fixture.tree.secret)]])).text).toBe(`next`)
  })

  it(`an existing keyless root gets its key first (sessionKeys.create)`, async () => {
    const { holder, api } = holderWith()
    const root = { ...keyedRoot, sealPublicKey: null, sealEpoch: null }
    const sealed = await sealSendInput({ sessionId: `r1`, text: `hi` }, deps(holder, [root]))
    expect(api.create).toHaveBeenCalledTimes(1)
    const made = (api.create as ReturnType<typeof vi.fn>).mock.calls[0]![0]
    expect(made.rootId).toBe(`r1`)
    expect(made.wraps.map((w: { installId: string }) => w.installId).sort()).toEqual([INSTALL, PHONE, DEVICE_INSTALL].sort())
    expect(openBody(sealed.input.text!, holder.keysFor(`r1`)).text).toBe(`hi`)
  })

  it(`a keyless root this install cannot key waits for its device's key, never plaintext (EDE-97)`, async () => {
    const { holder } = holderWith({ create: vi.fn(async () => Promise.reject(new Error(`NOT_FOUND`))) })
    const root = { ...keyedRoot, userId: `u-other`, sealPublicKey: null, sealEpoch: null }
    let polls = 0
    const waiting = {
      ...deps(holder, [root]),
      waits: { holderMs: 10, keyMs: 50, pollMs: 1 },
      sleep: async () => {},
      publicKey: async () => (++polls >= 3 ? { epoch: 1, publicKey: fixture.tree.publicKey } : undefined),
    }
    const sealed = await sealSendInput({ sessionId: `r1`, text: `hey @dana@acme.dev` }, waiting)
    expect(openBody(sealed.input.text!, new Map([[1, hex(fixture.tree.secret)]]))).toMatchObject({ status: `opened`, text: `hey @dana@acme.dev` })
    expect(sealed.input.mentionUserIds).toEqual([`u-dana`])
    // No key within the wait: the send fails, nothing leaves in clear.
    const never = { ...waiting, publicKey: async () => undefined, waits: { holderMs: 1, keyMs: 0, pollMs: 1 } }
    await expect(sealSendInput({ sessionId: `r1`, text: `hey` }, never)).rejects.toThrow(fixture.clearTree.noKeyRefusal)
  })

  it(`the first message to an agent creates its conversation's key inline`, async () => {
    const sealed = await sealSendInput({ agentId: `a1`, text: `hello` }, deps(holderWith().holder))
    expect(sealed.input.seal?.wraps.length).toBeGreaterThan(0)
    // An existing conversation with that agent is a keyed root: no inline key.
    const conversation = { ...keyedRoot, id: `conv`, rootId: `conv`, agentId: `a1` }
    const again = await sealSendInput({ agentId: `a1`, text: `hello` }, deps(holderWith().holder, [conversation]))
    expect(again.input.seal).toBeUndefined()
  })

  it(`without a key holder the send fails (EDE-97), a holder coming up is waited for`, async () => {
    const input = { sessionId: `r1`, text: `plain` }
    const none = { ...deps(undefined, [keyedRoot]), waits: { holderMs: 1, keyMs: 1, pollMs: 1 } }
    await expect(sealSendInput(input, none)).rejects.toThrow(fixture.clearTree.noKeyRefusal)
    await expect(sealSendInput(input, { ...none, awaitHolder: async () => undefined })).rejects.toThrow(fixture.clearTree.noKeyRefusal)
    const late = { ...none, awaitHolder: async () => holderWith().holder }
    expect((await sealSendInput(input, late)).input.text).toMatch(/^exp-sealed:v1:1:/)
    // An attachment-only send is not sealed (unchanged).
    const bare = { sessionId: `r1`, attachmentIds: [`a`] }
    expect((await sealSendInput(bare, none)).input).toBe(bare)
  })

  it(`an outside-MCP (clear) tree takes plaintext and is never keyed (EDE-97)`, async () => {
    const { holder, api } = holderWith()
    const clear = { ...keyedRoot, sealPublicKey: null, sealEpoch: null, clearTree: true }
    for (const h of [undefined, holder]) {
      const sealed = await sealSendInput({ sessionId: `r1`, text: `hi @dana@acme.dev` }, deps(h, [clear]))
      expect(sealed.input.text).toBe(`hi @dana@acme.dev`)
      expect(sealed.input.seal).toBeUndefined()
    }
    expect(api.create).not.toHaveBeenCalled()
    // A clear conversation the store has not synced yet: the server says so.
    const unsynced = { ...deps(holder), sendTarget: async () => ({ rootId: `r1`, epoch: null, publicKey: null, clearTree: true }) }
    const sealed = await sealSendInput({ agentId: `a1`, teamId: `t1`, text: `hi` }, unsynced)
    expect(sealed.input.text).toBe(`hi`)
    expect(sealed.input.seal).toBeUndefined()
    expect(api.create).not.toHaveBeenCalled()
  })
})

describe(`sealAnswerInput`, () => {
  it(`re-seals the FULL card with the answer, clear answered`, async () => {
    const { holder } = holderWith({ mine: async () => [{ rootId: `r1`, epoch: 1, wrapped: fixture.wrap.wrapped }] })
    await holder.start()
    const open = fixture.card.splits[0]!
    const out = sealAnswerInput({ card: open.envelope, rootId: `r1` }, keyedRoot, { answers: [`Postgres`] }, holder)
    expect(`sealedCard` in out).toBe(true)
    const sealedCard = (out as { sealedCard: Record<string, unknown> }).sealedCard
    expect(sealedCard.answered).toBe(true)
    expect(sealedCard.question).toBeUndefined()
    const opened = openCard(sealedCard, new Map([[1, hex(fixture.tree.secret)]]))
    expect(opened.card).toMatchObject({ kind: `question`, question: `Which database?`, answer: `Postgres`, answers: [`Postgres`] })
  })

  it(`a plan decision keeps decision + fresh in clear`, async () => {
    const { holder } = holderWith({ mine: async () => [{ rootId: `r1`, epoch: 1, wrapped: fixture.wrap.wrapped }] })
    await holder.start()
    const plan = fixture.card.splits[2]!
    const out = sealAnswerInput({ card: plan.envelope, rootId: `r1` }, keyedRoot, { decision: `approved`, fresh: true, answers: { scope: [`All`] } }, holder) as {
      decision: string
      fresh: boolean
      sealedCard: Record<string, unknown>
    }
    expect(out.decision).toBe(`approved`)
    expect(out.fresh).toBe(true)
    expect(out.sealedCard).toMatchObject({ kind: `plan`, decision: `approved`, fresh: true })
  })

  it(`a plaintext card answers as before; a sealed one without its key refuses`, () => {
    const input = { answer: `Postgres` }
    expect(sealAnswerInput({ card: { kind: `question`, question: `?` }, rootId: `r1` }, keyedRoot, input, undefined)).toBe(input)
    expect(() => sealAnswerInput({ card: fixture.card.splits[0]!.envelope, rootId: `r1` }, keyedRoot, input, undefined)).toThrow()
  })
})

describe(`sealAnswerInput (escalated stand-in)`, () => {
  it(`answers an origin this install cannot open from the mirror's copy, sealed to the origin tree`, () => {
    const open = fixture.card.splits[0]!
    const out = sealAnswerInput(
      { card: open.envelope, rootId: `origin-root` },
      undefined,
      { answers: [`SQLite`] },
      { keysFor: () => new Map(), current: () => undefined },
      { card: open.card, key: { epoch: 2, publicKey: fixture.rotatedTree.publicKey } }
    ) as { sealedCard: Record<string, unknown> }
    const opened = openCard(out.sealedCard, new Map([[2, hex(fixture.rotatedTree.secret)]]))
    expect(opened.card).toMatchObject({ kind: `question`, answer: `SQLite` })
  })
})

// EXP-1486: the fixture's answer cases end to end: the stored card alone
// picks the wire, and the server's `answeredCard` accepts every one.
describe(`sealAnswerInput (fixture answerCases)`, () => {
  type Card = Record<string, unknown>
  const storedCard = (stored: Card): Card =>
    typeof stored.split === `string` ? (fixture.card.splits.find((s) => s.name === stored.split)!.envelope as Card) : stored
  for (const c of fixture.answerCases as Array<Record<string, unknown> & { name: string; input: Record<string, unknown> }>) {
    it(c.name, async () => {
      const card = storedCard(c.stored as Card)
      let holder: KeyHolder | undefined
      if (c.keys === `tree`) {
        holder = holderWith({ mine: async () => [{ rootId: `r1`, epoch: 1, wrapped: fixture.wrap.wrapped }] }).holder
        await holder.start()
      }
      const root = c.keys === `tree` ? keyedRoot : { ...keyedRoot, sealPublicKey: null, sealEpoch: null }
      const run = () => sealAnswerInput({ card: card as never, rootId: `r1` }, root, c.input as never, holder)
      if (c.wire === `refused`) {
        expect(run).toThrow()
        return
      }
      const out = run() as Record<string, unknown>
      if (c.wire === `clear`) {
        expect(out).toBe(c.input)
      } else {
        const sealedCard = out.sealedCard as Card
        expect(Object.keys(out).sort()).toEqual([`sealedCard`, ...Object.keys(c.input).filter((k) => k === `decision` || k === `fresh`)].sort())
        expect(sealedCard).toMatchObject(c.clear as Card)
        expect(openCard(sealedCard, new Map([[1, hex(fixture.tree.secret)]])).card).toMatchObject(c.opened as Card)
      }
      const stamped = answeredCard(card as never, out as never)
      expect(stamped.ok).toBe(true)
      expect(stamped.ok && stamped.card).toMatchObject(c.server as Card)
    })
  }
})

// #FEED-248 (sealed-content.json `staleTree`): the synced store is a cache.
describe(`sealSendInput (fixture staleTree)`, () => {
  const stale = fixture.staleTree
  const treeKey = { epoch: 1, publicKey: fixture.tree.publicKey }
  for (const c of stale.cases) {
    it(c.name, async () => {
      const asks: string[] = []
      const serverKeyed = c.server === `keyed`
      const { holder } = holderWith({
        create: vi.fn(async () => {
          asks.push(`create`)
          if (serverKeyed) throw new Error(stale.refusal)
          return {}
        }),
      })
      const local =
        c.local === `missing`
          ? []
          : [{ ...keyedRoot, agentId: `a1`, ...(c.local === `keyless` ? { sealPublicKey: null, sealEpoch: null } : {}) }]
      const base = deps(holder, local)
      const d: SealDeps = {
        ...base,
        sendTarget: async () => {
          asks.push(`sendTarget`)
          return c.server === `none`
            ? { rootId: null, epoch: null, publicKey: null }
            : { rootId: `r1`, ...(serverKeyed ? treeKey : { epoch: null, publicKey: null }) }
        },
        publicKey: async () => {
          asks.push(`publicKeys`)
          return serverKeyed ? treeKey : undefined
        },
      }
      const input = c.send === `agent` ? { agentId: `a1`, teamId: `t1`, text: `hi` } : { sessionId: `r1`, text: `hi` }
      const sealed = await sealSendInput(input, d)
      expect(asks).toEqual(c.asks)
      if (c.wire === `inline`) {
        expect(sealed.input.seal?.epoch).toBe(1)
        return
      }
      expect(sealed.input.seal).toBeUndefined()
      const keys = c.wire === `create` ? holder.keysFor(`r1`) : new Map([[1, hex(fixture.tree.secret)]])
      expect(openBody(sealed.input.text!, keys).text).toBe(`hi`)
    })
  }

  for (const c of stale.retryCases) {
    it(c.name, async () => {
      // The tab missed the keyed conversation; the server knows it.
      const d: SealDeps = { ...deps(holderWith().holder), sendTarget: async () => ({ rootId: `r1`, ...treeKey }) }
      const sent: Array<Record<string, unknown>> = []
      let refusals = c.refusals
      const run = sendSealed({ agentId: `a1`, teamId: `t1`, text: `hi` }, d, async (input) => {
        sent.push(input)
        if (refusals-- > 0) throw new Error(stale.refusal)
        return { sessionId: `r1` }
      })
      if (c.outcome === `sent`) await expect(run).resolves.toEqual({ sessionId: `r1` })
      else await expect(run).rejects.toThrow(stale.refusal)
      expect(sent).toHaveLength(c.sends)
      // The re-send is sealed to the server's key, never a new inline one.
      expect(sent.at(-1)!.seal).toBeUndefined()
      expect(openBody(sent.at(-1)!.text as string, new Map([[1, hex(fixture.tree.secret)]])).text).toBe(`hi`)
    })
  }

  it(`an older server's raw epoch refusal is re-sealed too; anything else is not`, async () => {
    const d = deps(holderWith().holder, [keyedRoot])
    let calls = 0
    await sendSealed({ sessionId: `r1`, text: `hi` }, d, async () => {
      if (calls++ === 0) throw new Error(`The tree is at epoch 3`)
      return { sessionId: `r1` }
    })
    expect(calls).toBe(2)
    calls = 0
    await expect(
      sendSealed({ sessionId: `r1`, text: `hi` }, d, async () => {
        calls++
        throw new Error(`Session not found`)
      })
    ).rejects.toThrow(`Session not found`)
    expect(calls).toBe(1)
  })
})

// #EXP-2141: a keyed first send answered with another send's row.
describe(`sendSealed (fixture dedupedSend)`, () => {
  const ROOT = `00000000-0000-4000-8000-0000000000e1`
  /** What sealSendInput made, and the tree as the server has it. */
  async function run(input: Parameters<typeof sendSealed>[0], server: string) {
    const asked: string[] = []
    const { holder } = holderWith({
      // The first send's seal wrapped the tree's key to this install.
      mine: async ({ rootIds }) => (rootIds?.includes(ROOT) ? [{ rootId: ROOT, epoch: 1, wrapped: fixture.wrap.wrapped }] : []),
    })
    let own = ``
    const d: SealDeps = {
      ...deps(holder),
      publicKey: async (rootId) => {
        asked.push(rootId)
        if (server === `unknown`) throw new Error(`offline`)
        if (server === `keyless`) return undefined
        if (server === `own`) return { epoch: 1, publicKey: own }
        return { epoch: server === `other` ? 1 : 2, publicKey: fixture.tree.publicKey }
      },
    }
    await sendSealed(input, d, async (sealed) => {
      own = sealed.seal!.publicKey
      return { sessionId: ROOT }
    })
    return { holder, own, asked }
  }

  for (const c of fixture.dedupedSend.cases) {
    it(c.name, async () => {
      const { holder, own, asked } = await run(
        { agentId: `a1`, teamId: `t1`, text: `hi`, ...(c.keyed ? { clientMessageId: `c1` } : {}) } as never,
        c.server
      )
      expect(asked).toEqual(c.asks ? [ROOT] : [])
      // `fetch` = the chat's rows open here: the server's key, never this send's.
      expect(holder.current(ROOT)?.publicKey).toBe(c.step === `fetch` ? fixture.tree.publicKey : own)
    })
  }

  it(`a reload's resend names a chat this tab has not synced yet: its key is never replaced, whatever its epoch`, async () => {
    for (const server of [`other`, `otherEpoch`]) {
      const { holder, own } = await run({ sessionId: ROOT, teamId: `t1`, text: `hi`, clientMessageId: `c1` } as never, server)
      expect(holder.current(ROOT)?.publicKey).not.toBe(own)
      expect(holder.current(ROOT)?.publicKey).toBe(fixture.tree.publicKey)
    }
  })

  it(`a wrap not served yet is asked for again by the next pass`, async () => {
    let served = false
    const { holder } = holderWith({ mine: async () => (served ? [{ rootId: ROOT, epoch: 1, wrapped: fixture.wrap.wrapped }] : []) })
    await holder.fetchKey(ROOT, 1)
    expect(holder.current(ROOT)).toBeUndefined()
    served = true
    await holder.pass()
    expect(holder.current(ROOT)?.publicKey).toBe(fixture.tree.publicKey)
  })
})

describe(`#EXP-1960 keyless trees (fixture clearTree.keylessCases), real shapes`, () => {
  // Real-shaped ids: uuids for sessions, teams and installs; `sessions.device_id`
  // and `installs.list`'s `deviceId` = the MACHINE id, `devices.id` = a row uuid.
  const TEAM = `5b0c1f7e-2d4a-4b8e-9c61-0f3a7d2e9b14`
  const ROOT = `8e2f6a90-1c3b-4d5e-8f70-a1b2c3d4e5f6`
  const MACHINE = `0e85e497-b91c-48de-a99a-9e9f29c3ba85`
  const DEVICE_ROW = `c41d8a2e-7b6f-4e3a-9d10-5f2e8c7b6a49`
  const TEAMMATE = `ptobS12jrytMAoSNc7Jzi33t3aS8ucan`
  const trpcError = (code: string, message: string) => Object.assign(new Error(message), { data: { code, httpStatus: 0 } })
  /** A pre-#EDE-97 chat: never keyed, not clear, idle on its device. */
  const preEde97: SealSessionRow = {
    id: ROOT,
    rootId: ROOT,
    parentId: null,
    teamId: TEAM,
    userId: ME,
    deviceId: MACHINE,
    shared: false,
    sealPublicKey: null,
    sealEpoch: null,
    clearTree: false,
  }
  const realDeps = (holder: KeyHolder, extra: Partial<SealDeps> = {}): SealDeps & { slept: number[] } => {
    const slept: number[] = []
    const base = deps(holder, [preEde97])
    return {
      ...base,
      deviceRowIds: (machine) => (machine === MACHINE ? [DEVICE_ROW] : []),
      teamInstalls: async () => [
        { installId: INSTALL, x25519Public: fixture.install.x25519Public, userId: ME, deviceId: null },
        // The teammate's daemon hosting my chat on its shared box (`installs.list` shape).
        { installId: DEVICE_INSTALL, x25519Public: pub(deviceSecret), userId: TEAMMATE, deviceId: MACHINE },
        { installId: OTHER_INSTALL, x25519Public: pub(hex(`55`.repeat(32))), userId: TEAMMATE, deviceId: `another-machine` },
      ],
      waits: { holderMs: 10, keyMs: 20_000, pollMs: 1000 },
      sleep: async (ms) => {
        slept.push(ms)
      },
      slept,
      ...extra,
    }
  }
  const tree = new Map([[1, hex(fixture.tree.secret)]])

  it(`a teammate's shared host gets the key: its install is matched by the machine id`, async () => {
    const { holder, api } = holderWith()
    await sealSendInput({ sessionId: ROOT, text: `hi` }, realDeps(holder))
    const made = (api.create as ReturnType<typeof vi.fn>).mock.calls[0]![0]
    expect(made.wraps.map((w: { installId: string }) => w.installId).sort()).toEqual([INSTALL, PHONE, DEVICE_INSTALL].sort())
    expect(unwrapTreeKey(deviceSecret, made.wraps.find((w: { installId: string }) => w.installId === DEVICE_INSTALL).wrapped)).toBeTruthy()
  })

  it(`not a reader + an idle device: the device is asked to key it, the send is sealed once it did`, async () => {
    const create = vi.fn(async () => Promise.reject(trpcError(`NOT_FOUND`, `Session not found`)))
    const { holder } = holderWith({ create })
    let polls = 0
    const requestKey = vi.fn(async () => ({ state: `requested` as const }))
    const d = realDeps(holder, {
      requestKey,
      publicKey: async () => (++polls >= 2 ? { epoch: 1, publicKey: fixture.tree.publicKey } : undefined),
    })
    const sealed = await sealSendInput({ sessionId: ROOT, text: `still there?` }, d)
    expect(create).toHaveBeenCalledTimes(1)
    expect(requestKey).toHaveBeenCalledWith(ROOT)
    expect(openBody(sealed.input.text!, tree)).toMatchObject({ status: `opened`, text: `still there?` })
  })

  it(`not a reader and no device hosts the tree: fails at once, no silent wait`, async () => {
    const { holder } = holderWith({ create: vi.fn(async () => Promise.reject(trpcError(`NOT_FOUND`, `Session not found`))) })
    const publicKey = vi.fn(async () => undefined)
    const d = realDeps(holder, { requestKey: async () => ({ state: `noHost` as const }), publicKey })
    await expect(sealSendInput({ sessionId: ROOT, text: `hi` }, d)).rejects.toThrow(fixture.clearTree.noKeyRefusal)
    expect(publicKey).not.toHaveBeenCalled()
    expect(d.slept).toEqual([])
  })

  it(`a real NOT_FOUND from requestKey keeps the bare wait (then the refusal)`, async () => {
    const { holder } = holderWith({ create: vi.fn(async () => Promise.reject(trpcError(`NOT_FOUND`, `Session not found`))) })
    const publicKey = vi.fn(async () => undefined)
    const d = realDeps(holder, {
      requestKey: async () => Promise.reject(trpcError(`NOT_FOUND`, `Session not found`)),
      publicKey,
      waits: { holderMs: 1, keyMs: 0, pollMs: 1 },
    })
    await expect(sealSendInput({ sessionId: ROOT, text: `hi` }, d)).rejects.toThrow(fixture.clearTree.noKeyRefusal)
    expect(publicKey).toHaveBeenCalled()
  })

  it(`the device answers with the key at once: sealed without a wait`, async () => {
    const { holder } = holderWith({ create: vi.fn(async () => Promise.reject(trpcError(`NOT_FOUND`, `Session not found`))) })
    const d = realDeps(holder, { requestKey: async () => ({ state: `keyed` as const, epoch: 1, publicKey: fixture.tree.publicKey }) })
    const sealed = await sealSendInput({ sessionId: ROOT, text: `hi` }, d)
    expect(openBody(sealed.input.text!, tree).text).toBe(`hi`)
    expect(d.slept).toEqual([])
  })

  it(`a 5xx on create is retried, then keyed by this install`, async () => {
    let calls = 0
    const create = vi.fn(async () => (++calls === 1 ? Promise.reject(trpcError(`INTERNAL_SERVER_ERROR`, `boom`)) : {}))
    const { holder } = holderWith({ create })
    const requestKey = vi.fn()
    const d = realDeps(holder, { requestKey })
    const sealed = await sealSendInput({ sessionId: ROOT, text: `hi` }, d)
    expect(create).toHaveBeenCalledTimes(2)
    expect(d.slept).toEqual([fixture.clearTree.createRetryMs])
    expect(requestKey).not.toHaveBeenCalled()
    expect(openBody(sealed.input.text!, holder.keysFor(ROOT)).text).toBe(`hi`)
  })

  it(`no answer on every attempt: fails after createAttempts, never waits for a key`, async () => {
    const create = vi.fn(async () => Promise.reject(new TypeError(`Failed to fetch`)))
    const { holder } = holderWith({ create })
    const publicKey = vi.fn(async () => undefined)
    const d = realDeps(holder, { publicKey })
    await expect(sealSendInput({ sessionId: ROOT, text: `hi` }, d)).rejects.toThrow(fixture.clearTree.noKeyRefusal)
    expect(create).toHaveBeenCalledTimes(fixture.clearTree.createAttempts)
    expect(publicKey).not.toHaveBeenCalled()
  })

  it(`a refused wrap: once more wrapped for my own installs only`, async () => {
    let calls = 0
    const create = vi.fn(async () =>
      ++calls === 1 ? Promise.reject(trpcError(`BAD_REQUEST`, fixture.clearTree.wrapRefusal)) : {}
    )
    const { holder } = holderWith({ create })
    await sealSendInput({ sessionId: ROOT, text: `hi` }, realDeps(holder))
    expect(create).toHaveBeenCalledTimes(2)
    const retried = (create.mock.calls as unknown as Array<[{ wraps: Array<{ installId: string }> }]>)[1]![0]
    expect(retried.wraps.map((w) => w.installId).sort()).toEqual([INSTALL, PHONE].sort())
  })

  it(`a clear tree the store did not know as one: plaintext`, async () => {
    const { holder } = holderWith({
      create: vi.fn(async () => Promise.reject(trpcError(`BAD_REQUEST`, fixture.clearTree.clearRefusal))),
    })
    const sent = await sealSendInput({ sessionId: ROOT, text: `hi` }, realDeps(holder))
    expect(sent.input.text).toBe(`hi`)
  })
})

describe(`sendSealedAction (#VAPP-342, app-actions.json sealedWrites)`, () => {
  const answer = (sessionId: string) => ({ content: [{ type: `text`, text: JSON.stringify({ sessionId }) }] })
  const noCard = async (): Promise<ActionCard | undefined> => undefined

  it(`an app's Stop into the viewer's sealed chat leaves sealed, its other args untouched`, async () => {
    const sent: Record<string, unknown>[] = []
    const result = await sendSealedAction(
      `exponential_sessions_send`,
      { sessionId: `r1`, text: `[Wohnung Watch] stop`, wakeOn: [`pr:1`] },
      { ...deps(holderWith().holder, [keyedRoot]), findCard: noCard },
      async (args) => (sent.push(args), answer(`r1`))
    )
    expect(result).toEqual(answer(`r1`))
    expect(sent).toHaveLength(1)
    const { text, ...rest } = sent[0]!
    expect(rest).toEqual({ sessionId: `r1`, wakeOn: [`pr:1`] })
    expect(openBody(text as string, new Map([[1, hex(fixture.tree.secret)]]))).toMatchObject({ status: `opened`, text: `[Wohnung Watch] stop` })
  })

  it(`a new root's name leaves as sealedName with its key inline, kept for the result's session`, async () => {
    const { holder } = holderWith()
    const sent: Record<string, unknown>[] = []
    await sendSealedAction(
      `exponential_sessions_send`,
      { teamId: `t1`, deviceId: `machine-1`, name: `Watch`, text: `go` },
      { ...deps(holder), findCard: noCard },
      async (args) => (sent.push(args), answer(`new-root`))
    )
    expect(sent[0]!.name).toBeUndefined()
    expect(typeof sent[0]!.sealedName).toBe(`string`)
    expect(holder.current(`new-root`)?.publicKey).toBe((sent[0]!.seal as { publicKey: string }).publicKey)
  })

  it(`no key holder: nothing leaves (EDE-97), the call is never made`, async () => {
    const call = vi.fn(async () => answer(`r1`))
    await expect(sendSealedAction(`exponential_sessions_send`, { sessionId: `r1`, text: `stop` }, { ...deps(undefined, [keyedRoot]), findCard: noCard }, call)).rejects.toBeInstanceOf(NoKeyError)
    expect(call).not.toHaveBeenCalled()
  })

  it(`a refused tools/call rejects with the server's sentence`, async () => {
    const refused = { content: [{ type: `text`, text: `The session is in another team` }], isError: true }
    await expect(
      sendSealedAction(`exponential_sessions_send`, { sessionId: `r1`, text: `stop` }, { ...deps(holderWith().holder, [keyedRoot]), findCard: noCard }, async () => refused)
    ).rejects.toThrow(`The session is in another team`)
  })

  it(`an answer to a SEALED card leaves re-sealed inside the card, never in clear`, async () => {
    const { holder } = holderWith({ mine: async () => [{ rootId: `r1`, epoch: 1, wrapped: fixture.wrap.wrapped }] })
    await holder.start()
    const card = { id: `m1`, card: fixture.card.splits[0]!.envelope as Record<string, unknown>, rootId: `r1` }
    const sent: Record<string, unknown>[] = []
    await sendSealedAction(
      `exponential_sessions_send`,
      { sessionId: `r1`, answer: { answers: [`Postgres`] } },
      { ...deps(holder, [keyedRoot]), findCard: async () => card },
      async (args) => (sent.push(args), answer(`r1`))
    )
    const sentAnswer = sent[0]!.answer as Record<string, unknown>
    expect(Object.keys(sentAnswer).sort()).toEqual([`messageId`, `sealedCard`])
    expect(sentAnswer.messageId).toBe(`m1`)
    expect(JSON.stringify(sent[0])).not.toContain(`Postgres`)
    expect(openCard(sentAnswer.sealedCard as Record<string, unknown>, new Map([[1, hex(fixture.tree.secret)]])).card).toMatchObject({ answer: `Postgres` })
  })

  it(`an answer the tree's key cannot seal (no card found in a keyed tree, no key) is never sent`, async () => {
    const call = vi.fn(async () => answer(`r1`))
    const args = { sessionId: `r1`, answer: { answer: `Postgres` } }
    await expect(sendSealedAction(`exponential_sessions_send`, args, { ...deps(holderWith().holder, [keyedRoot]), findCard: noCard }, call)).rejects.toThrow()
    const card = { id: `m1`, card: fixture.card.splits[0]!.envelope as Record<string, unknown>, rootId: `r1` }
    await expect(sendSealedAction(`exponential_sessions_send`, args, { ...deps(undefined, [keyedRoot]), findCard: async () => card }, call)).rejects.toThrow()
    expect(call).not.toHaveBeenCalled()
  })

  it(`a plaintext card's answer goes as given`, async () => {
    const sent: Record<string, unknown>[] = []
    const plain = { ...keyedRoot, sealPublicKey: null, sealEpoch: null }
    const args = { sessionId: `r1`, answer: { answer: `Postgres` } }
    await sendSealedAction(
      `exponential_sessions_send`,
      args,
      { ...deps(holderWith().holder, [plain]), findCard: async () => ({ id: `m1`, card: { kind: `question`, question: `?` }, rootId: `r1` }) },
      async (a) => (sent.push(a), answer(`r1`))
    )
    expect(sent[0]).toEqual(args)
  })

  it(`cardInTree: the named message, else the session's newest unanswered question or plan`, () => {
    const tree = {
      content: [
        {
          type: `text`,
          text: JSON.stringify({
            root: { id: `r1` },
            messages: [
              { id: `a`, sessionId: `s1`, card: { kind: `question` }, answeredAt: null },
              { id: `b`, sessionId: `s1`, card: { kind: `plan` }, answeredAt: `2026-12-07` },
              { id: `c`, sessionId: `s2`, card: { kind: `plan` }, answeredAt: null },
              { id: `d`, sessionId: `s1`, card: null, answeredAt: null },
            ],
          }),
        },
      ],
    }
    expect(cardInTree(tree, `s1`, undefined)?.id).toBe(`a`)
    expect(cardInTree(tree, `s1`, `b`)).toEqual({ id: `b`, card: { kind: `plan` }, rootId: `r1` })
    expect(cardInTree({ content: [{ type: `text`, text: `nope` }] }, `s1`, undefined)).toBeUndefined()
  })
})
