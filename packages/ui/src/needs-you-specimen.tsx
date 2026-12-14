import type { NeedsYouRow } from "@exp/domain-contract/needs-you"
import fixture from "@exp/domain-contract/fixtures/needs-you.json"
import { NEEDS_YOU_CARD_ACTIONS, NeedsYouEntryRow, NeedsYouList, NeedsYouStuckButtons } from "./needs-you"

// The styleguide's `needs-you` (#FEED-191): `cases[1]` + the entry row.
// #EXP-2765: then a held PR as its server-posted question card's row
// (`specimen.heldCard`), never a PR row. Its own module: it reads the whole
// fixture's cases, the list itself only the runtime slice (#EXP-2422).

const SPECIMEN_ROWS: NeedsYouRow[] = [
  ...(fixture.cases[1]!.expected as unknown as NeedsYouRow[]),
  fixture.specimen.heldCard as NeedsYouRow,
]

/** THE styleguide specimen ×4: `cases[1]`'s rows + a held PR's card row and
 *  the phone entry row. */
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
        actions={(row) => (row.kind !== `pr` ? <NeedsYouStuckButtons actions={NEEDS_YOU_CARD_ACTIONS} /> : null)}
      />
    </div>
  )
}
