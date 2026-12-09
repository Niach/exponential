// Team-shared agent memory (part of #EXP-2584): the pure sync rules of
// fixtures/agent-memory.json, replayed by agent-memory.test.ts here and by
// the launcher crate (Rust). The server (`memories.upsert`, the launch
// list in `sessions.brief`) and the launcher (write, diff, import) call
// these; nothing else interprets a memory file.

import runtime from "../fixtures-runtime/agent-memory.json" with { type: "json" }

export const AGENT_MEMORY_TYPES = [`user`, `feedback`, `project`, `reference`] as const
export type AgentMemoryType = (typeof AGENT_MEMORY_TYPES)[number]

export const AGENT_MEMORY_LIMITS = runtime.limits
const NAME_PATTERN = new RegExp(AGENT_MEMORY_LIMITS.namePattern)

/** Where a row lives: team-wide, the run's repository, or the member's own. */
export type AgentMemoryScope = `team` | `repo` | `private`

/** One memory's content (a file minus its frontmatter noise). */
export interface AgentMemoryFile {
  name: string
  description: string
  type: AgentMemoryType
  body: string
}

/** A row as the rules see it: ISO timestamps, scope instead of ids. */
export interface AgentMemoryRow extends AgentMemoryFile {
  id: string
  scope: AgentMemoryScope
  updatedAt: string
  archivedAt: string | null
}

export type AgentMemoryRefusal = `file` | `frontmatter` | `name` | `description` | `type` | `body` | `tooLarge`

export const AGENT_MEMORY_INDEX_FILE = `MEMORY.md`

const utf8Bytes = (text: string) => new TextEncoder().encode(text).length

export function isAgentMemoryName(name: string): boolean {
  return name.length <= AGENT_MEMORY_LIMITS.nameMax && NAME_PATTERN.test(name)
}

/** A description is one line: line breaks fold to spaces, ends trimmed. */
export function oneLine(text: string): string {
  return text.replace(/\s*[\r\n]+\s*/g, ` `).trim()
}

/** The stored body: CRLF folded, leading blank lines and trailing
 *  whitespace cut (what a render → parse round trip keeps). */
export function normalizeBody(body: string): string {
  return body.replace(/\r\n?/g, `\n`).replace(/^(?:[ \t]*\n)+/, ``).replace(/\s+$/, ``)
}

const PLAIN_UNSAFE_START = /^[-?:,[\]{}#&*!|>'"%@`\s]/

function quoteScalar(value: string): string {
  if (value.length > 0 && !PLAIN_UNSAFE_START.test(value) && !value.includes(`: `) && !value.includes(` #`) && !/\s$/.test(value)) {
    return value
  }
  return `"${value.replace(/\\/g, `\\\\`).replace(/"/g, `\\"`)}"`
}

function unquoteScalar(raw: string): string | null {
  const value = raw.trim()
  if (value.startsWith(`"`)) {
    if (value.length < 2 || !value.endsWith(`"`)) return null
    let out = ``
    const inner = value.slice(1, -1)
    for (let i = 0; i < inner.length; i++) {
      const ch = inner[i]
      if (ch !== `\\`) {
        out += ch
        continue
      }
      const next = inner[++i]
      if (next === undefined) return null
      out += next === `n` ? `\n` : next === `t` ? `\t` : next
    }
    return out
  }
  if (value.startsWith(`'`)) {
    if (value.length < 2 || !value.endsWith(`'`)) return null
    return value.slice(1, -1).replace(/''/g, `'`)
  }
  return value
}

/** The file the launcher writes for a row (`<name>.md`). */
export function renderMemoryFile(memory: AgentMemoryFile): string {
  const body = normalizeBody(memory.body)
  return [
    `---`,
    `name: ${memory.name}`,
    `description: ${quoteScalar(oneLine(memory.description))}`,
    `metadata:`,
    `  type: ${memory.type}`,
    `---`,
    ``,
    body,
    ``,
  ].join(`\n`)
}

export type ParsedMemoryFile = { ok: true; memory: AgentMemoryFile } | { ok: false; reason: AgentMemoryRefusal }

/** A memory file back into a row's content. The file's STEM is the name
 *  (the frontmatter `name` is ignored); `type` sits under `metadata:` or
 *  at the top level, absent = `project`; other keys are dropped. */
export function parseMemoryFile(fileName: string, text: string): ParsedMemoryFile {
  if (!fileName.endsWith(`.md`) || fileName === AGENT_MEMORY_INDEX_FILE) return { ok: false, reason: `file` }
  const name = fileName.slice(0, -3)
  if (!isAgentMemoryName(name)) return { ok: false, reason: `name` }
  const lines = text.replace(/\r\n?/g, `\n`).split(`\n`)
  if (lines[0]?.trim() !== `---`) return { ok: false, reason: `frontmatter` }
  const close = lines.findIndex((line, i) => i > 0 && line.trim() === `---`)
  if (close < 0) return { ok: false, reason: `frontmatter` }
  let description: string | null = null
  let type: string | null = null
  let inMetadata = false
  for (const line of lines.slice(1, close)) {
    if (line.trim() === `` || line.trimStart().startsWith(`#`)) continue
    const indented = /^\s/.test(line)
    const match = /^\s*([A-Za-z_][\w-]*)\s*:(?:\s+(.*)|\s*)$/.exec(line)
    if (!match) continue
    const key = match[1]
    const raw = match[2] ?? ``
    if (!indented) {
      inMetadata = key === `metadata` && raw.trim() === ``
      if (key === `description`) description = unquoteScalar(raw)
      else if (key === `type`) type = unquoteScalar(raw)
      if (key === `description` && description === null) return { ok: false, reason: `frontmatter` }
    } else if (inMetadata && key === `type`) {
      type = unquoteScalar(raw)
    }
  }
  const desc = oneLine(description ?? ``)
  if (desc.length === 0 || desc.length > AGENT_MEMORY_LIMITS.descriptionMax) return { ok: false, reason: `description` }
  const kind = type === null || type.trim() === `` ? `project` : type.trim()
  if (!(AGENT_MEMORY_TYPES as readonly string[]).includes(kind)) return { ok: false, reason: `type` }
  const body = normalizeBody(lines.slice(close + 1).join(`\n`))
  if (body.length === 0) return { ok: false, reason: `body` }
  if (utf8Bytes(body) > AGENT_MEMORY_LIMITS.bodyMaxBytes) return { ok: false, reason: `tooLarge` }
  return { ok: true, memory: { name, description: desc, type: kind as AgentMemoryType, body } }
}

const SCOPE_RANK: Record<AgentMemoryScope, number> = { private: 0, repo: 1, team: 2 }

const newestFirst = (a: AgentMemoryRow, b: AgentMemoryRow) =>
  a.updatedAt === b.updatedAt ? (a.name < b.name ? -1 : a.name > b.name ? 1 : 0) : a.updatedAt < b.updatedAt ? 1 : -1

/** The run's memories as the launcher writes them: live rows only, one
 *  per name (private over repo over team), newest first, whole files kept
 *  while their rendered bytes fit `launchMaxBytes` (a file that does not
 *  fit is skipped, the next one may). */
export function launchMemories(rows: readonly AgentMemoryRow[]): AgentMemoryRow[] {
  const winner = new Map<string, AgentMemoryRow>()
  for (const row of rows) {
    if (row.archivedAt !== null) continue
    const held = winner.get(row.name)
    if (!held || SCOPE_RANK[row.scope] < SCOPE_RANK[held.scope]) winner.set(row.name, row)
  }
  let budget = AGENT_MEMORY_LIMITS.launchMaxBytes
  const out: AgentMemoryRow[] = []
  for (const row of [...winner.values()].sort(newestFirst)) {
    const bytes = utf8Bytes(renderMemoryFile(row))
    if (bytes > budget) continue
    budget -= bytes
    out.push(row)
  }
  return out
}

/** MEMORY.md, rendered from the launch list (never stored): one pointer
 *  line per memory in its order, at most `indexMaxLines`. */
export function renderMemoryIndex(memories: readonly AgentMemoryFile[]): string {
  const lines = memories
    .slice(0, AGENT_MEMORY_LIMITS.indexMaxLines)
    .map((memory) => `- [${memory.name}](${memory.name}.md) — ${oneLine(memory.description)}`)
  return lines.length === 0 ? `` : `${lines.join(`\n`)}\n`
}

export interface MemoryDiff {
  /** New or changed files, by name. */
  writes: AgentMemoryFile[]
  /** Names the launcher wrote that are gone from the dir. */
  archives: string[]
  refused: { file: string; reason: AgentMemoryRefusal }[]
}

/** The launcher's turn-end diff: `written` = file name → the exact text it
 *  last synced into the dir; `dir` = file name → text now. MEMORY.md and
 *  non-.md files are never memories. */
export function diffMemoryDir(written: Readonly<Record<string, string>>, dir: Readonly<Record<string, string>>): MemoryDiff {
  const writes: AgentMemoryFile[] = []
  const refused: MemoryDiff[`refused`] = []
  for (const file of Object.keys(dir).sort()) {
    if (!file.endsWith(`.md`) || file === AGENT_MEMORY_INDEX_FILE) continue
    if (written[file] === dir[file]) continue
    const parsed = parseMemoryFile(file, dir[file])
    if (parsed.ok) writes.push(parsed.memory)
    else refused.push({ file, reason: parsed.reason })
  }
  const archives = Object.keys(written)
    .filter((file) => file.endsWith(`.md`) && file !== AGENT_MEMORY_INDEX_FILE && !(file in dir))
    .sort()
    .map((file) => file.slice(0, -3))
  return { writes, archives, refused }
}

export type UpsertMode = `sync` | `import`

export type UpsertDecision =
  | { action: `insert`; scope: AgentMemoryScope }
  | { action: `update`; id: string }
  | { action: `unchanged`; id: string }
  | { action: `stale`; id: string }
  | { action: `skipped`; id: string }

/** Where a write lands: a `user` memory is the member's private row; any
 *  other type updates the run's shared row of that name (repo before team)
 *  or is new at the run's repository (team-wide without one). Archived rows
 *  count only when no live one has the name. */
function target(rows: readonly AgentMemoryRow[], name: string, type: AgentMemoryType, hasRepo: boolean): AgentMemoryRow | AgentMemoryScope {
  const scopes: AgentMemoryScope[] = type === `user` ? [`private`] : hasRepo ? [`repo`, `team`] : [`team`]
  const named = rows.filter((row) => row.name === name && scopes.includes(row.scope))
  const byScope = (list: AgentMemoryRow[]) => list.sort((a, b) => scopes.indexOf(a.scope) - scopes.indexOf(b.scope))[0]
  return byScope(named.filter((row) => row.archivedAt === null)) ?? byScope(named) ?? scopes[0]
}

const sameContent = (row: AgentMemoryFile, write: AgentMemoryFile) =>
  row.type === write.type && row.description === write.description && row.body === write.body

/** The server's decision for one write. `rows` = every row the run sees
 *  (live and archived); `writtenAt` = the file's time, clamped to the
 *  server's clock by the caller. Sync: last writer wins (strictly newer
 *  than the row's `updatedAt`, an archived row's `archivedAt`); identical
 *  content is `unchanged`. Import: a name any LIVE row of the run already
 *  has (any scope) is `skipped`, as is one archived at its target. */
export function decideUpsert(
  rows: readonly AgentMemoryRow[],
  write: AgentMemoryFile & { writtenAt: string },
  run: { hasRepo: boolean },
  mode: UpsertMode
): UpsertDecision {
  if (mode === `import`) {
    const live = rows.find((row) => row.name === write.name && row.archivedAt === null)
    if (live) return { action: `skipped`, id: live.id }
  }
  const at = target(rows, write.name, write.type, run.hasRepo)
  if (typeof at === `string`) return { action: `insert`, scope: at }
  if (mode === `import`) return { action: `skipped`, id: at.id }
  if (at.archivedAt === null && sameContent(at, write)) return { action: `unchanged`, id: at.id }
  const since = at.archivedAt ?? at.updatedAt
  return write.writtenAt > since ? { action: `update`, id: at.id } : { action: `stale`, id: at.id }
}

export type ArchiveDecision = { action: `archive`; id: string } | { action: `stale`; id: string } | { action: `missing` }

/** A deleted file: the row the run's launch would have written for that
 *  name (private over repo over team) is archived when the deletion is
 *  newer than its last write. */
export function decideArchive(rows: readonly AgentMemoryRow[], name: string, writtenAt: string): ArchiveDecision {
  const live = rows
    .filter((row) => row.name === name && row.archivedAt === null)
    .sort((a, b) => SCOPE_RANK[a.scope] - SCOPE_RANK[b.scope])[0]
  if (!live) return { action: `missing` }
  return writtenAt > live.updatedAt ? { action: `archive`, id: live.id } : { action: `stale`, id: live.id }
}
