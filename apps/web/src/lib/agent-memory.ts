// Team-shared agent memory (part of #EXP-2584; spec: packages/domain-contract
// fixtures/agent-memory.json). The server half: the run's rows, the launch
// list `sessions.brief {withMemories}` hands the launcher, and the writes
// `memories.upsert` brings back. The rules themselves (scope precedence,
// last writer wins, import dedup) are the pure fixture reference.

import { and, eq, isNull, or, type SQL } from "drizzle-orm"
import {
  decideArchive,
  decideUpsert,
  launchMemories,
  oneLine,
  normalizeBody,
  type AgentMemoryFile,
  type AgentMemoryRow,
  type AgentMemoryScope,
  type UpsertMode,
} from "@exp/domain-contract/agent-memory"
import { agentMemories, type AgentMemory, type Session } from "@/db/schema"
import type { Db } from "@/lib/sessions/tx"

/** The run a memory call speaks for, and who calls. Private (`user`)
 *  memories exist for the run only when the CALLER is its member: a shared
 *  device's host never reads or writes someone else's. */
export interface MemoryRun {
  run: Pick<Session, `id` | `teamId` | `userId` | `repositoryId`>
  callerId: string
}

/** One memory as the launcher writes it (`sessions.brief` `memories`). */
export interface LaunchMemory extends AgentMemoryFile {
  updatedAt: string
}

const privateVisible = ({ run, callerId }: MemoryRun) => run.userId === callerId

function scopeOf(row: Pick<AgentMemory, `repositoryId` | `userId`>): AgentMemoryScope {
  if (row.userId !== null) return `private`
  return row.repositoryId === null ? `team` : `repo`
}

function toRule(row: AgentMemory): AgentMemoryRow {
  return {
    id: row.id,
    name: row.name,
    scope: scopeOf(row),
    type: row.type,
    description: row.description,
    body: row.body,
    updatedAt: row.updatedAt.toISOString(),
    archivedAt: row.archivedAt?.toISOString() ?? null,
  }
}

/** Every row the run sees, live and archived: team-wide, its repository's
 *  and (for its own member) the member's private ones. */
export async function runMemoryRows(database: Db, memoryRun: MemoryRun): Promise<AgentMemory[]> {
  const { run } = memoryRun
  const shared = isNull(agentMemories.userId)
  const scopes: SQL[] = [and(shared, isNull(agentMemories.repositoryId))!]
  if (run.repositoryId) scopes.push(and(shared, eq(agentMemories.repositoryId, run.repositoryId))!)
  if (privateVisible(memoryRun)) {
    scopes.push(and(eq(agentMemories.userId, run.userId), isNull(agentMemories.repositoryId))!)
  }
  return database
    .select()
    .from(agentMemories)
    .where(and(eq(agentMemories.teamId, run.teamId), or(...scopes)))
}

/** The launch list: one live row per name, newest first, within the
 *  fixture's byte budget. */
export async function launchMemoriesFor(database: Db, memoryRun: MemoryRun): Promise<LaunchMemory[]> {
  const rows = await runMemoryRows(database, memoryRun)
  return launchMemories(rows.map(toRule)).map((row) => ({
    name: row.name,
    description: row.description,
    type: row.type,
    body: row.body,
    updatedAt: row.updatedAt,
  }))
}

export interface MemoryWrite extends AgentMemoryFile {
  writtenAt: string
}

export type MemoryOutcome =
  | `created`
  | `updated`
  | `unchanged`
  | `stale`
  | `skipped`
  | `refused`
  | `archived`
  | `missing`

export interface MemoryResult {
  name: string
  outcome: MemoryOutcome
}

/** A write's time, never ahead of the server's clock. */
function clampTime(iso: string, now: Date): Date {
  const at = new Date(iso)
  return Number.isNaN(at.getTime()) || at > now ? now : at
}

/** Applies one launcher sync (or the one-time import) in order: writes,
 *  then archives. Runs inside the caller's transaction. */
export async function applyMemoryUpsert(
  tx: Db,
  memoryRun: MemoryRun,
  input: { mode: UpsertMode; writes: MemoryWrite[]; archives: { name: string; writtenAt: string }[] },
  now: Date = new Date()
): Promise<MemoryResult[]> {
  const { run } = memoryRun
  const rows = await runMemoryRows(tx, memoryRun)
  const results: MemoryResult[] = []
  for (const raw of input.writes) {
    if (raw.type === `user` && !privateVisible(memoryRun)) {
      results.push({ name: raw.name, outcome: `refused` })
      continue
    }
    const at = clampTime(raw.writtenAt, now)
    const write = { ...raw, description: oneLine(raw.description), body: normalizeBody(raw.body), writtenAt: at.toISOString() }
    const decision = decideUpsert(rows.map(toRule), write, { hasRepo: run.repositoryId !== null }, input.mode)
    const content = { type: write.type, description: write.description, body: write.body, updatedAt: at, archivedAt: null }
    if (decision.action === `insert`) {
      const [row] = await tx
        .insert(agentMemories)
        .values({
          teamId: run.teamId,
          repositoryId: decision.scope === `repo` ? run.repositoryId : null,
          userId: decision.scope === `private` ? run.userId : null,
          name: write.name,
          createdBySessionId: run.id,
          createdAt: at,
          ...content,
        })
        // A racing launcher inserted the name first: its write stands.
        .onConflictDoNothing()
        .returning()
      if (row) rows.push(row)
      results.push({ name: write.name, outcome: row ? `created` : `stale` })
    } else if (decision.action === `update`) {
      const [row] = await tx.update(agentMemories).set(content).where(eq(agentMemories.id, decision.id)).returning()
      rows.splice(rows.findIndex((held) => held.id === row.id), 1, row)
      results.push({ name: write.name, outcome: `updated` })
    } else {
      results.push({ name: write.name, outcome: decision.action })
    }
  }
  for (const archive of input.archives) {
    const at = clampTime(archive.writtenAt, now)
    const decision = decideArchive(rows.map(toRule), archive.name, at.toISOString())
    if (decision.action === `archive`) {
      const [row] = await tx
        .update(agentMemories)
        .set({ archivedAt: at })
        .where(eq(agentMemories.id, decision.id))
        .returning()
      rows.splice(rows.findIndex((held) => held.id === row.id), 1, row)
      results.push({ name: archive.name, outcome: `archived` })
    } else {
      results.push({ name: archive.name, outcome: decision.action })
    }
  }
  return results
}
