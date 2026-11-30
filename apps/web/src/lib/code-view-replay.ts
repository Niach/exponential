// #EXP-2227: what packages/domain-contract/fixtures/code-view.json pins,
// computed by the web reference from each case's inputs (the world, the
// route). Its test replays the fixture; `scripts/bless-code-view.ts`
// rewrites the outputs after a deliberate change. The natives build the
// same inputs the same way (the fixture's `$comment` spells it out).
import fixture from "@exp/domain-contract/fixtures/code-view.json"
import type { CodeBlame, CodeBlob, CodeFiles, CodeLastCommits, CodeLog, CodeRef, CodeRefs, CodeTree } from "@/lib/ecode/code-types"
import {
  blobInfo,
  codeCommitsTree,
  codeHref,
  codeLoc,
  codeSplatCandidates,
  codeTreeItems,
  codeTreeOpen,
  codeViewScreen,
  formatBytes,
  rankGotoPaths,
  parentPath,
  parseCodeSplat,
  shortAge,
  type CodeRoute,
  type CodeViewInput,
  type CodeViewRepo,
} from "@/lib/code-view"

type Json = Record<string, unknown>

interface World {
  now: string
  repo: CodeViewRepo
  refs: CodeRefs
  commitCount: number | null
  folders: Record<string, CodeTree>
  lastCommits: Record<string, CodeLastCommits>
  blobs: Record<string, CodeBlob>
  blame: Record<string, CodeBlame>
  files: CodeFiles
  log: CodeLog
}

/** `scenario` (the default), `empty` (no refs, no data, an empty log) or
 *  `github` (a GitHub clone URL, the commit count unknown). */
export function codeWorld(name: unknown): World {
  const base = fixture.world as unknown as World
  if (name === `empty`) {
    return { ...base, refs: { defaultBranch: null, refs: [], branchCount: 0, tagCount: 0 }, commitCount: null, folders: {}, lastCommits: {}, blobs: {}, blame: {}, files: { commit: ``, paths: [], truncated: false }, log: { commits: [], next: null, count: null } }
  }
  if (name === `github`) return { ...base, repo: { fullName: `acme/engine`, cloneUrl: `https://github.com/acme/engine.git` }, commitCount: null }
  return base
}

/** A case's input: the world's data at the route; every `pending` name null. */
export function codeCaseInput(c: Json): CodeViewInput {
  const world = codeWorld(c.world)
  const route = c.route as CodeRoute
  const pending = (c.pending as string[] | undefined) ?? []
  const file = route.kind === `blob` || route.kind === `blame`
  const folder = route.kind === `tree` ? (world.folders[route.path] ?? null) : null
  const readmeEntry = folder?.entries.find((entry) => entry.kind === `file` && entry.name.toLowerCase() === `readme.md`)
  const input: CodeViewInput = {
    repo: world.repo,
    route,
    phone: c.phone === true,
    now: world.now,
    refs: world.refs,
    refMatches: (c.refMatches as CodeRef[] | undefined) ?? null,
    folder,
    lastCommits: route.kind === `tree` ? (world.lastCommits[route.path] ?? null) : file ? (world.lastCommits[parentPath(route.path)] ?? null) : null,
    readme: readmeEntry ? (world.blobs[readmeEntry.path] ?? null) : null,
    blob: file ? (world.blobs[route.path] ?? null) : null,
    blame: route.kind === `blame` ? (world.blame[route.path] ?? null) : null,
    files: world.files,
    expanded: (c.expanded as string[] | undefined) ?? [],
    query: (c.query as string | undefined) ?? ``,
    commitCount: world.commitCount,
    pending,
  }
  for (const key of pending) (input as unknown as Json)[key] = null
  return input
}

export function replayCodeCase(c: Json): unknown {
  return codeViewScreen(codeCaseInput(c))
}

export function replayCommitsCase(c: Json): unknown {
  const world = codeWorld(c.world)
  const pending = (c.pending as string[] | undefined) ?? []
  const log = pending.includes(`log`) ? null : c.lastPage ? { ...world.log, next: null } : world.log
  return codeCommitsTree({
    repo: world.repo,
    ref: c.ref as string,
    path: c.path as string,
    phone: c.phone === true,
    utcOffsetMinutes: (c.utcOffsetMinutes as number | undefined) ?? 60,
    refs: world.refs,
    refMatches: (c.refMatches as CodeRef[] | undefined) ?? null,
    log,
    loadingMore: false,
    pending,
  })
}

/** The pure rules' expected values, keyed like the fixture. */
export function replayRules() {
  const world = codeWorld(`scenario`)
  return {
    splitCases: fixture.splitCases.map((c) => ({ splat: c.splat, refs: c.refs, expected: parseCodeSplat(c.splat, c.refs) })),
    candidateCases: (fixture as unknown as { candidateCases: Array<{ splat: string }> }).candidateCases.map((c) => ({ splat: c.splat, expected: codeSplatCandidates(c.splat) })),
    hrefCases: fixture.hrefCases.map((c) => ({ ...c, expected: codeHref(c.kind as CodeRoute[`kind`], c.ref, c.path, c.selection) })),
    bytesCases: fixture.bytesCases.map((c) => {
      const bytes = typeof c === `number` ? c : (c as { bytes: number }).bytes
      return { bytes, expected: formatBytes(bytes) }
    }),
    ageCases: fixture.ageCases.map((c) => ({ at: c.at, now: c.now, expected: shortAge(c.at, c.now) })),
    locCases: fixture.locCases.map((c) => {
      const text = typeof c === `string` ? c : (c as { text: string }).text
      return { text, expected: codeLoc(text) }
    }),
    rankCases: (fixture as unknown as { rankCases: Array<{ query: string; paths?: string[] }> }).rankCases.map((c) => ({ query: c.query, ...(c.paths ? { paths: c.paths } : {}), expected: rankGotoPaths(c.paths ?? world.files.paths, c.query) })),
    infoCases: Object.values(world.blobs).map((blob) => ({ path: blob.path, expected: blobInfo(blob) })),
    treeItemCases: fixture.treeItemCases.map((c) => {
      const open = codeTreeOpen(c.route as CodeRoute, c.expanded)
      return { route: c.route, expanded: c.expanded, open, items: codeTreeItems(world.files.paths, new Set(open)) }
    }),
  }
}
