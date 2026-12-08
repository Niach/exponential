import { z } from "zod"
import { AGENT_MEMORY_LIMITS } from "@exp/domain-contract/agent-memory"
import { agentMemoryTypeSchema } from "@exp/db-schema/domain"
import { router, authedProcedure } from "@/lib/trpc"
import { resolveTeamAccess } from "@/lib/auth/access"
import { loadSessionForUser } from "@/lib/sessions/access"
import { assertDeviceHost } from "@/lib/sessions/host"
import { applyMemoryUpsert, type MemoryResult } from "@/lib/agent-memory"

// Team-shared agent memory (part of #EXP-2584; fixtures/agent-memory.json).
// The launcher's ONE write: what changed in the profile's memory dir since
// it last synced (new or edited files, deleted ones), or the one-time
// import of a device's existing store. Server-only rows: no shape, no MCP
// tool, no UI; the launch list rides on `sessions.brief {withMemories}`.

// NUL bytes are valid JSON/zod strings but unstorable in Postgres (22P05).
const hasNoNul = (value: string) => !value.includes(`\u0000`)

const nameSchema = z
  .string()
  .max(AGENT_MEMORY_LIMITS.nameMax)
  .regex(new RegExp(AGENT_MEMORY_LIMITS.namePattern), `Use lowercase letters, numbers and hyphens`)

const isoSchema = z.string().datetime({ offset: true })

export const memoryUpsertInputSchema = z.strictObject({
  sessionId: z.string().uuid(),
  mode: z.enum([`sync`, `import`]).default(`sync`),
  writes: z
    .array(
      z.strictObject({
        name: nameSchema,
        description: z.string().trim().min(1).max(AGENT_MEMORY_LIMITS.descriptionMax).refine(hasNoNul),
        type: agentMemoryTypeSchema,
        body: z
          .string()
          .refine(hasNoNul)
          .refine((value) => value.trim().length > 0, { message: `Body must not be empty` })
          .refine((value) => Buffer.byteLength(value, `utf8`) <= AGENT_MEMORY_LIMITS.bodyMaxBytes, {
            message: `Body is too long`,
          }),
        writtenAt: isoSchema,
      })
    )
    .max(AGENT_MEMORY_LIMITS.upsertMaxWrites)
    .default([]),
  archives: z
    .array(z.strictObject({ name: nameSchema, writtenAt: isoSchema }))
    .max(AGENT_MEMORY_LIMITS.upsertMaxWrites)
    .default([]),
})

export const memoriesRouter = router({
  /** The running device's sync: only the account its session's device runs
   *  under, for a member of the session's team. Per entry, in order:
   *  created | updated | unchanged | stale | skipped | refused (a `user`
   *  memory from someone else's device) | archived | missing. */
  upsert: authedProcedure
    .input(memoryUpsertInputSchema)
    .mutation(async ({ ctx, input }): Promise<{ results: MemoryResult[] }> => {
      const userId = ctx.session.user.id
      const run = await loadSessionForUser(userId, input.sessionId)
      await assertDeviceHost(userId, run)
      await resolveTeamAccess(userId, run.teamId, `read`)
      const results = await ctx.db.transaction((tx) =>
        applyMemoryUpsert(tx, { run, callerId: userId }, { mode: input.mode, writes: input.writes, archives: input.archives })
      )
      return { results }
    }),
})
