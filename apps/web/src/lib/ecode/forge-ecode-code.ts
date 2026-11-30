// #EXP-2226: eCode's half of the code reads (forge.ts `refs`, `resolveRef`,
// `tree`, `listPaths`, `blob`, `lastCommits`, `log`, `blame`), served by
// the SERVER from the repo's packs: no device online, no git process.
// Objects come from `code/object-store.ts` (range reads on the bucket
// through the server's own pack index, every object hash-checked); last
// commits and History from `repo_commits` (`code/commit-index.ts`, written
// at push, backfilled on a first read); blame computed lazily and kept in
// `repo_blames`. Spread into `ecodeForge`. Access, the provider-neutral
// caches and rate limits stay with the caller (`code-reads.ts`).
import { ForgeError, type Forge, type ForgeRepo } from "@/lib/ecode/forge"
import { CODE_BLOB_MAX_BYTES, CODE_TEXT_MAX_BYTES, CODE_TEXT_MAX_LINES, type CodeEntryKind, type CodeRef, type CodeTreeEntry } from "@/lib/ecode/code-types"
import { isGitlink, isSymlink, isTreeMode } from "@/lib/ecode/code/objects"
import { entryAtCommit, peelToCommit, readCommit, readTree, type ObjectReader } from "@/lib/ecode/code/object-reader"
import { computeBlame } from "@/lib/ecode/code/blame"

// The db-backed parts load on use (the forge's conformance replay imports
// this module without a database).
const index = () => import(`@/lib/ecode/code/commit-index`)
const listRefs = async (repositoryId: string) => (await import(`@/lib/ecode/git-store`)).listRefs(repositoryId)
const HEADS = `refs/heads/`

type CodeReads = Pick<Forge, `refs` | `resolveRef` | `tree` | `listPaths` | `blob` | `lastCommits` | `log` | `blame`>

export interface EcodeCodeDeps {
  defaultBranch(repo: ForgeRepo): Promise<string | null>
  /** The repo's objects (tests: a reader over local packs). */
  objects?(repositoryId: string): Promise<ObjectReader>
}

/** Every file listing stops here (Go to file on a huge repo). */
export const LIST_PATHS_MAX = 100_000

const TAGS = `refs/tags/`

const kindOf = (mode: string): CodeEntryKind => (isTreeMode(mode) ? `dir` : isGitlink(mode) ? `submodule` : isSymlink(mode) ? `symlink` : `file`)

/** Folders first, then by name in code-point order. */
function byFolderThenName(a: CodeTreeEntry, b: CodeTreeEntry): number {
  const fa = a.kind === `dir` ? 0 : 1
  const fb = b.kind === `dir` ? 0 : 1
  if (fa !== fb) return fa - fb
  return a.name < b.name ? -1 : a.name > b.name ? 1 : 0
}

const normalize = (path: string) => path.split(`/`).filter((s) => s.length > 0 && s !== `.`).join(`/`)

function checkPath(path: string): string {
  const clean = normalize(path)
  if (clean.split(`/`).includes(`..`) || clean.length > 4096) throw new ForgeError(422, `Invalid path`)
  return clean
}

export function ecodeCodeReads(deps: EcodeCodeDeps): CodeReads {
  const objects = async (repo: ForgeRepo) => {
    if (deps.objects) return deps.objects(repo.id)
    const { repoObjects } = await import(`@/lib/ecode/code/object-store`)
    return repoObjects(repo.id)
  }
  const commitOrThrow = async (reader: ObjectReader, sha: string) => {
    const commit = await readCommit(reader, sha)
    if (!commit) throw new ForgeError(404, `No such commit`)
    return commit
  }

  return {
    async refs(repo) {
      const [refs, defaultBranch, reader] = await Promise.all([listRefs(repo.id), deps.defaultBranch(repo), objects(repo)])
      const out: CodeRef[] = []
      for (const [name, sha] of Object.entries(refs)) {
        if (name.startsWith(HEADS)) out.push({ name: name.slice(HEADS.length), kind: `branch`, sha })
        else if (name.startsWith(TAGS)) {
          const peeled = await peelToCommit(reader, sha).catch(() => null)
          if (peeled) out.push({ name: name.slice(TAGS.length), kind: `tag`, sha: peeled })
        }
      }
      out.sort((a, b) => {
        if (a.kind !== b.kind) return a.kind === `branch` ? -1 : 1
        if (a.kind === `branch` && (a.name === defaultBranch) !== (b.name === defaultBranch)) return a.name === defaultBranch ? -1 : 1
        return a.name < b.name ? -1 : a.name > b.name ? 1 : 0
      })
      return { defaultBranch, refs: out }
    },

    async resolveRef(repo, ref) {
      const refs = await listRefs(repo.id)
      const named = refs[ref] ?? refs[`${HEADS}${ref}`] ?? refs[`${TAGS}${ref}`]
      const reader = await objects(repo)
      if (named) return peelToCommit(reader, named)
      if (!/^[0-9a-f]{4,64}$/.test(ref)) return null
      const found = ref.length === 40 ? [ref] : await reader.expand(ref)
      if (found.length !== 1) return null
      return peelToCommit(reader, found[0]!)
    },

    async tree(repo, { commit, path }) {
      const clean = checkPath(path)
      const reader = await objects(repo)
      await commitOrThrow(reader, commit)
      const folder = await entryAtCommit(reader, commit, clean)
      if (!folder || !isTreeMode(folder.mode)) return null
      const items = (await readTree(reader, folder.sha)) ?? []
      const entries: CodeTreeEntry[] = await Promise.all(
        items.map(async (item) => {
          const kind = kindOf(item.mode)
          const size = kind === `file` || kind === `symlink` ? ((await reader.stat(item.sha))?.size ?? null) : null
          return { name: item.name, path: clean ? `${clean}/${item.name}` : item.name, kind, sha: item.sha, size, mode: item.mode }
        })
      )
      return { commit, path: clean, sha: folder.sha, entries: entries.sort(byFolderThenName) }
    },

    async listPaths(repo, { commit }) {
      const reader = await objects(repo)
      const root = (await commitOrThrow(reader, commit)).tree
      const paths: string[] = []
      let truncated = false
      const walk = async (sha: string, prefix: string): Promise<void> => {
        for (const item of (await readTree(reader, sha)) ?? []) {
          if (paths.length >= LIST_PATHS_MAX) {
            truncated = true
            return
          }
          if (isTreeMode(item.mode)) await walk(item.sha, `${prefix}${item.name}/`)
          else if (!isGitlink(item.mode)) paths.push(prefix + item.name)
        }
      }
      await walk(root, ``)
      return { commit, paths: paths.sort(), truncated }
    },

    async blob(repo, { commit, path, sha }) {
      const clean = checkPath(path)
      const reader = await objects(repo)
      await commitOrThrow(reader, commit)
      const entry = await entryAtCommit(reader, commit, clean)
      if (!entry || isTreeMode(entry.mode) || isGitlink(entry.mode)) return null
      if (sha && sha !== entry.sha) return null
      const stat = await reader.stat(entry.sha)
      if (!stat) return null
      if (stat.size > CODE_BLOB_MAX_BYTES) throw new ForgeError(413, `File too large`)
      const object = await reader.read(entry.sha)
      if (!object || object.type !== `blob`) return null
      return { sha: entry.sha, size: object.data.length, bytes: object.data }
    },

    async lastCommits(repo, { commit, path, entries }) {
      const clean = checkPath(path)
      const reader = await objects(repo)
      await (await index()).ensureIndexed(repo.id, reader, commit)
      const [found, count] = await Promise.all([
        (await index()).lastCommitsFor(repo.id, commit, clean, entries),
        (await index()).countFor(repo.id, commit, clean),
      ])
      return { commit, path: clean, ...found, count }
    },

    async log(repo, { commit, path, cursor, limit }) {
      const clean = checkPath(path)
      const reader = await objects(repo)
      await (await index()).ensureIndexed(repo.id, reader, commit)
      const offset = cursor && /^\d+$/.test(cursor) ? Number(cursor) : 0
      const page = Math.max(1, Math.min(100, limit))
      const [{ commits, more }, count] = await Promise.all([
        (await index()).logFor(repo.id, commit, clean, offset, page),
        // Later pages: the caller's count cache answers (`code-reads.ts`).
        offset === 0 ? (await index()).countFor(repo.id, commit, clean) : Promise.resolve(null),
      ])
      return { commits, next: more ? String(offset + page) : null, count }
    },

    async blame(repo, { commit, path }) {
      const clean = checkPath(path)
      const reader = await objects(repo)
      const entry = await entryAtCommit(reader, commit, clean)
      if (!entry || isTreeMode(entry.mode) || isGitlink(entry.mode)) return null
      const stat = await reader.stat(entry.sha)
      if (!stat) return null
      if (stat.size > CODE_TEXT_MAX_BYTES) throw new ForgeError(413, `File too large to blame`)
      await (await index()).ensureIndexed(repo.id, reader, commit)
      const history = await (await index()).pathHistory(repo.id, commit, clean)
      const newest = history[0]
      if (!newest) return { commit, path: clean, ranges: [] }
      const ranges = await (await index()).cachedBlame(repo.id, entry.sha, newest.sha, clean, async () => {
        const object = await reader.read(entry.sha)
        if (!object || object.type !== `blob`) return []
        const text = Buffer.from(object.data)
        if (text.subarray(0, 8192).includes(0)) return []
        let lines = 0
        for (const byte of text) if (byte === 10) lines++
        if (lines > CODE_TEXT_MAX_LINES) throw new ForgeError(413, `File too large to blame`)
        return computeBlame(reader, clean, {
          initial: history,
          lastAt: async (at) => (await (await index()).pathHistory(repo.id, at, clean, 1))[0] ?? null,
        })
      })
      const commits = await (await index()).commitsBySha(repo.id, [...new Set(ranges.map((r) => r[2]))])
      return {
        commit,
        path: clean,
        ranges: ranges.flatMap(([startLine, endLine, sha]) => {
          const found = commits.get(sha)
          return found ? [{ startLine, endLine, commit: found }] : []
        }),
      }
    },
  }
}
