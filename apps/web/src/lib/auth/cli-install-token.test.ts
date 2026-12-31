// @vitest-environment node
import { describe, expect, it, vi } from "vitest"
import { PgDialect } from "drizzle-orm/pg-core"
import {
  createInstallToken,
  generateInstallToken,
  mintCloudInstallToken,
  hashInstallToken,
  isInstallTokenShape,
} from "./cli-install-token"
import {
  redeemInstallTokenRequest,
  type RedeemDeps,
} from "./cli-install-token-redeem"

vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/auth`, () => ({ auth: {} }))

describe(`install token shape (EXP-1111)`, () => {
  it(`mints expi_ + 32 random bytes and stores only the sha256 hex`, () => {
    const a = generateInstallToken()
    const b = generateInstallToken()
    expect(a.token).toMatch(/^expi_[A-Za-z0-9_-]{43}$/)
    expect(a.token).not.toBe(b.token)
    expect(a.tokenHash).toMatch(/^[0-9a-f]{64}$/)
    expect(a.tokenHash).toBe(hashInstallToken(a.token))
    expect(isInstallTokenShape(a.token)).toBe(true)
    expect(isInstallTokenShape(`expu_${a.token.slice(5)}`)).toBe(false)
    expect(isInstallTokenShape(`expi_short`)).toBe(false)
    expect(isInstallTokenShape(42)).toBe(false)
  })
})

describe(`createInstallToken`, () => {
  it(`revokes the caller's earlier unused tokens: one live token per user`, async () => {
    const calls: string[] = []
    let deleteWhere: unknown
    const database = {
      delete: () => ({
        where: async (cond: unknown) => {
          calls.push(`delete`)
          deleteWhere = cond
        },
      }),
      insert: () => ({
        values: async () => {
          calls.push(`insert`)
        },
      }),
    }
    const now = new Date(`2026-09-29T10:00:00Z`)
    const minted = await createInstallToken(database as never, `user-1`, null, now)

    expect(calls).toEqual([`delete`, `insert`])
    const { sql, params } = new PgDialect().sqlToQuery(deleteWhere as never)
    // Every row of the caller, unused ones included — not just spent/expired;
    // #EXP-2363: never a cloud device's guest token.
    expect(sql).toBe(`("cli_install_tokens"."user_id" = $1 and "cli_install_tokens"."cloud_device_id" is null)`)
    expect(params).toEqual([`user-1`])
    expect(minted.expiresAt.getTime()).toBe(now.getTime() + 15 * 60 * 1000)
  })
})

describe(`mintCloudInstallToken (#EXP-2363)`, () => {
  it(`marks the token with its cloud device and revokes only that device's earlier one`, async () => {
    let deleteWhere: unknown
    let inserted: Record<string, unknown> | undefined
    const database = {
      delete: () => ({ where: async (cond: unknown) => void (deleteWhere = cond) }),
      insert: () => ({ values: async (v: Record<string, unknown>) => void (inserted = v) }),
    }
    const now = new Date(`2026-12-03T10:00:00Z`)
    const minted = await mintCloudInstallToken(database as never, `user-1`, `cd-1`, now)
    expect(isInstallTokenShape(minted.token)).toBe(true)
    const { sql, params } = new PgDialect().sqlToQuery(deleteWhere as never)
    expect(sql).toBe(`"cli_install_tokens"."cloud_device_id" = $1`)
    expect(params).toEqual([`cd-1`])
    expect(inserted).toEqual({
      userId: `user-1`,
      cloudDeviceId: `cd-1`,
      tokenHash: hashInstallToken(minted.token),
      expiresAt: new Date(now.getTime() + 15 * 60 * 1000),
    })
  })

  it(`logs the token when it is made, by ids only`, async () => {
    const info = vi.spyOn(console, `info`).mockImplementation(() => {})
    try {
      const database = { delete: () => ({ where: async () => {} }), insert: () => ({ values: async () => {} }) }
      const minted = await mintCloudInstallToken(database as never, `user-1`, `cd-1`)
      const lines = info.mock.calls.map(([line]) => String(line))
      expect(lines).toHaveLength(1)
      expect(JSON.parse(lines[0]!.slice(10))).toMatchObject({ kind: `install-token-created`, userId: `user-1`, bySessionId: null, cloudDeviceId: `cd-1` })
      expect(lines[0]).not.toContain(minted.token)
    } finally {
      info.mockRestore()
    }
  })
})

function redeem(body: unknown, deps: Partial<RedeemDeps> = {}, cloudDeviceId: string | null = null) {
  const claimed = new Set<string>()
  const valid = generateInstallToken().token
  const full: RedeemDeps = {
    // Single use, like the conditional UPDATE.
    claim: async (token) => {
      if (token !== valid || claimed.has(token as string)) return null
      claimed.add(token as string)
      return { userId: `user-1`, cloudDeviceId, signedInWith: null }
    },
    createSession: async (userId) => ({ token: `session-for-${userId}`, id: `sid-${userId}` }),
    bindCloud: async () => {
      throw new Error(`a dialog token binds nothing`)
    },
    allow: () => true,
    ...deps,
  }
  const send = (payload: unknown) =>
    redeemInstallTokenRequest(
      new Request(`http://localhost/api/cli/install-token/redeem`, {
        method: `POST`,
        headers: { "content-type": `application/json` },
        body: typeof payload === `string` ? payload : JSON.stringify(payload),
      }),
      full
    )
  return {
    send: () => send(body === `VALID` ? { token: valid } : body),
    sendAgain: () => send({ token: valid }),
  }
}

describe(`POST /api/cli/install-token/redeem`, () => {
  it(`trades a valid token once for a Bearer session token`, async () => {
    const { send, sendAgain } = redeem(`VALID`)
    const first = await send()
    expect(first.status).toBe(200)
    expect(await first.json()).toEqual({
      access_token: `session-for-user-1`,
      token_type: `Bearer`,
    })
    expect(first.headers.get(`cache-control`)).toBe(`no-store`)
    const second = await sendAgain()
    expect(second.status).toBe(400)
    expect(await second.json()).toEqual({ error: `invalid_token` })
  })

  it(`answers invalid_token for junk, unknown tokens and bad JSON`, async () => {
    for (const body of [{ token: `expi_nope` }, {}, `not json`, null]) {
      const res = await redeem(body).send()
      expect(res.status).toBe(400)
      expect(await res.json()).toEqual({ error: `invalid_token` })
    }
  })

  it(`binds the session of a cloud device's token to that device (#EXP-2363)`, async () => {
    const bound: string[] = []
    const res = await redeem(`VALID`, { bindCloud: async (cd, sid) => void bound.push(`${cd}:${sid}`) }, `cd-1`).send()
    expect(res.status).toBe(200)
    expect(bound).toEqual([`cd-1:sid-user-1`])
  })

  it(`is rate-limited per IP`, async () => {
    const res = await redeem(`VALID`, { allow: () => false }).send()
    expect(res.status).toBe(429)
  })
})
