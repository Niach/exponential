import spec from "@exp/domain-contract/fixtures-runtime/getting-started.json"

// EXP-1270 (EXP-1259 D6): the pure Getting started model, replayed ×4 off
// `packages/domain-contract/fixtures/getting-started.json` (desktop
// getting_started.rs, iOS GettingStartedProgress.swift, Android
// GettingStartedModel.kt) — no React. The hook
// (`use-getting-started-progress`) gathers the signals; this derives the ONE
// list of rows: the steps in the fixture's order (#EXP-2175: GitHub last and optional), the first open one NEXT,
// done ones keep their check and stay clickable, no locked state (a step
// needing a device opens the device step until there is one), owner-only
// steps hidden from members, `phones: false` steps hidden on the phones.

export type GettingStartedStepKey =
  | `board`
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
  /** Any coding_sessions row in the team. */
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
  /** The first step not done: the expanded row. */
  next: boolean
}

export interface GettingStartedState {
  entries: GettingStartedEntry[]
  done: number
  total: number
  /** `{done} of {total}`. */
  progress: string
  /** Every visible step is done: the block and the entry go away. */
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
  /** Listed, never next, never counted (#EXP-2175: GitHub). */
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
  const visible = GETTING_STARTED_STEPS.filter(
    (step) =>
      (platform === `pointer` || step.phones) &&
      (step.visibleWhen === undefined || permissions[step.visibleWhen])
  )
  let nextTaken = false
  const entries = visible.map((step): GettingStartedEntry => {
    const done = isDone(step, signals)
    const next = !done && !nextTaken && !step.optional
    if (next) nextTaken = true
    return { key: step.key, done, target: targetOf(step, signals, hasDevice), next }
  })
  const counted = entries.filter((_, index) => !visible[index]!.optional)
  const done = counted.filter((entry) => entry.done).length
  const total = counted.length
  return {
    entries,
    done,
    total,
    progress: formatGettingStartedProgress(done, total),
    complete: total > 0 && done === total,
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
