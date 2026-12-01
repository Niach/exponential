// #EXP-1715 (composer-menu.json `teamsPick`): the Assistant's Teams pick,
// which teams a turn may touch; #EXP-2249 (`teamsPick.scopePill`): picked in
// THE scope pill of the composer's controls row (`TeamScopePill`). Nothing
// picked = every team (null). While the pick is several teams but not all,
// they ride as the composer's removable pill chips too.
import type { ScopeDefault, ScopeEntry, ScopeReason } from "@exp/domain-contract/scope-picker"
import { ChipRemoveButton, cn, Pill, TeamAvatar } from "@exp/ui"
import { ScopePicker } from "@/components/scope-picker"

export interface PickTeam {
  id: string
  name: string
  iconUrl: string | null
}

/** A changed set back to the stored pick: every team = null; never none. */
export function nextTeamsPick(next: readonly string[], teams: readonly PickTeam[]): string[] | null {
  const kept = teams.filter((team) => next.includes(team.id)).map((team) => team.id)
  if (kept.length === 0 || kept.length === teams.length) return null
  return kept
}

/** Whether the pick rides as chips: a subset of the teams, and more than the
 *  one team the pill already names. */
export function teamPickShowsChips(picked: readonly string[] | null, teams: readonly PickTeam[]): boolean {
  if (picked === null) return false
  const chosen = teams.filter((team) => picked.includes(team.id)).length
  return chosen > 1 && chosen < teams.length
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

/** `removableCases`: the chips with an ×: never one that could only widen a
 *  plain chat's pick. */
export function removableTeamChips(owner: TeamPickOwner, chips: readonly string[]): string[] {
  if (owner.kind === `root`) return chips.filter((id) => id !== owner.own)
  if (owner.kind === `home` && chips.length === 1) return []
  return [...chips]
}

/** The Teams pick of a composer (the viewer's Assistant, a plain chat). */
export interface ComposerTeamsBinding {
  teams: readonly PickTeam[]
  /** null = every team; [] = none yet (Home's new chat with no default). */
  picked: readonly string[] | null
  onChange: (next: string[] | null) => void
  owner: TeamPickOwner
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
export function TeamScopePill({ pick, disabled }: { pick: ComposerTeamsBinding; disabled?: boolean }) {
  const { teams, picked, onChange, single } = pick
  if (teams.length < 2) return null
  const shared = { mode: `team` as const, teams, disabled, className: `max-w-28 md:max-w-56` }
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
      // The last checked team stays: a turn always touches one.
      onToggle={(next) => next.length > 0 && onChange(nextTeamsPick(next, teams))}
    />
  )
}

/** The picked teams as the composer's chips (a subset only). */
export function TeamPickChips({
  teams,
  picked,
  onChange,
  owner,
  disabled,
}: {
  teams: readonly PickTeam[]
  picked: readonly string[] | null
  onChange: (next: string[] | null) => void
  owner: TeamPickOwner
  disabled?: boolean
}) {
  if (picked === null || !teamPickShowsChips(picked, teams)) return null
  const chosen = teams.filter((team) => picked.includes(team.id))
  const removable = removableTeamChips(
    owner,
    chosen.map((team) => team.id)
  )
  return (
    <>
      {chosen.map((team) => (
        <Pill
          key={team.id}
          size="sm"
          mode="readonly"
          className={cn(`max-w-[16rem]`, removable.includes(team.id) && `pr-1`)}
          data-testid={`agent-composer-chip-team-${team.id}`}
          title={team.name}
        >
          <TeamAvatar iconUrl={team.iconUrl} size={12} />
          <span className="min-w-0 truncate">{team.name}</span>
          {removable.includes(team.id) && (
            <ChipRemoveButton
              label={`Remove ${team.name}`}
              testId={`agent-composer-chip-team-${team.id}-remove`}
              disabled={disabled}
              onRemove={() =>
                onChange(
                  chosen.length === 1 ? null : nextTeamsPick(chosen.filter((row) => row.id !== team.id).map((row) => row.id), teams)
                )
              }
            />
          )}
        </Pill>
      ))}
    </>
  )
}
