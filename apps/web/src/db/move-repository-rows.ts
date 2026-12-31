/**
 * Moves a team's rows from a GitHub repository entry to the hosted
 * repository that mirrors to it, and back. A dry run shows what it would
 * move and writes a plan; --apply moves what that plan holds, in one
 * transaction, and writes the old values to a file that --revert reads.
 *
 * In the web container (it reads the container's DATABASE_URL):
 *   bun apps/web/src/db/move-repository-rows.ts --team <team id> --from <repository id> --to <repository id> --plan <file>
 *   then the same line with --apply --old-values <file>: it moves only what
 *   the plan holds and stops if anything differs from the dry run.
 *
 *   bun apps/web/src/db/move-repository-rows.ts --revert <old-values file> --plan <file>
 *   then the same line with --apply: it moves back only the rows the file
 *   names, and only those still on the hosted repository.
 *
 *   --team <id>          the team; every row moved is that team's
 *   --from <id>          the GitHub entry (provider github) of that team
 *   --to <id>            the hosted repository (provider ecode) of that team
 *                        whose mirror is the GitHub entry's repository
 *   --plan <file>        the dry run writes it (ids and counts only); --apply
 *                        reads it and refuses a plan older than 24 hours or
 *                        made for another command line
 *   --old-values <file>  --apply writes it (0600, ids only), never over an
 *                        existing file
 *   --revert <file>      moves back what an --old-values file names
 *   --apply              change them
 *
 * What moves: boards, sessions (ended ones too: a continuation and a
 * resume on another device read the session's repository), agents, cloud
 * devices started for the team on it, the design-system override and the
 * agent memories of the entry. A design-system override or a memory whose
 * place on the hosted repository is already taken stays (listed). Pull
 * requests, their checks, CI runs and secrets, flakes, merge trains and
 * pushes stay with the repository they happened on. The rows moved keep their
 * `updated_at`, both ways. Output: ids and counts only.
 *
 * The dry run lists the sessions it would move under a running session's
 * feet: live ones, and any with an open pull request or a pushed branch not
 * merged on the GitHub entry. Their branches and pull requests stay there.
 *
 * When: no deploy and no daily round running, after a dump, staging first.
 * Move when the listed sessions are idle or ended, or their branches are in
 * the hosted repository.
 */
import { createHash } from "node:crypto"
import { sql } from "drizzle-orm"
import type { db as Db } from "@/db/connection"

type Database = typeof Db
type Executor = Pick<Database, `execute`>

/** One kind of row that names a repository. Fixed names, never input. */
interface RowKind {
  name: string
  table: string
  /** The column naming the repository. */
  column: string
  /** The column naming the team. */
  team: string
  /** SQL true when the row cannot move: its place on `to` is taken. */
  taken?: (to: string) => ReturnType<typeof sql>
}

export const ROW_KINDS: readonly RowKind[] = [
  { name: `boards`, table: `boards`, column: `repository_id`, team: `team_id` },
  { name: `sessions`, table: `sessions`, column: `repository_id`, team: `team_id` },
  { name: `agents`, table: `agents`, column: `repository_id`, team: `team_id` },
  { name: `cloud_devices`, table: `cloud_devices`, column: `starter_repository_id`, team: `starter_team_id` },
  {
    name: `design_system_defaults`,
    table: `design_system_defaults`,
    column: `repository_id`,
    team: `team_id`,
    taken: (to) => sql`EXISTS (SELECT 1 FROM design_system_defaults o WHERE o.repository_id = ${to})`,
  },
  {
    name: `agent_memories`,
    table: `agent_memories`,
    column: `repository_id`,
    team: `team_id`,
    taken: (to) =>
      sql`EXISTS (SELECT 1 FROM agent_memories o WHERE o.team_id = t.team_id AND o.repository_id = ${to} AND o.user_id IS NOT DISTINCT FROM t.user_id AND o.name = t.name)`,
  },
]

export type Rows = Record<string, string[]>

export type MoveOptions =
  | { mode: `move`; team: string; from: string; to: string; plan: string; oldValues: string | null; apply: boolean }
  | { mode: `revert`; file: string; plan: string; apply: boolean }

export interface MovePlan {
  version: 1
  mode: `move` | `revert`
  madeAt: string
  key: string
  /** The rows it moves, per kind. */
  rows: Rows
  /** The rows that stay (their place is taken), per kind. */
  stays: Rows
}

export interface OldValues {
  version: 1
  kind: `move-repository-rows`
  at: string
  team: string
  /** Every row listed had this repository before the move. */
  from: string
  to: string
  rows: Rows
}

export interface Io {
  print: (line: string) => void
  read: (path: string) => string
  writePlan: (path: string, text: string) => void
  /** Writes a new 0600 file; throws when it exists. */
  writeNew: (path: string, text: string) => void
  exists: (path: string) => boolean
}

const DAY_MS = 24 * 60 * 60 * 1000
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const VALUE_FLAGS = [`--team`, `--from`, `--to`, `--plan`, `--old-values`, `--revert`]

/** Pure: the command line, or an error naming what is wrong with it. */
export function parseMoveOptions(argv: readonly string[]): MoveOptions {
  const values = new Map<string, string>()
  let apply = false
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i]!
    if (VALUE_FLAGS.includes(arg)) {
      const value = argv[++i]
      if (!value || value.startsWith(`--`)) throw new Error(`${arg} needs a value`)
      if (values.has(arg)) throw new Error(`${arg} is given twice`)
      values.set(arg, value)
    } else if (arg === `--apply`) apply = true
    else throw new Error(`Unknown argument: ${arg}`)
  }
  const plan = values.get(`--plan`)
  if (!plan) throw new Error(`--plan <file> is needed: the dry run writes it, --apply reads it`)
  if (values.has(`--revert`)) {
    for (const flag of [`--team`, `--from`, `--to`, `--old-values`]) {
      if (values.has(flag)) throw new Error(`${flag} does not go with --revert: the file names them`)
    }
    return { mode: `revert`, file: values.get(`--revert`)!, plan, apply }
  }
  const ids = [`--team`, `--from`, `--to`].map((flag) => {
    const value = values.get(flag)
    if (!value) throw new Error(`${flag} <id> is needed`)
    if (!UUID.test(value)) throw new Error(`${flag} needs an id, not ${value}`)
    return value.toLowerCase()
  })
  const [team, from, to] = ids as [string, string, string]
  if (from === to) throw new Error(`--from and --to name the same repository`)
  const oldValues = values.get(`--old-values`) ?? null
  if (apply && !oldValues) throw new Error(`--apply needs --old-values <file>: the revert reads it`)
  if (!apply && oldValues) throw new Error(`--old-values goes with --apply`)
  return { mode: `move`, team, from, to, plan, oldValues, apply }
}

const hash = (value: unknown) => createHash(`sha256`).update(JSON.stringify(value)).digest(`hex`)

/** What a plan must have been made for. */
export function moveKey(options: MoveOptions, oldValuesText?: string): string {
  return options.mode === `move` ? hash({ mode: `move`, team: options.team, from: options.from, to: options.to }) : hash({ mode: `revert`, file: oldValuesText ?? `` })
}

const rowsOf = async (db: Executor, query: ReturnType<typeof sql>) => (await db.execute(query)).rows as Record<string, unknown>[]

/** The repository rows a move is between, checked. */
async function checkPair(db: Executor, team: string, from: string, to: string): Promise<void> {
  const found = await rowsOf(db, sql`SELECT id::text AS id, team_id::text AS team_id, provider::text AS provider, full_name, archived_at, sync FROM repositories WHERE id IN (${from}, ${to})`)
  const fromRow = found.find((row) => row.id === from)
  const toRow = found.find((row) => row.id === to)
  if (!fromRow) throw new Error(`No repository ${from}`)
  if (!toRow) throw new Error(`No repository ${to}`)
  if (fromRow.team_id !== team) throw new Error(`Repository ${from} is not the team's`)
  if (toRow.team_id !== team) throw new Error(`Repository ${to} is not the team's`)
  if (fromRow.provider !== `github`) throw new Error(`--from must be a GitHub entry; ${from} is ${String(fromRow.provider)}`)
  if (toRow.provider !== `ecode`) throw new Error(`--to must be a hosted repository; ${to} is ${String(toRow.provider)}`)
  if (toRow.archived_at) throw new Error(`Repository ${to} is archived`)
  const sync = (toRow.sync ?? {}) as { mode?: string; url?: string }
  const target = sync.mode === `mirror` ? /^https:\/\/github\.com\/([^/]+\/[^/]+?)(\.git)?\/?$/i.exec(sync.url ?? ``)?.[1] : null
  if (!target || target.toLowerCase() !== String(fromRow.full_name).toLowerCase()) {
    throw new Error(`Repository ${to} does not mirror to ${from}'s GitHub repository`)
  }
}

/** The team's rows on `from`, per kind: those that move and those that stay. */
async function rowsOn(db: Executor, team: string, from: string, to: string): Promise<{ rows: Rows; stays: Rows }> {
  const rows: Rows = {}
  const stays: Rows = {}
  for (const kind of ROW_KINDS) {
    const taken = kind.taken ? kind.taken(to) : sql`false`
    const found = await rowsOf(
      db,
      sql`SELECT t.id::text AS id, ${taken} AS taken FROM ${sql.identifier(kind.table)} t WHERE t.${sql.identifier(kind.team)} = ${team} AND t.${sql.identifier(kind.column)} = ${from} ORDER BY t.id`
    )
    rows[kind.name] = found.filter((row) => !row.taken).map((row) => String(row.id))
    stays[kind.name] = found.filter((row) => row.taken).map((row) => String(row.id))
  }
  return { rows, stays }
}

/** Per kind: the team's rows on each repository. */
async function counts(db: Executor, team: string, from: string, to: string): Promise<string> {
  const parts: string[] = []
  for (const kind of ROW_KINDS) {
    const [row] = await rowsOf(
      db,
      sql`SELECT count(*) FILTER (WHERE ${sql.identifier(kind.column)} = ${from})::int AS on_from, count(*) FILTER (WHERE ${sql.identifier(kind.column)} = ${to})::int AS on_to FROM ${sql.identifier(kind.table)} WHERE ${sql.identifier(kind.team)} = ${team}`
    )
    parts.push(`${kind.name} ${row!.on_from}/${row!.on_to}`)
  }
  return `${parts.join(`, `)} (on the GitHub entry / on the hosted repository)`
}

/** The sessions a move would affect while they work: ids per reason. */
async function affected(db: Executor, team: string, from: string): Promise<{ live: string[]; openPullRequests: string[]; unmergedBranches: string[] }> {
  const ids = async (query: ReturnType<typeof sql>) => (await rowsOf(db, query)).map((row) => String(row.id))
  return {
    live: await ids(sql`SELECT id::text AS id FROM sessions WHERE team_id = ${team} AND repository_id = ${from} AND ended_at IS NULL ORDER BY id`),
    openPullRequests: await ids(
      sql`SELECT DISTINCT s.id::text AS id FROM pull_requests p JOIN sessions s ON s.id IN (p.session_id, p.root_session_id) WHERE p.repository_id = ${from} AND p.state IN ('open', 'draft') AND s.team_id = ${team} ORDER BY 1`
    ),
    unmergedBranches: await ids(
      sql`SELECT DISTINCT b.session_id::text AS id FROM branch_pushes b JOIN sessions s ON s.id = b.session_id WHERE b.repository_id = ${from} AND s.team_id = ${team} AND NOT EXISTS (SELECT 1 FROM pull_requests p WHERE p.repository_id = ${from} AND p.head = b.branch AND p.state = 'merged') ORDER BY 1`
    ),
  }
}

/** Until the commit the rows keep their `updated_at`: a move is bookkeeping,
 *  not an edit, and the revert could not put the old times back. */
const keepUpdatedAt = (tx: Executor) => tx.execute(sql`SELECT set_config('exponential.preserve_timestamps', 'on', true)`)

const same = (a: Rows, b: Rows) => ROW_KINDS.every((kind) => JSON.stringify(a[kind.name] ?? []) === JSON.stringify(b[kind.name] ?? []))
const total = (rows: Rows) => Object.values(rows).reduce((n, ids) => n + ids.length, 0)
const listed = (rows: Rows) => ROW_KINDS.map((kind) => `${kind.name} ${(rows[kind.name] ?? []).length}`).join(`, `)

class Changed extends Error {}

function readPlan(io: Io, path: string, key: string, mode: MovePlan[`mode`], now: Date): MovePlan {
  let plan: MovePlan
  try {
    plan = JSON.parse(io.read(path)) as MovePlan
  } catch {
    throw new Error(`No readable plan at ${path}: run the same line without --apply first`)
  }
  if (plan.version !== 1 || plan.mode !== mode || typeof plan.rows !== `object` || typeof plan.stays !== `object`) throw new Error(`${path} is not a plan of this command`)
  if (plan.key !== key) throw new Error(`${path} was made for another command line`)
  const madeAt = new Date(plan.madeAt)
  if (Number.isNaN(madeAt.getTime()) || madeAt > now || now.getTime() - madeAt.getTime() > DAY_MS) throw new Error(`${path} is older than 24 hours: make a new one`)
  return plan
}

function readOldValues(io: Io, path: string): { values: OldValues; text: string } {
  let text: string
  let values: OldValues
  try {
    text = io.read(path)
    values = JSON.parse(text) as OldValues
  } catch {
    throw new Error(`No readable old values at ${path}`)
  }
  const ids = [values.team, values.from, values.to]
  if (values.version !== 1 || values.kind !== `move-repository-rows` || !ids.every((id) => typeof id === `string` && UUID.test(id)) || typeof values.rows !== `object`) {
    throw new Error(`${path} is not an old-values file of this command`)
  }
  for (const [name, list] of Object.entries(values.rows)) {
    if (!ROW_KINDS.some((kind) => kind.name === name)) throw new Error(`${path} names rows of an unknown kind: ${name}`)
    if (!Array.isArray(list) || !list.every((id) => typeof id === `string` && UUID.test(id))) throw new Error(`${path} holds something other than row ids under ${name}`)
  }
  return { values, text }
}

/** Moves a team's rows (module header). → the rows moved (or, dry, to move). */
export async function moveRepositoryRows(db: Database, options: MoveOptions, io: Io, now = new Date()): Promise<Rows> {
  return options.mode === `move` ? move(db, options, io, now) : revert(db, options, io, now)
}

async function move(db: Database, options: Extract<MoveOptions, { mode: `move` }>, io: Io, now: Date): Promise<Rows> {
  const { print } = io
  const { team, from, to } = options
  const key = moveKey(options)
  const plan = options.apply ? readPlan(io, options.plan, key, `move`, now) : null
  if (options.oldValues && io.exists(options.oldValues)) throw new Error(`${options.oldValues} exists: name a new file`)
  await checkPair(db, team, from, to)
  print(`Before: ${await counts(db, team, from, to)}`)
  if (!plan) {
    const { rows, stays } = await rowsOn(db, team, from, to)
    print(`Would move: ${listed(rows)}.`)
    const working = await affected(db, team, from)
    print(`Sessions on the GitHub entry that are live: ${working.live.length} ${JSON.stringify(working.live)}`)
    print(`Sessions with an open pull request there: ${working.openPullRequests.length} ${JSON.stringify(working.openPullRequests)}`)
    print(`Sessions with a pushed branch not merged there: ${working.unmergedBranches.length} ${JSON.stringify(working.unmergedBranches)}`)
    if (total(stays)) print(`Would stay (their place on the hosted repository is taken): ${listed(stays)}; ids: ${JSON.stringify(stays)}`)
    io.writePlan(options.plan, `${JSON.stringify({ version: 1, mode: `move`, madeAt: now.toISOString(), key, rows, stays } satisfies MovePlan)}\n`)
    print(`Nothing was changed. Plan written to ${options.plan}; add --apply --old-values <file> to the same line to move what it holds.`)
    return rows
  }
  await db
    .transaction(async (tx) => {
      // The repository rows stay as checked until the commit.
      await tx.execute(sql`SELECT id FROM repositories WHERE id IN (${from}, ${to}) FOR SHARE`)
      await keepUpdatedAt(tx)
      await checkPair(tx, team, from, to)
      const { rows, stays } = await rowsOn(tx, team, from, to)
      if (!same(rows, plan.rows) || !same(stays, plan.stays)) throw new Changed(`The rows differ from the dry run (now: move ${listed(rows)}; stay ${listed(stays)}). Nothing was changed; make a new plan.`)
      for (const kind of ROW_KINDS) {
        const ids = rows[kind.name]!
        if (ids.length === 0) continue
        const moved = await rowsOf(
          tx,
          sql`UPDATE ${sql.identifier(kind.table)} SET ${sql.identifier(kind.column)} = ${to} WHERE ${sql.identifier(kind.team)} = ${team} AND ${sql.identifier(kind.column)} = ${from} AND id IN (${sql.join(ids.map((id) => sql`${id}`), sql`, `)}) RETURNING id`
        )
        if (moved.length !== ids.length) throw new Changed(`${kind.name}: ${moved.length} of ${ids.length} rows moved. Nothing was changed; make a new plan.`)
      }
      // Written before the commit: no move without its old values.
      io.writeNew(options.oldValues!, `${JSON.stringify({ version: 1, kind: `move-repository-rows`, at: now.toISOString(), team, from, to, rows } satisfies OldValues)}\n`)
    })
  print(`Moved: ${listed(plan.rows)}. Old values written to ${options.oldValues}.`)
  print(`After: ${await counts(db, team, from, to)}`)
  return plan.rows
}

async function revert(db: Database, options: Extract<MoveOptions, { mode: `revert` }>, io: Io, now: Date): Promise<Rows> {
  const { print } = io
  const { values, text } = readOldValues(io, options.file)
  const { team, from, to } = values
  const key = moveKey(options, text)
  const plan = options.apply ? readPlan(io, options.plan, key, `revert`, now) : null
  await checkPair(db, team, from, to)
  print(`Before: ${await counts(db, team, from, to)}`)
  /** The file's rows by where they are now. */
  const sort = async (executor: Executor) => {
    const back: Rows = {}
    const gone: Rows = {}
    const elsewhere: Rows = {}
    for (const kind of ROW_KINDS) {
      const ids = values.rows[kind.name] ?? []
      back[kind.name] = []
      gone[kind.name] = []
      elsewhere[kind.name] = []
      if (ids.length === 0) continue
      const found = await rowsOf(
        executor,
        sql`SELECT id::text AS id, ${sql.identifier(kind.column)}::text AS repo, ${sql.identifier(kind.team)}::text AS team FROM ${sql.identifier(kind.table)} WHERE id IN (${sql.join(ids.map((id) => sql`${id}`), sql`, `)})`
      )
      for (const id of [...ids].sort()) {
        const row = found.find((r) => r.id === id)
        if (!row) gone[kind.name]!.push(id)
        else if (row.team === team && row.repo === to) back[kind.name]!.push(id)
        else if (!(row.team === team && row.repo === from)) elsewhere[kind.name]!.push(id)
      }
    }
    return { back, gone, elsewhere }
  }
  if (!plan) {
    const { back, gone, elsewhere } = await sort(db)
    if (total(elsewhere)) throw new Error(`Rows of the file are on another repository now, so they are not moved back: ${JSON.stringify(elsewhere)}`)
    print(`Would move back: ${listed(back)}.`)
    if (total(gone)) print(`Gone since (nothing to move back): ${listed(gone)}`)
    io.writePlan(options.plan, `${JSON.stringify({ version: 1, mode: `revert`, madeAt: now.toISOString(), key, rows: back, stays: gone } satisfies MovePlan)}\n`)
    print(`Nothing was changed. Plan written to ${options.plan}; add --apply to the same line to move back what it holds.`)
    return back
  }
  await db.transaction(async (tx) => {
    await tx.execute(sql`SELECT id FROM repositories WHERE id IN (${from}, ${to}) FOR SHARE`)
    await keepUpdatedAt(tx)
    await checkPair(tx, team, from, to)
    const { back, gone, elsewhere } = await sort(tx)
    if (total(elsewhere)) throw new Changed(`Rows of the file are on another repository now: ${JSON.stringify(elsewhere)}. Nothing was changed.`)
    if (!same(back, plan.rows) || !same(gone, plan.stays)) throw new Changed(`The rows differ from the dry run. Nothing was changed; make a new plan.`)
    for (const kind of ROW_KINDS) {
      const ids = back[kind.name]!
      if (ids.length === 0) continue
      const moved = await rowsOf(
        tx,
        sql`UPDATE ${sql.identifier(kind.table)} SET ${sql.identifier(kind.column)} = ${from} WHERE ${sql.identifier(kind.team)} = ${team} AND ${sql.identifier(kind.column)} = ${to} AND id IN (${sql.join(ids.map((id) => sql`${id}`), sql`, `)}) RETURNING id`
      )
      if (moved.length !== ids.length) throw new Changed(`${kind.name}: ${moved.length} of ${ids.length} rows moved back. Nothing was changed.`)
    }
  })
  print(`Moved back: ${listed(plan.rows)}.`)
  print(`After: ${await counts(db, team, from, to)}`)
  return plan.rows
}

if ((import.meta as { main?: boolean }).main) {
  try {
    const fs = await import(`node:fs`)
    const options = parseMoveOptions(process.argv.slice(2))
    const { db } = await import(`@/db/connection`)
    await moveRepositoryRows(db, options, {
      print: (line) => console.log(line),
      read: (path) => fs.readFileSync(path, `utf8`),
      writePlan: (path, text) => fs.writeFileSync(path, text, { mode: 0o600 }),
      writeNew: (path, text) => fs.writeFileSync(path, text, { mode: 0o600, flag: `wx` }),
      exists: (path) => fs.existsSync(path),
    })
    process.exit(0)
  } catch (err) {
    console.error(err instanceof Error ? err.message : err)
    process.exit(1)
  }
}
