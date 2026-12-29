import { createContext, useContext, useEffect, useMemo, useState } from "react"
import { and, eq, isNull, useLiveQuery } from "@tanstack/react-db"
import {
  ciRunCollection,
  deviceCollection,
  issueCollection,
  repositoryCollection,
  sessionCollection,
} from "@/lib/collections"
import { hasDesktopApp } from "@exp/domain-contract/desktop-app"
import { listedDevices } from "@/lib/steer-devices"
import { trpc } from "@/lib/trpc-client"
import { useIsMobile } from "@exp/ui"
import { useSession } from "@/hooks/use-session"
import { useSessionTitles, type SessionRow } from "@/hooks/use-session-tree"
import {
  useTeamBoards,
  useTeamInvites,
  useTeamUsers,
} from "@/hooks/use-team-data"
import {
  useTeamPermissions,
  type TeamPermissions,
} from "@/hooks/use-team-permissions"
import {
  deriveGettingStarted,
  type GettingStartedEntry,
  type GettingStartedSignals,
  type GettingStartedWork,
} from "@/components/getting-started/getting-started-model"
import type { Device, Issue, Team } from "@/db/schema"

export interface GettingStartedProgress {
  /** Some signal source has not answered yet — render neutral / stay hidden. */
  loading: boolean
  signals: GettingStartedSignals
  permissions: TeamPermissions
  entries: GettingStartedEntry[]
  /** #EXP-2973: the work that finished the path. */
  work: GettingStartedWork | null
  done: number
  total: number
  /** `{done} of {total}` (getting-started.json). */
  progress: string
  /**
   * EXP-548: every visible step is done (never true while loading). The
   * sidebar entry and the block hide on this — there is no dismissal.
   */
  complete: boolean
}

// One instance per team layout (`GettingStartedProgressProvider` in
// `t/$teamSlug/route.tsx`): the sidebar entry's dialog, the empty-board
// block and the Agent home's block all read the same answer, so the one-shots fire once per team, not
// once per consumer.
const GettingStartedProgressContext =
  createContext<GettingStartedProgress | null>(null)

export const GettingStartedProgressProvider =
  GettingStartedProgressContext.Provider

export function useGettingStartedProgressContext(): GettingStartedProgress {
  const value = useContext(GettingStartedProgressContext)
  if (!value) {
    throw new Error(
      `useGettingStartedProgressContext must be used inside GettingStartedProgressProvider`
    )
  }
  return value
}

// Signal gathering for Getting started (EXP-141, EXP-1270: the eight steps of
// getting-started.json). Live signals come from Electric (boards, coding
// sessions, devices); the rest are one-shot
// tRPC queries fired on mount (httpBatchLink — imperative .query(), the
// repositories-section convention). Deliberately NEVER calls
// repositories.list here: that procedure heals default branches against
// GitHub per call — far too heavy for a checklist.
export function useGettingStartedProgress(
  team: Team | null | undefined
): GettingStartedProgress {
  const { data: session } = useSession()
  const { members } = useTeamUsers(team?.id)
  const invites = useTeamInvites(team?.id)
  const permissions = useTeamPermissions(team)
  const teamId = team?.id

  // Same contract as useSettingsPage (settings/-shared.tsx): permissions are
  // transiently all-false until the user's own member row has synced, so
  // nothing permission-gated may fire before `resolved`.
  const currentUserId = session?.user?.id
  const resolved = Boolean(
    team &&
      currentUserId &&
      members.some((member) => member.userId === currentUserId)
  )

  const boards = useTeamBoards(teamId)
  const liveBoards = useMemo(
    () => boards.filter((board) => !board.deletedAt),
    [boards]
  )

  // Lean existence query: has the team started any chat yet (#EXP-2973: an
  // agent's own conversation and an app's editor are none).
  const { data: sessionRows, isReady: sessionsReady } = useLiveQuery(
    (query) =>
      teamId
        ? query
            .from({ sessions: sessionCollection })
            .where(({ sessions }) =>
              and(eq(sessions.teamId, teamId), isNull(sessions.parentId), isNull(sessions.agentId), isNull(sessions.appId))
            )
            // #EXP-2423: the id alone, so an agent streaming into a
            // session's digest never re-derives the steps.
            .select(({ sessions }) => ({ id: sessions.id }))
        : undefined
  )

  // #EXP-2973: has the team an issue yet.
  const { data: issueRows, isReady: issuesReady } = useLiveQuery(
    (query) =>
      teamId
        ? query
            .from({ issues: issueCollection })
            .where(({ issues }) => eq(issues.teamId, teamId))
            .select(({ issues }) => ({ id: issues.id }))
        : undefined
  )
  const hasIssue = (issueRows ?? []).length > 0

  // #EXP-2175: the team's repositories (hosted or linked) and its green runs.
  const { data: repoRows, isReady: reposReady } = useLiveQuery(
    (query) =>
      teamId
        ? query
            .from({ r: repositoryCollection })
            .where(({ r }) => eq(r.teamId, teamId))
        : undefined
  )
  const { data: greenRuns } = useLiveQuery(
    (query) =>
      teamId
        ? query
            .from({ r: ciRunCollection })
            .where(({ r }) => and(eq(r.teamId, teamId), eq(r.state, `success`)))
        : undefined
  )

  // One-shot answers; null = not asked / not answered yet. Failures resolve
  // to false — these drive a checklist hint, not access control.
  const [githubInstalled, setGithubInstalled] = useState<boolean | null>(null)
  const [hasWidget, setHasWidget] = useState<boolean | null>(null)
  const [mcpConnected, setMcpConnected] = useState<boolean | null>(null)
  const [hasCode, setHasCode] = useState<boolean | null>(null)

  // Team-scoped answers must not leak across a team switch — the
  // sidebar keeps this hook mounted, and a stale `true` would flash the new
  // team's steps as done.
  useEffect(() => {
    setGithubInstalled(null)
    setHasWidget(null)
    setHasCode(null)
  }, [teamId])

  // #EXP-2175 (`push`): whether a repository holds code. Re-asked on focus:
  // the push happens in a terminal, the person comes back to the window.
  const repoCount = (repoRows ?? []).length
  useEffect(() => {
    if (!resolved || !teamId) return
    let cancelled = false
    const check = () => {
      trpc.repositories.hasCode
        .query({ teamId })
        .then((result) => {
          if (cancelled) return
          setHasCode(result.hasCode)
          if (result.hasCode) window.removeEventListener(`focus`, check)
        })
        .catch(() => {
          if (!cancelled) setHasCode(false)
        })
    }
    check()
    window.addEventListener(`focus`, check)
    return () => {
      cancelled = true
      window.removeEventListener(`focus`, check)
    }
  }, [resolved, teamId, repoCount])

  const isMember = permissions.isMember
  useEffect(() => {
    if (!resolved || !isMember || !teamId) return
    let cancelled = false
    const check = () => {
      trpc.integrations.github.status
        .query({ teamId })
        .then((status) => {
          if (cancelled) return
          // SLOP-7: the entry is done once the viewer's GitHub lists an
          // installed account (the team's repositories count too, below).
          setGithubInstalled(status.installed)
          // The listener only exists to catch not-installed → installed
          // (returning from the guided page's popup); once installed there
          // is nothing left to detect, so stop re-querying on every focus.
          if (status.installed) window.removeEventListener(`focus`, check)
        })
        .catch(() => {
          if (!cancelled) setGithubInstalled(false)
        })
    }
    check()
    // Re-detect when the user returns from the GitHub install/connect tab —
    // same window-focus convention as the repositories settings section.
    window.addEventListener(`focus`, check)
    return () => {
      cancelled = true
      window.removeEventListener(`focus`, check)
    }
  }, [resolved, isMember, teamId])

  // widgets.list is owner-only on the server — never fire it for members.
  const canManageWidgets = permissions.canManageWidgets
  useEffect(() => {
    if (!resolved || !canManageWidgets || !teamId) return
    let cancelled = false
    trpc.widgets.list
      .query({ teamId })
      .then((rows) => {
        if (!cancelled) setHasWidget(rows.length > 0)
      })
      .catch(() => {
        if (!cancelled) setHasWidget(false)
      })
    return () => {
      cancelled = true
    }
  }, [resolved, canManageWidgets, teamId])

  // User-level, team-independent. The synced devices shape already carries
  // the caller's own rows (EXP-481) — "installed the app / ran the server
  // one-liner in another window" arrives as a live insert, so the old
  // one-shot tRPC fetch + focus listener is gone (EXP-485).
  const { data: deviceRows } = useLiveQuery((query) =>
    query.from({ d: deviceCollection })
  )
  const deviceKinds = useMemo(() => {
    if (deviceRows === undefined || !currentUserId) return null
    const own = listedDevices(deviceRows as Device[]).filter(
      (device) => device.userId === currentUserId
    )
    return {
      desktop: own.some(hasDesktopApp),
      server: own.some((device) => device.kind === `server`),
      // #EXP-2175: any synced device (own or shared) runs CI.
      runner: listedDevices(deviceRows as Device[]).some(
        (device) => device.runner?.enabled === true
      ),
    }
  }, [deviceRows, currentUserId])

  // User-level, team-independent — fire immediately.
  useEffect(() => {
    let cancelled = false
    void Promise.allSettled([
      trpc.mcpGrants.hasAny.query(),
      trpc.users.listPersonalApiKeys.query(),
    ]).then(([grants, apiKeys]) => {
      if (cancelled) return
      const hasGrant = grants.status === `fulfilled` && grants.value.hasAny
      const hasKey =
        apiKeys.status === `fulfilled` && apiKeys.value.keys.length > 0
      setMcpConnected(hasGrant || hasKey)
    })
    return () => {
      cancelled = true
    }
  }, [])

  const signals: GettingStartedSignals = useMemo(
    () => ({
      hasBoard: liveBoards.length > 0,
      hasIssue,
      hasRepository: repoCount > 0,
      hasPushedCode: hasCode === true,
      hasRunner: deviceKinds?.runner === true,
      hasGreenRun: (greenRuns ?? []).length > 0,
      // A repo-backed board proves a teammate connected GitHub for the team:
      // the step is done for everyone, not only for whoever linked it.
      githubInstalled: githubInstalled === true,
      // `Add a device` is done by any desktop OR server device
      // (getting-started.json `doneWhen`).
      hasDesktopDevice: deviceKinds?.desktop === true,
      hasServerDevice: deviceKinds?.server === true,
      hasCodingSession: (sessionRows ?? []).length > 0,
      hasInvitedTeam: members.length > 1 || invites.length > 0,
      mcpConnected: mcpConnected === true,
      hasWidget: hasWidget === true,
    }),
    [
      deviceKinds,
      githubInstalled,
      members,
      invites,
      liveBoards,
      hasIssue,
      sessionRows,
      hasWidget,
      mcpConnected,
      repoCount,
      hasCode,
      greenRuns,
    ]
  )

  // Neutral until every signal source has answered — checks/locks that pop in
  // one by one read as state changes, not loading.
  const loading =
    !resolved ||
    !sessionsReady ||
    !issuesReady ||
    !reposReady ||
    hasCode === null ||
    githubInstalled === null ||
    deviceKinds === null ||
    (canManageWidgets && hasWidget === null) ||
    mcpConnected === null

  // A phone-width browser is a phone (#EXP-1676): `phones: false` steps go
  // there too, so every phone lists the same steps and count.
  const isMobile = useIsMobile()
  const state = useMemo(
    () =>
      deriveGettingStarted(
        signals,
        {
          canManageMembers: permissions.canManageMembers,
          canManageWidgets: permissions.canManageWidgets,
        },
        isMobile ? `phone` : `pointer`
      ),
    [signals, permissions.canManageMembers, permissions.canManageWidgets, isMobile]
  )

  return {
    loading,
    signals,
    permissions,
    ...state,
    complete: !loading && state.complete,
  }
}

export interface GettingStartedWorkItem {
  kind: GettingStartedWork
  /** null while the row or its title has not synced. */
  title: string | null
  open: { sessionId: string } | { boardId: string; identifier: string } | null
}

/** #EXP-2973: the team's FIRST session (or issue), the row the block leads
 *  with. Read only where the block is mounted. */
export function useGettingStartedWork(
  teamId: string,
  work: GettingStartedWork | null
): GettingStartedWorkItem | null {
  const { data: sessionRows } = useLiveQuery((query) =>
    work === `session`
      ? query
          .from({ sessions: sessionCollection })
          .where(({ sessions }) =>
            and(eq(sessions.teamId, teamId), isNull(sessions.parentId), isNull(sessions.agentId), isNull(sessions.appId))
          )
          .orderBy(({ sessions }) => sessions.createdAt)
          .orderBy(({ sessions }) => sessions.id)
          .limit(1)
      : undefined
  )
  const { data: issueRows } = useLiveQuery((query) =>
    work === `issue`
      ? query
          .from({ issues: issueCollection })
          .where(({ issues }) => eq(issues.teamId, teamId))
          .orderBy(({ issues }) => issues.createdAt)
          .orderBy(({ issues }) => issues.id)
          .limit(1)
      : undefined
  )
  const session = work === `session` ? ((sessionRows ?? [])[0] as SessionRow | undefined) : undefined
  const { titles } = useSessionTitles(session ? [session] : [])
  if (work === null) return null
  if (work === `session`) {
    return {
      kind: work,
      title: session ? (titles.get(session.id) ?? null) : null,
      open: session ? { sessionId: session.id } : null,
    }
  }
  const issue = (issueRows ?? [])[0] as Issue | undefined
  return {
    kind: work,
    title: issue?.title ?? null,
    open: issue ? { boardId: issue.boardId, identifier: issue.identifier } : null,
  }
}
