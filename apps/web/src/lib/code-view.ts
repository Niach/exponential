import type { NestedNode } from "@exponential_app/eui"
import type {
  CodeBlame,
  CodeBlob,
  CodeCommit,
  CodeFiles,
  CodeLastCommits,
  CodeLog,
  CodeRef,
  CodeRefs,
  CodeTree,
} from "@/lib/ecode/code-types"
import fixture from "@exp/domain-contract/fixtures-runtime/code-view.json"

// #EXP-2227 (fixtures/code-view.json, #EXP-2173 Phase 3): THE CODE TAB, the
// file view, blame, Go to file and the Commits tab as genUI trees, the same
// on every platform. This file is the reference; desktop
// (domain::code_view), iOS (ExpCore CodeView) and Android (domain CodeView)
// mirror it node for node and replay the fixture. The platform adds its page
// chrome (the repo title, its tab switcher, back) and maps the events.

export const CODE_VIEW_COPY = fixture.copy

/** Events the trees fire. Context keys: `path`, `kind` (dir | file),
 *  `action`; the pickers, segments and menus carry the control's `value`;
 *  the Tree carries `id` (+ `open`), the CodeBlock `anchor`. */
export const CODE_VIEW_EVENTS = {
  ref: `code-ref`,
  open: `code-open`,
  goto: `code-goto`,
  clone: `code-clone`,
  branches: `code-branches`,
  history: `code-history`,
  mode: `code-mode`,
  file: `code-file`,
  copyPath: `code-copy-path`,
  select: `code-select`,
  treeSelect: `code-tree-select`,
  treeToggle: `code-tree-toggle`,
  commit: `code-commit`,
  /** Go to file's field (`query` in the payload): rank again. */
  gotoSearch: `code-goto-search`,
  /** #EXP-2236: the ref picker's field (`query` in the payload): the host
   *  asks the server (`repositories.refs {query}`) and rebuilds with
   *  `refMatches` (a blank query = null). */
  refSearch: `code-ref-search`,
} as const

export type CodeRouteKind = `tree` | `blob` | `blame` | `find`

/** Where the Code tab is: a folder (`tree`), a file (`blob`, `blame`) or
 *  Go to file (`find`) at `ref`. */
export interface CodeRoute {
  kind: CodeRouteKind
  /** A branch, a tag or a commit sha (as written in the URL). */
  ref: string
  /** Repo-relative, no leading or trailing slash ('' = the root). */
  path: string
  /** `L16` / `L16-L22` (the URL hash), null = none. */
  selection: string | null
  /** A Markdown file's Code view (GitHub's `?plain=1`); else Preview. */
  plain: boolean
}

export interface CodeViewRepo {
  /** The full name (`acme/engine`). */
  fullName: string
  /** `exp://team/name` or the GitHub clone URL. */
  cloneUrl: string
}

/** Everything one Code tab screen shows. A data field is null when absent
 *  (no README, not found) or while its name is in `pending`. */
export interface CodeViewInput {
  repo: CodeViewRepo
  route: CodeRoute
  phone: boolean
  /** ISO now: blame ages. */
  now: string
  /** The FIRST page of branches and tags, with the repo's counts
   *  (#EXP-2236: the page never waits for every ref). */
  refs: CodeRefs | null
  /** #EXP-2236: the server's answer to the ref picker's query (null = no
   *  query): the picker's options instead of `refs`. */
  refMatches: CodeRef[] | null
  /** The folder shown (`tree`; `find` reads the root). */
  folder: CodeTree | null
  /** The shown folder's last commits; a file's: its parent folder's. */
  lastCommits: CodeLastCommits | null
  readme: CodeBlob | null
  blob: CodeBlob | null
  blame: CodeBlame | null
  /** Every path at the commit (Go to file, the left Tree). */
  files: CodeFiles | null
  /** Open folders of the left Tree beyond the current path's ancestors. */
  expanded: string[]
  /** Go to file's query. */
  query: string
  /** Total commits at the ref (null = unknown: the button reads History). */
  commitCount: number | null
  /** Still loading: `refs`, `folder`, `lastCommits`, `readme`, `blob`, `blame`, `files`. */
  pending: string[]
}

/** The screen: its page title, whether the platform shows the repo tabs
 *  above it (false = a pushed phone page with back) and the tree. */
export interface CodeViewScreen {
  title: string
  tabs: boolean
  tree: NestedNode
}

// ── pure rules ─────────────────────────────────────────────────────────────

/** The last path segment ('' for the root). */
export function baseName(path: string): string {
  const at = path.lastIndexOf(`/`)
  return at < 0 ? path : path.slice(at + 1)
}

/** The parent folder ('' for a top-level entry or the root). */
export function parentPath(path: string): string {
  const at = path.lastIndexOf(`/`)
  return at < 0 ? `` : path.slice(0, at)
}

/** The most candidates a splat yields (its 16 shortest prefixes). */
export const CODE_SPLAT_MAX_CANDIDATES = 16

/** #EXP-2236: the ref names a URL splat may start with: every prefix
 *  ending at a segment end, LONGEST first (`a/b/c` → `a/b/c`, `a/b`, `a`),
 *  at most the 16 shortest. Empty segments drop. The server checks them
 *  (`repositories.resolveSplat`) and `parseCodeSplat` picks among the real
 *  ones: no full ref list needed. */
export function codeSplatCandidates(splat: string): string[] {
  const parts = splat.split(`/`).filter((part) => part.length > 0)
  const out: string[] = []
  for (let n = Math.min(parts.length, CODE_SPLAT_MAX_CANDIDATES); n > 0; n--) out.push(parts.slice(0, n).join(`/`))
  return out
}

/** `ref` + `path` out of a URL splat (`main/src/x.ts`): the LONGEST known
 *  ref name that is the splat or a prefix of it ending at a `/` wins; else
 *  the first segment is the ref (a sha or an unknown name). Empty
 *  segments drop. `refNames` = the candidates the server found real
 *  (#EXP-2236), or any list of known names. */
export function parseCodeSplat(splat: string, refNames: readonly string[]): { ref: string; path: string } {
  const clean = splat
    .split(`/`)
    .filter((part) => part.length > 0)
    .join(`/`)
  let best = ``
  for (const name of refNames) {
    if (name.length > best.length && (clean === name || clean.startsWith(`${name}/`))) best = name
  }
  if (best) return { ref: best, path: clean.slice(best.length + 1) }
  const at = clean.indexOf(`/`)
  return at < 0 ? { ref: clean, path: `` } : { ref: clean.slice(0, at), path: clean.slice(at + 1) }
}

/** The URL tail after `/repos/<slug>/` (GitHub's shapes): `tree/<ref>`,
 *  `tree/<ref>/<path>`, `blob/<ref>/<path>#L1-L2`, `blame/<ref>/<path>`,
 *  `find/<ref>`, `commits/<ref>[/<path>]`. Ref and path segments are
 *  percent-encoded one by one (`/` stays). */
export function codeHref(kind: CodeRouteKind | `commits`, ref: string, path: string, selection: string | null = null): string {
  const enc = (value: string) =>
    value
      .split(`/`)
      .map((part) => encodeURIComponent(part))
      .join(`/`)
  const tail = path && kind !== `find` ? `/${enc(path)}` : ``
  const hash = selection && (kind === `blob` || kind === `blame`) ? `#${selection}` : ``
  return `${kind}/${enc(ref)}${tail}${hash}`
}

/** `612 B`, `1.6 KB`, `2.3 MB`, `1 GB`: 1024-based, one decimal, `.0` dropped. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  const units = [`KB`, `MB`, `GB`, `TB`]
  let value = bytes / 1024
  let unit = 0
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024
    unit += 1
  }
  let tenths = Math.round(value * 10)
  // `1023.96 KB` rounds to 1024: that is the next unit's 1.
  if (tenths >= 10240 && unit < units.length - 1) {
    unit += 1
    tenths = 10
  }
  const whole = Math.floor(tenths / 10)
  const rest = tenths % 10
  return `${rest === 0 ? whole : `${whole}.${rest}`} ${units[unit]}`
}

/** `1,284`: thousands grouped with commas. */
export function groupThousands(value: number): string {
  const digits = String(Math.trunc(Math.abs(value)))
  let out = ``
  for (let i = 0; i < digits.length; i += 1) {
    if (i > 0 && (digits.length - i) % 3 === 0) out += `,`
    out += digits[i]
  }
  return value < 0 ? `-${out}` : out
}

/** Lines that hold anything but spaces, tabs and CRs (GitHub's `loc`); a
 *  trailing newline does not start a line. */
export function codeLoc(text: string): number {
  const lines = text.split(`\n`)
  if (lines.length > 0 && lines[lines.length - 1] === ``) lines.pop()
  let loc = 0
  for (const line of lines) {
    for (const ch of line) {
      if (ch !== ` ` && ch !== `\t` && ch !== `\r`) {
        loc += 1
        break
      }
    }
  }
  return loc
}

/** A blame block's short age from `at` to `now`: `now`, `5m`, `2h`, `3d`,
 *  `3w` (under 30 days), `4mo` (under 365 days), `2y`. */
export function shortAge(at: string, now: string): string {
  const seconds = Math.max(0, Math.floor((Date.parse(now) - Date.parse(at)) / 1000))
  if (seconds < 60) return CODE_VIEW_COPY.justNow
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return `${minutes}m`
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return `${hours}h`
  const days = Math.floor(hours / 24)
  if (days < 7) return `${days}d`
  if (days < 30) return `${Math.floor(days / 7)}w`
  if (days < 365) return `${Math.floor(days / 30)}mo`
  return `${Math.floor(days / 365)}y`
}

/** Markdown files get Preview: `.md`, `.markdown`, `.mdx` (any case). */
export function isMarkdownPath(path: string): boolean {
  const name = baseName(path).toLowerCase()
  return name.endsWith(`.md`) || name.endsWith(`.markdown`) || name.endsWith(`.mdx`)
}

/** The short sha (7). */
export const shortSha = (sha: string) => sha.slice(0, 7)

/** A commit's author as shown: name, else login, else `copy.unknownAuthor`. */
export function commitAuthor(commit: CodeCommit): string {
  return commit.authorName || commit.authorLogin || CODE_VIEW_COPY.unknownAuthor
}

/** The file bar's info: text `42 lines (36 loc) · 1.6 KB`; too large
 *  `20,001 lines · 3.4 MB` (or the size alone); LFS `Stored with Git LFS
 *  · <lfs size>`; image and binary the size. */
export function blobInfo(blob: CodeBlob): string {
  const size = formatBytes(blob.size)
  const copy = CODE_VIEW_COPY
  switch (blob.kind) {
    case `text`:
      return `${groupThousands(blob.lines)} ${blob.lines === 1 ? copy.line : copy.lines} (${groupThousands(codeLoc(blob.text))} ${copy.loc}) · ${size}`
    case `too_large`:
      return blob.lines === null ? size : `${groupThousands(blob.lines)} ${blob.lines === 1 ? copy.line : copy.lines} · ${size}`
    case `lfs`:
      return `${copy.lfs} · ${formatBytes(blob.lfsSize)}`
    default:
      return size
  }
}

/** Day groups of a log, newest first as given: `Commits on Nov 29, 2026`
 *  in the viewer's offset. */
export function commitDays(commits: readonly CodeCommit[], utcOffsetMinutes: number): Array<{ id: string; title: string; commits: CodeCommit[] }> {
  const months = [`Jan`, `Feb`, `Mar`, `Apr`, `May`, `Jun`, `Jul`, `Aug`, `Sep`, `Oct`, `Nov`, `Dec`]
  const groups: Array<{ id: string; title: string; commits: CodeCommit[] }> = []
  for (const commit of commits) {
    const local = new Date(Date.parse(commit.authoredAt) + utcOffsetMinutes * 60_000)
    const y = local.getUTCFullYear()
    const m = local.getUTCMonth()
    const d = local.getUTCDate()
    const id = `${y}-${String(m + 1).padStart(2, `0`)}-${String(d).padStart(2, `0`)}`
    const last = groups[groups.length - 1]
    if (last && last.id === id) last.commits.push(commit)
    else groups.push({ id, title: CODE_VIEW_COPY.commitsOn.replace(`{date}`, `${months[m]} ${d}, ${y}`), commits: [commit] })
  }
  return groups
}

const asciiLower = (text: string) => text.replace(/[A-Z]/g, (c) => c.toLowerCase())

/** Go to file's order for `query` (whitespace dropped, ASCII letters
 *  lower-cased): a path matches when the query's characters appear in it in
 *  order; ranked by tier (0 the file name starts with the query, 1 the name
 *  contains it, 2 the path contains it, 3 only in order), then the shorter
 *  path (UTF-16 code units), then code-unit order. An empty query keeps
 *  `paths` as given. */
export function rankGotoPaths(paths: readonly string[], query: string): string[] {
  const q = asciiLower(query.replace(/[ \t\n\r]/g, ``))
  if (!q) return [...paths]
  const ranked: Array<{ path: string; tier: number }> = []
  for (const path of paths) {
    const lower = asciiLower(path)
    const name = baseName(lower)
    let tier = -1
    if (name.startsWith(q)) tier = 0
    else if (name.includes(q)) tier = 1
    else if (lower.includes(q)) tier = 2
    else {
      let k = 0
      for (let i = 0; i < lower.length && k < q.length; i += 1) if (lower[i] === q[k]) k += 1
      if (k === q.length) tier = 3
    }
    if (tier >= 0) ranked.push({ path, tier })
  }
  ranked.sort((a, b) => a.tier - b.tier || a.path.length - b.path.length || (a.path < b.path ? -1 : a.path > b.path ? 1 : 0))
  return ranked.map((entry) => entry.path)
}

/** The default tab once refs are known: Code when a commit exists. */
export function codeHasCommits(refs: CodeRefs | null): boolean | null {
  return refs === null ? null : refs.refs.length > 0
}

// ── nodes ──────────────────────────────────────────────────────────────────

type Node = NestedNode
const vstack = (id: string, children: Node[], gap = `md`, style?: Record<string, unknown>): Node => ({
  id,
  component: `Stack`,
  props: { direction: `vertical`, gap, align: `stretch` },
  ...(style ? { style } : {}),
  children,
})
const hstack = (id: string, children: Node[], gap = `sm`): Node => ({
  id,
  component: `Stack`,
  props: { direction: `horizontal`, gap, align: `center` },
  children,
})
const relative = (value: string) => ({ "@call": `formatRelativeTime`, args: { value } })
const event = (name: string, context?: Record<string, unknown>) => ({ event: context ? { name, context } : { name } })
const skeleton = (id: string, rows = 6): Node => ({ id, component: `Skeleton`, props: { rows } })

const pending = (input: CodeViewInput, key: string) => input.pending.includes(key)

/** A full or abbreviated commit sha (7 to 64 hex digits). */
const SHA_LIKE = /^[0-9a-f]{7,64}$/i

/** The ref picker: the first page of branches, then tags (`refs` order),
 *  or the server's matches while a query is typed (`refMatches`); the
 *  current ref added first when not among them (its kind when known, a
 *  sha short with `hash`, else a branch). Typing fires `code-ref-search`. */
function refSelect(input: CodeViewInput, variant: string): Node {
  const known = input.refs?.refs ?? []
  const shown = input.refMatches ?? known
  const option = (ref: CodeRef) => ({ label: ref.name, value: ref.name, icon: ref.kind === `tag` ? `tag` : `git-branch` })
  const options = shown.map(option)
  const current = input.route.ref
  if (!shown.some((ref) => ref.name === current)) {
    const named = known.find((ref) => ref.name === current) ?? input.refMatches?.find((ref) => ref.name === current)
    options.unshift(named ? option(named) : SHA_LIKE.test(current) ? { label: shortSha(current), value: current, icon: `hash` } : { label: current, value: current, icon: `git-branch` })
  }
  return {
    id: `code-ref`,
    component: `Select`,
    props: { name: `ref`, options, value: current, triggerVariant: variant, triggerIcon: true, searchable: true },
    on: { change: event(CODE_VIEW_EVENTS.ref), search: event(CODE_VIEW_EVENTS.refSearch) },
  }
}

function cloneMenu(input: CodeViewInput, phone: boolean): Node {
  const button: Node = { id: `code-clone.button`, component: `Button`, props: { label: CODE_VIEW_COPY.clone, icon: `code`, size: `sm` } }
  if (phone) return { ...button, id: `code-clone`, on: { press: event(CODE_VIEW_EVENTS.clone) } }
  return {
    id: `code-clone`,
    component: `Menu`,
    props: { label: CODE_VIEW_COPY.clone, icon: `code`, items: [{ label: CODE_VIEW_COPY.copyClone.replace(`{url}`, input.repo.cloneUrl), value: `copy`, icon: `copy` }] },
    on: { select: event(CODE_VIEW_EVENTS.clone) },
    children: [button],
  }
}

/** Wide root and Go to file: ref picker, branch and tag counts; Go to file
 *  and Clone at the end. Phones: the picker, then search and Clone. */
function repoToolbar(input: CodeViewInput): Node {
  const copy = CODE_VIEW_COPY
  if (input.phone) {
    return {
      id: `code-toolbar`,
      component: `Toolbar`,
      children: [refSelect(input, `pill`)],
      slots: {
        trailing: hstack(
          `code-toolbar.end`,
          [{ id: `code-goto`, component: `Button`, props: { icon: `search`, variant: `outline`, size: `icon` }, on: { press: event(CODE_VIEW_EVENTS.goto) } }, cloneMenu(input, true)],
          `xs`
        ),
      },
    }
  }
  // #EXP-2236: the repo's counts (GraphQL `totalCount`), never the page's.
  const branches = input.refs?.branchCount ?? 0
  const tags = input.refs?.tagCount ?? 0
  const count = (id: string, n: number, one: string, many: string, icon: string, kind: string): Node => ({
    id,
    component: `Button`,
    props: { label: `${groupThousands(n)} ${n === 1 ? one : many}`, icon, variant: `ghost`, size: `sm` },
    on: { press: event(CODE_VIEW_EVENTS.branches, { kind }) },
  })
  return {
    id: `code-toolbar`,
    component: `Toolbar`,
    children: [
      refSelect(input, `button`),
      count(`code-branches`, branches, copy.branch, copy.branches, `git-branch`, `branch`),
      count(`code-tags`, tags, copy.tag, copy.tags, `tag`, `tag`),
    ],
    slots: {
      trailing: hstack(`code-toolbar.end`, [
        { id: `code-goto`, component: `Button`, props: { label: copy.goToFile, icon: `search`, variant: `outline`, size: `sm` }, on: { press: event(CODE_VIEW_EVENTS.goto) } },
        cloneMenu(input, false),
      ]),
    },
  }
}

/** The commit Row card: avatar, message, `author · age`; wide trails the
 *  short sha and History (`N commits` on the root when known); phones an
 *  icon History button. */
function commitRow(input: CodeViewInput, commit: CodeCommit | null, path: string, countLabel: boolean): Node | null {
  const id = `code-commit`
  if (!commit) return pending(input, `lastCommits`) ? skeleton(id, 1) : null
  const copy = CODE_VIEW_COPY
  const label = countLabel && input.commitCount !== null ? `${groupThousands(input.commitCount)} ${input.commitCount === 1 ? copy.commit : copy.commits}` : copy.history
  const history: Node = input.phone
    ? { id: `${id}.history`, component: `Button`, props: { icon: `history`, variant: `ghost`, size: `icon` }, on: { press: event(CODE_VIEW_EVENTS.history, { path }) } }
    : { id: `${id}.history`, component: `Button`, props: { label, icon: `history`, variant: `ghost`, size: `sm` }, on: { press: event(CODE_VIEW_EVENTS.history, { path }) } }
  const trailing = input.phone
    ? history
    : hstack(`${id}.trailing`, [{ id: `${id}.sha`, component: `Text`, props: { text: shortSha(commit.sha), variant: `code` } }, history])
  const author = commitAuthor(commit)
  return {
    id,
    component: `Row`,
    props: {
      title: commit.message,
      subtitle: { "@call": `fill`, args: { template: `{author} · {age}`, params: { author, age: relative(commit.authoredAt) } } },
      surface: `card`,
    },
    slots: {
      leading: {
        id: `${id}.avatar`,
        component: `Avatar`,
        props: { name: author, ...(commit.authorAvatarUrl ? { src: commit.authorAvatarUrl } : {}), seed: commit.authorEmail ?? author, size: `sm` },
      },
      trailing,
    },
  }
}

/** The folder's entries (folders first, code-point order, as `tree` gives
 *  them); a sub-folder adds `..` first (wide). */
function entryRows(input: CodeViewInput, folder: CodeTree) {
  const last = input.lastCommits && input.lastCommits.path === folder.path ? input.lastCommits.entries : null
  const rows = folder.entries.map((entry) => {
    const commit = last ? (last[entry.name] ?? null) : null
    return {
      id: entry.path,
      name: entry.name,
      kind: entry.kind === `dir` || entry.kind === `submodule` ? entry.kind : `file`,
      icon: entry.kind === `dir` ? `folder` : entry.kind === `submodule` ? `package` : entry.kind === `symlink` ? `link` : `file`,
      message: commit ? commit.message : ``,
      age: commit ? commit.authoredAt : null,
    }
  })
  return rows
}

/** Wide: the file Table (no header, plain names, whole rows pressable). */
function fileTable(input: CodeViewInput, folder: CodeTree): Node {
  const rows: Array<Record<string, unknown>> = entryRows(input, folder)
  if (folder.path) rows.unshift({ id: parentPath(folder.path), name: `..`, kind: `dir`, icon: `folder`, message: ``, age: null })
  return {
    id: `code-files`,
    component: `Table`,
    props: {
      columns: [
        { key: `name`, label: CODE_VIEW_COPY.columns.name, type: `slot`, slot: `name` },
        { key: `message`, label: CODE_VIEW_COPY.columns.message, truncate: true },
        { key: `age`, label: CODE_VIEW_COPY.columns.age, type: `relativeTime`, align: `end`, width: 140 },
      ],
      rows,
      header: false,
      density: `compact`,
    },
    slots: {
      name: hstack(`code-files.name`, [
        { id: `code-files.icon`, component: `Icon`, props: { name: { "@path": `icon` }, size: `sm`, tone: `neutral` } },
        { id: `code-files.label`, component: `Text`, props: { text: { "@path": `name` } } },
      ]),
    },
    on: { rowPress: event(CODE_VIEW_EVENTS.open, { path: { "@path": `id` }, kind: { "@path": `kind` } }) },
  }
}

/** Phones: Rows that drill down (folders chevron). */
function fileList(input: CodeViewInput, folder: CodeTree): Node {
  return {
    id: `code-files`,
    component: `List`,
    props: { divided: true },
    children: entryRows(input, folder).map((row) => ({
      id: `code-files.${row.id}`,
      component: `Row`,
      props: {
        title: row.name,
        icon: row.icon,
        ...(row.age ? { meta: relative(row.age) } : {}),
        chevron: row.kind === `dir` ? `right` : `none`,
        pressable: true,
      },
      on: { press: event(CODE_VIEW_EVENTS.open, { path: row.id, kind: row.kind }) },
    })),
  }
}

/** README of a folder: a Card titled with its name over the Markdown. */
function readmeCard(input: CodeViewInput): Node | null {
  if (pending(input, `readme`)) return skeleton(`code-readme`, 4)
  const readme = input.readme
  if (!readme || readme.kind !== `text`) return null
  return { id: `code-readme`, component: `Card`, props: { title: baseName(readme.path) }, children: [{ id: `code-readme.text`, component: `Markdown`, props: { text: readme.text } }] }
}

/** The left Tree's items from `files`: the root's entries, an open folder's
 *  children nested; a closed folder `hasChildren`. Folders first, then
 *  files, each in code-point order. */
export function codeTreeItems(paths: readonly string[], open: ReadonlySet<string>): Array<Record<string, unknown>> {
  type Dir = { dirs: Map<string, Dir>; files: string[] }
  const root: Dir = { dirs: new Map(), files: [] }
  for (const path of paths) {
    const parts = path.split(`/`)
    let dir = root
    for (let i = 0; i < parts.length - 1; i += 1) {
      let next = dir.dirs.get(parts[i])
      if (!next) {
        next = { dirs: new Map(), files: [] }
        dir.dirs.set(parts[i], next)
      }
      dir = next
    }
    dir.files.push(parts[parts.length - 1])
  }
  const cmp = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0)
  const build = (dir: Dir, prefix: string): Array<Record<string, unknown>> => {
    const out: Array<Record<string, unknown>> = []
    for (const name of [...dir.dirs.keys()].sort(cmp)) {
      const id = prefix ? `${prefix}/${name}` : name
      const node: Record<string, unknown> = { id, title: name, icon: `folder` }
      if (open.has(id)) node.children = build(dir.dirs.get(name) as Dir, id)
      else node.hasChildren = true
      out.push(node)
    }
    for (const name of [...dir.files].sort(cmp)) {
      const id = prefix ? `${prefix}/${name}` : name
      out.push({ id, title: name, icon: `file` })
    }
    return out
  }
  return build(root, ``)
}

/** The open folders: every ancestor of `path` (the folder itself on a
 *  `tree` route) plus `expanded`, sorted. */
export function codeTreeOpen(route: CodeRoute, expanded: readonly string[]): string[] {
  const open = new Set(expanded)
  const parts = route.path ? route.path.split(`/`) : []
  const upTo = route.kind === `tree` ? parts.length : parts.length - 1
  for (let i = 1; i <= upTo; i += 1) open.add(parts.slice(0, i).join(`/`))
  return [...open].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
}

/** Wide folder and file: the left pane (ref, Go to file, Tree). */
function leftPane(input: CodeViewInput): Node {
  const id = `code-pane`
  const open = codeTreeOpen(input.route, input.expanded)
  const tree: Node =
    pending(input, `files`) || !input.files
      ? skeleton(`${id}.tree`, 8)
      : {
          id: `${id}.tree`,
          component: `Tree`,
          props: { label: CODE_VIEW_COPY.files, items: codeTreeItems(input.files.paths, new Set(open)), expanded: open, value: input.route.path },
          on: {
            select: event(CODE_VIEW_EVENTS.treeSelect),
            toggle: event(CODE_VIEW_EVENTS.treeToggle),
            load: event(CODE_VIEW_EVENTS.treeToggle),
          },
        }
  return vstack(
    id,
    [
      hstack(`${id}.head`, [
        { id: `${id}.ref`, component: `Box`, style: { flexGrow: 1, minWidth: 0 }, children: [refSelect(input, `field`)] },
        { id: `${id}.search`, component: `Button`, props: { icon: `search`, variant: `outline`, size: `icon` }, on: { press: event(CODE_VIEW_EVENTS.goto) } },
      ]),
      {
        id: `${id}.goto`,
        component: `Input`,
        props: { label: CODE_VIEW_COPY.goToFile, name: `goto`, placeholder: CODE_VIEW_COPY.goToFile, variant: `box`, size: `sm` },
        on: { focus: event(CODE_VIEW_EVENTS.goto) },
      },
      tree,
    ],
    `sm`,
    { width: 260, flexShrink: 0 }
  )
}

const split = (left: Node, right: Node[]): Node => ({
  id: `code-split`,
  component: `Stack`,
  props: { direction: `horizontal`, gap: `lg`, align: `start` },
  children: [left, vstack(`code-main`, right, `md`, { flexGrow: 1, minWidth: 0 })],
})

/** Wide: Breadcrumb (repo name, then each segment) + copy path. */
function crumbs(input: CodeViewInput): Node {
  const parts = input.route.path ? input.route.path.split(`/`) : []
  const items = [{ label: baseName(input.repo.fullName), value: `` }, ...parts.map((label, i) => ({ label, value: parts.slice(0, i + 1).join(`/`) }))]
  return hstack(
    `code-crumbs`,
    [
      { id: `code-crumbs.path`, component: `Breadcrumb`, props: { items }, on: { select: event(CODE_VIEW_EVENTS.open, { kind: `dir` }) } },
      { id: `code-crumbs.copy`, component: `Button`, props: { icon: `copy`, variant: `ghost`, size: `icon-xs` }, on: { press: event(CODE_VIEW_EVENTS.copyPath, { path: input.route.path }) } },
    ],
    `xs`
  )
}

/** Phones: the muted location line (`engine / src / pack`, a file:
 *  `src/pack · 42 lines · 1.6 KB`). */
function phoneCaption(text: string): Node {
  return { id: `code-caption`, component: `Text`, props: { text, variant: `muted` } }
}

const notFound = (): Node => ({ id: `code-missing`, component: `EmptyState`, props: { icon: `file`, title: CODE_VIEW_COPY.notFound, size: `list` } })

/** A folder's last commit: the folder's own, else (root) none yet. */
function folderCommit(input: CodeViewInput, path: string): CodeCommit | null {
  return input.lastCommits && input.lastCommits.path === path ? input.lastCommits.folder : null
}

/** A file's last commit: its entry in the parent folder's last commits. */
function fileCommit(input: CodeViewInput): CodeCommit | null {
  const parent = parentPath(input.route.path)
  if (!input.lastCommits || input.lastCommits.path !== parent) return null
  return input.lastCommits.entries[baseName(input.route.path)] ?? null
}

/** The modes of a file: Code | Blame, Markdown Preview | Code | Blame. */
function fileModes(input: CodeViewInput): { items: Array<{ label: string; value: string }>; value: string } {
  const copy = CODE_VIEW_COPY
  const markdown = isMarkdownPath(input.route.path)
  const items = [...(markdown ? [{ label: copy.preview, value: `preview` }] : []), { label: copy.code, value: `code` }, { label: copy.blame, value: `blame` }]
  const value = input.route.kind === `blame` ? `blame` : markdown && !input.route.plain ? `preview` : `code`
  return { items, value }
}

const modeSegments = (input: CodeViewInput): Node => {
  const modes = fileModes(input)
  return { id: `code-mode`, component: `Segmented`, props: { items: modes.items, value: modes.value, size: `sm` }, on: { change: event(CODE_VIEW_EVENTS.mode) } }
}

/** The file's content node by blob kind and mode. */
function fileContent(input: CodeViewInput, blob: CodeBlob): Node {
  const copy = CODE_VIEW_COPY
  const id = `code-content`
  const box = (state: { icon: string; title: string; description: string; action: string; act: string }): Node => ({
    id,
    component: `Card`,
    children: [
      {
        id: `${id}.state`,
        component: `EmptyState`,
        props: { icon: state.icon, title: state.title, description: state.description, actionLabel: state.action, size: `page` },
        on: { press: event(CODE_VIEW_EVENTS.file, { action: state.act }) },
      },
    ],
  })
  switch (blob.kind) {
    case `image`:
      return {
        id,
        component: `Card`,
        children: [{ id: `${id}.image`, component: `Image`, props: { src: blob.rawUrl, alt: baseName(blob.path), fit: `contain` }, style: { maxHeight: 640 } }],
      }
    case `binary`:
      return box({ icon: `file`, title: copy.binary, description: formatBytes(blob.size), action: copy.download, act: `download` })
    case `lfs`:
      return box({ icon: `file`, title: copy.lfs, description: formatBytes(blob.lfsSize), action: copy.download, act: `download` })
    case `too_large`:
      return box({ icon: `file`, title: copy.tooLarge, description: formatBytes(blob.size), action: copy.viewRaw, act: `raw` })
    case `text`: {
      const mode = fileModes(input).value
      if (mode === `preview`) {
        const markdown: Node = { id: `${id}.markdown`, component: `Markdown`, props: { text: blob.text } }
        return input.phone ? { ...markdown, id } : { id, component: `Card`, children: [markdown] }
      }
      const base = { code: blob.text, title: blob.path, header: false, lineNumbers: true, anchors: true, copyable: false }
      if (mode === `blame`) {
        if (pending(input, `blame`)) return skeleton(id, 12)
        const blame = input.blame
        if (!blame) return { id, component: `CodeBlock`, props: { ...base, ...(input.route.selection ? { selection: input.route.selection } : {}) }, on: { select: event(CODE_VIEW_EVENTS.select) } }
        const entries = blame.ranges.map((range) => ({
          start: range.startLine,
          author: commitAuthor(range.commit),
          age: shortAge(range.commit.authoredAt, input.now),
          message: range.commit.message,
          commit: shortSha(range.commit.sha),
          seed: range.commit.authorEmail ?? commitAuthor(range.commit),
        }))
        return {
          id,
          component: `CodeBlock`,
          props: { ...base, gutter: `blame`, blame: entries, ...(input.route.selection ? { selection: input.route.selection } : {}) },
          on: { select: event(CODE_VIEW_EVENTS.select) },
        }
      }
      return {
        id,
        component: `CodeBlock`,
        props: { ...base, ...(input.route.selection ? { selection: input.route.selection } : {}) },
        on: { select: event(CODE_VIEW_EVENTS.select) },
      }
    }
  }
}

/** Wide file bar: modes, info; Raw, Copy (text), Download. */
function fileBar(input: CodeViewInput, blob: CodeBlob): Node {
  const copy = CODE_VIEW_COPY
  const action = (id: string, act: string, props: Record<string, unknown>): Node => ({ id, component: `Button`, props, on: { press: event(CODE_VIEW_EVENTS.file, { action: act }) } })
  const end: Node[] = [action(`code-bar.raw`, `raw`, { label: copy.raw, variant: `outline`, size: `sm` })]
  if (blob.kind === `text`) end.push(action(`code-bar.copy`, `copy`, { icon: `copy`, variant: `ghost`, size: `icon` }))
  end.push(action(`code-bar.download`, `download`, { icon: `download`, variant: `ghost`, size: `icon` }))
  return {
    id: `code-bar`,
    component: `Toolbar`,
    children: [...modeSegmentsFor(input, blob), { id: `code-bar.info`, component: `Text`, props: { text: blobInfo(blob), variant: `muted` } }],
    slots: { trailing: hstack(`code-bar.end`, end, `xs`) },
  }
}

/** Only text files switch modes (the others: no Segmented). */
function modeSegmentsFor(input: CodeViewInput, blob: CodeBlob): Node[] {
  return blob.kind === `text` ? [modeSegments(input)] : []
}

/** Phones: the ⋯ menu (Raw, Copy, Download, Copy link to lines, History). */
function phoneMenu(input: CodeViewInput, blob: CodeBlob): Node {
  const copy = CODE_VIEW_COPY
  const items: Array<Record<string, unknown>> = [{ label: copy.raw, value: `raw`, icon: `file-text` }]
  if (blob.kind === `text`) items.push({ label: copy.copy, value: `copy`, icon: `copy` })
  items.push({ label: copy.download, value: `download`, icon: `download` })
  items.push({ label: input.route.selection ? copy.copyLinkTo.replace(`{lines}`, input.route.selection) : copy.copyLink, value: `link`, icon: `link` })
  items.push({ label: copy.history, value: `history`, icon: `history` })
  return {
    id: `code-menu`,
    component: `Menu`,
    props: { label: copy.more, icon: `ellipsis`, items },
    on: { select: event(CODE_VIEW_EVENTS.file) },
    children: [{ id: `code-menu.button`, component: `Button`, props: { icon: `ellipsis`, variant: `ghost`, size: `icon` } }],
  }
}

// ── screens ────────────────────────────────────────────────────────────────

function emptyRepo(input: CodeViewInput): CodeViewScreen {
  const copy = CODE_VIEW_COPY
  return {
    title: input.repo.fullName,
    tabs: true,
    tree: {
      id: `code-empty`,
      component: `EmptyState`,
      props: { icon: `code`, title: copy.empty, description: copy.emptyHint.replace(`{url}`, input.repo.cloneUrl), actionLabel: copy.copyCloneUrl, size: `page` },
      on: { press: event(CODE_VIEW_EVENTS.clone, { value: `copy` }) },
    },
  }
}

function folderScreen(input: CodeViewInput): CodeViewScreen {
  const path = input.route.path
  const root = path === ``
  const folder = input.folder
  const body: Node[] = []
  if (pending(input, `folder`)) body.push(skeleton(`code-files`, 8))
  else if (!folder) body.push(notFound())
  if (input.phone) {
    if (root) body.unshift(repoToolbar(input))
    else body.unshift(phoneCaption([baseName(input.repo.fullName), ...path.split(`/`)].join(` / `)))
    if (folder) {
      const commit = commitRow(input, folderCommit(input, path), path, root)
      if (commit) body.push(commit)
      body.push(fileList(input, folder))
      const readme = readmeCard(input)
      if (readme) body.push(readme)
    }
    return { title: root ? input.repo.fullName : baseName(path), tabs: root, tree: vstack(`code`, body, `md`) }
  }
  if (folder) {
    const commit = commitRow(input, folderCommit(input, path), path, root)
    body.push(vstack(`code-listing`, commit ? [commit, fileTable(input, folder)] : [fileTable(input, folder)], `none`))
    const readme = readmeCard(input)
    if (readme) body.push(readme)
  }
  if (root) return { title: input.repo.fullName, tabs: true, tree: vstack(`code`, [repoToolbar(input), ...body], `md`) }
  return { title: input.repo.fullName, tabs: true, tree: vstack(`code`, [split(leftPane(input), [crumbs(input), ...body])], `md`) }
}

function fileScreen(input: CodeViewInput): CodeViewScreen {
  const path = input.route.path
  const blob = input.blob
  const commit = blob || pending(input, `blob`) ? commitRow(input, pending(input, `lastCommits`) ? null : fileCommit(input), path, false) : null
  if (input.phone) {
    const body: Node[] = []
    if (pending(input, `blob`)) body.push(phoneCaption(parentPath(path) || baseName(input.repo.fullName)), skeleton(`code-content`, 12))
    else if (!blob) body.push(notFound())
    else {
      const where = parentPath(path) || baseName(input.repo.fullName)
      body.push(phoneCaption(`${where} · ${blobInfo(blob)}`))
      body.push({ id: `code-bar`, component: `Toolbar`, children: modeSegmentsFor(input, blob), slots: { trailing: phoneMenu(input, blob) } })
      body.push(fileContent(input, blob))
    }
    return { title: baseName(path), tabs: false, tree: vstack(`code`, body, `md`) }
  }
  const right: Node[] = [crumbs(input), ...(commit ? [commit] : [])]
  if (pending(input, `blob`)) right.push(skeleton(`code-content`, 12))
  else if (!blob) right.push(notFound())
  else right.push(vstack(`code-file`, [fileBar(input, blob), fileContent(input, blob)], `sm`))
  return { title: input.repo.fullName, tabs: true, tree: vstack(`code`, [split(leftPane(input), right)], `md`) }
}

function findScreen(input: CodeViewInput): CodeViewScreen {
  const copy = CODE_VIEW_COPY
  const files = input.files
  const list: Node =
    pending(input, `files`) || !files
      ? skeleton(`code-find.list`, 8)
      : {
          id: `code-find.list`,
          component: `SearchList`,
          props: (() => {
            // The host ranks (`on.search`): the best match first and picked.
            const ranked = rankGotoPaths(files.paths, input.query)
            const picked = input.query.trim() && ranked.length > 0 ? { value: ranked[0] } : {}
            return {
              items: ranked.map((path) => ({ label: path, value: path, icon: `file` })),
              ...picked,
              placeholder: copy.goToFile,
              maxRows: 12,
              showCount: true,
            }
          })(),
          on: { select: event(CODE_VIEW_EVENTS.open, { kind: `file` }), search: event(CODE_VIEW_EVENTS.gotoSearch) },
        }
  if (input.phone) return { title: copy.goToFile, tabs: false, tree: vstack(`code`, [{ ...list, id: `code-find` }], `md`) }
  const count = files ? `${groupThousands(files.paths.length)} ${files.paths.length === 1 ? copy.file : copy.filesCount}` : ``
  return {
    title: input.repo.fullName,
    tabs: true,
    tree: vstack(
      `code`,
      [
        repoToolbar(input),
        { id: `code-find`, component: `Card`, props: { title: copy.goToFile, description: count ? `${input.route.ref} · ${count}` : input.route.ref }, children: [list] },
      ],
      `md`
    ),
  }
}

/** THE Code tab screen for a route (fixtures/code-view.json `cases`). */
export function codeViewScreen(input: CodeViewInput): CodeViewScreen {
  if (pending(input, `refs`)) return { title: input.repo.fullName, tabs: true, tree: skeleton(`code`, 8) }
  if (input.refs && input.refs.refs.length === 0) return emptyRepo(input)
  switch (input.route.kind) {
    case `find`:
      return findScreen(input)
    case `blob`:
    case `blame`:
      return fileScreen(input)
    default:
      return folderScreen(input)
  }
}

// ── Commits tab ──────────────────────────────────────────────────────────

export interface CodeCommitsInput {
  repo: CodeViewRepo
  ref: string
  /** History of a path ('' = the whole ref). */
  path: string
  phone: boolean
  utcOffsetMinutes: number
  refs: CodeRefs | null
  /** The ref picker's server matches (null = no query). */
  refMatches: CodeRef[] | null
  log: CodeLog | null
  /** More pages are loading. */
  loadingMore: boolean
  pending: string[]
}

/** The Commits tab (History): the ref picker (and the path), then the
 *  commits as day Sections; a row = avatar, message, `author · age`, the
 *  short sha; `Load more` while `next`. */
export function codeCommitsTree(input: CodeCommitsInput): NestedNode {
  const copy = CODE_VIEW_COPY
  const asView: CodeViewInput = {
    repo: input.repo,
    route: { kind: `tree`, ref: input.ref, path: input.path, selection: null, plain: false },
    phone: input.phone,
    now: ``,
    refs: input.refs,
    refMatches: input.refMatches,
    folder: null,
    lastCommits: null,
    readme: null,
    blob: null,
    blame: null,
    files: null,
    expanded: [],
    query: ``,
    commitCount: null,
    pending: [],
  }
  const head: Node[] = [refSelect(asView, input.phone ? `pill` : `button`)]
  if (input.path) head.push({ id: `commits-path`, component: `Text`, props: { text: copy.historyFor.replace(`{path}`, input.path), variant: `muted` } })
  const toolbar: Node = { id: `commits-toolbar`, component: `Toolbar`, children: head }
  if (input.pending.includes(`refs`) || input.pending.includes(`log`) || !input.log) return vstack(`commits`, [toolbar, skeleton(`commits-list`, 8)], `md`)
  if (input.log.commits.length === 0) {
    return vstack(`commits`, [toolbar, { id: `commits-list`, component: `EmptyState`, props: { icon: `history`, title: copy.noCommits, size: `list` } }], `md`)
  }
  const sections: Node[] = commitDays(input.log.commits, input.utcOffsetMinutes).map((day) => ({
    id: `commits-day.${day.id}`,
    component: `Section`,
    props: { title: day.title },
    children: day.commits.map((commit) => {
      const author = commitAuthor(commit)
      const id = `commits-row.${commit.sha}`
      return {
        id,
        component: `Row`,
        props: {
          title: commit.message,
          subtitle: { "@call": `fill`, args: { template: `{author} · {age}`, params: { author, age: relative(commit.authoredAt) } } },
          ...(input.phone ? {} : { meta: shortSha(commit.sha) }),
          pressable: true,
        },
        slots: {
          leading: {
            id: `${id}.avatar`,
            component: `Avatar`,
            props: { name: author, ...(commit.authorAvatarUrl ? { src: commit.authorAvatarUrl } : {}), seed: commit.authorEmail ?? author, size: `sm` },
          },
        },
        on: { press: event(CODE_VIEW_EVENTS.commit, { sha: commit.sha }) },
      }
    }),
  }))
  const children: Node[] = [toolbar, vstack(`commits-list`, sections, `lg`)]
  if (input.log.next) {
    children.push({
      id: `commits-more`,
      component: `Button`,
      props: { label: copy.loadMore, variant: `outline`, loading: input.loadingMore },
      on: { press: event(`code-more`) },
    })
  }
  return vstack(`commits`, children, `md`)
}
