import { useMemo } from "react"
import { and, eq, useLiveQuery } from "@tanstack/react-db"
import type { PrCheckRowLike } from "@exp/domain-contract/pr-checks"
import { conceptIcon, prChecksMenuEntry, type MenuEntry } from "@exp/ui"
import { setChecksFirst } from "@/lib/checks-first"
import { ciRunCollection, pullRequestCheckCollection, userCollection } from "@/lib/collections"
import { MERGE_TRAIN_COPY, MERGE_TRAIN_TEST_IDS, mergeMenuEntries, type MenuEntryId } from "@exp/domain-contract/merge-train"
import { prMergeState, type PullRequestRow } from "@/lib/session-tree"

// #EXP-1611 (pr-checks.json): one PR's synced `pull_request_checks` rows
// (its head commit), read by THE header status pill's tap and the `…`
// menu's Checks submenu. No client calls GitHub.

const toIso = (value: Date | string | null | undefined): string | null =>
  value == null ? null : typeof value === `string` ? value : value.toISOString()

const NONE: PrCheckRowLike[] = []

/** The PR's check rows as pr-checks.ts reads them (null id = none). */
export function usePullRequestChecks(pullRequestId: string | null | undefined): PrCheckRowLike[] {
  const { data } = useLiveQuery(
    (query) =>
      pullRequestId
        ? query
            .from({ checks: pullRequestCheckCollection })
            .where(({ checks }) => eq(checks.pullRequestId, pullRequestId))
        : undefined
  )
  return useMemo(
    () =>
      data && data.length > 0
        ? data.map((row) => ({
            name: row.name,
            status: String(row.status),
            conclusion: row.conclusion == null ? null : String(row.conclusion),
            required: row.required,
            startedAt: toIso(row.startedAt),
            completedAt: toIso(row.completedAt),
            detailsUrl: row.detailsUrl ?? null,
          }))
        : NONE,
    [data]
  )
}

type FirstPr = Pick<PullRequestRow, `id` | `state`> & Partial<Pick<PullRequestRow, `checksFirstAt` | `checksFirstBy`>>

/** #EXP-2994 (pr-checks.json FIRST): who put the PR's checks first (null =
 *  they go in turn), and whether a run of our own CI is still pending, so
 *  that an owner may. */
export function usePullRequestFirst(pr: FirstPr | null): { first: { by: string | null } | null; waiting: boolean } {
  const id = pr && (pr.state === `open` || pr.state === `draft`) ? pr.id : null
  const isFirst = id !== null && pr?.checksFirstAt != null
  const byId = isFirst ? (pr?.checksFirstBy ?? null) : null
  const { data: runs } = useLiveQuery(
    (query) =>
      id
        ? query
            .from({ r: ciRunCollection })
            .where(({ r }) => and(eq(r.pullRequestId, id), eq(r.provider, `exponential`), eq(r.state, `pending`)))
        : undefined
  )
  const { data: users } = useLiveQuery(
    (query) => (byId ? query.from({ u: userCollection }).where(({ u }) => eq(u.id, byId)) : undefined)
  )
  const by = users?.[0]?.name ?? null
  return useMemo(() => ({ first: isFirst ? { by } : null, waiting: (runs ?? []).length > 0 }), [isFirst, by, runs])
}

const FirstIcon = conceptIcon(`ui-arrow-up`)

/** The `…` menu's PR rows (#EXP-1710: merge-train.json `mergeMenuEntries`
 *  ×4): the Checks submenu
 *  whenever the PR has check rows (any viewer), Run checks first | Stop
 *  running first (owners, #EXP-2994), Merge now (owners), Hold |
 *  Resume auto-merge (members), Close (members); the callers own the rows. */
export function usePullRequestGuideEntries(
  pr: (FirstPr & Pick<PullRequestRow, `mergeState`>) | null,
  viewer: { member: boolean; owner: boolean },
  rows: Partial<Record<Exclude<MenuEntryId, `checks` | `run-first` | `stop-first`>, MenuEntry | null>>
): MenuEntry[] {
  const checks = usePullRequestChecks(pr?.id)
  const { first, waiting } = usePullRequestFirst(pr)
  if (!pr) return []
  const mergeState = prMergeState(pr)
  return mergeMenuEntries({ state: pr.state, ...viewer, checks: checks.length, mergeState, first: first !== null, waiting }).flatMap(
    (id): MenuEntry[] => {
      if (id === `checks`) {
        const entry = prChecksMenuEntry(checks, new Date(), undefined, first)
        return entry ? [entry] : []
      }
      if (id === `run-first` || id === `stop-first`) {
        const on = id === `run-first`
        return [
          {
            kind: `item`,
            id,
            label: on ? MERGE_TRAIN_COPY.menu.runFirst : MERGE_TRAIN_COPY.menu.stopFirst,
            icon: FirstIcon,
            onSelect: () => void setChecksFirst(pr.id, on),
            "data-testid": MERGE_TRAIN_TEST_IDS.runFirst,
          },
        ]
      }
      const row = rows[id]
      return row ? [row] : []
    }
  )
}
