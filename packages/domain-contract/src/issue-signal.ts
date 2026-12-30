// #EXP-2974 THE ISSUE SIGNAL ×4 (fixtures/issue-signal.json: its `$comment` is
// the spec): one map per issue list, a waiting decision of the viewer's else
// failing checks on the current pull request. Mirrors: desktop
// `domain::issue_signal`, iOS `IssueSignal.swift`, Android `domain/IssueSignal.kt`.

import fixture from "../fixtures-runtime/issue-signal.json" with { type: "json" }
import type { NeedsYouRow } from "./needs-you"

export const ISSUE_SIGNAL_COPY = fixture.copy
export const ISSUE_SIGNAL_TONES = fixture.tones as Record<IssueSignalKind, `attention` | `danger`>
export const ISSUE_SIGNAL_TEST_IDS = fixture.testIds
export const ISSUE_SIGNAL_LAYOUT = fixture.layout

export type IssueSignalKind = `question` | `plan` | `checks`

export type IssueSignalTarget =
  | { kind: `card`; messageId: string }
  | { kind: `pull`; pullRequestId: string }
  /** The link is ambiguous: the issue itself. */
  | { kind: `issue` }

export interface IssueSignal {
  kind: IssueSignalKind
  target: IssueSignalTarget
}

/** One row of THE needs-you fold; `conversation` = its chat's root is an
 *  agent's conversation, which sits in no issue. */
export type IssueSignalWaiting = Pick<NeedsYouRow, `messageId` | `kind` | `sessionId` | `rootId`> & { conversation: boolean }

export interface IssueSignalInput {
  /** Newest first, as the fold answers them. */
  waiting: readonly IssueSignalWaiting[]
  links: readonly { sessionId: string; issueId: string }[]
  pullRequests: readonly { id: string; number: number; state: string; checksState: string; createdAt: string }[]
  pullRequestIssues: readonly { pullRequestId: string; issueId: string }[]
}

const LIVE = new Set([`open`, `draft`])

export function issueSignals(input: IssueSignalInput): Record<string, IssueSignal> {
  const issuesOf = new Map<string, Set<string>>()
  for (const { sessionId, issueId } of input.links) {
    const held = issuesOf.get(sessionId)
    if (held) held.add(issueId)
    else issuesOf.set(sessionId, new Set([issueId]))
  }
  const out: Record<string, IssueSignal> = {}
  for (const row of input.waiting) {
    // An agent's conversation lends no issue, to its own ask or a child's.
    const root = row.conversation ? undefined : issuesOf.get(row.rootId)
    const issues = row.sessionId === row.rootId ? root : (issuesOf.get(row.sessionId) ?? root)
    if (!issues) continue
    for (const issueId of issues) {
      const newer = out[issueId]
      if (newer) newer.target = { kind: `issue` }
      else out[issueId] = { kind: row.kind, target: issues.size > 1 ? { kind: `issue` } : { kind: `card`, messageId: row.messageId } }
    }
  }
  const live = new Map(input.pullRequests.filter((pr) => LIVE.has(pr.state)).map((pr) => [pr.id, pr]))
  const current = new Map<string, IssueSignalInput[`pullRequests`][number]>()
  for (const { pullRequestId, issueId } of input.pullRequestIssues) {
    const pr = live.get(pullRequestId)
    if (!pr) continue
    const held = current.get(issueId)
    const diff = held ? Date.parse(pr.createdAt) - Date.parse(held.createdAt) || pr.number - held.number : 1
    if (diff > 0) current.set(issueId, pr)
  }
  for (const [issueId, pr] of current) {
    if (!out[issueId] && pr.checksState === `failure`) {
      out[issueId] = { kind: `checks`, target: { kind: `pull`, pullRequestId: pr.id } }
    }
  }
  return out
}

/** The issue page's Chats chip while a decision waits in the chat's tree
 *  (the newest one), null = the ordinary chip. */
export function issueChatAsk(
  waiting: readonly Pick<IssueSignalWaiting, `messageId` | `kind` | `rootId`>[],
  rootId: string,
  title: string
): { kind: `question` | `plan`; label: string; messageId: string } | null {
  const row = waiting.find((entry) => entry.rootId === rootId)
  if (!row) return null
  return { kind: row.kind, label: `${ISSUE_SIGNAL_COPY[row.kind]}${ISSUE_SIGNAL_COPY.separator}${title}`, messageId: row.messageId }
}
