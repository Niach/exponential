import { NEEDS_YOU_CARD_ACTIONS, NeedsYouActions } from "@exp/ui"
import { useAnswerMessage } from "@/hooks/use-answer-message"
import type { NeedsYouRow } from "@exp/domain-contract/needs-you"

/** #FEED-298 (needs-you.json DISMISS): a plan's or question's row carries ONE
 *  Dismiss (THE Button sm row): THE answer path's dismiss (`sessions.answer
 *  {dismissed}`), at once, no confirm; a failure is THE toast. */
export function NeedsYouRowActions({ row }: { row: NeedsYouRow }) {
  const { answer, pending } = useAnswerMessage()
  return (
    <NeedsYouActions
      actions={NEEDS_YOU_CARD_ACTIONS}
      disabled={pending.has(row.messageId)}
      onAction={() => void answer(row.messageId, { dismissed: true })}
    />
  )
}
