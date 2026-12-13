import { useSyncExternalStore } from "react"

import type { LaunchSeed } from "@/lib/launch-seed"

// EXP-1019: the start-coding DIALOG's open state, and nothing else.
//
// Every play button in the app used to navigate to the Agent page with a
// preselection in the URL, which put the person in front of a composer whose
// subject was one small badge — nobody read that as "your action is loaded,
// press send". A subject-carrying start opens the composer as a DIALOG over
// wherever the click happened instead, and the dialog says what it is about
// in its headline.
//
// The open state is deliberately NOT in the URL (a launcher is not a
// destination; a shared link must not reopen someone else's half-typed draft)
// and deliberately NOT React state — the callers are scattered across the
// whole team subtree (issue detail, the bulk bar, the actions page, the
// sidebar's pinned rows) with the layout between them. So it is the
// three-line external store the agent-login dialog already uses, with ONE
// `LaunchDialogHost` mounted in the team route.

/** What a play button hands the launcher: the seed. EXP-1293: a start
 *  always opens its new chat, so the click's origin no longer rides.
 *  #EXP-2696: the launcher IS the New composer; an opener may seed its tab
 *  (`issue`, `agent:<id>`, `device:<id>`) and the Issue tab's board and
 *  status. */
export type LaunchDialogRequest = LaunchSeed & {
  tab?: string
  boardId?: string
  statusId?: string
  /** The Issue tab's title (the description rides as `text`). */
  title?: string
  /** A chat's New issue: filed into that chat, which opens on it. */
  chatId?: string
  /** A share's New issue: the pending share ends with the issue. */
  share?: boolean
}

let pending: LaunchDialogRequest | null = null
const listeners = new Set<() => void>()

function emit(): void {
  for (const listener of listeners) listener()
}

/** Open the launcher on `seed`. A second call re-seeds the open dialog. */
export function requestLaunchDialog(seed: LaunchDialogRequest): void {
  pending = seed
  emit()
}

/** #EXP-2696: open THE New composer (the New button, New issue, a
 *  reopen): nothing seeded = the draft restores as it was. */
export function openNewComposer(request: Omit<LaunchDialogRequest, `issueIds`> & { issueIds?: string[] } = {}): void {
  requestLaunchDialog({ ...request, issueIds: request.issueIds ?? [] })
}

/** Shut it — on dismissal, and once a session has been started. */
export function closeLaunchDialog(): void {
  if (pending === null) return
  pending = null
  emit()
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** The seed the dialog is open on, or `null` while it is shut. */
export function useLaunchDialogSeed(): LaunchDialogRequest | null {
  // Server render: the launcher is always shut.
  return useSyncExternalStore(
    subscribe,
    () => pending,
    () => null
  )
}
