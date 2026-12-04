import {
  resumeStep,
  setupEntry,
  setupSteps,
  type SetupEntry,
  type SetupStep,
} from "@exp/domain-contract/team-setup"

// #EXP-2277 (team-setup.json ENTRIES + RESUME): which flow `/onboarding`
// runs and where it starts, as plain data so the route stays a resolver.
// `?entry=new&from=<teamId>` = a New team (never derived); `?step=` is the
// shots pipeline's capture hook (`invite` = the people step, its older name).

export type OnboardingSearch = {
  step?: `invite` | `people` | `devices`
  entry?: `new`
  from?: string
}

export function parseOnboardingSearch(search: Record<string, unknown>): OnboardingSearch {
  const step = search.step === `invite` || search.step === `people` || search.step === `devices` ? search.step : undefined
  const entry = search.entry === `new` ? (`new` as const) : undefined
  const from = typeof search.from === `string` && search.from ? search.from : undefined
  return { step, entry, from }
}

/** The capture hook's step (`invite` = people). */
export function captureStep(step: OnboardingSearch[`step`]): SetupStep | undefined {
  if (!step) return undefined
  return step === `invite` ? `people` : step
}

export type ResumeSignals = {
  /** The person owns the team the route resolved. */
  ownsTeam: boolean
  hasBoard: boolean
  /** A pending invite or another member. */
  hasPeople: boolean
  /** One of the person's devices is shared with the team. */
  sharedDevice: boolean
  /** The person owns any device. */
  ownsDevice: boolean
}

export type OnboardingStart =
  | { kind: `invite`; token: string }
  | { kind: `team`; slug: string }
  | { kind: `wizard`; entry: SetupEntry; step: SetupStep }

/** The route's decision once its signals are in. `team` = teams.getDefault
 *  (null = none); `signals` only matter with a team. */
export function onboardingStart(input: {
  search: OnboardingSearch
  pendingInvite: string | null
  onboarded: boolean
  team: { slug: string } | null
  signals: ResumeSignals | null
}): OnboardingStart {
  const capture = captureStep(input.search.step)
  if (input.search.entry === `new`) {
    return { kind: `wizard`, entry: `newTeam`, step: setupSteps(`newTeam`)[0] }
  }
  const decided = setupEntry({
    pendingInvite: input.pendingInvite !== null,
    hasTeam: input.team !== null,
    ownsTeam: input.signals?.ownsTeam ?? false,
    onboarded: input.onboarded,
  })
  if (decided === `join` && input.pendingInvite) return { kind: `invite`, token: input.pendingInvite }
  if (decided === `none`) return { kind: `team`, slug: input.team!.slug }
  if (!input.team) return { kind: `wizard`, entry: decided, step: setupSteps(decided)[0] }
  const s = input.signals
  const step = resumeStep(decided, {
    hasBoard: s?.hasBoard ?? false,
    hasPeople: s?.hasPeople ?? false,
    hasDevices: (s?.sharedDevice ?? false) || (decided === `first` && (s?.ownsDevice ?? false)),
  })
  return { kind: `wizard`, entry: decided, step: capture && setupSteps(decided).includes(capture) ? capture : step }
}
