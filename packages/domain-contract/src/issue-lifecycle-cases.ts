// #EXP-2422: the replay case lists of fixtures/issue-lifecycle.json (tests only: the app
// imports the runtime slice, which has no case lists).
import fixture from "../fixtures/issue-lifecycle.json" with { type: "json" }
import type { IssueLifecycleEvent, IssueLifecycleState, IssueLifecycleTarget, PrLinksInput } from "./issue-lifecycle"

export const ISSUE_LIFECYCLE_CASES = fixture.cases as {
  name: string
  input: { event: IssueLifecycleEvent } & IssueLifecycleState
  expected: IssueLifecycleTarget | null
}[]

export const PR_LINK_CASES = fixture.links.cases as {
  name: string
  input: PrLinksInput
  expected: { link: string[]; close: string[] }
}[]

export const SQUASH_TITLE_CASES = fixture.squashTitle.cases as {
  name: string
  input: { identifier: string | null; title: string; number: number }
  expected: string
}[]

export const ISSUE_TRASH_CAPTION_CASES = fixture.trash.captionCases as {
  name: string
  input: { purgeAt: string | null; now: string }
  expected: string
}[]

export const ISSUE_TRASH_ACTION_CASES = fixture.trash.actionCases as {
  name: string
  input: { role: string }
  expected: string[]
}[]

export const ISSUE_PURGE_DUE_CASES = fixture.trash.purgeDueCases as {
  name: string
  input: { deletedAt: string | null; now: string }
  expected: boolean
}[]
