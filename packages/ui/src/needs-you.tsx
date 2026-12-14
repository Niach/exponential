import { useEffect, useRef, type ComponentProps, type ReactNode } from "react"
import { CHATS_SHELL } from "@exp/domain-contract/chats"
import { DECISION_CARD_COPY, DECISION_CARD_LAYOUT, DECISION_CARD_TEST_IDS } from "@exp/domain-contract/decision-card"
import { NEEDS_YOU_COPY, NEEDS_YOU_LAYOUT, NEEDS_YOU_TEST_IDS, type NeedsYouRow } from "@exp/domain-contract/needs-you"
import { Badge } from "./badge"
import { Button } from "./button"
import { cn } from "./cn"
import { DecisionCard, DecisionCardHeader, type DecisionDraft, type DecisionRow } from "./decision-card"
import { EmptyState } from "./empty-state"
import { conceptIcon } from "./icons.generated"
import type { ChatPlanDecision, ChatQuestionAnswer } from "./session-chat-view"
import { Skeleton } from "./skeleton"
import { TeamAvatar, type RowTeam } from "./team-avatar"

// #FEED-191 NEEDS YOU ×web (fixtures/needs-you.json; desktop domain::needs_you,
// iOS ExpCore NeedsYou.swift, Android domain/NeedsYou.kt): the model is the
// contract's `needsYou()`; these only paint it.
//
//   NeedsYouList      one reading column of THE decision card (#EXP-2779:
//                     each entry answerable in place), else THE EmptyState
//   NeedsYouEntryRow  the phones' first row of Chats (the Archived row's box)
//   NeedsYouSpecimen  (./needs-you-specimen) the styleguide's `needs-you`

const NEEDS_YOU_TONE = `text-yellow-400`
const EntryIcon = conceptIcon(`nav-needs-you`)

/** A row with its full card: null = not read yet (`loading`) or unreadable here. */
export interface NeedsYouEntry<Row extends NeedsYouRow = NeedsYouRow> {
  row: Row
  card: DecisionRow | null
  loading?: boolean
  /** The specimen's state. */
  draft?: Partial<DecisionDraft>
}

export interface NeedsYouHandlers<Row extends NeedsYouRow> {
  onDecide?: (row: Row, input: ChatPlanDecision) => void
  onAnswer?: (row: Row, input: ChatQuestionAnswer) => void
  onDismiss?: (row: Row) => void
  /** A plan's corner button: THE plan page. A question's: its chat. */
  onOpen?: (row: Row) => void
}

export function NeedsYouList<Row extends NeedsYouRow>({
  entries,
  renderText,
  attachmentSrc,
  pending,
  teamOf,
  target,
  className,
  ...handlers
}: {
  entries: readonly NeedsYouEntry<Row>[]
  renderText: (text: string) => ReactNode
  attachmentSrc: (attachmentId: string) => string
  /** The cards whose answer is in flight. */
  pending?: ReadonlySet<string>
  /** #EXP-2027: a row's team mark on the cross-team list, else null. */
  teamOf?: (row: Row) => RowTeam | null
  /** The deep link's card (`card=`): scrolled to the top once. */
  target?: string
  className?: string
} & NeedsYouHandlers<Row>) {
  const listRef = useRef<HTMLDivElement | null>(null)
  const reached = useRef<string | null>(null)
  useEffect(() => {
    if (!target || reached.current === target) return
    const node = listRef.current?.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(target)}"]`)
    // Once its card is drawn at its real height.
    if (!node || node.dataset.loading !== undefined) return
    reached.current = target
    node.scrollIntoView({ block: `start` })
  }, [target, entries])
  if (entries.length === 0) {
    return <EmptyState icon={EntryIcon} title={NEEDS_YOU_COPY.empty} size="page" />
  }
  return (
    <div ref={listRef} data-testid={NEEDS_YOU_TEST_IDS.list} className={cn(`flex flex-col`, className)} style={{ gap: NEEDS_YOU_LAYOUT.gap }}>
      {entries.map((entry) => (
        <div
          key={entry.row.messageId}
          className="flex scroll-mt-16 flex-col"
          data-testid={NEEDS_YOU_TEST_IDS.row}
          data-message-id={entry.row.messageId}
          data-kind={entry.row.kind}
          data-loading={entry.loading ? `` : undefined}
        >
          <NeedsYouCard
            entry={entry}
            team={teamOf?.(entry.row) ?? null}
            renderText={renderText}
            attachmentSrc={attachmentSrc}
            busy={pending?.has(entry.row.messageId) ?? false}
            {...handlers}
          />
        </div>
      ))}
    </div>
  )
}

function NeedsYouCard<Row extends NeedsYouRow>({
  entry,
  team,
  renderText,
  attachmentSrc,
  busy,
  onDecide,
  onAnswer,
  onDismiss,
  onOpen,
}: {
  entry: NeedsYouEntry<Row>
  team: RowTeam | null
  renderText: (text: string) => ReactNode
  attachmentSrc: (attachmentId: string) => string
  busy: boolean
} & NeedsYouHandlers<Row>) {
  const { row, card } = entry
  const open = onOpen ? () => onOpen(row) : undefined
  const list = {
    age: row.age,
    lead: team ? <TeamAvatar iconUrl={team.iconUrl} size={NEEDS_YOU_LAYOUT.teamMark} /> : undefined,
    onOpenChat: open,
  }
  if (card) {
    return (
      <DecisionCard
        row={card}
        sessionName={row.chat}
        list={list}
        renderText={renderText}
        attachmentSrc={attachmentSrc}
        busy={busy}
        onDecide={onDecide && ((input) => onDecide(row, input))}
        onAnswer={onAnswer && ((input) => onAnswer(row, input))}
        onDismiss={onDismiss && (() => onDismiss(row))}
        onOpenFull={open}
        initialDraft={entry.draft}
      />
    )
  }
  // The card is on its way, or this install cannot read it: what the digest says.
  const { radius, padding, gap } = DECISION_CARD_LAYOUT
  return (
    <section
      data-testid={DECISION_CARD_TEST_IDS.card}
      data-kind={row.kind}
      aria-label={row.title}
      aria-busy={entry.loading || undefined}
      className="flex min-w-0 flex-col border border-glass-stroke-card bg-glass-card-opaque text-card-foreground"
      style={{ borderRadius: radius, padding, gap }}
    >
      <DecisionCardHeader kind={row.kind} title={row.title} sessionName={row.chat} list={list} renderText={renderText} onOpenFull={open} />
      {entry.loading && (
        <div className="flex flex-col gap-2">
          <Skeleton className="h-4 w-3/4" />
          <Skeleton className="h-4 w-1/2" />
        </div>
      )}
      {onDismiss && (
        <div className="flex">
          <Button type="button" size="sm" variant="ghost" data-testid={DECISION_CARD_TEST_IDS.dismiss} disabled={busy} onClick={() => onDismiss(row)}>
            {DECISION_CARD_COPY.dismiss}
          </Button>
        </div>
      )}
    </section>
  )
}

/** The phones' Needs you entry: as tall as the Archived row, the glyph in the
 *  needs-you tone centred in the lead disc's column (no disc), the count Badge
 *  trailing in the same tone. */
export function NeedsYouEntryRow({
  count,
  onOpen,
  className,
  ...props
}: Omit<ComponentProps<`button`>, `onClick`> & { count: number; onOpen?: () => void }) {
  return (
    <button
      type="button"
      data-testid={NEEDS_YOU_TEST_IDS.entry}
      {...props}
      onClick={onOpen}
      className={cn(
        `flex w-full items-center gap-4 text-left outline-none transition-colors duration-fast active:bg-glass-active/40 focus-visible:bg-glass-active/40`,
        className
      )}
    >
      <span className={cn(`flex shrink-0 justify-center`, NEEDS_YOU_TONE)} style={{ width: CHATS_SHELL.leadDisc }}>
        <EntryIcon style={{ width: CHATS_SHELL.archivedGlyph, height: CHATS_SHELL.archivedGlyph }} />
      </span>
      <span className="flex min-w-0 flex-1 items-center gap-2 self-stretch border-b border-glass-stroke py-3">
        <span className="min-w-0 flex-1 truncate text-[15px] font-medium text-foreground">{NEEDS_YOU_COPY.entry}</span>
        <Badge count={count} tone="attention" />
      </span>
    </button>
  )
}
