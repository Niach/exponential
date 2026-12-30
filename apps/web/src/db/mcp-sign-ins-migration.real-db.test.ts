// @vitest-environment node
// Migration 0366 against REAL Postgres, replayed on data as a server of the
// previous release leaves it: each `mcp_grants` row moves to the one sign-in
// it was made for, every sign-in whose limits are not certain has to be made
// again, and nothing reaches more than before.
import { readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"
import { describe, expect, it } from "vitest"
import { sql } from "drizzle-orm"
import { inRollback, probeRealDb, shadowTables, type RealDbTx } from "@/test/real-db"

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'mcp_sign_ins') AS ok`)
if (!ready.ok) console.info(`[mcp-sign-ins-migration.real-db] skipped: ${ready.reason}`)

const TABLES = [`mcp_grants`, `mcp_sign_ins`, `oauth2_refresh_tokens`, `oauth2_access_tokens`, `event_webhook_subscriptions`, `mcp_tasks`]
const dataStatements = readFileSync(join(dirname(fileURLToPath(import.meta.url)), `out`, `0366_exp2967_mcp_sign_ins.sql`), `utf8`)
  .split(`--> statement-breakpoint`)
  .map((s) => s.replace(/^\s*--.*$/gm, ``).trim())
  .filter((s) => /^(UPDATE|WITH|DELETE)/.test(s))

let n = 0
type Code = string | null
/** Minutes before now; `updated` = when the last consent wrote the row. */
const grant = (tx: RealDbTx, g: { client?: string; kind?: string; board?: string; all?: boolean; created: number; updated?: number }) =>
  tx.execute(sql`
    INSERT INTO mcp_grants (user_id, client_id, kind, all_teams, board_ids, created_at, updated_at)
    VALUES ('u', ${g.client ?? `c`}, ${g.kind ?? `builtin`}, ${g.all ?? false}, ${JSON.stringify(g.board ? [g.board] : [])}::jsonb,
      now() - ${g.created} * interval '1 minute', now() - ${g.updated ?? g.created} * interval '1 minute')`)
/** A sign-in's tokens: the first `at` minutes ago (+2 s), rotated since when
 *  `rotated`. */
async function family(tx: RealDbTx, f: { client?: string; code: Code; at: number; rotated?: boolean; dead?: boolean; resource?: string }) {
  const row = async (created: number, revoked: boolean) => {
    const id = `t${++n}`
    const resources = f.resource ? sql`ARRAY[${f.resource}]` : sql`NULL`
    const at = sql`(now() AT TIME ZONE 'UTC') - ${created} * interval '1 minute' + interval '2 seconds'`
    const expires = sql`(now() AT TIME ZONE 'UTC') + ${f.dead ? -1 : 1} * interval '1 hour'`
    await tx.execute(sql`INSERT INTO oauth2_refresh_tokens (id, token, client_id, user_id, authorization_code_id, resources, expires_at, created_at, revoked, scopes)
      VALUES (${id}, ${id}, ${f.client ?? `c`}, 'u', ${f.code}, ${resources}, ${expires}, ${at}, ${revoked ? sql`now()` : sql`NULL`}, ARRAY['openid'])`)
    await tx.execute(sql`INSERT INTO oauth2_access_tokens (id, token, client_id, user_id, authorization_code_id, resources, refresh_id, expires_at, created_at, scopes)
      VALUES (${id}, ${id}, ${f.client ?? `c`}, 'u', ${f.code}, ${resources}, ${id}, ${expires}, ${at}, ARRAY['openid'])`)
  }
  await row(f.at, Boolean(f.rotated))
  if (f.rotated) await row(1, false)
}

async function migrated(seed: (tx: RealDbTx) => Promise<void>, check: (r: { signIns: Record<string, unknown>[]; tokens: Code[] }, tx: RealDbTx) => Promise<void> | void) {
  await inRollback(async (tx) => {
    await shadowTables(tx, TABLES, sql`false`)
    await seed(tx)
    for (const statement of dataStatements) await tx.execute(sql.raw(statement))
    const signIns = (await tx.execute(sql`SELECT client_id AS client, kind, authorization_code_id AS code, all_teams AS "all", board_ids AS boards FROM mcp_sign_ins ORDER BY authorization_code_id`)).rows
    const tokens = (await tx.execute<{ code: Code }>(sql`
      SELECT DISTINCT authorization_code_id AS code FROM (SELECT authorization_code_id FROM oauth2_refresh_tokens UNION ALL SELECT authorization_code_id FROM oauth2_access_tokens) t ORDER BY 1`)).rows
    await check({ signIns, tokens: tokens.map((t) => t.code) }, tx)
  })
}

describe.skipIf(!ready.ok)(`0365: the sign-ins of a server that updates`, () => {
  it(`a client with one consent keeps it, however often it refreshed`, async () => {
    await migrated(
      async (tx) => {
        await grant(tx, { board: `web`, created: 9000 })
        await family(tx, { code: `a`, at: 9000, rotated: true })
      },
      async ({ signIns, tokens }, tx) => {
        expect(signIns).toEqual([{ client: `c`, kind: `builtin`, code: `a`, all: false, boards: [`web`] }])
        expect(tokens).toEqual([`a`])
        // Last used = its newest token, a minute ago (+2 s).
        expect((await tx.execute(sql`SELECT round(extract(epoch FROM now() - last_used_at))::int AS s FROM mcp_sign_ins`)).rows).toEqual([{ s: 58 }])
      }
    )
  })

  it(`tokens carried over from 1.6 name no code: one consent keeps them all, a repeated one keeps none`, async () => {
    await migrated(
      async (tx) => {
        await grant(tx, { board: `web`, created: 90_000 })
        await family(tx, { code: null, at: 80_000 })
        await family(tx, { code: null, at: 70_000, rotated: true })
        await grant(tx, { client: `twice`, board: `web`, created: 90_000, updated: 70_000 })
        await family(tx, { client: `twice`, code: null, at: 70_000 })
      },
      ({ signIns, tokens }) => {
        expect(signIns).toHaveLength(1)
        expect(signIns[0]).toMatchObject({ client: `c`, boards: [`web`] })
        expect(tokens).toEqual([signIns[0]!.code])
      }
    )
  })

  it(`nothing is guessed: a client that consented more than once, or has two sign-ins, keeps none`, async () => {
    await migrated(
      async (tx) => {
        // The last consent's own family, whatever the timing says.
        await grant(tx, { all: true, created: 5000, updated: 100 })
        await family(tx, { code: `a`, at: 5000, rotated: true })
        await family(tx, { code: `b`, at: 100 })
        // One family right after a second consent: it may be the first one's.
        await grant(tx, { client: `late`, all: true, created: 101, updated: 100 })
        await family(tx, { client: `late`, code: `c`, at: 100 })
        // The last consent was never used.
        await grant(tx, { client: `unused`, all: true, created: 5000, updated: 100 })
        await family(tx, { client: `unused`, code: `d`, at: 5000, rotated: true })
        // One consent, two families, one of them ended.
        await grant(tx, { client: `pair`, all: true, created: 5000 })
        await family(tx, { client: `pair`, code: `e`, at: 5000 })
        await family(tx, { client: `pair`, code: `f`, at: 4000, dead: true })
        // One consent, a named family beside a carried-over one.
        await grant(tx, { client: `mixed`, all: true, created: 5000, updated: 4000 })
        await family(tx, { client: `mixed`, code: null, at: 5000 })
        await family(tx, { client: `mixed`, code: `g`, at: 4000 })
      },
      ({ signIns, tokens }) => expect([signIns, tokens]).toEqual([[], []])
    )
  })

  it(`a client with a grant of each kind, or tokens for the other endpoint, signs in again`, async () => {
    await migrated(
      async (tx) => {
        await grant(tx, { board: `web`, created: 5000 })
        await grant(tx, { kind: `apps`, created: 100 })
        await family(tx, { code: `tools`, at: 5000, rotated: true, resource: `https://x.test/api/mcp` })
        await grant(tx, { client: `other`, kind: `apps`, created: 100 })
        await family(tx, { client: `other`, code: `o`, at: 100, resource: `https://x.test/api/mcp` })
        await grant(tx, { client: `apps`, kind: `apps`, created: 100 })
        await family(tx, { client: `apps`, code: `z`, at: 100, resource: `https://x.test/api/mcp/apps` })
      },
      ({ signIns }) => expect(signIns.map((s) => [s.code, s.kind])).toEqual([[`z`, `apps`]])
    )
  })

  it(`an expired sign-in, a token without any grant and a grant without a token leave nothing`, async () => {
    await migrated(
      async (tx) => {
        await grant(tx, { all: true, created: 5000 })
        await family(tx, { code: `old`, at: 5000, dead: true })
        await family(tx, { client: `none`, code: `n`, at: 10 })
        await grant(tx, { client: `empty`, all: true, created: 5000 })
      },
      async ({ signIns, tokens }, tx) => {
        expect([signIns, tokens]).toEqual([[], []])
        // The previous release, still serving during the deploy, keeps its table.
        expect((await tx.execute(sql`SELECT 1 FROM mcp_grants`)).rows).toHaveLength(2)
      }
    )
  })

  it(`running work follows a client's only sign-in, and nobody when there were two`, async () => {
    await migrated(
      async (tx) => {
        for (const client of [`c`, `two`]) {
          await grant(tx, { client, board: `web`, created: 5000, updated: client === `two` ? 100 : 5000 })
          await family(tx, { client, code: client, at: client === `two` ? 100 : 5000 })
          await tx.execute(sql`INSERT INTO event_webhook_subscriptions (public_id, user_id, client_id, name, arguments_key, url, secret_ciphertext, position_tx_id, position_seq)
            VALUES (${client}, 'u', ${client}, 'issue.created', '{}', ${`https://${client}.test`}, 's', '1', 1)`)
          await tx.execute(sql`INSERT INTO mcp_tasks (id, user_id, "grant", principal, kind, expires_at) VALUES (${client}, 'u', ${`oauth:${client}`}, ${`user:u|client:oauth:${client}`}, 'events', now() + interval '1 day')`)
        }
        await family(tx, { client: `two`, code: `other`, at: 4000 })
      },
      async (_, tx) => {
        const [own] = (await tx.execute<{ id: string }>(sql`SELECT id FROM mcp_sign_ins WHERE client_id = 'c'`)).rows
        expect((await tx.execute(sql`SELECT client_id AS c, sign_in_id AS s FROM event_webhook_subscriptions ORDER BY 1`)).rows).toEqual([{ c: `c`, s: own!.id }, { c: `two`, s: null }])
        expect((await tx.execute(sql`SELECT principal AS p FROM mcp_tasks ORDER BY id`)).rows).toEqual([{ p: `user:u|client:oauth:${own!.id}` }, { p: `user:u|client:oauth:two` }])
      }
    )
  })
})
