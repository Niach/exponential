import { useCallback, useEffect, useRef, useState, type ReactNode } from "react"
import { NEEDS_YOU_CARD_ACTIONS, NeedsYouStuckButtons } from "@exp/ui"
import { useAnswerMessage } from "@/hooks/use-answer-message"
import { usePullRequestApproval } from "@/components/session-merge-button"
import type { NeedsYouListRow } from "@/hooks/use-needs-you"
import type { PullRequestRow } from "@/lib/session-tree"

// #FEED-298 (needs-you.json DISMISS): a plan's or question's row carries ONE
// Dismiss (THE Button sm row). #EXP-2765: the stuck/held PR row and its
// Retry / Resume / Merge now / Close PR buttons are gone: a PR waiting for a
// person is its question card's row.

export function NeedsYouRowActions({ row }: { row: NeedsYouListRow }) {
  if (row.kind !== `pr`) return <DismissAction messageId={row.messageId} />
  return null
}

/** #FEED-298: THE answer path's dismiss (`sessions.answer {dismissed}`),
 *  at once, no confirm; a failure is THE toast. */
function DismissAction({ messageId }: { messageId: string }) {
  const { answer, pending } = useAnswerMessage()
  return (
    <NeedsYouStuckButtons
      actions={NEEDS_YOU_CARD_ACTIONS}
      disabled={pending.has(messageId)}
      onAction={() => void answer(messageId, { dismissed: true })}
    />
  )
}

/** #EXP-1710 (needs-you.json): an `approval` ready PR row's press is Needs
 *  approval, never the chat: THE pill's confirm (`usePullRequestApproval`,
 *  the plain or the stack confirm), Merge queues it, Cancel leaves the row.
 *  `open` wraps the list's own press: any other row opens as before. Render
 *  `dialog` once. */
export function useNeedsYouPress(
  open: (row: NeedsYouListRow) => void
): { press: (row: NeedsYouListRow) => void; dialog: ReactNode } {
  const [pending, setPending] = useState<PullRequestRow | null>(null)
  const press = useCallback(
    (row: NeedsYouListRow) => {
      if (row.approve) setPending(row.approve)
      else open(row)
    },
    [open]
  )
  const dialog = pending ? (
    <ApprovalConfirm key={pending.id} pr={pending} onSettled={() => setPending(null)} />
  ) : null
  return { press, dialog }
}

function ApprovalConfirm({ pr, onSettled }: { pr: PullRequestRow; onSettled: () => void }) {
  const approval = usePullRequestApproval(pr, onSettled)
  const asked = useRef(false)
  const { ready, request } = approval
  // The stack read decides which confirm asks: wait for it, then ask once.
  useEffect(() => {
    if (!ready || asked.current) return
    asked.current = true
    request()
  }, [ready, request])
  return <>{approval.dialog}</>
}
