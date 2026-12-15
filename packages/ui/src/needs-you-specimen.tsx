import { chatAskRow, type TreeMessage } from "@exp/domain-contract/session-tree"
import type { NeedsYouRow } from "@exp/domain-contract/needs-you"
import fixture from "@exp/domain-contract/fixtures/needs-you.json"
import { NeedsYouEntryRow, NeedsYouList, type NeedsYouEntry } from "./needs-you"

// The styleguide's `needs-you` (#FEED-191, #EXP-2779): the entry row over
// `specimenCases` in THE list. Its own module: it reads the whole fixture,
// the list itself only the runtime slice (#EXP-2422).

const ENTRIES: NeedsYouEntry[] = fixture.specimenCases.map((entry) => {
  const kind = entry.card.kind as NeedsYouRow[`kind`]
  const message = { id: entry.messageId, sessionId: entry.messageId, answeredAt: null, card: entry.card } as unknown as TreeMessage
  return {
    row: {
      messageId: entry.messageId,
      sessionId: entry.messageId,
      rootId: entry.messageId,
      kind,
      opens: kind === `plan` ? `plan` : `card`,
      title: ``,
      chat: entry.chat,
      meta: ``,
      age: entry.age,
      createdAt: ``,
    },
    card: chatAskRow(message),
    draft: entry.draft as unknown as NeedsYouEntry[`draft`],
  }
})

const text = (body: string) => (
  <div className="flex flex-col gap-2">
    {body.split(`\n\n`).map((para, index) => (
      <p key={index}>{para.split(`**`).map((part, i) => (i % 2 === 1 ? <strong key={i}>{part}</strong> : part))}</p>
    ))}
  </div>
)
const noop = () => {}

/** THE styleguide specimen ×4. */
export function NeedsYouSpecimen({ width = 720 }: { width?: number }) {
  return (
    <div
      data-testid="needs-you-specimen"
      className="flex flex-col gap-4 rounded-3xl border border-glass-stroke-card bg-background p-5 max-md:rounded-none max-md:border-0 max-md:p-4"
      style={{ width, maxWidth: `100%` }}
    >
      <NeedsYouEntryRow count={ENTRIES.length} />
      <NeedsYouList
        entries={ENTRIES}
        renderText={text}
        attachmentSrc={(id) => id}
        onDecide={noop}
        onAnswer={noop}
        onDismiss={noop}
        onOpen={noop}
      />
    </div>
  )
}
