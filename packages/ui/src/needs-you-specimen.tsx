import type { NeedsYouRow } from "@exp/domain-contract/needs-you"
import fixture from "@exp/domain-contract/fixtures/needs-you.json"
import mergeTrain from "@exp/domain-contract/fixtures-runtime/merge-train.json"
import { stuckRow, type StuckInput } from "@exp/domain-contract/merge-train"
import {
  NEEDS_YOU_CARD_ACTIONS,
  NeedsYouEntryRow,
  NeedsYouList,
  NeedsYouStuckButtons,
  type StuckAction,
} from "./needs-you"

// The styleguide's `needs-you` (#FEED-191): `cases[1]` + one stuck row
// (merge-train `stuckRow` cases[0]) + the entry row. Its own module: it reads
// the whole fixture's cases, the list itself only the runtime slice (#EXP-2422).

type SpecimenRow = NeedsYouRow & { actions?: readonly StuckAction[] }

const SPECIMEN_STUCK = stuckRow(mergeTrain.stuckRow[0]!.input as StuckInput)!
// #EXP-2739: a person's Hold (the first `holdReason: person` case, owner).
const SPECIMEN_HELD = stuckRow({
  ...(mergeTrain.stuckRow.find((c) => c.input.holdReason === `person`)!.input as StuckInput),
  number: 14,
})!

// `cases[1]`'s rows, then a person's Hold (#EXP-2739) and ONE stuck PR row
// (merge-train `stuckRow` cases[0]) under them: PR rows sit under every
// decision, newest first.
const SPECIMEN_ROWS: SpecimenRow[] = [
  ...(fixture.cases[1]!.expected as unknown as NeedsYouRow[]),
  {
    messageId: `pr14`,
    sessionId: `r2`,
    rootId: `r2`,
    kind: `pr`,
    opens: `results`,
    title: SPECIMEN_HELD.title,
    chat: `Palette`,
    meta: SPECIMEN_HELD.meta,
    age: `2h`,
    createdAt: `2027-01-15T06:00:00.000Z`,
    actions: SPECIMEN_HELD.actions,
  },
  {
    messageId: `pr12`,
    sessionId: `r2`,
    rootId: `r2`,
    kind: `pr`,
    opens: `results`,
    title: SPECIMEN_STUCK.title,
    chat: `Palette`,
    meta: SPECIMEN_STUCK.meta,
    age: `3h`,
    createdAt: `2027-01-15T05:00:00.000Z`,
    actions: SPECIMEN_STUCK.actions,
  },
]

/** THE styleguide specimen ×4: `cases[1]`'s rows + one stuck row and the
 *  phone entry row. */
export function NeedsYouSpecimen({ width = 560 }: { width?: number }) {
  return (
    <div
      data-testid="needs-you-specimen"
      className="flex flex-col gap-4 rounded-3xl border border-glass-stroke-card bg-background p-5 max-md:rounded-none max-md:border-0 max-md:p-4"
      style={{ width, maxWidth: `100%` }}
    >
      <NeedsYouEntryRow count={SPECIMEN_ROWS.length} />
      <NeedsYouList
        rows={SPECIMEN_ROWS}
        actions={(row) =>
          row.actions ? (
            <NeedsYouStuckButtons actions={row.actions} />
          ) : row.kind !== `pr` ? (
            <NeedsYouStuckButtons actions={NEEDS_YOU_CARD_ACTIONS} />
          ) : null
        }
      />
    </div>
  )
}
