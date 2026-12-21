/**
 * Stores GitHub's repository id on every GitHub entry that has none yet,
 * from the repository listing of the entry's own installation. An entry is
 * bound only to the repository listed under exactly its name; an entry
 * whose name the installation does not list stays as it is (listed).
 *
 * In the web container (it reads the container's DATABASE_URL and the App;
 * the image ships it bundled, see the Dockerfile; from a checkout, run the
 * .ts file the same way):
 *   bun apps/web/src/db/dist/backfill-github-ids.js
 *     a dry run: what it would store, and what it leaves
 *   bun apps/web/src/db/dist/backfill-github-ids.js --apply --old-values <file>
 *     stores them in one transaction and writes the entry ids it changed
 *     (0600, never over an existing file) before the commit
 *   bun apps/web/src/db/dist/backfill-github-ids.js --revert <file> [--apply]
 *     removes the ids that file names, where they are still the ones stored
 *
 * Output: entry and team ids and counts only. The entries a dry run lists
 * as not listed under their name are the ones GitHub answers for under
 * another name or not at all.
 */
import { sql } from "drizzle-orm"
import type { db as Db } from "@/db/connection"

type Database = typeof Db
type Executor = Pick<Database, `execute`>

export type BackfillOptions =
  | { mode: `backfill`; apply: boolean; oldValues: string | null }
  | { mode: `revert`; apply: boolean; file: string }

export interface BackfillIo {
  print: (line: string) => void
  read: (path: string) => string
  writeNew: (path: string, text: string) => void
  exists: (path: string) => boolean
  /** The repositories installation `id` lists (name and GitHub id). */
  list: (installationId: number) => Promise<Array<{ fullName: string; githubId?: number }>>
}

interface OldValues {
  version: 1
  kind: `backfill-github-ids`
  at: string
  /** Entry id → the id stored. */
  set: Record<string, number>
}

export function parseBackfillOptions(argv: string[]): BackfillOptions {
  let apply = false
  let oldValues: string | null = null
  let revert: string | null = null
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i]
    const value = () => {
      const next = argv[++i]
      if (!next || next.startsWith(`--`)) throw new Error(`${arg} needs a value`)
      return next
    }
    if (arg === `--apply`) apply = true
    else if (arg === `--old-values`) oldValues = value()
    else if (arg === `--revert`) revert = value()
    else throw new Error(`Unknown argument: ${arg}`)
  }
  if (revert) {
    if (oldValues) throw new Error(`--revert takes no --old-values`)
    return { mode: `revert`, apply, file: revert }
  }
  if (apply && !oldValues) throw new Error(`--apply needs --old-values <file>`)
  return { mode: `backfill`, apply, oldValues }
}

async function rowsOf<T>(executor: Executor, query: ReturnType<typeof sql>): Promise<T[]> {
  return (await executor.execute(query)).rows as T[]
}

interface Entry {
  id: string
  teamId: string
  fullName: string
  installationId: number
}

/** GitHub entries without an id, by installation. */
async function unbound(executor: Executor): Promise<{ entries: Entry[]; noInstallation: string[] }> {
  const rows = await rowsOf<{ id: string; team_id: string; full_name: string; installation_id: string | null }>(
    executor,
    sql`SELECT id::text AS id, team_id::text AS team_id, full_name, provider_config->>'installationId' AS installation_id
        FROM repositories
        WHERE provider = 'github' AND archived_at IS NULL AND (provider_config->>'githubId') IS NULL
        ORDER BY id`
  )
  return {
    entries: rows.filter((r) => r.installation_id != null).map((r) => ({ id: r.id, teamId: r.team_id, fullName: r.full_name, installationId: Number(r.installation_id) })),
    noInstallation: rows.filter((r) => r.installation_id == null).map((r) => `${r.id} (team ${r.team_id})`),
  }
}

/** Entry id → GitHub id, from each installation's listing; and the entries
 *  their installation does not list under their name. */
async function match(entries: Entry[], io: BackfillIo): Promise<{ found: Record<string, number>; unlisted: string[]; unreadable: string[] }> {
  const found: Record<string, number> = {}
  const unlisted: string[] = []
  const unreadable: string[] = []
  const installations = [...new Set(entries.map((e) => e.installationId))].sort((a, b) => a - b)
  for (const installationId of installations) {
    const mine = entries.filter((e) => e.installationId === installationId)
    let listed: Array<{ fullName: string; githubId?: number }>
    try {
      listed = await io.list(installationId)
    } catch {
      unreadable.push(...mine.map((e) => `${e.id} (team ${e.teamId})`))
      continue
    }
    const byName = new Map<string, number[]>()
    for (const repo of listed) {
      if (typeof repo.githubId !== `number`) continue
      const key = repo.fullName.toLowerCase()
      byName.set(key, [...(byName.get(key) ?? []), repo.githubId])
    }
    for (const entry of mine) {
      const ids = byName.get(entry.fullName.toLowerCase()) ?? []
      if (ids.length === 1) found[entry.id] = ids[0]!
      else unlisted.push(`${entry.id} (team ${entry.teamId})`)
    }
  }
  return { found, unlisted, unreadable }
}

export async function backfillGithubIds(db: Database, options: BackfillOptions, io: BackfillIo, now = new Date()): Promise<Record<string, number>> {
  if (options.mode === `revert`) return revert(db, options, io)
  const { print } = io
  if (options.apply && io.exists(options.oldValues!)) throw new Error(`${options.oldValues} exists; name a new file`)
  const { entries, noInstallation } = await unbound(db)
  const { found, unlisted, unreadable } = await match(entries, io)
  print(`Entries without a GitHub id: ${entries.length + noInstallation.length}. Would store: ${Object.keys(found).length}.`)
  if (unlisted.length) print(`Not listed under their name by their installation (left as they are): ${unlisted.join(`, `)}`)
  if (unreadable.length) print(`Installation listing failed (left as they are): ${unreadable.join(`, `)}`)
  if (noInstallation.length) print(`No installation stored (left as they are): ${noInstallation.join(`, `)}`)
  if (!options.apply) {
    print(`Nothing was changed; add --apply --old-values <file> to store them.`)
    return found
  }
  const set: Record<string, number> = {}
  await db.transaction(async (tx) => {
    for (const entry of entries) {
      const githubId = found[entry.id]
      if (githubId == null) continue
      // Only while the entry is still what was listed.
      const changed = await rowsOf<{ id: string }>(
        tx,
        sql`UPDATE repositories
            SET provider_config = coalesce(provider_config, '{}'::jsonb) || jsonb_build_object('githubId', ${githubId}::bigint)
            WHERE id = ${entry.id} AND provider = 'github' AND archived_at IS NULL
              AND (provider_config->>'githubId') IS NULL
              AND (provider_config->>'installationId')::bigint = ${entry.installationId}
              AND full_name = ${entry.fullName}
            RETURNING id::text AS id`
      )
      if (changed.length === 1) set[entry.id] = githubId
    }
    // Written before the commit: no change without its record.
    io.writeNew(options.oldValues!, `${JSON.stringify({ version: 1, kind: `backfill-github-ids`, at: now.toISOString(), set } satisfies OldValues)}\n`)
  })
  print(`Stored: ${Object.keys(set).length}. Changed entries written to ${options.oldValues}.`)
  return set
}

async function revert(db: Database, options: Extract<BackfillOptions, { mode: `revert` }>, io: BackfillIo): Promise<Record<string, number>> {
  const values = JSON.parse(io.read(options.file)) as OldValues
  if (values?.kind !== `backfill-github-ids` || values.version !== 1 || typeof values.set !== `object`) {
    throw new Error(`${options.file} is not a file this script wrote`)
  }
  const ids = Object.keys(values.set).sort()
  if (ids.length === 0) {
    io.print(`The file names no entry.`)
    return {}
  }
  const current = await rowsOf<{ id: string; github_id: string | null }>(
    db,
    sql`SELECT id::text AS id, provider_config->>'githubId' AS github_id FROM repositories WHERE id IN (${sql.join(ids.map((id) => sql`${id}`), sql`, `)})`
  )
  const back: Record<string, number> = {}
  for (const id of ids) {
    const row = current.find((r) => r.id === id)
    if (row && Number(row.github_id) === values.set[id]) back[id] = values.set[id]!
  }
  io.print(`Would remove: ${Object.keys(back).length} of ${ids.length} (the rest changed since or are gone).`)
  if (!options.apply) {
    io.print(`Nothing was changed; add --apply to remove them.`)
    return back
  }
  let removed = 0
  await db.transaction(async (tx) => {
    for (const [id, githubId] of Object.entries(back)) {
      const changed = await rowsOf<{ id: string }>(
        tx,
        sql`UPDATE repositories SET provider_config = provider_config - 'githubId'
            WHERE id = ${id} AND (provider_config->>'githubId')::bigint = ${githubId}
            RETURNING id::text AS id`
      )
      removed += changed.length
    }
  })
  io.print(`Removed: ${removed}.`)
  return back
}

if ((import.meta as { main?: boolean }).main) {
  try {
    const fs = await import(`node:fs`)
    const options = parseBackfillOptions(process.argv.slice(2))
    const { db } = await import(`@/db/connection`)
    const { listAllInstallationRepos } = await import(`@/lib/integrations/github-app`)
    await backfillGithubIds(db, options, {
      print: (line) => console.log(line),
      read: (path) => fs.readFileSync(path, `utf8`),
      writeNew: (path, text) => fs.writeFileSync(path, text, { mode: 0o600, flag: `wx` }),
      exists: (path) => fs.existsSync(path),
      list: async (installationId) => {
        const { repos, hasMore } = await listAllInstallationRepos(installationId, { maxPages: 100 })
        if (hasMore) throw new Error(`more repositories than the listing reads`)
        return repos
      },
    })
    process.exit(0)
  } catch (err) {
    console.error(err instanceof Error ? err.message : err)
    process.exit(1)
  }
}
