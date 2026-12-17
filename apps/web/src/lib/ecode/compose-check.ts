// #EXP-2866: the server checks the chain a device composes for a merge
// train before anything tests or lands it. The compose job answers with a
// head; the server reads the objects (hash-checked, `object-reader.ts`) and
// decides whether that head is the queue it dispatched on the base it read:
// - every dispatched PR is either kept (composed) or dropped (a conflict),
//   exactly once;
// - from the head, first parents lead back to `base_sha` through one commit
//   per kept PR, in queue order; a PR with nothing to commit has none;
// - each commit's parents are exact (squash `[previous]`, merge `[previous,
//   head]`) and its message is `{title} (#{number})` as dispatched;
// - each commit's content, per path by (mode, oid) against the previous tip,
//   the PR head and their merge-base: a path only the PR changes equals the
//   head's, any other path the commit changes equals the previous tip's, a
//   path both changed is accepted and reported (`both`); a path a
//   generated-file rule or a lockfile of the BASE's
//   `.exponential/merge-train.json` claims may differ and is reported
//   (`generated`);
// - a renumber rule regenerates exactly the files the PR added under its
//   `verify` globs (contents, names aside), and a claimed JSON journal
//   (`entries`) keeps the previous tip's entries as its prefix and appends
//   one entry per added file, named by it, each once; a journal that no
//   longer parses is a failure. Its other outputs (snapshots) rest on the
//   device and are reported.
// A merge-base it cannot name (past the cap, a criss-cross) is a failure.
import type { ResolveRule, TrainPipelineUnit, TrainUnitOutcome } from "@exp/domain-contract/merge-train"
import { globMatch } from "@exp/domain-contract/merge-train"
import { COMMIT_PATHS_MAX, diffTrees } from "@/lib/ecode/code/commit-walk"
import { entryAt, readCommit, type ObjectReader } from "@/lib/ecode/code/object-reader"
import type { Commit, TreeItem } from "@/lib/ecode/code/objects"
import { entryId, isAncestor, mergeBase, noMergeBase, WRONG_MAX, type WrongPath } from "@/lib/ecode/landing-check"

/** What the check reads of the base's `.exponential/merge-train.json`. */
export interface ComposePolicy {
  generated?: Array<ResolveRule & { verify?: string[] }>
  lockfiles?: { paths?: string[] }
}

export interface ComposeCheckInput {
  /** The base tip the job composed onto (as dispatched). */
  baseSha: string
  /** The head the job reported. */
  head: string
  /** The units as dispatched, in queue order. */
  units: readonly TrainPipelineUnit[]
  /** The units as the job reported them. */
  outcome: readonly TrainUnitOutcome[]
  /** The base's policy; null = none (nothing is generated). */
  policy: ComposePolicy | null
}

export type ComposeCheck =
  | { ok: true; commits: number; both: string[]; generated: string[] }
  | { ok: false; reason: string; paths?: string[]; wrong?: WrongPath[] }

const fail = (reason: string, paths?: string[], wrong?: WrongPath[]): ComposeCheck => ({
  ok: false,
  reason,
  ...(paths ? { paths: paths.slice(0, WRONG_MAX) } : {}),
  ...(wrong ? { wrong: wrong.slice(0, WRONG_MAX) } : {}),
})

const same = (x: TreeItem | null, y: TreeItem | null) => (x === null ? y === null : y !== null && x.mode === y.mode && x.sha === y.sha)

const trimMessage = (message: string) => message.replace(/\n+$/, ``)

/** A numbered file (`0042_name.sql`, `7-x.json`), as the engine renumbers them. */
export function fileNumber(path: string): number | null {
  const name = path.slice(path.lastIndexOf(`/`) + 1)
  const match = /^(\d+)[_-]/.exec(name)
  return match ? Number(match[1]) : null
}

async function blobText(reader: ObjectReader, entry: TreeItem | null): Promise<string | null> {
  if (!entry) return null
  const object = await reader.read(entry.sha)
  return object && object.type === `blob` ? new TextDecoder().decode(object.data) : null
}

async function changed(reader: ObjectReader, a: string, b: string): Promise<string[] | null> {
  const paths = await diffTrees(reader, a, b)
  return paths.length > COMMIT_PATHS_MAX ? null : paths
}

/** The previous tip, the PR head and their merge-base, with the paths each side changed. */
interface Sides {
  prev: Commit
  head: Commit
  base: Commit
  theirs: Set<string>
  ours: Set<string>
}

async function sides(reader: ObjectReader, prevSha: string, headSha: string): Promise<Sides | string> {
  const [prev, head] = await Promise.all([readCommit(reader, prevSha), readCommit(reader, headSha)])
  if (!prev || !head) return `${prev ? headSha : prevSha} is not in the repository`
  const mb = await mergeBase(reader, prevSha, headSha)
  if (mb === `cap` || mb === `missing` || mb === `none` || mb === `many`) return noMergeBase(mb)
  const base = await readCommit(reader, mb)
  if (!base) return `the merge-base ${mb} is not in the repository`
  const [theirs, ours] = await Promise.all([changed(reader, base.tree, head.tree), changed(reader, base.tree, prev.tree)])
  if (!theirs || !ours) return `more than ${COMMIT_PATHS_MAX} paths changed`
  return { prev, head, base, theirs: new Set(theirs), ours: new Set(ours) }
}

/** The check (see the header). */
export async function checkCompose(reader: ObjectReader, input: ComposeCheckInput): Promise<ComposeCheck> {
  // Kept + dropped = the queue, each PR once.
  const queue = input.units.flatMap((unit) => unit.prs.map((pr) => pr.number))
  const reported = input.outcome.flatMap((unit) => unit.prs)
  const sorted = (list: number[]) => [...list].sort((a, b) => a - b).join(`,`)
  if (new Set(queue).size !== queue.length || sorted(queue) !== sorted(reported)) {
    return fail(`the reported units (${sorted(reported) || `none`}) are not the dispatched queue (${sorted(queue)})`)
  }
  const outcomeOf = (unit: TrainPipelineUnit) => input.outcome.find((o) => o.prs.length === unit.prs.length && o.prs.every((n, i) => n === unit.prs[i]!.number))
  const kept: Array<{ number: number; headSha: string; message: string; method: `squash` | `merge` }> = []
  for (const unit of input.units) {
    const outcome = outcomeOf(unit)
    if (!outcome) return fail(`the unit of #${unit.prs.map((pr) => pr.number).join(`, #`)} was reported split or merged`)
    if (outcome.outcome !== `composed`) continue
    const method = unit.method ?? `squash`
    if ((outcome.method ?? `squash`) !== method) return fail(`the unit of #${unit.prs[0]!.number} was composed as a ${outcome.method ?? `squash`}, not a ${method}`)
    for (const pr of unit.prs) kept.push({ number: pr.number, headSha: pr.head_sha, message: `${pr.title} (#${pr.number})`, method })
  }

  // First parents from the head back to the base: at most one per kept PR.
  const chain: Array<{ sha: string; commit: Commit }> = []
  let at = input.head
  while (at !== input.baseSha) {
    if (chain.length >= kept.length) return fail(`the head does not reach ${input.baseSha} through one commit per kept pull request`)
    const commit = await readCommit(reader, at)
    if (!commit) return fail(`the commit ${at} is not in the repository`)
    if (commit.parents.length === 0) return fail(`the head does not descend from ${input.baseSha}`)
    chain.unshift({ sha: at, commit })
    at = commit.parents[0]!
  }

  const policy = input.policy ?? {}
  const rules = policy.generated ?? []
  const claims = [...rules.flatMap((rule) => rule.paths), ...(policy.lockfiles?.paths ?? [])]
  const claimed = (path: string) => claims.some((glob) => globMatch(glob, path))
  const both = new Set<string>()
  const generated = new Set<string>()
  let prev = input.baseSha
  let next = 0
  for (const pr of kept) {
    const step = chain[next]
    const s = await sides(reader, prev, pr.headSha)
    if (typeof s === `string`) return fail(`#${pr.number}: ${s}`)
    if (!step || trimMessage(step.commit.message) !== trimMessage(pr.message)) {
      // Nothing to commit: the head was already in the tip.
      const absent = pr.method === `merge` ? !(await isAncestor(reader, pr.headSha, prev)) : !(await alreadyIn(reader, s))
      if (absent) return fail(`#${pr.number} has no commit on the train, but the tip does not hold it`)
      continue
    }
    next += 1
    const parents = pr.method === `merge` ? [prev, pr.headSha] : [prev]
    const got = step.commit.parents
    if (got.length !== parents.length || got.some((p, i) => p !== parents[i])) {
      return fail(`#${pr.number}: its commit's parents are ${got.join(`, `)}, not ${parents.join(`, `)}`)
    }
    const result = await changed(reader, s.prev.tree, step.commit.tree)
    if (!result) return fail(`#${pr.number}: more than ${COMMIT_PATHS_MAX} paths changed`)
    const wrong: WrongPath[] = []
    for (const path of new Set([...s.theirs, ...result])) {
      const entry = await entryAt(reader, step.commit.tree, path)
      const two = s.theirs.has(path) && s.ours.has(path)
      const expected = two ? null : s.theirs.has(path) ? await entryAt(reader, s.head.tree, path) : await entryAt(reader, s.prev.tree, path)
      if (claimed(path)) {
        if (two || !same(entry, expected)) generated.add(path)
      } else if (two) both.add(path)
      else if (!same(entry, expected)) wrong.push({ pr: pr.number, step: next, path, expected: entryId(expected), found: entryId(entry) })
    }
    if (wrong.length > 0) {
      return fail(`#${pr.number}: ${wrong.length} path(s) are neither the pull request's nor the train's`, wrong.map((w) => w.path), wrong)
    }
    const renumbered = await checkRenumber(reader, rules, s, step.commit, result)
    if (renumbered) return fail(`#${pr.number}: ${renumbered.reason}`, renumbered.paths)
    prev = step.sha
  }
  if (next !== chain.length) return fail(`the train holds ${chain.length - next} commit(s) no kept pull request accounts for`)
  return { ok: true, commits: chain.length, both: [...both], generated: [...generated] }
}

/** A squash with nothing to commit: every path only the PR changed is already the head's in the tip. */
async function alreadyIn(reader: ObjectReader, s: Sides): Promise<boolean> {
  for (const path of s.theirs) {
    if (s.ours.has(path)) continue
    if (!same(await entryAt(reader, s.prev.tree, path), await entryAt(reader, s.head.tree, path))) return false
  }
  return true
}

/** A renumber rule's outputs (see the header); null = they hold. */
async function checkRenumber(
  reader: ObjectReader,
  rules: ReadonlyArray<ResolveRule & { verify?: string[] }>,
  s: Sides,
  commit: Commit,
  result: readonly string[]
): Promise<{ reason: string; paths?: string[] } | null> {
  for (const rule of rules) {
    if (rule.strategy !== `renumber`) continue
    const verify = rule.verify ?? []
    const inRule = (path: string) => rule.paths.some((glob) => globMatch(glob, path))
    const checked = (path: string) => verify.some((glob) => globMatch(glob, path))
    // What the PR added (its numbered files) and what the commit added.
    const dropped: string[] = []
    for (const path of s.theirs) {
      if (!inRule(path) || !checked(path) || fileNumber(path) === null) continue
      if (await entryAt(reader, s.base.tree, path)) continue
      const text = await blobText(reader, await entryAt(reader, s.head.tree, path))
      if (text !== null) dropped.push(text)
    }
    const added: string[] = []
    const addedNames: string[] = []
    for (const path of result) {
      if (!checked(path) || (await entryAt(reader, s.prev.tree, path))) continue
      const text = await blobText(reader, await entryAt(reader, commit.tree, path))
      if (text === null) continue
      added.push(text)
      addedNames.push(path.slice(path.lastIndexOf(`/`) + 1).replace(/\.[^.]*$/, ``))
    }
    if (verify.length > 0) {
      const norm = (list: string[]) => list.map((text) => text.trimEnd()).sort().join(`\0\0`)
      if (norm(dropped) !== norm(added)) {
        return { reason: `the ${rule.name} rule added ${added.length} file(s) that are not the ${dropped.length} the pull request added` }
      }
    }
    // A claimed journal keeps its prefix and appends one entry per added file.
    for (const path of result) {
      if (!inRule(path) || !path.endsWith(`.json`)) continue
      const before = await journal(reader, s.prev.tree, path)
      if (!before) continue
      const after = await journal(reader, commit.tree, path)
      if (!after) return { reason: `the ${rule.name} journal is no longer a journal`, paths: [path] }
      const prefix = after.slice(0, before.length)
      if (JSON.stringify(prefix) !== JSON.stringify(before)) return { reason: `the ${rule.name} journal rewrote entries the train already had`, paths: [path] }
      const appended = after.slice(before.length)
      const tags = appended.map((entry) => (entry && typeof entry === `object` && `tag` in entry ? String((entry as { tag: unknown }).tag) : null))
      const unique = new Set(tags).size === tags.length
      if (!unique || appended.length !== addedNames.length || tags.some((tag) => tag === null || !addedNames.includes(tag))) {
        return { reason: `the ${rule.name} journal does not append exactly the added files`, paths: [path] }
      }
    }
  }
  return null
}

/** A JSON file's `entries` array; null = not a journal. */
async function journal(reader: ObjectReader, tree: string, path: string): Promise<unknown[] | null> {
  const text = await blobText(reader, await entryAt(reader, tree, path))
  if (text === null) return null
  try {
    const parsed = JSON.parse(text) as { entries?: unknown }
    return Array.isArray(parsed.entries) ? parsed.entries : null
  } catch {
    return null
  }
}
