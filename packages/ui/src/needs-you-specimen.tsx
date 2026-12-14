import type { NeedsYouRow } from "@exp/domain-contract/needs-you"
import fixture from "@exp/domain-contract/fixtures/needs-you.json"
import { NEEDS_YOU_CARD_ACTIONS, NeedsYouEntryRow, NeedsYouList, NeedsYouActions } from "./needs-you"

// The styleguide's `needs-you` (#FEED-191): `cases[1]` + the entry row.
// Its own module: it reads the whole fixture's cases, the list itself only the runtime slice (#EXP-2422).

const SPECIMEN_ROWS = fixture.cases[1]!.expected as unknown as NeedsYouRow[]

/** THE styleguide specimen ×4: `cases[1]`'s rows and the phone entry row. */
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
        actions={() => <NeedsYouActions actions={NEEDS_YOU_CARD_ACTIONS} />}
      />
    </div>
  )
}
