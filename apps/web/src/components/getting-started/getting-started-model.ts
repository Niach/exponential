import spec from "@exp/domain-contract/fixtures-runtime/getting-started.json"

// EXP-1270 (EXP-1259 D6): the pure Getting started model, replayed ×4 off
// `packages/domain-contract/fixtures/getting-started.json` (desktop
// getting_started.rs, iOS GettingStartedProgress.swift, Android
// GettingStartedModel.kt) — no React. The hook
// (`use-getting-started-progress`) gathers the signals; this derives the ONE
// list of rows. #EXP-2973: the open CORE steps first (a board, then the first
// issue or session; the first open one NEXT, only they count), then the other
// open steps as optional setup, then the done ones; once an issue or a session
// exists the block leads with that work. No locked state (a step needing a
// device opens the device step until there is one), owner-only steps hidden
// from members, `phones: false` steps hidden on the phones.

export type GettingStartedStepKey =
  | `board`
  | `issue`
  | `repository`
  | `device`
  | `push`
  | `run`
  | `ci`
  | `invite`
  | `server`
  | `mcp`
  | `widget`
  | `github`

export type GettingStartedTarget =
  | `create-board`
  | `new-issue`
  | `new-repository`
  | `push`
  | `ci`
  | `github`
  | `add-device`
  | `agent`
  | `invite`
  | `add-server`
  | `mcp`
  | `widget`

export interface GettingStartedSignals {
  /** Any live (non-trashed) board. */
  hasBoard: boolean
  /** #EXP-2973: the team has an issue. */
  hasIssue: boolean
  /** #EXP-2175: the team has a repository, hosted or linked. */
  hasRepository: boolean
  /** #EXP-2175: a repository holds code (`repositories.hasCode`). */
  hasPushedCode: boolean
  /** #EXP-2175: a synced device has its CI runner on. */
  hasRunner: boolean
  /** #EXP-2175: a team CI run succeeded. */
  hasGreenRun: boolean
  /** The viewer's GitHub lists an installed account, or a board has a repo. */
  githubInstalled: boolean
  /** The caller owns a desktop device. */
  hasDesktopDevice: boolean
  /** The caller owns a server (CLI daemon) device. */
  hasServerDevice: boolean
  /** A chat in the team (an agent's or an app editor's is none). */
  hasCodingSession: boolean
  /** More than one member, or an invite row. */
  hasInvitedTeam: boolean
  /** An MCP OAuth grant or a personal API key. */
  mcpConnected: boolean
  /** A feedback widget exists (owner-only signal). */
  hasWidget: boolean
}

export interface GettingStartedPermissions {
  canManageMembers: boolean
  canManageWidgets: boolean
}

export type GettingStartedPlatform = `pointer` | `phone`

export interface GettingStartedEntry {
  key: GettingStartedStepKey
  done: boolean
  /** What a click runs (`add-device` while a device-needing step has none). */
  target: GettingStartedTarget
  /** The first open core step: the expanded row. */
  next: boolean
  /** The path's open steps, open optional setup, or folded as done. */
  group: GettingStartedGroup
}

export type GettingStartedGroup = `path` | `optional` | `done`
/** #EXP-2973: the real work that finished the path. */
export type GettingStartedWork = `session` | `issue`

export interface GettingStartedState {
  /** In display order: path, optional, done. */
  entries: GettingStartedEntry[]
  /** What the block leads with once the path is finished. */
  work: GettingStartedWork | null
  done: number
  total: number
  /** `{done} of {total}` over the core steps (empty without any). */
  progress: string
  /** Every visible step but GitHub is done: the block and the entry go away. */
  complete: boolean
}

export interface GettingStartedStep {
  key: GettingStartedStepKey
  title: string
  icon: string
  target: GettingStartedTarget
  needsDevice?: boolean
  needsRepository?: boolean
  needsRunner?: boolean
  /** #EXP-2973: opens Create a board for an owner, hidden for others. */
  needsBoard?: boolean
  /** #EXP-2973: a step of the path (the only counted ones). */
  core?: boolean
  /** Never counted in `complete` (#EXP-2175: GitHub). */
  optional?: boolean
  visibleWhen?: keyof GettingStartedPermissions
  phones: boolean
  /** Signal names OR'd together (`hasDesktopDevice || hasServerDevice`). */
  doneWhen: string
}

export const GETTING_STARTED_STEPS = spec.steps as readonly GettingStartedStep[]

/** `doneWhen` is a disjunction of signal names: the fixture's own words. */
function isDone(step: GettingStartedStep, signals: GettingStartedSignals) {
  return step.doneWhen
    .split(`||`)
    .some((name) => signals[name.trim() as keyof GettingStartedSignals] === true)
}

export function formatGettingStartedProgress(done: number, total: number) {
  return spec.progress
    .replace(`{done}`, String(done))
    .replace(`{total}`, String(total))
}

/** A step's click: the device step first, then New repository, then the
 *  device step again for its runner switch. */
function targetOf(
  step: GettingStartedStep,
  signals: GettingStartedSignals,
  hasDevice: boolean
): GettingStartedTarget {
  if (step.needsBoard && !signals.hasBoard) return `create-board`
  if (step.needsDevice && !hasDevice) return `add-device`
  if (step.needsRepository && !signals.hasRepository) return `new-repository`
  if (step.needsRunner && !signals.hasRunner) return `add-device`
  return step.target
}

export function deriveGettingStarted(
  signals: GettingStartedSignals,
  permissions: GettingStartedPermissions,
  platform: GettingStartedPlatform
): GettingStartedState {
  const hasDevice = signals.hasDesktopDevice || signals.hasServerDevice
  const allowed = (step: GettingStartedStep) =>
    step.visibleWhen === undefined || permissions[step.visibleWhen]
  const canCreateBoard = allowed(GETTING_STARTED_STEPS.find((step) => step.key === `board`)!)
  const visible = GETTING_STARTED_STEPS.filter(
    (step) =>
      (platform === `pointer` || step.phones) &&
      allowed(step) &&
      (!step.needsBoard || signals.hasBoard || canCreateBoard)
  )
  const work: GettingStartedWork | null = signals.hasCodingSession
    ? `session`
    : signals.hasIssue
      ? `issue`
      : null
  const groups: Record<GettingStartedGroup, GettingStartedEntry[]> = { path: [], optional: [], done: [] }
  for (const step of visible) {
    const done = isDone(step, signals)
    // A session finished the path: there is no first issue to show as done.
    if (step.key === `issue` && done && !signals.hasIssue) continue
    const group = done ? `done` : step.core && work === null ? `path` : `optional`
    groups[group].push({
      key: step.key,
      done,
      target: targetOf(step, signals, hasDevice),
      next: group === `path` && groups.path.length === 0,
      group,
    })
  }
  const core = visible.filter((step) => step.core)
  const total = core.length
  const done = work === null ? core.filter((step) => isDone(step, signals)).length : total
  const required = visible.filter((step) => !step.optional)
  return {
    entries: [...groups.path, ...groups.optional, ...groups.done],
    work,
    done,
    total,
    progress: total === 0 ? `` : formatGettingStartedProgress(done, total),
    complete: required.length > 0 && required.every((step) => isDone(step, signals)),
  }
}

/** #EXP-2175 (`push`): the Push your code dialog's commands. */
export function pushCommands(team: string, fullName: string, branch: string): string {
  const name = fullName.slice(fullName.lastIndexOf(`/`) + 1)
  return spec.push.commands
    .map((line) =>
      line.replace(`{team}`, team).replace(`{repository}`, name).replace(`{branch}`, branch)
    )
    .join(`\n`)
}
