// #EXP-2225: GitHub's half of the code reads (forge.ts `refs`, `lookupRefs`, `resolveRef`,
// `tree`, `listPaths`, `blob`, `lastCommits`, `log`, `blame`), with the App's
// installation token (a self-hoster's GITHUB_TOKEN as the read fallback).
// Built by `githubForge` over its own transport (`call`, the token).
//
// - Trees: `git/trees/<commit>?recursive=1`, ONE call per commit; when
//   GitHub truncates it, one folder at a time (`git/trees/<tree sha>`).
//   Trees are immutable: kept here by object sha.
// - Blobs: the contents API (base64 JSON); above 1 MB the raw media type.
// - Last commits: ONE GraphQL call per folder, an aliased
//   `history(path:, first: 1)` per entry (plus the folder itself).
// - Blame and History: GraphQL.
import { byCodePoint } from "@exp/ecode"
import { CodeCache } from "@/lib/ecode/code-cache"
import {
  CODE_BLOB_MAX_BYTES,
  CODE_REFS_PAGE,
  CODE_REFS_SEARCH_PAGE,
  CODE_TEXT_MAX_BYTES,
  type CodeCommit,
  type CodeEntryKind,
  type CodeRef,
  type CodeTree,
  type CodeTreeEntry,
} from "@/lib/ecode/code-types"
import { ForgeError, type Forge, type ForgeRepo } from "@/lib/ecode/forge"

export type GithubCodeReads = Pick<
  Forge,
  `refs` | `lookupRefs` | `resolveRef` | `tree` | `listPaths` | `blob` | `lastCommits` | `log` | `blame`
>

/** How the code reads reach GitHub (`githubForge`'s transport). */
export interface GithubCodeTransport {
  /** A REST call relative to api.github.com; `accept` overrides the media type. */
  call(repo: ForgeRepo, path: string, init?: { method?: string; body?: unknown; accept?: string }): Promise<Response>
}

/** The most aliases in one last-commits query (a 100-entry folder = one call). */
export const LAST_COMMITS_BATCH = 250
const RAW_MEDIA_TYPE = `application/vnd.github.raw+json`
const SHA_RE = /^[0-9a-f]{40}([0-9a-f]{24})?$/i

interface GithubTreeItem {
  path: string
  mode: string
  type: `blob` | `tree` | `commit`
  sha: string
  size?: number
}

interface GithubTree {
  sha: string
  tree: GithubTreeItem[]
  truncated: boolean
}

interface GqlAuthor {
  name?: string | null
  email?: string | null
  avatarUrl?: string | null
  user?: { login?: string | null } | null
}

interface GqlCommit {
  oid: string
  messageHeadline?: string | null
  authoredDate?: string | null
  author?: GqlAuthor | null
}

type RefTarget = { __typename?: string; oid: string; target?: { oid?: string } | null } | null

interface RefNode {
  name: string
  target: RefTarget
}

interface RefsData {
  repository: {
    defaultBranchRef: { name: string; target: { oid: string } | null } | null
    branches: { totalCount: number; nodes: RefNode[] }
    tags: { totalCount: number; nodes: RefNode[] }
  } | null
}

/** A ref's target: a commit, or an annotated tag peeled one level. */
const REF_TARGET = `target { __typename oid ... on Tag { target { oid } } }`

/** The commit a ref points at (an annotated tag: its target). */
function peeled(target: RefTarget): string | null {
  if (!target) return null
  return (target.__typename === `Tag` ? target.target?.oid : target.oid) ?? null
}

interface GqlAnswer<T> {
  data: T | null
  errors: Array<{ type?: string; message?: string }>
}

const COMMIT_FIELDS = `oid messageHeadline authoredDate author { name email avatarUrl user { login } }`

function commitOf(node: GqlCommit): CodeCommit {
  return {
    sha: node.oid,
    message: node.messageHeadline ?? ``,
    authorName: node.author?.name ?? null,
    authorEmail: node.author?.email ?? null,
    authorLogin: node.author?.user?.login ?? null,
    authorAvatarUrl: node.author?.avatarUrl ?? null,
    authoredAt: node.authoredDate ?? new Date(0).toISOString(),
  }
}

function kindOf(item: Pick<GithubTreeItem, `mode` | `type`>): CodeEntryKind {
  if (item.type === `tree` || item.mode === `040000`) return `dir`
  if (item.type === `commit` || item.mode === `160000`) return `submodule`
  if (item.mode === `120000`) return `symlink`
  return `file`
}

/** Folders first, then by name in code-point order. */
export function sortEntries(entries: CodeTreeEntry[]): CodeTreeEntry[] {
  return entries.sort((a, b) => {
    const da = a.kind === `dir` ? 0 : 1
    const db = b.kind === `dir` ? 0 : 1
    return da - db || byCodePoint(a.name, b.name)
  })
}

function entryOf(item: GithubTreeItem, path: string): CodeTreeEntry {
  const name = path.split(`/`).pop() ?? path
  const kind = kindOf(item)
  return {
    name,
    path,
    kind,
    sha: item.sha,
    size: kind === `file` || kind === `symlink` ? (item.size ?? null) : null,
    mode: item.mode,
  }
}

const encodePath = (path: string) => path.split(`/`).map(encodeURIComponent).join(`/`)

function splitName(fullName: string): { owner: string; name: string } {
  const [owner = ``, name = ``] = fullName.split(`/`)
  return { owner, name }
}

async function failure(res: Response, what: string): Promise<never> {
  let message = ``
  try {
    message = ((await res.json()) as { message?: string }).message ?? ``
  } catch {
    // no body
  }
  throw new ForgeError(res.status >= 500 ? 502 : res.status, `GitHub returned ${res.status} ${what}${message ? `: ${message}` : ``}`)
}

export function createGithubCodeReads(transport: GithubCodeTransport): GithubCodeReads & {
  /** Tests: forget the tree cache. */
  resetForTests(): void
} {
  // Trees by object sha (and a commit's recursive listing by commit sha).
  const trees = new CodeCache<GithubTree>({
    maxBytes: 64 * 1024 * 1024,
    size: (t) => 64 + t.tree.reduce((n, i) => n + i.path.length + 120, 0),
  })

  async function gql<T>(repo: ForgeRepo, query: string, variables: Record<string, unknown>): Promise<GqlAnswer<T>> {
    const res = await transport.call(repo, `/graphql`, { method: `POST`, body: { query, variables } })
    if (!res.ok) await failure(res, `querying ${repo.fullName}`)
    const body = (await res.json()) as { data?: T | null; errors?: Array<{ type?: string; message?: string }> }
    return { data: body.data ?? null, errors: body.errors ?? [] }
  }

  function gqlFailed(repo: ForgeRepo, errors: Array<{ message?: string }>): never {
    throw new ForgeError(502, `GitHub could not answer for ${repo.fullName}: ${errors.map((e) => e.message).join(`; `)}`)
  }

  async function readTree(repo: ForgeRepo, sha: string, recursive: boolean): Promise<GithubTree | null> {
    const key = `${repo.fullName}|${sha}|${recursive ? `r` : `1`}`
    const cached = trees.get(key)
    if (cached) return cached
    const res = await transport.call(repo, `/repos/${repo.fullName}/git/trees/${encodeURIComponent(sha)}${recursive ? `?recursive=1` : ``}`)
    if (res.status === 404 || res.status === 422) return null
    if (!res.ok) await failure(res, `reading the tree of ${repo.fullName}@${sha}`)
    const tree = (await res.json()) as GithubTree
    const out: GithubTree = { sha: tree.sha, tree: tree.tree ?? [], truncated: Boolean(tree.truncated) }
    trees.set(key, out)
    return out
  }

  /** One folder, walked from the root a tree at a time (a truncated repo). */
  async function walkTo(repo: ForgeRepo, commit: string, path: string): Promise<GithubTree | null> {
    let at = await readTree(repo, commit, false)
    if (!at || !path) return at
    for (const segment of path.split(`/`)) {
      const next = at.tree.find((item) => item.path === segment && item.type === `tree`)
      if (!next) return null
      at = await readTree(repo, next.sha, false)
      if (!at) return null
    }
    return at
  }

  return {
    resetForTests() {
      trees.clear()
    },

    async refs(repo, opts) {
      const { owner, name } = splitName(repo.fullName)
      const query = opts?.query?.trim() || null
      const first = query ? CODE_REFS_SEARCH_PAGE : CODE_REFS_PAGE
      // #EXP-2236: ONE call: the first page of branches (by name) and tags
      // (newest first), or a query's matches, with GitHub's own counts.
      const { data, errors } = await gql<RefsData>(
        repo,
        `query($owner: String!, $name: String!, $q: String, $first: Int!) { repository(owner: $owner, name: $name) {
          defaultBranchRef { name target { oid } }
          branches: refs(refPrefix: "refs/heads/", first: $first, query: $q, orderBy: { field: ALPHABETICAL, direction: ASC }) { totalCount nodes { name target { oid } } }
          tags: refs(refPrefix: "refs/tags/", first: $first, query: $q, orderBy: { field: TAG_COMMIT_DATE, direction: DESC }) { totalCount nodes { name ${REF_TARGET} } }
        } }`,
        { owner, name, q: query, first }
      )
      if (!data?.repository) {
        if (errors.length) gqlFailed(repo, errors)
        throw new ForgeError(404, `${repo.fullName} is not readable`)
      }
      const r = data.repository
      const defaultBranch = r.defaultBranchRef?.name ?? null
      const branches: CodeRef[] = []
      for (const node of r.branches.nodes) {
        if (node.target?.oid) branches.push({ name: node.name, kind: `branch`, sha: node.target.oid })
      }
      // The default branch tops the page even when its name sorts past it.
      const head = r.defaultBranchRef
      const at = branches.findIndex((b) => b.name === defaultBranch)
      if (at > 0) branches.unshift(...branches.splice(at, 1))
      else if (at < 0 && !query && head?.target?.oid) branches.unshift({ name: head.name, kind: `branch`, sha: head.target.oid })
      const tags: CodeRef[] = []
      for (const node of r.tags.nodes) {
        const sha = peeled(node.target)
        if (sha) tags.push({ name: node.name, kind: `tag`, sha })
      }
      return { defaultBranch, refs: [...branches, ...tags], branchCount: r.branches.totalCount, tagCount: r.tags.totalCount }
    },

    async lookupRefs(repo, names) {
      if (names.length === 0) return []
      const { owner, name } = splitName(repo.fullName)
      // #EXP-2236: every name as a branch and as a tag, ONE aliased call.
      const vars: Record<string, unknown> = { owner, name }
      const decl: string[] = []
      const fields: string[] = []
      names.forEach((ref, i) => {
        vars[`b${i}`] = `refs/heads/${ref}`
        vars[`t${i}`] = `refs/tags/${ref}`
        decl.push(`$b${i}: String!`, `$t${i}: String!`)
        fields.push(`b${i}: ref(qualifiedName: $b${i}) { name ${REF_TARGET} }`, `t${i}: ref(qualifiedName: $t${i}) { name ${REF_TARGET} }`)
      })
      const { data, errors } = await gql<{ repository: Record<string, RefNode | null> | null }>(
        repo,
        `query($owner: String!, $name: String!, ${decl.join(`, `)}) { repository(owner: $owner, name: $name) { ${fields.join(` `)} } }`,
        vars
      )
      if (!data?.repository) {
        if (errors.length) gqlFailed(repo, errors)
        throw new ForgeError(404, `${repo.fullName} is not readable`)
      }
      const found = data.repository
      return names.map((ref, i) => {
        const branch = peeled(found[`b${i}`]?.target ?? null)
        if (branch) return { name: ref, kind: `branch` as const, sha: branch }
        const tag = peeled(found[`t${i}`]?.target ?? null)
        return tag ? { name: ref, kind: `tag` as const, sha: tag } : null
      })
    },

    async resolveRef(repo, ref) {
      if (SHA_RE.test(ref)) return ref.toLowerCase()
      // One call for a branch, a tag or a short sha: the sha media type.
      const res = await transport.call(repo, `/repos/${repo.fullName}/commits/${encodePath(ref)}`, {
        accept: `application/vnd.github.sha`,
      })
      if (res.status === 404 || res.status === 422 || res.status === 409) return null
      if (!res.ok) await failure(res, `resolving ${repo.fullName}@${ref}`)
      const sha = (await res.text()).trim()
      return SHA_RE.test(sha) ? sha.toLowerCase() : null
    },

    async tree(repo, { commit, path }) {
      const full = await readTree(repo, commit, true)
      if (!full) return null
      if (!full.truncated) {
        const dir = path ? full.tree.find((i) => i.path === path && i.type === `tree`) : null
        if (path && !dir) return null
        const prefix = path ? `${path}/` : ``
        const entries = full.tree
          .filter((i) => i.path.startsWith(prefix) && !i.path.slice(prefix.length).includes(`/`))
          .map((i) => entryOf(i, i.path))
        return { commit, path, sha: dir?.sha ?? full.sha, entries: sortEntries(entries) } satisfies CodeTree
      }
      // Truncated: one folder at a time.
      const folder = await walkTo(repo, commit, path)
      if (!folder) return null
      const entries = folder.tree.map((i) => entryOf(i, path ? `${path}/${i.path}` : i.path))
      return { commit, path, sha: folder.sha, entries: sortEntries(entries) } satisfies CodeTree
    },

    async listPaths(repo, { commit }) {
      const full = await readTree(repo, commit, true)
      if (!full) throw new ForgeError(404, `No commit ${commit} in ${repo.fullName}`)
      const paths = full.tree.filter((i) => i.type === `blob`).map((i) => i.path)
      return { commit, paths: paths.sort(byCodePoint), truncated: full.truncated }
    },

    async blob(repo, { commit, path, sha: knownSha, size }) {
      if (size != null && size > CODE_BLOB_MAX_BYTES) throw new ForgeError(413, `${path} is larger than 100 MB`)
      const url = `/repos/${repo.fullName}/contents/${encodePath(path)}?ref=${encodeURIComponent(commit)}`
      const raw = async (sha: string, known: number | null) => {
        const res = await transport.call(repo, url, { accept: RAW_MEDIA_TYPE })
        if (res.status === 404) return null
        if (!res.ok) await failure(res, `reading ${repo.fullName}:${path}@${commit}`)
        const bytes = new Uint8Array(await res.arrayBuffer())
        return { sha, size: known ?? bytes.length, bytes }
      }
      // Known to be above the contents API's inline limit: straight to raw.
      if (size != null && size > CODE_TEXT_MAX_BYTES) return raw(knownSha ?? ``, size)
      const res = await transport.call(repo, url)
      if (res.status === 404) return null
      if (!res.ok) await failure(res, `reading ${repo.fullName}:${path}@${commit}`)
      const data = (await res.json()) as
        | { type?: string; sha?: string; size?: number; encoding?: string; content?: string; target?: string }
        | unknown[]
      if (Array.isArray(data)) return null
      if (data.type === `symlink`) {
        const bytes = new TextEncoder().encode(data.target ?? ``)
        return { sha: data.sha ?? ``, size: bytes.length, bytes }
      }
      if (data.type !== `file`) return null
      const fileSize = data.size ?? 0
      if (fileSize > CODE_BLOB_MAX_BYTES) throw new ForgeError(413, `${path} is larger than 100 MB`)
      // Above 1 MB the JSON carries no content (`encoding: none`).
      if (data.encoding !== `base64` || typeof data.content !== `string`) return raw(data.sha ?? ``, fileSize)
      const bytes = new Uint8Array(Buffer.from(data.content, `base64`))
      return { sha: data.sha ?? ``, size: fileSize || bytes.length, bytes }
    },

    async lastCommits(repo, { commit, path, entries }) {
      const { owner, name } = splitName(repo.fullName)
      const result: Record<string, CodeCommit | null> = Object.fromEntries(entries.map((e) => [e, null]))
      let folder: CodeCommit | null = null
      let count: number | null = null
      const chunks: string[][] = []
      for (let i = 0; i < entries.length; i += LAST_COMMITS_BATCH) chunks.push(entries.slice(i, i + LAST_COMMITS_BATCH))
      if (chunks.length === 0) chunks.push([])
      for (const [index, chunk] of chunks.entries()) {
        const withFolder = index === 0
        const vars: Record<string, unknown> = { owner, name, oid: commit }
        const decls = [`$owner: String!`, `$name: String!`, `$oid: GitObjectID!`]
        const fields: string[] = []
        if (withFolder) {
          if (path) {
            vars.f = path
            decls.push(`$f: String!`)
            fields.push(`f: history(first: 1, path: $f) { totalCount nodes { ...C } }`)
          } else {
            fields.push(`f: history(first: 1) { totalCount nodes { ...C } }`)
          }
        }
        chunk.forEach((entry, i) => {
          vars[`p${i}`] = path ? `${path}/${entry}` : entry
          decls.push(`$p${i}: String!`)
          fields.push(`e${i}: history(first: 1, path: $p${i}) { nodes { ...C } }`)
        })
        const query = `query(${decls.join(`, `)}) { repository(owner: $owner, name: $name) { object(oid: $oid) { ... on Commit { ${fields.join(` `)} } } } }
fragment C on Commit { ${COMMIT_FIELDS} }`
        const { data, errors } = await gql<{ repository: { object: Record<string, { totalCount?: number; nodes: GqlCommit[] }> | null } | null }>(repo, query, vars)
        const object = data?.repository?.object
        if (!object) {
          if (errors.length) gqlFailed(repo, errors)
          throw new ForgeError(404, `No commit ${commit} in ${repo.fullName}`)
        }
        if (withFolder) {
          const node = object.f?.nodes?.[0]
          folder = node ? commitOf(node) : null
          count = typeof object.f?.totalCount === `number` ? object.f.totalCount : null
        }
        chunk.forEach((entry, i) => {
          const node = object[`e${i}`]?.nodes?.[0]
          result[entry] = node ? commitOf(node) : null
        })
      }
      return { commit, path, folder, entries: result, count }
    },

    async log(repo, { commit, path, cursor, limit }) {
      const { owner, name } = splitName(repo.fullName)
      const { data, errors } = await gql<{
        repository: { object: { history: { totalCount?: number; nodes: GqlCommit[]; pageInfo: { hasNextPage: boolean; endCursor: string | null } } } | null } | null
      }>(
        repo,
        `query($owner: String!, $name: String!, $oid: GitObjectID!, $first: Int!, $after: String, $path: String) {
          repository(owner: $owner, name: $name) { object(oid: $oid) { ... on Commit {
            history(first: $first, after: $after, path: $path) { totalCount nodes { ${COMMIT_FIELDS} } pageInfo { hasNextPage endCursor } }
          } } } }`,
        { owner, name, oid: commit, first: Math.max(1, Math.min(100, limit)), after: cursor ?? null, path: path || null }
      )
      const history = data?.repository?.object?.history
      if (!history) {
        if (errors.length) gqlFailed(repo, errors)
        throw new ForgeError(404, `No commit ${commit} in ${repo.fullName}`)
      }
      return {
        commits: history.nodes.map(commitOf),
        next: history.pageInfo.hasNextPage ? history.pageInfo.endCursor : null,
        count: typeof history.totalCount === `number` ? history.totalCount : null,
      }
    },

    async blame(repo, { commit, path }) {
      const { owner, name } = splitName(repo.fullName)
      const { data, errors } = await gql<{
        repository: { object: { blame: { ranges: Array<{ startingLine: number; endingLine: number; commit: GqlCommit }> } } | null } | null
      }>(
        repo,
        `query($owner: String!, $name: String!, $oid: GitObjectID!, $path: String!) {
          repository(owner: $owner, name: $name) { object(oid: $oid) { ... on Commit {
            blame(path: $path) { ranges { startingLine endingLine commit { ${COMMIT_FIELDS} } } }
          } } } }`,
        { owner, name, oid: commit, path }
      )
      const blame = data?.repository?.object?.blame
      if (!blame) {
        // A path that is not a file at the commit: GitHub's NOT_FOUND.
        if (errors.length && errors.every((e) => e.type === `NOT_FOUND` || /could not resolve|not found/i.test(e.message ?? ``))) return null
        if (errors.length) gqlFailed(repo, errors)
        return null
      }
      return {
        commit,
        path,
        ranges: blame.ranges.map((r) => ({ startLine: r.startingLine, endLine: r.endingLine, commit: commitOf(r.commit) })),
      }
    },
  }
}
