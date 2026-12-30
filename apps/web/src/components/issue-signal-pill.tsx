import { ISSUE_SIGNAL_COPY, ISSUE_SIGNAL_TEST_IDS, ISSUE_SIGNAL_TONES, type IssueSignalKind } from "@exp/domain-contract/issue-signal"
import { Pill } from "@exp/ui"
import { checksDotColor } from "@/components/repo/checks-dot"

/** #EXP-2974: the dot of a waiting decision (LiveDot's attention) or of
 *  failing checks (the checks rollup's). */
export const issueSignalDot = (kind: IssueSignalKind) =>
  ISSUE_SIGNAL_TONES[kind] === `danger` ? checksDotColor(`failure`) : `var(--color-yellow-400)`

/** #EXP-2974 (issue-signal.json THE PILL): the row's one link to what waits.
 *  Its press never opens or selects the row. */
export function IssueSignalPill({ kind, onOpen, className }: { kind: IssueSignalKind; onOpen: () => void; className?: string }) {
  return (
    <Pill
      mode="action"
      dot={issueSignalDot(kind)}
      data-testid={ISSUE_SIGNAL_TEST_IDS.pill}
      data-kind={kind}
      className={`shrink-0 text-foreground ${className ?? ``}`}
      onClick={(event) => {
        event.stopPropagation()
        onOpen()
      }}
    >
      {ISSUE_SIGNAL_COPY[kind]}
    </Pill>
  )
}
