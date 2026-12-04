import fixture from "@exp/domain-contract/fixtures-runtime/issue-draft.json"
import shareFixture from "@exp/domain-contract/fixtures-runtime/share-targets.json"
import {
  isFallbackStatusOption,
  type StatusRowOption,
} from "@/lib/team-statuses"
import {
  capturedOrigin,
  formatOrigin,
  parseOrigin,
  screenFromPath,
} from "@/lib/detail-origin"

// EXP-1170: the New issue PAGE, locked ×4 against the ONE contract fixture
// (desktop domain::issue_draft, iOS ExpCore IssueDraftPage, Android
// domain/IssueDraftPage). There is no create dialog any more: every "New
// issue" opener mints a draft id and navigates to the issue detail in DRAFT
// mode, which autosaves to `issue_drafts` until Create files it.

/** The page's copy: header slot, placeholders, the two actions, the list label. */
export const ISSUE_DRAFT_COPY = fixture.copy

/** Quiet time after the last title/description edit before the draft is written. */
export const ISSUE_DRAFT_AUTOSAVE_MS = fixture.autosave.debounceMs

/** EXP-1231: how long a draft row that vanished from the shape (with no issue
 *  created from it) may stay gone before the page concludes it was discarded
 *  elsewhere. A row that returns within it resumes editing. */
export const ISSUE_DRAFT_DISCARDED_GRACE_MS = fixture.concurrency.discardedGraceMs

/** The draft page's search params: the board it files onto, the group
 *  status a "+" seeded, and the `?from=` origin (`lib/detail-origin.ts`). */
export interface IssueDraftSearch {
  board?: string
  status?: string
  from?: string
  /** EXP-1284: `New issue in this chat` — the created issue joins it. */
  chat?: string
  /** EXP-1635: the pending share prefills the page, Back returns to Share to. */
  share?: string
  /** #EXP-2249: opened with no board and no team in force: the resolver
   *  picks (scope-picker.json), never the URL's team. */
  resolve?: string
}

export function parseIssueDraftSearch(
  search: Record<string, unknown>
): IssueDraftSearch {
  const pick = (value: unknown) =>
    typeof value === `string` && value ? value : undefined
  return {
    board: pick(search.board),
    status: pick(search.status),
    from: pick(search.from),
    chat: pick(search.chat),
    share: pick(search.share),
    resolve: pick(search.resolve),
  }
}

/**
 * EXP-1170: the ONE "New issue" navigation every opener runs. The draft id is
 * minted HERE, at tap time, so the page's every write is the same idempotent
 * upsert of that id. A constructed fallback status (`builtin:<key>`, shape not
 * synced yet) never travels: the page then lands on the team's Backlog, which
 * is what the fallback means anyway.
 */
export function newDraftNavigation({
  teamSlug,
  boardId,
  status,
  from,
  chatId,
  share,
  resolve,
  draftId = crypto.randomUUID(),
}: {
  teamSlug: string
  boardId?: string
  status?: StatusRowOption
  from?: string
  /** EXP-1284: file the issue into this chat. */
  chatId?: string
  /** EXP-1635: opened from the Share to page. */
  share?: boolean
  /** #EXP-2249: the resolver picks the board. */
  resolve?: boolean
  draftId?: string
}) {
  const search: IssueDraftSearch = {}
  if (boardId) search.board = boardId
  if (status && !isFallbackStatusOption(status)) search.status = status.id
  if (from) search.from = from
  if (chatId) search.chat = chatId
  if (share) search.share = `1`
  if (resolve) search.resolve = `1`
  return {
    to: `/t/$teamSlug/drafts/$draftId` as const,
    params: { teamSlug, draftId },
    search,
  }
}

/** #EXP-2249 (share-targets.json `issuePage.copy.submit`): Create names the
 *  board it files onto; none picked = the plain word. */
export function createIssueLabel(prefix: string | null | undefined): string {
  return prefix ? shareFixture.issuePage.copy.submit.replace(`{prefix}`, prefix) : ISSUE_DRAFT_COPY.create
}

/** Reopening an existing draft (the Drafts lists): same page, its own id. */
export function openDraftNavigation({
  teamSlug,
  draftId,
  boardId,
  from,
}: {
  teamSlug: string
  draftId: string
  boardId?: string
  from?: string
}) {
  return newDraftNavigation({ teamSlug, draftId, boardId, from })
}

/**
 * The `?from=` a New issue opener hands the draft page: the list in force
 * where the tap happened (a board, the inbox, the list an open issue carries),
 * so md+ keeps that list beside the draft and Back returns to it. Context-free
 * screens hand on nothing.
 */
export function draftOriginFrom(
  pathname: string,
  from: string | null | undefined
): string | undefined {
  return formatOrigin(capturedOrigin(screenFromPath(pathname), parseOrigin(from)))
}

/** Which prompt an exit raises: none (go at once), the three-choice leave
 *  dialog, or EXP-1272 `keep` (save, then go, never asking). */
export type DraftExitPrompt = `none` | `leave` | `keep`

/**
 * EXP-1212: how the page leaves on any in-app navigation (Back, a nav entry,
 * another screen); EXP-1247: discarding is the leave dialog's answer. A
 * draft WITH content (title, description or attachment) never goes
 * silently; an empty one goes at once, as before. EXP-1272: a REOPENED
 * draft (its row existed when the page opened) never asks — leaving saves
 * it and goes on — so only a fresh New issue with content asks. The page's
 * own exits after a successful Create never ask.
 */
export function draftExitPrompt(
  hasContent: boolean,
  reopened: boolean
): DraftExitPrompt {
  if (!hasContent) return `none`
  return reopened ? `keep` : `leave`
}

/** EXP-1272: the phone Inbox tab's dot — lit by unread notifications OR a
 *  draft of the caller's in the team (wide layouts keep their Drafts entry). */
export function inboxDotLit(unread: number, drafts: number): boolean {
  return unread > 0 || drafts > 0
}

/** The page's Create (and the leave dialog's): a title, nothing filing yet,
 *  no eager upload still in flight. */
export function canCreateDraft({
  title,
  creating,
  uploading,
}: {
  title: string
  creating: boolean
  uploading: boolean
}): boolean {
  return title.trim().length > 0 && !creating && !uploading
}

/**
 * EXP-1284 (review T11): where a created draft lands. A "New issue in this
 * chat" draft lands back on the CHAT with the new issue's tab selected
 * (`?tab=issues&open=issue&issue=<id>`, keeping `?from=`); every other draft lands on the
 * issue's page, keeping `?from=`.
 */
export function draftLandingNavigation({
  teamSlug,
  chatId,
  boardSlug,
  issueId,
  identifier,
  from,
}: {
  teamSlug: string
  chatId: string | null
  boardSlug: string
  issueId: string
  identifier: string
  from?: string
}) {
  if (chatId) {
    return {
      to: `/t/$teamSlug/sessions/$sessionId` as const,
      params: { teamSlug, sessionId: chatId },
      search: { tab: `issues` as const, open: `issue` as const, issue: issueId, ...(from ? { from } : {}) },
    }
  }
  return {
    to: `/t/$teamSlug/boards/$boardSlug/issues/$issueIdentifier` as const,
    params: { teamSlug, boardSlug, issueIdentifier: identifier },
    search: from ? { from } : {},
  }
}
