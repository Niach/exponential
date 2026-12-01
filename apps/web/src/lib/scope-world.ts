import {
  resolveScopeDefault,
  type ScopeDefault,
  type ScopeEntry,
  type ScopeResolveInput,
  type ScopeWorld,
} from "@exp/domain-contract/scope-picker"
import type { Board, Team } from "@/db/schema"
import { readScopeActivity, readScopeRecents } from "@/lib/scope-recents"
import { newDraftNavigation } from "@/lib/issue-draft-page"

// #EXP-2249: the synced rows as scope-picker.json's `world`.

export type ScopeTeamRow = Pick<Team, `id` | `name`> & { slug?: string; iconUrl?: string | null }
export type ScopeBoardRow = Pick<Board, `id` | `teamId` | `name` | `prefix` | `sortOrder`> & {
  slug?: string
  icon?: string | null
  color?: string | null
  repositoryId?: string | null
}

/** `teams` in sidebar order, `boards` in canonical order. */
export function scopeWorld(
  teams: readonly ScopeTeamRow[],
  boards: readonly ScopeBoardRow[],
  activity?: ReadonlyMap<string, string>
): ScopeWorld {
  return {
    teams: teams.map((team) => ({ id: team.id, name: team.name, lastActivityAt: activity?.get(team.id) ?? null })),
    boards: boards.map((board) => ({
      id: board.id,
      teamId: board.teamId,
      name: board.name,
      prefix: board.prefix,
      sortOrder: board.sortOrder ?? Number.MAX_SAFE_INTEGER,
      icon: board.icon ?? null,
      repositoryId: board.repositoryId ?? null,
    })),
  }
}

/** Where a new issue goes: THE resolver over what is synced right now. */
export function resolveIssueScope(input: {
  me: string | null | undefined
  surface: `issue` | `share`
  teams: readonly (ScopeTeamRow & { slug: string })[]
  boards: readonly (ScopeBoardRow & { slug: string })[]
  context?: ScopeResolveInput[`context`]
  cues?: ScopeResolveInput[`cues`]
  issues?: ScopeResolveInput[`issues`]
  repositories?: ScopeResolveInput[`repositories`]
}): { resolved: ScopeDefault; recents: ScopeEntry[] } {
  const recents = readScopeRecents(input.me, input.surface, input)
  const resolved = resolveScopeDefault({
    ...scopeWorld(input.teams, input.boards, readScopeActivity(input.me)),
    mode: `teamBoard`,
    surface: input.surface,
    context: input.context,
    cues: input.cues,
    issues: input.issues,
    repositories: input.repositories,
    recents,
  })
  return { resolved, recents }
}

/** The "New issue" of a screen (the sidebar's, the phones' New): the board or
 *  team on screen, else the resolver's; null = no board anywhere. */
export function newIssueNavigation(input: {
  me: string | null | undefined
  teams: readonly (ScopeTeamRow & { slug: string })[]
  boards: readonly (ScopeBoardRow & { slug: string })[]
  onScreen: { teamSlug?: string; boardSlug?: string }
  from?: string
}): ReturnType<typeof newDraftNavigation> | null {
  const team = input.teams.find((row) => row.slug === input.onScreen.teamSlug)
  const board = input.boards.find((row) => row.teamId === team?.id && row.slug === input.onScreen.boardSlug)
  const { resolved } = resolveIssueScope({
    ...input,
    surface: `issue`,
    context: { boardId: board?.id, teamId: team?.id },
  })
  const target = input.teams.find((row) => row.id === resolved.teamId)
  if (target && resolved.boardId) {
    // Only the context travels: the page resolves the rest again, so its pill
    // can say why (last used, most active).
    return newDraftNavigation({
      teamSlug: target.slug,
      ...(resolved.reason === `context` ? { boardId: resolved.boardId } : { resolve: true }),
      from: input.from,
    })
  }
  // No default: the page opens on no board at all ("Choose board").
  const host = input.teams.find((row) => input.boards.some((b) => b.teamId === row.id))
  return host ? newDraftNavigation({ teamSlug: host.slug, resolve: true, from: input.from }) : null
}

/** The `#IDENT`s of a text (cue:issue). */
export function scopeIssueRefs(text: string): string[] {
  return [...text.matchAll(/#([A-Za-z][A-Za-z0-9]*-\d+)/g)].map((match) => match[1]!)
}

/** A share's link (cue:url): its url, else the text's first GitHub one. */
export function scopeShareUrl(share: { url: string; text: string }): string | null {
  return share.url.trim() || (share.text.match(/https?:\/\/(?:www\.)?github\.com\/\S+/i)?.[0] ?? null)
}
