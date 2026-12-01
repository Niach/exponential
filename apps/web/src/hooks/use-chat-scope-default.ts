import { useMemo, useRef } from "react"
import { eq, useLiveQuery } from "@tanstack/react-db"
import {
  resolveScopeDefault,
  scopeRepositoryCue,
  scopeTextCues,
  type ScopeDefault,
  type ScopeEntry,
  type ScopeRepository,
  type ScopeResolveInput,
} from "@exp/domain-contract/scope-picker"
import { useLiveScope } from "@/hooks/use-live-scope"
import { useScopeRepositories } from "@/hooks/use-scope-repositories"
import { useBoardsForTeams } from "@/hooks/use-team-data"
import { deviceWorktreeCollection, sessionCollection } from "@/lib/collections"
import { readScopeActivity, readScopeIssues, readScopeRecents } from "@/lib/scope-recents"
import { scopeWorld } from "@/lib/scope-world"

const NO_IDS: string[] = []
const NO_REPOSITORIES: ScopeRepository[] = []

// #EXP-2249 (scope-picker.json `resolveScopeDefault`, mode `team`, surface
// `chat`): a new chat's team, resolved once the composer opens (its sessions
// synced), then fixed: activity that syncs later never moves it. #EXP-2273: a
// cue in what is written (or picked) does.
export function useChatScopeDefault({
  me,
  teams,
  text = ``,
  repositoryId = null,
  deviceRowId = null,
  picked = false,
}: {
  me: string | null
  /** Home's member teams; null = the composer has one team. */
  teams: readonly { id: string; name: string }[] | null
  text?: string
  /** The repository picked by hand. */
  repositoryId?: string | null
  /** The `devices` row of the device picked by hand. */
  deviceRowId?: string | null
  /** A hand pick, a picked subject or a send in flight. */
  picked?: boolean
}): { resolved: ScopeDefault | null; recents: ScopeEntry[]; flash: number } {
  const latched = useRef<ScopeDefault | null>(null)
  const recents = useMemo(() => readScopeRecents(me, `chat`), [me])
  const { data: own, isReady } = useLiveQuery((query) =>
    teams && me ? query.from({ scopeSessions: sessionCollection }).where(({ scopeSessions }) => eq(scopeSessions.userId, me)) : undefined
  )
  const key = teams?.map((team) => team.id).join(`,`) ?? null
  const teamIds = useMemo(() => (key ? key.split(`,`) : NO_IDS), [key])
  const { boards } = useBoardsForTeams(teamIds)
  const resolve = (cues?: ScopeResolveInput[`cues`], repositories?: ScopeResolveInput[`repositories`]) =>
    resolveScopeDefault({
      ...scopeWorld(teams ?? [], cues ? boards : [], readScopeActivity(me)),
      mode: `team`,
      surface: `chat`,
      recents,
      cues,
      issues: cues?.issueRefs ? readScopeIssues(cues.issueRefs) : undefined,
      repositories,
    })
  const opened = useMemo(() => {
    if (!teams) return null
    const held = latched.current
    if (held && teams.some((team) => team.id === held.teamId)) return held
    const next = resolve()
    if (next.teamId !== null && isReady) latched.current = next
    return next
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, me, recents, own, isReady])

  const textCues = useMemo(() => scopeTextCues(text), [text])
  const { data: worktrees } = useLiveQuery(
    (query) =>
      deviceRowId
        ? query
            .from({ scopeWorktrees: deviceWorktreeCollection })
            .where(({ scopeWorktrees }) => eq(scopeWorktrees.deviceRowId, deviceRowId))
        : undefined
  )
  const deviceRepositories = ((worktrees ?? []) as { repoFullName: string }[]).map((row) => row.repoFullName)
  const repositories =
    useScopeRepositories(
      teamIds,
      teams !== null && Boolean(textCues.url || repositoryId || (deviceRowId && deviceRepositories.length > 0))
    ) ?? NO_REPOSITORIES
  const repositoryCue = scopeRepositoryCue({ picked: repositoryId, deviceRepositories: deviceRowId ? deviceRepositories : [], repositories })
  const cueKey = JSON.stringify([textCues, repositoryCue])
  const fresh = useMemo(() => {
    const cued = textCues.issueRefs.length > 0 || textCues.url !== null || repositoryCue !== null
    if (!teams || !opened || !cued) return opened
    return resolve({ ...textCues, repositoryId: repositoryCue }, repositories)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cueKey, opened, boards, repositories])
  const live = useLiveScope({ opened, fresh, picked })
  return { resolved: live.scope && teams ? live.scope : opened, recents, flash: live.flash }
}
