// #EXP-2225 / #EXP-2226 (#EXP-2173 Phase 3): THE CODE READS' shared types.
// Every provider (GitHub via the App, eCode's own packs) answers the Code
// tab with these shapes, through the forge seam (`forge.ts` `tree`, `blob`,
// `lastCommits`, `log`, `blame`, `refs`, `files`) and the provider-neutral
// service with its caches (`code-reads.ts`), behind tRPC
// `repositories.refs / tree / blob / readme / lastCommits / log / blame /
// files` and the raw endpoint `/api/repos/:id/raw/:ref/*path`. No GitHub
// type crosses them. Pure (no db, no fetch): clients may import the types.

/** A git object id (40 hex, sha-1; 64 for sha-256 repos). */
export type ObjectSha = string

/** One branch or tag (`refs`). */
export interface CodeRef {
  name: string
  kind: `branch` | `tag`
  /** The commit it points at (a tag: peeled to its commit). */
  sha: ObjectSha
}

/** A repo's branches and tags (`refs`): #EXP-2236 ONE page (the first,
 *  or the matches of a `query`), never the whole list; the counts are the
 *  repo's (GitHub's `totalCount`). */
export interface CodeRefs {
  defaultBranch: string | null
  /** Branches first (the default at the top), then tags (GitHub: newest
   *  first; eCode: by name). At most `CODE_REFS_PAGE` of each. */
  refs: CodeRef[]
  /** Every branch of the repo (a query: every matching one). */
  branchCount: number
  /** Every tag of the repo (a query: every matching one). */
  tagCount: number
}

/** Branches (and tags) per `refs` page. */
export const CODE_REFS_PAGE = 100
/** A ref picker query's page (each kind). */
export const CODE_REFS_SEARCH_PAGE = 30

/** #EXP-2236 `resolveSplat`: a URL splat's ref and path (`commit` = what
 *  the ref resolved to, null = no such ref). */
export interface CodeSplat {
  ref: string
  path: string
  commit: ObjectSha | null
}

/** The kind of one tree entry. `submodule` = a gitlink (mode 160000). */
export type CodeEntryKind = `file` | `dir` | `symlink` | `submodule`

/** One entry directly in a folder (`tree`). */
export interface CodeTreeEntry {
  /** The last path segment. */
  name: string
  /** The repo-relative path (no leading slash). */
  path: string
  kind: CodeEntryKind
  /** The entry's object: blob (file, symlink), tree (dir), commit (submodule). */
  sha: ObjectSha
  /** Bytes; files and symlinks only (null = unknown or not a blob). */
  size: number | null
  /** The git mode, e.g. `100644`, `100755`, `040000`, `120000`, `160000`. */
  mode: string
}

/** One folder at a commit (`tree`). Entries: folders first, then by name
 *  in code-point order (GitHub's file table). */
export interface CodeTree {
  /** The commit the read resolved the ref to. */
  commit: ObjectSha
  /** The folder ('' = the root). */
  path: string
  /** The folder's own tree object (the last-commits cache key). */
  sha: ObjectSha
  entries: CodeTreeEntry[]
}

/** A commit as the Code tab shows it (last commit, History, blame). */
export interface CodeCommit {
  sha: ObjectSha
  /** The first line of the message. */
  message: string
  authorName: string | null
  authorEmail: string | null
  /** The forge account (GitHub login), null when none or unknown. */
  authorLogin: string | null
  authorAvatarUrl: string | null
  /** ISO time the commit was authored. */
  authoredAt: string
}

/** The last commit touching each entry of one folder (`lastCommits`). */
export interface CodeLastCommits {
  commit: ObjectSha
  path: string
  /** The folder's own last commit (the table's header row). */
  folder: CodeCommit | null
  /** Entry name → its last commit (null = unknown). */
  entries: Record<string, CodeCommit | null>
  /** #EXP-2233: how many commits reachable from `commit` touch `path`
   *  ('' = every commit): the root's `N commits`. null = unknown. Cached by
   *  commit sha + path (`code-reads.ts`). */
  count: number | null
}

/** One page of a path's history (`log`). */
export interface CodeLog {
  commits: CodeCommit[]
  /** Pass back as `cursor` for the next page; null = the end. */
  next: string | null
  /** #EXP-2233: the path's whole history length at the commit (see
   *  `CodeLastCommits.count`); null = unknown. */
  count: number | null
}

/** Consecutive lines last changed by one commit (`blame`), 1-based, inclusive. */
export interface CodeBlameRange {
  startLine: number
  endLine: number
  commit: CodeCommit
}

/** A file's blame at a commit (`blame`). */
export interface CodeBlame {
  commit: ObjectSha
  path: string
  ranges: CodeBlameRange[]
}

/** Every file path at a commit (`files`, Go to file). */
export interface CodeFiles {
  commit: ObjectSha
  paths: string[]
  /** The forge capped the listing (very large repos): some paths are missing. */
  truncated: boolean
}

/** A blob's raw bytes as a forge returns them (`blob`). */
export interface ForgeBlob {
  sha: ObjectSha
  size: number
  bytes: Uint8Array
}

/** Text above either cap is not shown inline: the view offers View raw. */
export const CODE_TEXT_MAX_BYTES = 1024 * 1024
export const CODE_TEXT_MAX_LINES = 20_000
/** The NUL scan window of the binary detection. */
export const CODE_BINARY_SNIFF_BYTES = 8 * 1024
/** The largest blob any read fetches (GitHub's own blob limit). */
export const CODE_BLOB_MAX_BYTES = 100 * 1024 * 1024

/** A file as the file view shows it (`blob`, `readme`). `rawUrl` = the raw
 *  endpoint (`/api/repos/:id/raw/:ref/*path`), `downloadUrl` = the same
 *  with `?download=1` (attachment). */
export type CodeBlob =
  | (CodeBlobBase & { kind: `text`; text: string; lines: number })
  /** An image of the safe raster set, shown from `rawUrl`. */
  | (CodeBlobBase & { kind: `image`; mime: string })
  /** NUL in the first 8 KB (or SVG/HTML-free bytes we never inline). */
  | (CodeBlobBase & { kind: `binary` })
  /** A Git LFS pointer: the real file lives in LFS storage. */
  | (CodeBlobBase & { kind: `lfs`; oid: string; lfsSize: number })
  /** Text above 1 MB or 20k lines: View raw only. `lines` = null when not counted. */
  | (CodeBlobBase & { kind: `too_large`; lines: number | null })

export interface CodeBlobBase {
  commit: ObjectSha
  path: string
  sha: ObjectSha
  size: number
  rawUrl: string
  downloadUrl: string
}
