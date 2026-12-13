// #EXP-2443 (waits.json): THE "Waiting on" view on the web. The rows are
// resolved LIVE from the synced sessions, PRs and issues (`waitsView`), the
// sheet body + footer are ONE genUI surface (`waitsSurface`) painted by the
// core catalog like ×4, and its events land here.

import { useSessionRowsLoad } from "@/lib/session-children"
import { useCallback, useMemo, useRef, useState, type ReactNode } from "react"
import { useLiveQuery, inArray } from "@tanstack/react-db"
import { useNavigate } from "@tanstack/react-router"
import type { SurfaceActionEvent } from "@exponential_app/eui-react"
import { DockSheetBody, DockSheetFooter } from "@exp/ui"
import {
  waitsSurface,
  waitsView,
  WAITS,
  type WaitSectionKind,
  type WaitSessionState,
  type WaitsInput,
  type WaitsView,
} from "@exp/domain-contract/waits"
import type { SessionWatchingJson } from "@exp/db-schema"
import { CiSurface } from "@/components/ci/ci-surface"
import { issueCollection, issueStatusCollection, pullRequestCollection, sessionCollection, sessionIssueCollection } from "@/lib/collections"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { appLinkPath, classifyAppLink } from "@/lib/app-link"
import { trpc } from "@/lib/trpc-client"
import { useSessionTitles } from "@/hooks/use-session-tree"
import { buildStatusOptions, defaultStatusOptions, resolveIssueStatus } from "@/lib/team-statuses"
import type { IssueStatusRow } from "@/db/schema"
import type { PullRequestRow, SessionRow } from "@/lib/session-tree"

type IssueRow = { id: string; identifier: string; title: string; status: string; statusId?: string | null; teamId: string }
type LinkRow = { sessionId: string; issueId: string; sortOrder: number }

const iso = (value: Date | string | null | undefined): string | null =>
  value ? (value instanceof Date ? value.toISOString() : value) : null

/** A session's live state for the waits (waits.json `sessions[].state`). */
export function waitSessionState(row: Pick<SessionRow, `status` | `needsInput` | `busy`>): WaitSessionState {
  if (row.status === `ended`) return `ended`
  if (row.needsInput) return `needs_input`
  return row.busy ? `working` : `idle`
}

/** `16:30` today, else `Dec 5, 09:00`, in the viewer's own time. */
export function waitTimeLabel(at: string, now: number): string {
  const date = new Date(at)
  const time = date.toLocaleTimeString(undefined, { hour: `2-digit`, minute: `2-digit` })
  return date.toDateString() === new Date(now).toDateString()
    ? time
    : `${date.toLocaleDateString(undefined, { month: `short`, day: `numeric` })}, ${time}`
}

/** The view over `watching`, the subjects read from the synced collections. */
export function useWaits(
  session: Pick<SessionRow, `id` | `teamId`>,
  watching: readonly SessionWatchingJson[],
  now: number
): {
  view: WaitsView | null
  renderSheet: (close: () => void, compact?: boolean) => ReactNode
} {
  const navigate = useNavigate()
  // Optimistic Stop: the rows leave at once, a refusal brings them back.
  const [stopped, setStopped] = useState<ReadonlySet<string>>(new Set())
  const [query, setQuery] = useState(``)
  const [expanded, setExpanded] = useState<readonly WaitSectionKind[]>([])
  const watches = useMemo(() => watching.filter((watch) => !stopped.has(watch.id)), [watching, stopped])
  const ids = (kind: (k: SessionWatchingJson[`kind`]) => boolean) =>
    [...new Set(watches.filter((w) => kind(w.kind) && w.subjectId).map((w) => w.subjectId!))].sort()
  const sessionIds = ids((k) => k === `session`)
  const prIds = ids((k) => k === `pr_checks` || k === `pr_closed`)
  const issueIds = ids((k) => k === `issue_status`)
  // #EXP-2744: a watched child that ended loads on demand.
  useSessionRowsLoad(sessionIds)
  const { data: sessionRows } = useLiveQuery(
    (q) => (sessionIds.length > 0 ? q.from({ s: sessionCollection }).where(({ s }) => inArray(s.id, sessionIds)) : undefined)
  )
  const { data: links } = useLiveQuery(
    (q) => (sessionIds.length > 0 ? q.from({ l: sessionIssueCollection }).where(({ l }) => inArray(l.sessionId, sessionIds)) : undefined)
  )
  const linkedIssueIds = useMemo(() => [...new Set(((links ?? []) as LinkRow[]).map((l) => l.issueId))].sort(), [links])
  const allIssueIds = useMemo(() => [...new Set([...issueIds, ...linkedIssueIds])].sort(), [issueIds.join(`,`), linkedIssueIds]) // eslint-disable-line react-hooks/exhaustive-deps
  const { data: issueRows } = useLiveQuery(
    (q) => (allIssueIds.length > 0 ? q.from({ i: issueCollection }).where(({ i }) => inArray(i.id, allIssueIds)) : undefined)
  )
  const { data: prRows } = useLiveQuery(
    (q) => (prIds.length > 0 ? q.from({ p: pullRequestCollection }).where(({ p }) => inArray(p.id, prIds)) : undefined)
  )
  const sessions = (sessionRows ?? []) as SessionRow[]
  const { titles } = useSessionTitles(sessions)
  // #EXP-2462: a watched issue's status reads ITS OWN team's statuses (an
  // Assistant watches issues of every scope team).
  const issueTeamIds = useMemo(
    () => [...new Set(((issueRows ?? []) as IssueRow[]).filter((issue) => issueIds.includes(issue.id)).map((issue) => issue.teamId))].sort(),
    [issueRows, issueIds.join(`,`)] // eslint-disable-line react-hooks/exhaustive-deps
  )
  const { data: statusRows } = useLiveQuery((q) =>
    issueTeamIds.length > 0 ? q.from({ st: issueStatusCollection }).where(({ st }) => inArray(st.teamId, issueTeamIds)) : undefined
  )
  const statuses = useMemo(() => {
    const byTeam = new Map<string, IssueStatusRow[]>()
    for (const row of (statusRows ?? []) as IssueStatusRow[]) byTeam.set(row.teamId, [...(byTeam.get(row.teamId) ?? []), row])
    const options = new Map([...byTeam].map(([teamId, rows]) => [teamId, buildStatusOptions(rows)]))
    return (issue: IssueRow) => {
      const own = options.get(issue.teamId) ?? defaultStatusOptions()
      return resolveIssueStatus(issue as never, own, new Map(own.map((option) => [option.id, option])))
    }
  }, [statusRows])

  const input = useMemo<WaitsInput>(() => {
    const issuesById = new Map(((issueRows ?? []) as IssueRow[]).map((issue) => [issue.id, issue]))
    const firstIssue = new Map<string, string>()
    for (const link of [...((links ?? []) as LinkRow[])].sort((a, b) => a.sortOrder - b.sortOrder)) {
      const issue = issuesById.get(link.issueId)
      if (issue && !firstIssue.has(link.sessionId)) firstIssue.set(link.sessionId, issue.identifier)
    }
    return {
      watches: watches.map((w) => ({ id: w.id, kind: w.kind, subjectId: w.subjectId, label: w.label, at: w.at ?? null, createdAt: w.createdAt ?? null })),
      sessions: sessions.map((row) => {
        const state = waitSessionState(row)
        // The latest turn's start: what the synced row knows of when it last moved.
        const since = state === `working` || state === `idle` ? (row.lastTurnAt ?? row.updatedAt) : null
        return { id: row.id, title: titles.get(row.id) ?? row.title ?? WAITS.copy.session, identifier: firstIssue.get(row.id) ?? null, state, since: iso(since) }
      }),
      pullRequests: ((prRows ?? []) as PullRequestRow[]).map((pr) => ({
        id: pr.id,
        number: pr.number,
        title: pr.title ?? ``,
        state: pr.state,
        checks: (pr.checksState === `none` ? null : pr.checksState === `pending` ? `running` : pr.checksState) as WaitsInput[`pullRequests`][number][`checks`],
      })),
      issues: issueIds.flatMap((id) => {
        const issue = issuesById.get(id)
        if (!issue) return []
        const status = statuses(issue)
        return [{ id, identifier: issue.identifier, title: issue.title, status: status.name, category: status.category }]
      }),
      query,
      expanded,
      now,
    }
  }, [watches, sessions, titles, links, issueRows, prRows, statuses, issueIds.join(`,`), query, expanded, now]) // eslint-disable-line react-hooks/exhaustive-deps

  const view = useMemo(() => waitsView(input), [input])

  const stop = useCallback(
    (ids: readonly string[]) => {
      if (ids.length === 0) return
      setStopped((prev) => new Set([...prev, ...ids]))
      trpc.sessions.unwatch
        .mutate({ sessionId: session.id, ids: [...ids] }, SKIP_ERROR_TOAST)
        .then(({ txid }) => sessionCollection.utils.awaitTxId(txid, 3000).catch(() => undefined))
        .catch((error) => {
          setStopped((prev) => new Set([...prev].filter((id) => !ids.includes(id))))
          failedAction(`stop`, `waiting`, error)
        })
    },
    [session.id]
  )

  const open = useCallback(
    (watchId: string) => {
      const row = view?.sections.flatMap((s) => s.rows).find((r) => r.id === watchId)
      const target = row?.target
      if (!target) return
      if (target.kind === `pr`) {
        const pr = ((prRows ?? []) as PullRequestRow[]).find((p) => p.id === target.id)
        if (pr?.url) window.open(pr.url, `_blank`, `noopener`)
        return
      }
      const href = target.kind === `session` ? `~/sessions/${target.id}` : `~/issues/${row.identifier ?? target.id}`
      const teamSlug = window.location.pathname.match(/^\/t\/([^/]+)/)?.[1] ?? null
      const path = appLinkPath(classifyAppLink(href, window.location.origin, teamSlug))
      if (path) void navigate({ to: path })
    },
    [view, prRows, navigate]
  )

  const latest = useRef({ view, stop, open })
  latest.current = { view, stop, open }
  const onAction = useCallback((event: SurfaceActionEvent) => {
    const { view, stop, open } = latest.current
    const context = (event.context ?? {}) as Record<string, unknown>
    const events = WAITS.events
    if (event.name === events.open) open(String(context.id))
    else if (event.name === events.menu) {
      if (context.value === `open`) open(String(context.id))
      else if (context.value === `stop`) stop([String(context.id)])
    } else if (event.name === events.search) setQuery(String(context.value ?? ``))
    else if (event.name === events.more) setExpanded((prev) => [...prev, context.kind as WaitSectionKind])
    else if (event.name === events.bulk) {
      const bulk = view?.bulk ?? view?.sections.find((s) => s.bulk)?.bulk
      if (bulk) stop(bulk.ids)
    }
  }, [])

  const renderSheet = useCallback(
    (_close: () => void, compact = false) => {
      if (!view) return null
      const times: Record<string, string> = {}
      for (const row of view.sections.flatMap((s) => s.rows)) if (row.at) times[row.id] = waitTimeLabel(row.at, now)
      const surface = waitsSurface(view, { compact, times, query })
      return (
        <>
          <DockSheetBody>
            <div data-testid="dock-watches">
              <CiSurface surfaceId={`waits-${session.id}`} tree={surface.body as never} data={{ waits_search: query }} onAction={onAction} />
            </div>
          </DockSheetBody>
          {surface.footer ? (
            <DockSheetFooter>
              <CiSurface surfaceId={`waits-footer-${session.id}`} tree={surface.footer as never} onAction={onAction} />
            </DockSheetFooter>
          ) : null}
        </>
      )
    },
    [view, now, query, session.id, onAction]
  )

  return { view, renderSheet }
}
