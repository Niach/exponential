// @vitest-environment node
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { eq, sql } from "drizzle-orm"
import { agents, devices, sessions, teams } from "@/db/schema"
import { inRollback, probeRealDb, retryingConflict } from "@/test/real-db"

// Owner 2026-12-21 (contract `codingModel.retired`): migration 0358 rewrites
// every stored `sonnet` pick to `opus` (= Opus 5.6) against the REAL migrated
// Postgres: a device's launch defaults (each agent's model, computer use,
// genUI model + fallback; the CAS stamp moves), an agent definition's model
// and a live session's model + subagent model. Everything else stays: other
// keys and agents, other models, an ended session's history. Idempotent.

const ready = await probeRealDb(
  `SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'devices' AND column_name = 'launch_defaults_updated_at') AS ok`
)
if (!ready.ok) console.info(`[opus56-retire-sonnet.real-db] skipped: ${ready.reason}`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const statements = readFileSync(join(__dirname, `out/0358_opus56_retire_sonnet.sql`), `utf8`)
  .split(`--> statement-breakpoint`)
  .map((statement) => statement.trim())
  .filter(Boolean)

describe.skipIf(!ready.ok)(`0358: stored sonnet picks become opus (Opus 5.6)`, () => {
  it(`rewrites devices, agents and live sessions, keeps the rest, and runs twice`, async () => {
    await retryingConflict(() =>
      inRollback(async (tx) => {
        const me = `opus56-${id8()}`
        await tx.execute(sql`
          INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
          VALUES (${me}, 'Tester', ${`${me}@opus56.test`}, true, false, now(), now())
        `)
        const [team] = await tx
          .insert(teams)
          .values({ name: `Personal`, slug: `opus56-${id8()}`, kind: `personal`, ownerId: me })
          .returning({ id: teams.id })
        const stale = new Date(`2026-12-01T00:00:00Z`)
        const sonnetBox = `dev-${id8()}`
        const opusBox = `dev-${id8()}`
        await tx.insert(devices).values([
          {
            userId: me,
            deviceId: sonnetBox,
            label: `mint`,
            kind: `desktop`,
            launchDefaultsUpdatedAt: stale,
            launchDefaults: {
              defaultAgent: `claude`,
              computerUse: true,
              computerUseModel: `sonnet`,
              genuiModel: `sonnet`,
              genuiFallback: `sonnet`,
              agents: { claude: { model: `sonnet`, effort: `high` }, codex: { model: `gpt-6.3-astra` } },
            },
          },
          {
            userId: me,
            deviceId: opusBox,
            label: `mac`,
            kind: `desktop`,
            launchDefaultsUpdatedAt: stale,
            launchDefaults: { computerUseModel: `haiku`, genuiModel: `local:r9-4b`, genuiFallback: `haiku`, agents: { claude: { model: `fable` } } },
          },
        ])
        const [pinned] = await tx
          .insert(agents)
          .values({
            teamId: team!.id,
            name: `Release`,
            instructions: ``,
            triggers: [],
            defaults: { deviceId: sonnetBox, cli: `claude`, account: null, model: `sonnet` },
            ownerId: me,
          })
          .returning({ id: agents.id })
        const [unpinned] = await tx
          .insert(agents)
          .values({
            teamId: team!.id,
            name: `Triage`,
            instructions: ``,
            triggers: [],
            defaults: { deviceId: sonnetBox, cli: `claude`, account: null, model: `haiku` },
            ownerId: me,
          })
          .returning({ id: agents.id })
        const live = crypto.randomUUID()
        const ended = crypto.randomUUID()
        for (const [id, status] of [
          [live, `running`],
          [ended, `ended`],
        ] as const) {
          await tx.insert(sessions).values({
            id,
            rootId: id,
            teamId: team!.id,
            userId: me,
            deviceId: sonnetBox,
            shared: true,
            status,
            cli: `claude`,
            model: `sonnet`,
            subagentModel: `sonnet`,
          } as never)
        }

        const migrate = async () => {
          for (const statement of statements) await tx.execute(sql.raw(statement))
        }
        await migrate()

        const box = async (deviceId: string) =>
          (await tx.select().from(devices).where(eq(devices.deviceId, deviceId)))[0]!
        const moved = await box(sonnetBox)
        expect(moved.launchDefaults).toEqual({
          defaultAgent: `claude`,
          computerUse: true,
          computerUseModel: `opus`,
          genuiModel: `opus`,
          genuiFallback: `opus`,
          agents: { claude: { model: `opus`, effort: `high` }, codex: { model: `gpt-6.3-astra` } },
        })
        expect(moved.launchDefaultsUpdatedAt!.getTime()).toBeGreaterThan(stale.getTime())
        const kept = await box(opusBox)
        expect(kept.launchDefaults).toEqual({ computerUseModel: `haiku`, genuiModel: `local:r9-4b`, genuiFallback: `haiku`, agents: { claude: { model: `fable` } } })
        expect(kept.launchDefaultsUpdatedAt!.getTime()).toBe(stale.getTime())

        const definition = async (id: string) => (await tx.select().from(agents).where(eq(agents.id, id)))[0]!.defaults
        expect((await definition(pinned!.id)).model).toBe(`opus`)
        expect((await definition(unpinned!.id)).model).toBe(`haiku`)

        const row = async (id: string) => (await tx.select().from(sessions).where(eq(sessions.id, id)))[0]!
        expect(await row(live)).toMatchObject({ model: `opus`, subagentModel: `opus` })
        expect(await row(ended)).toMatchObject({ model: `sonnet`, subagentModel: `sonnet` })

        // A second run matches nothing: the stamp a device converged to stays.
        const stamp = (await box(sonnetBox)).launchDefaultsUpdatedAt
        await migrate()
        expect((await box(sonnetBox)).launchDefaultsUpdatedAt).toEqual(stamp)
      })
    )
  })
})
