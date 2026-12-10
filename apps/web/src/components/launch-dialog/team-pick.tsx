// #EXP-1715 (composer-menu.json `teamsPick`): the Assistant's Teams pick,
// which teams a turn may touch; #EXP-2249 (`teamsPick.scopePill`): picked in
// THE scope pill of the composer's controls row (`TeamScopePill`). Nothing
// picked = every team (null). #EXP-2321 (scope-picker.json `multiPick`): the
// pill is the ONE place the pick shows (no chip row); its picker stays open
// while toggling.
import type { ScopeDefault, ScopeEntry, ScopeReason } from "@exp/domain-contract/scope-picker"
import { ScopePicker } from "@/components/scope-picker"

export interface PickTeam {
  id: string
  name: string
  iconUrl: string | null
}

/** #EXP-2122 (`plainCases`): a plain root's pick: its own team always, the
 *  others from the composer's `picked` (null = untouched: the stored ones);
 *  `scope` = the next send's `scopeTeamIds` (undefined = left out). */
export function plainTeamsPick(input: {
  own: string
  stored: readonly string[] | null
  picked: readonly string[] | null
  teams: readonly { id: string }[]
}): { shown: string[]; scope: string[] | null | undefined } {
  const ordered = (ids: readonly string[]) =>
    input.teams.filter((team) => team.id !== input.own && ids.includes(team.id)).map((team) => team.id)
  const stored = ordered(input.stored ?? [])
  const others = input.picked === null ? stored : ordered(input.picked)
  return {
    shown: input.teams.filter((team) => team.id === input.own || others.includes(team.id)).map((team) => team.id),
    scope: others.join(`,`) === stored.join(`,`) ? undefined : others.length > 0 ? others : null,
  }
}

/** Who the pick belongs to: the Assistant, a plain root (`own` = its own
 *  team), or Home's plain chat. */
export type TeamPickOwner = { kind: `assistant` } | { kind: `root`; own: string } | { kind: `home` }

/** The Teams pick of a composer (the viewer's Assistant, a plain chat). */
export interface ComposerTeamsBinding {
  teams: readonly PickTeam[]
  /** null = every team; [] = none yet (Home's new chat with no default). */
  picked: readonly string[] | null
  onChange: (next: string[] | null) => void
  owner: TeamPickOwner
  /** The team Only this team targets: the route's (the Assistant); a plain
   *  root's own team. Unset = none. */
  current?: string | null
  /** Home's new chat: ONE team, what it defaulted to and why. */
  single?: {
    resolved: ScopeDefault | null
    recents: readonly ScopeEntry[]
    reason: ScopeReason | null
    /** Counts the cues that moved it (#EXP-2273). */
    flash: number
  }
}

/** THE scope pill, right of the "+": one team in Home's new chat, checkboxes
 *  in an existing plain chat (its own team stays checked) and the Assistant's. */
export function TeamScopePill({ pick, disabled, subtle, readOnly }: { pick: ComposerTeamsBinding; disabled?: boolean; subtle?: boolean; readOnly?: boolean }) {
  const { teams, picked, onChange, single, owner } = pick
  if (teams.length < 2) return null
  const shared = { mode: `team` as const, teams, disabled, subtle, readOnly, className: subtle ? `max-w-48 md:max-w-64` : `max-w-28 md:max-w-56` }
  if (single) {
    return (
      <ScopePicker
        {...shared}
        value={{ teamId: picked?.[0] ?? null, boardId: null, teamIds: null }}
        resolved={single.resolved}
        recents={single.recents}
        reason={single.reason}
        flash={single.flash}
        onPick={(option) => onChange([option.team])}
      />
    )
  }
  return (
    <ScopePicker
      {...shared}
      multi
      value={{ teamId: null, boardId: null, teamIds: picked === null ? null : [...picked] }}
      // The last checked team (and a plain root's own) stays: scopeMultiToggle.
      onToggle={onChange}
      current={owner.kind === `root` ? owner.own : (pick.current ?? null)}
      locked={owner.kind === `root` ? owner.own : null}
    />
  )
}
