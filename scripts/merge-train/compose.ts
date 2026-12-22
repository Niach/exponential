// EXP-1708 (fixtures/merge-train.json `pipeline`): THE TRAIN ENGINE. Generic:
// it knows git and the repo's `.exponential/merge-train.json`, nothing about
// this repo and nothing about a forge. From `base_sha`, each PR of each unit
// in queue order is squash-merged onto the train tip (a `method: merge` unit:
// as a merge commit that keeps the head's history, #FEED-318); conflicted paths go
// through the repo's resolver rules; a unit that cannot be resolved is dropped
// whole (the tip resets to before it) and composing goes on.

import { readFileSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import {
  globMatch,
  resolveConflicts,
  staleRules,
  trainChecksMode,
  type ResolveStrategy,
  type TrainChecksMode,
  type TrainMergeMethod,
  type TrainPipelineOutcome,
  type TrainPipelineUnit,
  type TrainRepoConfig,
  type TrainUnitOutcome,
} from "../../packages/domain-contract/src/merge-train"
import { Git, sh } from "./git"
import { fileNumber, jsonSum, jsonUnion, lockfileDuplicates, prependUnion, sameContents } from "./strategies"

export interface ComposeInput {
  /** A clone with base_sha and every head (and tested_sha) fetched. */
  dir: string
  trainId: string
  baseSha: string
  mode: `test` | `untested`
  units: TrainPipelineUnit[]
  /** null = the base's own `.exponential/merge-train.json`. */
  config?: TrainRepoConfig | null
  /** Runs a repo command (setup, a rule's command) in `dir`. */
  runCommand?: (command: string, dir: string) => boolean
}

export interface ComposeResult {
  outcome: TrainPipelineOutcome
  /** The CI workflows the caller starts on the ref (`checks` = dispatched). */
  dispatch: string[]
}

const shell = (command: string, dir: string): boolean => {
  const r = sh(dir, [`bash`, `-euo`, `pipefail`, `-c`, command])
  if (!r.ok) console.error(`[merge-train] \`${command}\` failed:\n${r.err || r.out}`)
  return r.ok
}

/** The repo's policy as the BASE declares it (never a unit's). */
export function readConfig(git: Git, baseSha: string): TrainRepoConfig {
  const text = git.show(baseSha, `.exponential/merge-train.json`)
  if (!text) return { generated: [] }
  const parsed = JSON.parse(text) as Partial<TrainRepoConfig>
  return { setup: parsed.setup, ci: parsed.ci, generated: parsed.generated ?? [], ...(parsed.lockfiles ? { lockfiles: parsed.lockfiles } : {}) }
}

class UnitConflict extends Error {
  constructor(readonly files: string[]) {
    super(`conflict`)
  }
}

export function compose(input: ComposeInput): ComposeResult {
  const git = new Git(input.dir)
  const run = input.runCommand ?? shell
  const config = input.config ?? readConfig(git, input.baseSha)
  let setupDone = false
  git.must(`checkout`, `--quiet`, `--detach`, input.baseSha)
  git.must(`reset`, `--quiet`, `--hard`, input.baseSha)

  const units: TrainUnitOutcome[] = []
  for (const unit of input.units) {
    const before = git.must(`rev-parse`, `HEAD`)
    const prs = unit.prs.map((p) => p.number)
    const resolved = new Set<string>()
    const drifted = new Set<string>()
    try {
      for (const [i, pr] of unit.prs.entries()) {
        const applied = applyPr(git, unit, i, config, run, () => {
          if (setupDone || !config.setup) return true
          setupDone = true
          return run(config.setup, input.dir)
        })
        for (const name of applied.resolved) resolved.add(name)
        for (const path of applied.drifted) drifted.add(path)
        const message = `${pr.title} (#${pr.number})`
        if (!pendingCommit(git)) continue // already in the base
        git.must(`commit`, `--quiet`, `--no-verify`, `-m`, message, ...(pr.author ? [`--author`, pr.author] : []))
      }
      units.push({ prs, outcome: `composed`, files: [], resolved: [...resolved], ...(drifted.size > 0 ? { drifted: [...drifted] } : {}), ...(unit.method === `merge` ? { method: `merge` as const } : {}) })
    } catch (e) {
      if (!(e instanceof UnitConflict)) throw e
      git.must(`reset`, `--quiet`, `--hard`, before)
      git.must(`clean`, `-fdq`)
      // #EXP-1711: behind earlier units, does it compose on the base alone?
      // Then only a sibling that has not landed is in its way: no bounce.
      const alone = before !== input.baseSha && composesAlone(git, input.baseSha, unit, config, run, () => {
        if (setupDone || !config.setup) return true
        setupDone = true
        return run(config.setup, input.dir)
      })
      git.must(`checkout`, `--quiet`, `--detach`, before)
      git.must(`reset`, `--quiet`, `--hard`, before)
      git.must(`clean`, `-fdq`)
      units.push({ prs, outcome: `conflict`, files: e.files, resolved: [], ...(alone ? { against: `batch` as const } : {}) })
    }
  }

  const composed = units.some((u) => u.outcome === `composed`)
  if (!composed) git.must(`commit`, `--quiet`, `--allow-empty`, `-m`, `exp-train ${input.trainId}: nothing composed`)
  const head = git.must(`rev-parse`, `HEAD`)
  const workflows = config.ci?.workflows ?? []
  // #LOGS-2: a Merge now is untested only when nothing was resolved, no
  // lockfile drifted from its head and no PR is behind the base (its own
  // checks ran on an older one); else the tree is one nobody tested.
  const riding = units.filter((u) => u.outcome === `composed`)
  const behind =
    input.mode === `untested` &&
    input.units.some(
      (unit, i) =>
        units[i]!.outcome === `composed` &&
        unit.prs.some((pr) => !git.run(`merge-base`, `--is-ancestor`, input.baseSha, pr.head_sha).ok)
    )
  const checks: TrainChecksMode = trainChecksMode({
    mode: input.mode,
    composed,
    resolved: riding.some((u) => u.resolved.length > 0),
    drifted: riding.some((u) => (u.drifted ?? []).length > 0),
    behind,
    proven: composed && proven(git, input.units, units, head),
    workflows,
  })
  return {
    outcome: { train: input.trainId, base_sha: input.baseSha, head, checks, units, error: null },
    dispatch: checks === `dispatched` ? workflows : [],
  }
}

/** #EXP-1711: the unit composed onto the bare base, thrown away after. */
function composesAlone(
  git: Git,
  baseSha: string,
  unit: TrainPipelineUnit,
  config: TrainRepoConfig,
  run: (command: string, dir: string) => boolean,
  setup: () => boolean
): boolean {
  git.must(`checkout`, `--quiet`, `--detach`, baseSha)
  git.must(`reset`, `--quiet`, `--hard`, baseSha)
  try {
    for (const [i, pr] of unit.prs.entries()) {
      applyPr(git, unit, i, config, run, setup)
      if (!pendingCommit(git)) continue
      git.must(`commit`, `--quiet`, `--no-verify`, `-m`, `probe #${pr.number}`)
    }
    return true
  } catch (e) {
    if (e instanceof UnitConflict) return false
    throw e
  } finally {
    git.must(`reset`, `--quiet`, `--hard`)
    git.must(`clean`, `-fdq`)
  }
}

/** A lone unit whose composed tree IS the tree its green checks ran on. */
function proven(git: Git, input: TrainPipelineUnit[], units: TrainUnitOutcome[], head: string): boolean {
  if (input.length !== 1 || units[0].outcome !== `composed` || !input[0].tested_sha) return false
  const tested = git.run(`rev-parse`, `${input[0].tested_sha}^{tree}`)
  return tested.ok && tested.out.trim() === git.must(`rev-parse`, `${head}^{tree}`)
}

/** Whether the applied head has something to commit: a change, or (a merge,
 *  #FEED-318) history the tip lacks, even when its tree is already there. */
function pendingCommit(git: Git): boolean {
  return git.run(`rev-parse`, `--verify`, `--quiet`, `MERGE_HEAD`).ok || !git.run(`diff`, `--cached`, `--quiet`).ok
}

/** The unit's PR `i` onto the tip, uncommitted. A stack's upper PR is merged
 *  against the head of the PR below it: that one sits on the tip as a squash
 *  git knows nothing of, so from the history alone every line of it the upper
 *  PR changes again would conflict. For the merge the tip gets the lower head
 *  as a second parent; the commit that lands does not. */
function applyPr(git: Git, unit: TrainPipelineUnit, i: number, ...rest: ApplyRest): { resolved: string[]; drifted: string[] } {
  const head = unit.prs[i].head_sha
  if (i === 0 || unit.method === `merge`) return apply(git, head, unit.method, ...rest)
  const tip = git.must(`rev-parse`, `HEAD`)
  const joined = git.must(`commit-tree`, `${tip}^{tree}`, `-p`, tip, `-p`, unit.prs[i - 1].head_sha, `-m`, `exp-train: a stack's merge base`)
  git.must(`reset`, `--quiet`, `--soft`, joined)
  const applied = apply(git, head, unit.method, ...rest)
  git.must(`reset`, `--quiet`, `--soft`, tip)
  return applied
}

type ApplyRest = [config: TrainRepoConfig, run: (command: string, dir: string) => boolean, setup: () => boolean]

/** The paths that differ at `rev` from EVERY merge base: with several (a
 *  stack's upper PR that merged a newer base itself), a path equal to one of
 *  them came from there. */
function changedSince(git: Git, bases: string[], rev: string, ...filter: string[]): string[] {
  return bases.map((base) => git.lines(`diff`, `--name-only`, ...filter, base, rev)).reduce((all, these) => all.filter((p) => these.includes(p)))
}

/** Squash (or merge) one head onto the tip, uncommitted, resolving generated files; → the rule
 *  names applied + the drifted lockfiles (`lockDrift`). Throws
 *  UnitConflict with the files that bounce it. */
function apply(
  git: Git,
  head: string,
  method: TrainMergeMethod = `squash`,
  config: TrainRepoConfig,
  run: (command: string, dir: string) => boolean,
  setup: () => boolean
): { resolved: string[]; drifted: string[] } {
  const tip = git.must(`rev-parse`, `HEAD`)
  const how = method === `merge` ? `--no-ff` : `--squash`
  const merge = git.run(`merge`, how, `--no-commit`, head)
  const conflicted = git.lines(`diff`, `--name-only`, `--diff-filter=U`)
  if (!merge.ok && conflicted.length === 0) throw new Error(`git merge ${how} ${head}: ${merge.err.trim() || merge.out.trim()}`)
  // A regenerate/renumber rule BOTH the train and this unit touched (a
  // claimed path or one of its `inputs`, #EXP-2580) is stale even when git
  // merged it cleanly: it runs too, with or without a path of the unit's.
  const mergeBases = git.lines(`merge-base`, `--all`, tip, head)
  const ourChanges = changedSince(git, mergeBases, tip)
  const theirChanges = changedSince(git, mergeBases, head)
  const ruleOf = (p: string) => config.generated.find((r) => r.paths.some((g) => globMatch(g, p)))
  const rules = staleRules(config.generated, ourChanges, theirChanges)
  const stale = theirChanges.filter((p) => !conflicted.includes(p) && rules.includes(ruleOf(p)?.name ?? ``))
  if (conflicted.length === 0 && rules.length === 0) {
    brokenLocks(git, ourChanges, theirChanges)
    return { resolved: [], drifted: lockDrift(git, head, config, ourChanges, theirChanges) }
  }

  const verdict = resolveConflicts([...conflicted, ...stale], config.generated, rules)
  if (!verdict.ok) throw new UnitConflict(verdict.files)

  // 1. Every rule's file picks, so a later command sees no conflict markers.
  const verify: Array<{ paths: string[]; globs: string[]; dropped: string[] }> = []
  for (const step of verdict.steps) {
    const rule = config.generated.find((r) => r.name === step.name)!
    if (step.strategy === `renumber`) {
      const added = changedSince(git, mergeBases, head, `--diff-filter=A`)
        .filter((p) => fileNumber(p) !== null && rule.paths.some((g) => globMatch(g, p)))
      const globs = rule.verify ?? []
      const dropped = added.filter((p) => globs.some((g) => globMatch(g, p))).map((p) => git.show(head, p) ?? ``)
      // The unit's own numbered files go (an add/add keeps the tip's); the
      // rest of the rule takes the tip's side; the command renumbers.
      for (const p of added) conflicted.includes(p) ? pick(git, p, `ours`, tip) : remove(git, p)
      for (const p of step.paths) if (!added.includes(p)) pick(git, p, `ours`, tip)
      verify.push({ paths: [...new Set([...step.paths, ...added])], globs, dropped })
    } else {
      for (const p of step.paths) {
        if (conflicted.includes(p)) pickBy(git, p, step.strategy, tip, mergeBases)
        else if (step.strategy === `regenerate`) pick(git, p, `ours`, tip)
      }
    }
  }
  // 2. The commands, in policy order, after the repo's setup.
  //    #FEED-372: a setup that fails is this machine's (a tool missing from
  //    its PATH), never the unit's: a pipeline error, so nobody bounces.
  for (const step of verdict.steps) {
    if (!step.command) continue
    if (!setup()) throw new Error(`the repo's setup \`${config.setup}\` failed on the composing machine`)
    if (!run(step.command, git.dir)) throw new UnitConflict(step.paths)
  }
  git.must(`add`, `-A`)
  // 3. A renumber must regenerate exactly what it dropped.
  for (const v of verify) {
    if (v.globs.length === 0) continue
    const fresh = git
      .lines(`diff`, `--cached`, `--name-only`, `--diff-filter=A`, tip)
      .filter((p) => v.globs.some((g) => globMatch(g, p)))
      .map((p) => git.show(`:0`, p) ?? ``)
    if (!sameContents(v.dropped, fresh)) throw new UnitConflict(v.paths)
  }
  // 4. A regenerate must keep the unit's change (#FEED-212): a claimed path
  //    the unit changed that came out as the tip's blob, while the head's
  //    differs from the tip's, was silently dropped by a command that never
  //    regenerated it.
  const dropped = verdict.steps
    .filter((s) => s.strategy === `regenerate`)
    .flatMap((s) => s.paths)
    .filter((p) => {
      if (!theirChanges.includes(p)) return false
      const tipBlob = blobAt(git, tip, p)
      return blobAt(git, ``, p) === tipBlob && blobAt(git, head, p) !== tipBlob
    })
  if (dropped.length > 0) throw new UnitConflict(dropped)
  const left = git.lines(`diff`, `--name-only`, `--diff-filter=U`)
  if (left.length > 0) throw new UnitConflict(left)
  brokenLocks(git, ourChanges, theirChanges)
  return { resolved: verdict.steps.map((s) => s.name), drifted: lockDrift(git, head, config, ourChanges, theirChanges) }
}

/** #FEED-340 (`pipeline.lockfileDuplicates`): a lockfile BOTH the train and
 *  the unit changed that git merged into one listing an entry twice is a
 *  conflict on that file (the unit bounces), never a composed tree that
 *  cannot even be read. */
function brokenLocks(git: Git, ourChanges: string[], theirChanges: string[]): void {
  const broken = theirChanges.filter((p) => {
    if (!ourChanges.includes(p)) return false
    let text: string
    try {
      text = readFileSync(join(git.dir, p), `utf8`)
    } catch {
      return false
    }
    return lockfileDuplicates(p, text).length > 0
  })
  if (broken.length > 0) throw new UnitConflict(broken)
}

/** #LOGS-2 (`repoPolicy.lockfiles`): the unit's lockfiles whose composed blob
 *  is not the one at its head (git merged a lock cleanly onto a base that
 *  moved it: a lock nobody resolved), + the paired locks the train moved
 *  under a manifest the unit changed. */
function lockDrift(git: Git, head: string, config: TrainRepoConfig, ourChanges: string[], theirChanges: string[]): string[] {
  const policy = config.lockfiles
  if (!policy) return []
  const isLock = (p: string) => policy.paths.some((g) => globMatch(g, p))
  const blob = (rev: string, p: string) => blobAt(git, rev, p)
  const drifted = theirChanges.filter((p) => isLock(p) && blob(``, p) !== blob(head, p))
  const dirOf = (p: string) => (p.includes(`/`) ? p.slice(0, p.lastIndexOf(`/`)) : ``)
  for (const pair of policy.manifests ?? []) {
    const changed = theirChanges.filter((p) => pair.paths.some((g) => globMatch(g, p)))
    for (const lock of ourChanges) {
      if (lock.split(`/`).pop() !== pair.lock || !isLock(lock) || drifted.includes(lock)) continue
      const root = dirOf(lock)
      if (changed.some((m) => root === `` || m.startsWith(`${root}/`))) drifted.push(lock)
    }
  }
  return drifted
}

/** A path's blob id at `rev` (`` = the index); null = absent. */
function blobAt(git: Git, rev: string, path: string): string | null {
  const r = git.run(`rev-parse`, `--verify`, `--quiet`, `${rev}:${path}`)
  return r.ok ? r.out.trim() : null
}

function remove(git: Git, path: string): void {
  git.run(`rm`, `--quiet`, `--force`, `--cached`, `--`, path)
  rmSync(join(git.dir, path), { force: true })
}

/** Take one side's version (its deletion included); a path git merged
 *  cleanly takes the train tip's. */
function pick(git: Git, path: string, side: `ours` | `theirs`, tip: string): void {
  const unmerged = git.lines(`ls-files`, `--unmerged`, `--`, path).length > 0
  if (!unmerged) {
    if (git.show(tip, path) === null) return remove(git, path)
    git.must(`checkout`, tip, `--`, path)
    return
  }
  if (git.stage(side === `ours` ? 2 : 3, path) === null) return remove(git, path)
  git.must(`checkout`, `--${side}`, `--`, path)
  git.must(`add`, `--`, path)
}

/** What both sides started from. Several merge bases (`applyPr`) are merged by
 *  the file's own rule: git's own merge of them (stage 1) may hold conflict
 *  markers. Throws UnitConflict when they don't merge: only this unit bounces. */
function baseText(git: Git, path: string, strategy: ResolveStrategy, bases: string[]): string | null {
  if (bases.length === 1) return git.stage(1, path)
  return bases.map((b) => ({ rev: b, text: git.show(b, path) })).reduce((a, b) => {
    if (a.text === null || b.text === null) return { rev: b.rev, text: a.text ?? b.text }
    const root = git.show(git.must(`merge-base`, bases[0], b.rev), path)
    let text: string | null = null
    try {
      text = strategy === `json-union` ? jsonUnion(root, a.text, b.text) : strategy === `json-sum` ? jsonSum(root, a.text, b.text) : prependUnion(root ?? ``, a.text, b.text)
    } catch {
      // not JSON
    }
    if (text === null) throw new UnitConflict([path])
    return { rev: b.rev, text }
  }).text
}

function pickBy(git: Git, path: string, strategy: ResolveStrategy, tip: string, bases: string[]): void {
  if (strategy === `regenerate`) return pick(git, path, `ours`, tip)
  if (strategy === `take-later`) return pick(git, path, `theirs`, tip)
  const ours = git.stage(2, path)
  const theirs = git.stage(3, path)
  if (ours === null || theirs === null) return pick(git, path, theirs === null ? `ours` : `theirs`, tip)
  const base = baseText(git, path, strategy, bases)
  let text: string
  if (strategy === `json-union`) text = jsonUnion(base, ours, theirs)
  else if (strategy === `json-sum`) text = jsonSum(base, ours, theirs)
  else {
    // prepend-union: each side ONE pure insertion at one split point, the
    // later unit's block first; anything else bounces (#LOGS-2).
    const merged = prependUnion(base ?? ``, ours, theirs)
    if (merged === null) throw new UnitConflict([path])
    text = merged
  }
  writeFileSync(join(git.dir, path), text)
  git.must(`add`, `--`, path)
}
