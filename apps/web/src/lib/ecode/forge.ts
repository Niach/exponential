// EXP-1709 (#EXP-1614, merge-train.json): THE FORGE SEAM. Everything the
// server asks of a code host goes through this interface, provider-neutral:
// no GitHub type crosses it. The merge train, the PR model
// (`lib/pull-requests.ts`) and the PR state writer (`pr-sync.ts`) call ONLY
// this (forge-seam.test.ts greps it). The ops are eCode's PR-tree primitives
// (packages/ecode `fixtures/forge.json`, every implementation conforms:
// forge-conformance.test.ts). GitHub is the one implementation today
// (`forge-github.ts`) and eCode's own (`forge-ecode.ts`, #EXP-1616).
import type {
  TrainCheck,
  TrainMergeMethod,
  TrainPipelineInputs,
  TrainPipelineOutcome,
} from "@exp/domain-contract/merge-train"
import type { Capability, ForgeReason, Mergeability, Provider } from "@exp/ecode"
import type {
  CodeBlame,
  CodeFiles,
  CodeLastCommits,
  CodeLog,
  CodeRef,
  CodeRefs,
  CodeTree,
  ForgeBlob,
  ObjectSha,
} from "@/lib/ecode/code-types"

/** The repository a forge call is about (a `repositories` row). */
export interface ForgeRepo {
  id: string
  /** `owner/name` as the forge names it. */
  fullName: string
  /** `repositories.provider`; absent = github (every pre-eCode row). */
  provider?: Provider
  /** GitHub's App installation (`provider_config.installationId`). */
  installationId?: number | null
  /** GitHub's id of the repository, once known (`provider_config.githubId`):
   *  the forge's own tokens name the repository by it. */
  githubId?: number | null
  /** A credential the caller already resolved (and gated); absent = the
   *  forge resolves its own. */
  token?: string | null
}

/** A refused forge op. `status` = the forge's HTTP-like status (404 gone,
 *  409 head moved, 422 invalid, 405 not mergeable), `reason` = eCode's
 *  contract reason when the forge's answer names one (null = unknown). */
export class ForgeError extends Error {
  constructor(
    readonly status: number,
    message: string,
    readonly reason: ForgeReason | null = null
  ) {
    super(message)
    this.name = `ForgeError`
  }
}

/** A PR as the PR-tree ops list it. */
export interface ForgePullRef {
  number: number
  url: string
  headRef: string
  baseRef: string
}

/** A live PR as the repo's open-PR list shows it (the Reviews queue). */
export interface ForgeOpenPull extends ForgePullRef {
  title: string
  draft: boolean
  authorLogin: string | null
  authorAvatarUrl: string | null
  /** ISO time. */
  createdAt: string
}

/** One changed file, head against the merge base (`pr.files`). */
export interface ForgeFile {
  path: string
  /** Where a renamed/copied file came from. */
  previousPath: string | null
  change: `added` | `modified` | `removed` | `renamed` | `copied` | `changed` | `unchanged`
  additions: number
  deletions: number
  patch: string | null
  /** #EXP-2975: the head commit this answer was read at (absent = unknown). */
  headSha?: string
}

/** How a device reaches the repo's git remote (`repositories.credentials`):
 *  the URL to fetch and push, and an HTTP basic credential for it. */
export interface ForgeCredentials {
  remoteUrl: string
  username: string
  token: string
  /** The token's real expiry (devices refresh before it). */
  expiresAt: Date
  /** GitHub: the installation the token was minted from. */
  installationId?: number | null
}

export interface ForgeMergeOrderedResult {
  merged: Array<{ number: number; sha: string | null }>
  /** The first refusal (the ones after it never ran); null = all landed. */
  failed: { number: number; reason: ForgeReason | null; message: string } | null
}

/** What a forge says about one PR. */
export interface ForgePullRequest {
  number: number
  state: `open` | `closed`
  merged: boolean
  draft: boolean
  headSha: string | null
  headRef: string | null
  baseRef: string | null
  title: string
  mergedAt: Date | null
  /** The forge account that merged it (raw, resolved by the caller). */
  mergedBy: { id?: number | null; login?: string | null; type?: string | null } | null
  /** The PR author as a commit author line `Name <email>`, when known. */
  author: string | null
  /** False = conflicts with its base; null = not computed yet. */
  mergeable?: boolean | null
  /** The forge's last update of the PR. */
  updatedAt?: Date | null
  /** The PR's page. */
  url?: string | null
  /** Its head is another repository's; absent = not known. */
  fork?: boolean
}

/** #EXP-2866: the runs a bridged train started on its mirror, by what stays
 *  the same over a re-run: started by dispatch, on the mirror itself, on
 *  this branch, at the commit read. `runIds` = the ids the dispatch
 *  answered; empty = none known, the other facts decide. */
export interface DispatchedRuns {
  branch: string
  runIds: readonly string[]
}

/** One pipeline run's result as the forge holds it. */
export interface ForgePipelineResult {
  /** The pipeline's report (merge-train.json `pipeline.check`), null = none yet. */
  outcome: TrainPipelineOutcome | null
  /** The run finished (with or without a report); false = unknown or running. */
  finished: boolean
  /** #EXP-2795: the server composes this train: `alive` = its process beats,
   *  `lost` = it stopped (a restart mid-compose). Absent = not known. */
  composing?: `alive` | `lost`
  /** #EXP-2534 (merge-train.json `pipeline.mirrorBridge`): the GitHub
   *  mirror (`owner/name`) whose workflows run on the train too; its
   *  required checks gate the run. Absent = none. */
  bridge?: string | null
  /** The ids of the workflow runs started there, when known. */
  bridgeRuns?: string[]
}

export type FastForwardResult =
  | { ok: true }
  /** The branch is no longer at the expected sha (someone landed): recompose. */
  | { ok: false; reason: `moved`; current: string | null }
  /** The forge refused (permissions, a ruleset without the App on its bypass list). */
  | { ok: false; reason: `refused`; message: string }

export type DirectMergeResult =
  | { ok: true; sha: string | null }
  | { ok: false; conflict: boolean; message: string; reason?: ForgeReason | null; transient?: boolean }

export interface Forge {
  readonly kind: Provider
  /** What this provider supports (`@exp/ecode` `supports()`): the UI and the
   *  playbook read these instead of assuming GitHub. */
  readonly capabilities: readonly Capability[]

  // ── the PR tree (forge.json) ──────────────────────────────────────────
  /** `pr.open`: a PR on ANY base. A second live PR for the head = ForgeError
   *  reason `exists`. */
  openPullRequest(
    repo: ForgeRepo,
    /** `issueIds` (#FEED-396): the issues an in-app opener links; a forge
     *  that records the PR itself (eCode) links exactly these instead of
     *  what the head, title and body name. Omitted = the out-of-band rule. */
    args: { head: string; base: string; title: string; body?: string; draft?: boolean; issueIds?: string[] }
  ): Promise<{ number: number; url: string; /** The base the forge recorded (#FEED-252). */ base?: string }>
  /** The live PR on `head` (narrowed to `base` when given), null = none. */
  findOpenByHead(repo: ForgeRepo, head: string, base?: string): Promise<ForgePullRef | null>
  /** `pr.list_by_base`: the live PRs based on `base` (a stack parent's children). */
  listOpenByBase(repo: ForgeRepo, base: string): Promise<ForgePullRef[]>
  /** Every live PR of the repo (the base inference's candidates). */
  listOpen(repo: ForgeRepo): Promise<ForgeOpenPull[]>
  /** `pr.retarget`: a new base for a live PR. */
  retarget(repo: ForgeRepo, args: { number: number; base: string }): Promise<void>
  /** Flip a live PR between draft and ready. */
  setDraft(repo: ForgeRepo, args: { number: number; draft: boolean }): Promise<void>
  /** `pr.mergeability`: clean | dirty, null = not computed yet; `conflicts`
   *  = the paths when the forge names them. */
  mergeability(repo: ForgeRepo, number: number): Promise<{ mergeability: Mergeability | null; conflicts: string[] }>
  /** `pr.merge_ordered`: squash-merge in order, each its own transaction,
   *  stop at the first refusal. */
  mergeOrdered(
    repo: ForgeRepo,
    args: { numbers: number[]; expectedHeads?: Record<number, string> }
  ): Promise<ForgeMergeOrderedResult>
  /** `pr.close`: close without merging (children stay on its branch). */
  close(repo: ForgeRepo, args: { number: number }): Promise<void>
  /** `pr.files`: head against the merge base, in code-point path order.
   *  `fresh` skips any cache (a reader that must see a push from seconds ago). */
  files(repo: ForgeRepo, number: number, opts?: { fresh?: boolean }): Promise<ForgeFile[]>
  /** A branch's changes against `base` (no PR needed), null = the branch
   *  is not on the forge (not pushed, or gone). */
  branchFiles(repo: ForgeRepo, args: { base: string; branch: string }): Promise<ForgeFile[] | null>
  /** Rewrite a live PR's title and/or body (an omitted field keeps its value). */
  update(repo: ForgeRepo, args: { number: number; title?: string; body?: string }): Promise<void>
  /** Where `head` sits on top of the live PRs (`candidates`): the nearest
   *  one whose head is an ancestor of it, else `defaultBranch`. */
  inferBase(
    repo: ForgeRepo,
    args: {
      head: string
      defaultBranch: string
      candidates?: ReadonlyArray<{ number: number; branch: string }>
      stopBranches?: readonly string[]
    }
  ): Promise<{ base: string; prNumber: number | null }>
  /** A PR in a forge-native stack refuses a new base: take it out first
   *  (capability `native_stacks`; a no-op where there is none). */
  leaveNativeStack(repo: ForgeRepo, number: number): Promise<void>
  /** Is the PR in a forge-native stack? */
  inNativeStack(repo: ForgeRepo, number: number): Promise<boolean>

  /** The credential to act on (and clone, push) the repo; null = the forge
   *  cannot act there (not configured, no access). */
  credentials(repo: ForgeRepo): Promise<ForgeCredentials | null>

  // ── branches ──────────────────────────────────────────────────────────
  readPullRequest(repo: ForgeRepo, number: number): Promise<ForgePullRequest | null>
  /** The sha a branch points at, null when it does not exist. */
  readBranch(repo: ForgeRepo, branch: string): Promise<string | null>
  /** #FEED-418: the merge base of two COMMITS (shas, any order): where their
   *  histories split, null = they share none. Throws when unreadable. */
  mergeBase(repo: ForgeRepo, a: string, b: string): Promise<string | null>
  /** Delete a branch (a merged PR's head); `gone` = it no longer existed. */
  deleteBranch(repo: ForgeRepo, branch: string): Promise<`deleted` | `gone`>
  /** The repo's default branch as the forge reports it, null = unknown. */
  defaultBranch(repo: ForgeRepo): Promise<string | null>
  /** The base branch's REQUIRED check names (never hard-coded). */
  requiredChecks(repo: ForgeRepo, base: string): Promise<string[]>
  /** #EXP-1617: a file's text at `ref` (a sha or branch), null = no such
   *  file there. Throws when unreadable (no access, rate limited). */
  readFile(repo: ForgeRepo, path: string, ref: string): Promise<string | null>
  /** #EXP-1617: the file NAMES directly in `dir` at `ref`, null = no such
   *  directory. Throws when unreadable. */
  listFiles(repo: ForgeRepo, dir: string, ref: string): Promise<string[] | null>
  /** #EXP-1617: report one of OUR checks on the forge's commit (GitHub:
   *  a commit status `context`), for a repo that asked for it. */
  reportStatus(
    repo: ForgeRepo,
    sha: string,
    status: { context: string; state: `pending` | `success` | `failure` | `error`; description?: string; targetUrl?: string | null }
  ): Promise<void>
  /** Start ONE pipeline run (merge-train.json `pipeline.inputs`). `missing` =
   *  the repo has no pipeline installed, or the forge lets this App run none
   *  there (#FEED-223): the train then lands directly. */
  dispatchPipeline(
    repo: ForgeRepo,
    inputs: TrainPipelineInputs
  ): Promise<{ ok: true; runRef: string | null } | { ok: false; missing: boolean; message: string }>
  /** The run's report (the `exp-train` result on `exp-train/<train_id>`). */
  readPipeline(repo: ForgeRepo, trainId: string, runRef: string | null): Promise<ForgePipelineResult>
  /** #EXP-2795: go on with a train whose compose was `lost`; false = there
   *  is nothing to go on with (requeue it). */
  resumePipeline?(repo: ForgeRepo, trainId: string, runRef: string | null): Promise<boolean>
  /** #EXP-2192: drop the refs of every train but the `live` ones (eCode:
   *  `exp-train/<id>`, never an event); absent = the forge's pipeline cleans up. */
  releasePipelines?(repo: ForgeRepo, live: readonly string[]): Promise<void>
  /** #EXP-2334: drop ONE finished train's ref (GitHub: the `exp-train/<id>`
   *  branch its pipeline pushed), once its run is over. */
  releasePipeline?(repo: ForgeRepo, trainId: string): Promise<void>
  /** #EXP-2534: start ONE workflow on `ref` with `inputs` (GitHub:
   *  workflow_dispatch); throws when refused. Absent = no such thing. */
  dispatchWorkflow?(
    repo: ForgeRepo,
    args: { workflow: string; ref: string; inputs: Record<string, string> }
  ): Promise<{ runId: string | null }>
  /** Every check at `sha`, null = unreadable (no permission, rate limited).
   *  With `only`: the jobs of those dispatched runs. */
  checksAt(repo: ForgeRepo, sha: string, only?: DispatchedRuns): Promise<TrainCheck[] | null>
  /** #EXP-2787 (merge-train.json `pipeline.failFast`): cancel the forge's
   *  CI runs at `sha` that still run (GitHub: its workflow runs). → how many
   *  it asked to stop. Absent = the forge's CI is our own (`ci_runs`). */
  cancelRunsAt?(repo: ForgeRepo, sha: string, only?: DispatchedRuns): Promise<number>
  /** #EXP-2787 (`pipeline.retry`): re-run the failed jobs of the forge's
   *  finished, red CI runs at `sha` (GitHub: rerun-failed-jobs), e.g. a
   *  bridged train's runs on the mirror, which have no `ci_runs` row here.
   *  → how many re-ran. Absent = our own CI only. */
  retryFailedRunsAt?(repo: ForgeRepo, sha: string, only?: DispatchedRuns): Promise<number>
  /** #FEED-340: whether every check SUITE at `sha` that started a check
   *  finished (GitHub: a workflow's job waiting on `needs` has no check run
   *  yet, so the runs alone can read green early). Gates a train whose base
   *  names no required check. Absent = the checks are complete when listed
   *  (eCode CI writes every job's row when the run is planned); null =
   *  unreadable. With `only`: whether those dispatched runs finished, none red. */
  checksSettled?(repo: ForgeRepo, sha: string, only?: DispatchedRuns): Promise<boolean | null>
  /** #FEED-212: `branch` points at or contains `sha` (read now, after a
   *  push); null = unreadable. A landing is confirmed only through this. */
  branchContains(repo: ForgeRepo, branch: string, sha: string): Promise<boolean | null>
  /** Move `branch` from `from` to `to`, fast-forward only. `composedAt`
   *  (#EXP-2866, hosted): older than the rule in force = `moved`. */
  fastForward(repo: ForgeRepo, args: { branch: string; from: string; to: string; composedAt?: Date }): Promise<FastForwardResult>
  /** Close a PR whose commits landed through the train, with a comment
   *  naming the commit (the forge shows Closed; Exponential shows Merged). */
  closeAsLanded(repo: ForgeRepo, args: { number: number; sha: string; base: string }): Promise<void>
  // ── code reads (#EXP-2225 GitHub, #EXP-2226 eCode; types: code-types.ts) ──
  // Every read takes a COMMIT sha (`resolveRef` first): its answer is then
  // immutable and `code-reads.ts` caches it by object sha. Membership is the
  // caller's (resolveTeamAccess); a forge never sees a ref name it must trust.
  /** #EXP-2236: ONE page of the repo's branches and tags (the first, the
   *  default branch on top; or the names containing `query`, any case),
   *  with the repo's counts. Never the whole list. */
  refs(repo: ForgeRepo, opts?: { query?: string | null }): Promise<CodeRefs>
  /** #EXP-2236: each name as a branch (else a tag), null = neither. One
   *  forge call for all (splat resolution, `code-reads.ts`). */
  lookupRefs(repo: ForgeRepo, names: readonly string[]): Promise<Array<CodeRef | null>>
  /** A branch, tag or (abbreviated) sha → its commit sha, null = no such ref. */
  resolveRef(repo: ForgeRepo, ref: string): Promise<ObjectSha | null>
  /** The entries directly in folder `path` ('' = root), null = no such folder. */
  tree(repo: ForgeRepo, args: { commit: ObjectSha; path: string }): Promise<CodeTree | null>
  /** Every file path at `commit` (Go to file; tRPC `repositories.files`). */
  listPaths(repo: ForgeRepo, args: { commit: ObjectSha }): Promise<CodeFiles>
  /** A file's bytes (any content, not only UTF-8), null = no such file.
   *  `sha`/`size` = the entry as `tree` listed it (lets the forge fetch by
   *  object id); above `CODE_BLOB_MAX_BYTES` throws ForgeError 413. */
  blob(
    repo: ForgeRepo,
    args: { commit: ObjectSha; path: string; sha?: ObjectSha | null; size?: number | null }
  ): Promise<ForgeBlob | null>
  /** The last commit touching each of `entries` (names in folder `path`) and
   *  the folder itself, at `commit`. GitHub: ONE batched call per folder. */
  lastCommits(
    repo: ForgeRepo,
    args: { commit: ObjectSha; path: string; entries: readonly string[] }
  ): Promise<CodeLastCommits>
  /** The commits touching `path` ('' = the whole repo), newest first. */
  log(
    repo: ForgeRepo,
    args: { commit: ObjectSha; path: string; cursor?: string | null; limit: number }
  ): Promise<CodeLog>
  /** A file's blame at `commit`, null = no such file. */
  blame(repo: ForgeRepo, args: { commit: ObjectSha; path: string }): Promise<CodeBlame | null>

  /** A repo without the pipeline: the forge's own merge, one PR at a time
   *  (serialized, untested, unresolved), by `method` (absent = squash,
   *  #FEED-318). `expectedHead` guards a push. */
  mergeDirect(
    repo: ForgeRepo,
    args: { number: number; title: string; expectedHead: string | null; method?: TrainMergeMethod }
  ): Promise<DirectMergeResult>
}

let override: ((repo: ForgeRepo) => Forge | null) | null = null

/** The forge of a repository: GitHub's, or eCode's own (#EXP-1616). */
export async function forgeFor(repo: ForgeRepo): Promise<Forge> {
  const forged = override?.(repo)
  if (forged) return forged
  if (repo.provider === `ecode`) {
    const { ecodeForge } = await import(`@/lib/ecode/forge-ecode`)
    return ecodeForge()
  }
  const { githubForge } = await import(`@/lib/ecode/forge-github`)
  return githubForge
}

/** Tests: route every forgeFor through `fake` (null restores the default). */
export function setForgeForTests(fake: ((repo: ForgeRepo) => Forge | null) | null): void {
  override = fake
}

/** Tests: a forge with only `ops`; any other op throws when called. */
export function partialForgeForTests(ops: Partial<Forge> & Pick<Forge, `kind`>): Forge {
  return new Proxy(ops as Forge, {
    get(target, key) {
      if (key in target) return target[key as keyof Forge]
      if (key === `capabilities`) return []
      // An optional op not given is absent, never a throwing stub.
      if (key === `resumePipeline` || key === `releasePipelines` || key === `releasePipeline` || key === `checksSettled` || key === `cancelRunsAt` || key === `retryFailedRunsAt`) return undefined
      if (typeof key !== `string` || key === `then`) return undefined
      return () => {
        throw new Error(`fake forge: ${key} is not implemented`)
      }
    },
  })
}
