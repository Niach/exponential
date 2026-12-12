// @vitest-environment node
import { describe, expect, it } from "vitest"
import { sql } from "drizzle-orm"
import { inRollback, probeRealDb } from "@/test/real-db"

// #EXP-2713 (#EXP-2386): migration 0346 narrows `sidebar_layout.section` to
// `team`, the only section the server writes (trpc/sidebar-layout.ts).

const ready = await probeRealDb(
  `SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE indexname = 'idx_agents_defaults_device') AS ok`
)
if (!ready.ok) console.info(`[legacy-cleanup.real-db] skipped: ${ready.reason}`)

describe.skipIf(!ready.ok)(`legacy cleanup (real DB)`, () => {
  it(`a sidebar_layout row outside section team is refused`, async () => {
    await inRollback(async (tx) => {
      await expect(
        tx.execute(sql`
          INSERT INTO sidebar_layout (user_id, team_id, section, kind, target_id)
          VALUES ('nobody', gen_random_uuid(), 'board', 'item', gen_random_uuid())
        `)
      ).rejects.toMatchObject({ cause: { constraint: `sidebar_layout_section_check` } })
    })
  })
})
