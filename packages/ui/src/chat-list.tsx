import {
  useCallback,
  type ComponentProps,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react"
import {
  CHAT_SECTION_KEYS,
  CHATS_COPY,
  CHATS_SHELL,
  CHATS_TEST_IDS,
  chatSections,
  type AgentChatRow,
  type AppChatRow,
  type ChatLead,
  type ChatMark,
  type ChatRow as ChatRowModel,
  type ChatSelectionAction,
} from "@exp/domain-contract/chats"
import { CHATS_LIST_COPY, chatRowWordText } from "@exp/domain-contract/session-tree"

import { rowBadge } from "@exp/domain-contract/nav-badges"
import { Badge } from "./badge"
import { TeamCorner, type RowTeam } from "./team-avatar"
import { AgentWorkingMark, RUN_MARK_BADGE_CLASS } from "./agent-brand-mark"
import { BoardGlyph } from "./board-glyph"
import { agentGlyph, getAppIcon } from "./board-icons"
import { ExponentialLogo } from "./exponential-logo"
import { CHECKBOX_CLASSES } from "@exponential_app/eui/web/primitives"
import { cn } from "./cn"
import { EmptyState } from "./empty-state"
import { PageHeader } from "./page-header"
import { ChatMarks } from "./chat-marks"
import { conceptIcon } from "./icons.generated"
import { menuProps } from "./menu"
import { SkeletonRows } from "./skeleton"
import { WindowedList } from "@exponential_app/eui-react"
import { useInk } from "./color-mode"

/** #FEED-263: a row's wall as its word reads it (`chatRowWordText`). */
export interface ChatWallWord {
  kind: string
  device: string | null
}

// Chat 58cb32df (#EXP-1373, fixture `chats.json` ×4): the PHONE Chats
// screen's pieces, shared by the web-mobile page and the styleguide so they
// cannot drift. The model is the contract's (`chatList`, `chatSections`);
// these only paint it. iOS ExpUI `ChatRow`, Android `ui/components` `ChatRow`
// are the twins.
//
//   ChatsHeader      the large "Chats" headline + search + inbox circles
//   AgentAvatar      an agent's avatar glyph: the Assistant = the brand
//                    mark in the foreground colour, an agent = its icon
//   ChatRow          one flat WhatsApp row: 52 lead disc, title + time,
//                    two-line preview, word, unread badge; while the list
//                    SELECTS (#EXP-1388) wide leads with the issue rows'
//                    Checkbox, phones never shift: a selected row is a
//                    full-width tint with the check badge on its disc
//   ChatArchivedRow  the Archived entry (#EXP-1388): the plain ui-archive
//                    glyph in the disc column, the count in the time slot
//   AgentChatRowButton  S-3: an agent row pinned on top (its avatar disc)
//   ChatList         #FEED-191: Agents, then `chatSections` under their headers
//                    (the Archived entry = first under Chats); the Archived
//                    page is flat. Or the skeleton / the empty state.

const ChatsIcon = conceptIcon(`nav-chats`)
/** S-3 (`shell.chatLead`): a chat row's plain lead glyph. */
const ChatLeadIcon = conceptIcon(CHATS_SHELL.chatLead as Parameters<typeof conceptIcon>[0])
const PrOpenIcon = conceptIcon(`pr-open`)
const PrMergedIcon = conceptIcon(`pr-merged`)
const PrStackIcon = conceptIcon(`pr-stack`)
const ArchiveIcon = conceptIcon(`ui-archive`)
const CheckIcon = conceptIcon(`ui-check`)

/** #EXP-1388: the selection bar's action glyphs (`chatSelectionActions`). */
export const CHAT_SELECTION_ICONS: Record<ChatSelectionAction, ReturnType<typeof conceptIcon>> = {
  markRead: conceptIcon(`ui-mark-read`),
  markUnread: conceptIcon(`ui-mark-unread`),
  archive: ArchiveIcon,
  unarchive: conceptIcon(`ui-unarchive`),
  delete: conceptIcon(`ui-delete`),
}

/** The Chats page header: THE page header (`page-header.tsx`, chats.json
 *  `shell.header`) titled `copy.title`. */
export function ChatsHeader({
  title = CHATS_COPY.title,
  ...props
}: Omit<ComponentProps<typeof PageHeader>, `title`> & { title?: string }) {
  return <PageHeader title={title} {...props} />
}

/** S-3: an agent's AVATAR glyph ×4: the viewer's Assistant = the Exponential
 *  brand mark in the foreground colour (never its stored icon/color), any
 *  other agent = its icon in its colour. Callers put it on the bg-muted disc. */
export function AgentAvatar({
  agent,
  className,
}: {
  agent: { icon: string; color: string; assistant?: boolean }
  className?: string
}) {
  if (agent.assistant) {
    return (
      <ExponentialLogo
        variant="light"
        className={cn(`shrink-0 text-foreground`, className)}
      />
    )
  }
  return <BoardGlyph board={agentGlyph(agent)} className={className} />
}

/** #EXP-1388 (owner on #1286): the touch selection mark on the disc's
 *  bottom-right corner, THE checkbox look (owner 2026-10-27: every check is
 *  the square Checkbox): the primary square at `selectBadgeRadius` with the
 *  Checkbox's check, ringed in the selected row's ground (the background
 *  under the fillActive tint, outer corner = radius + ring) so it reads cut
 *  out of the disc. */
export function ChatSelectBadge({ className }: { className?: string }) {
  const { selectBadge, selectBadgeRing, selectBadgeGlyph, selectBadgeRadius } = CHATS_SHELL
  const outer = selectBadge + 2 * selectBadgeRing
  const ringRadius = selectBadgeRadius + selectBadgeRing
  return (
    <span
      aria-hidden
      data-slot="chat-select-badge"
      className={cn(`absolute right-0 bottom-0 bg-background`, className)}
      style={{ width: outer, height: outer, borderRadius: ringRadius }}
    >
      <span
        className="flex size-full items-center justify-center bg-glass-active"
        style={{ padding: selectBadgeRing, borderRadius: ringRadius }}
      >
        <span
          className="flex size-full items-center justify-center bg-primary text-primary-foreground"
          style={{ borderRadius: selectBadgeRadius }}
        >
          <CheckIcon style={{ width: selectBadgeGlyph, height: selectBadgeGlyph }} />
        </span>
      </span>
    </span>
  )
}

/** The 52 lead DISC (bg muted) and what it holds (`lead`): the chat glyph
 *  (`shell.chatLead`) with the amber badge, the working mark, the root's PR
 *  glyph, else the bare chat glyph (S-3: the brand mark is the Assistant's
 *  avatar now, never a chat's). `avatar` = an agent row's avatar instead. #EXP-1388: a SELECTED row's disc steps one grey notch
 *  up (fillActive over muted) so it never blends into the highlight. */
export function ChatLeadDisc({
  lead,
  agent,
  selected = false,
  badge,
  team = null,
  avatar,
  className,
}: {
  lead: ChatLead
  /** The root's agent CLI (its working mark). */
  agent: string | null
  /** S-3: an agent row's avatar (`AgentAvatar`) in place of the chat glyph. */
  avatar?: ReactNode
  /** #EXP-1388: the row is selected (the stronger disc). */
  selected?: boolean
  /** #EXP-1388: the touch selection badge (`ChatSelectBadge`). */
  badge?: ReactNode
  /** The row's team mark (nav-badges.json `teamMark`); the selection check
   *  takes its corner. */
  team?: RowTeam | null
  className?: string
}) {
  const size = CHATS_SHELL.leadDisc
  let body: ReactNode
  if (lead === `working`) body = <AgentWorkingMark agent={agent} className="size-6" />
  else if (lead === `open`) body = <PrOpenIcon className="size-6 text-emerald-500" />
  else if (lead === `merged`) body = <PrMergedIcon className="size-6 text-violet-400" />
  else if (avatar) body = avatar
  else body = <ChatLeadIcon data-slot="chat-lead-glyph" className="size-6 text-muted-foreground" />
  return (
    <span
      data-slot="chat-lead"
      data-lead={lead}
      data-selected={selected || undefined}
      className={cn(
        `relative flex shrink-0 items-center justify-center rounded-full bg-muted`,
        selected && `bg-[linear-gradient(var(--glass-fill-active),var(--glass-fill-active))]`,
        className
      )}
      style={{ width: size, height: size }}
    >
      {body}
      {lead === `needs_you` && (
        <span
          aria-hidden
          data-slot="run-mark-badge"
          className={cn(
            `absolute right-2.5 top-2.5 size-2.5 rounded-full ring-2 ring-muted`,
            RUN_MARK_BADGE_CLASS.needs_input
          )}
        />
      )}
      {team && <TeamCorner team={team} lead={size} />}
      {badge}
    </span>
  )
}

/** The preview's copy prefix (`Question: `, `Plan: `, `You: `), painted at
 *  full emphasis before the muted rest. */
function previewParts(preview: ChatRowModel[`preview`]): { prefix: string; rest: string } {
  const kind = preview.kind
  // #EXP-1990: a teammate's line leads with their name, as `You: ` does.
  if (kind === `member`) {
    const at = preview.text.indexOf(`: `)
    return at > 0 ? { prefix: preview.text.slice(0, at + 2), rest: preview.text.slice(at + 2) } : { prefix: ``, rest: preview.text }
  }
  if (kind === `question` || kind === `plan` || kind === `you`) {
    const prefix = CHATS_COPY.preview[kind].split(`{text}`)[0] ?? ``
    if (prefix && preview.text.startsWith(prefix)) {
      return { prefix, rest: preview.text.slice(prefix.length) }
    }
  }
  return { prefix: ``, rest: preview.text }
}

/** A row's two text lines (a chat's and an agent row's alike): title +
 *  time, then the preview, the row word and the unread badge. */
function ChatRowText({
  title,
  time,
  needsYou,
  unreadCount,
  preview,
  word: wordKey = null,
  waiting = null,
  wall = null,
  marks = [],
  className,
}: {
  title: string
  time: string
  needsYou: boolean
  unreadCount: number
  preview: ChatRowModel[`preview`]
  word?: ChatRowModel[`word`]
  /** #NEW-49: what the root waits on (`sessionWaiting`), the `waiting` word's labels. */
  waiting?: string | null
  /** #FEED-263: the row's wall and its device's name (the `wall` word's text). */
  wall?: ChatWallWord | null
  /** #EDE-98: the title's glyphs (chats.json `chatMarks`). */
  marks?: readonly ChatMark[]
  className?: string
}) {
  const unread = unreadCount > 0
  const { prefix, rest } = previewParts(preview)
  const word = chatRowWordText(wordKey, waiting, wall)
  const row = { title, time, needsYou, unreadCount, preview, word: wordKey }
  const badge = rowBadge({ unreadCount, needsYou })
  // #EXP-2973 (chats.json A CHAT WITHOUT MESSAGES): the title alone, centred
  // in the height of a one-line preview; the word and badge trail beside it.
  const empty = preview.kind === `empty`
  const trailing = (
    <>
      {word && (
        // #NEW-49: a long word ("waiting on …") truncates; it never takes the preview's half.
        <span className="flex min-w-0 max-w-[45%] items-center gap-1 text-xs text-muted-foreground">
          {row.word === `stack` && <PrStackIcon className="size-3.5 shrink-0" />}
          <span className="truncate">{word}</span>
        </span>
      )}
      {/* #FEED-232: THE count badge (nav-badges.json `rowBadge`). */}
      <Badge count={badge.count} tone={badge.tone} data-slot="chat-unread" />
    </>
  )
  return (
      <span
        data-empty={empty || undefined}
        className={cn(
          // EXP-1554: the natives' row metrics (iOS 12pt vertical padding,
          // 3pt between the lines).
          `flex min-w-0 flex-1 flex-col gap-[3px] border-b border-glass-stroke py-3`,
          empty && `min-h-[70px] justify-center max-md:min-h-[68px]`,
          // Phones: no hairline inside the selected band (WhatsApp's).
          className
        )}
      >
        <span className={cn(`flex min-w-0 gap-2`, empty ? `items-center` : `items-baseline`)}>
          <span className="flex min-w-0 flex-1 items-center" style={{ gap: CHATS_SHELL.markGap }}>
            <span
              className={cn(
                `min-w-0 truncate text-[15px] text-foreground max-md:leading-snug`,
                unread ? `font-semibold` : `font-medium`
              )}
            >
              {row.title}
            </span>
            <ChatMarks marks={marks} />
            {empty && <span className="sr-only">{preview.text}</span>}
          </span>
          {empty ? (
            trailing
          ) : (
            <span
              className={cn(
                `shrink-0 text-xs tabular-nums`,
                row.needsYou ? `text-yellow-400` : unread ? `text-foreground` : `text-muted-foreground`
              )}
            >
              {row.time}
            </span>
          )}
        </span>
        {!empty && <span className="flex min-w-0 items-center gap-2">
          <span
            className={cn(
              `line-clamp-2 min-w-0 flex-1 text-sm leading-snug text-muted-foreground`,
              (row.preview.kind === `working` || row.preview.kind === `locked`) && `italic`
            )}
          >
            {prefix && <span className="text-foreground/85">{prefix}</span>}
            {rest}
          </span>
          {trailing}
        </span>}
      </span>
  )
}

/** The row's button classes, shared by a chat and the Archived entry. */
const ROW_CLASS = `flex w-full items-center gap-4 text-left outline-none transition-colors duration-fast active:bg-glass-active/40 focus-visible:bg-glass-active/40`

/** One chat (a ROOT session) as the flat list row. Right-click / long-press
 *  opens its menu through the platform's ONE menu host
 *  (`menuProps('chat', sessionId)`). A SELECTABLE row (#EXP-1388,
 *  `onSelectToggle`) is the issue row's on md+: the Checkbox column leads
 *  every row (shown on hover, always while selecting; a click toggles),
 *  the row fills on hover. Phones never shift (owner on #1286): a selected
 *  row is a full-width fillActive tint with `ChatSelectBadge` on its disc.
 *  While selecting `onRowClick` gets every click (a toggle, never an
 *  open). */
export function ChatRow({
  row,
  agent = null,
  waiting = null,
  wall = null,
  marks = [],
  team = null,
  onOpen,
  onRowClick,
  onRowPointerDown,
  onSelectToggle,
  selecting = false,
  selected = false,
  className,
  ...props
}: Omit<ComponentProps<`button`>, `onClick`> & {
  row: ChatRowModel
  /** #EXP-2027: the row's team mark on a cross-team list . */
  team?: RowTeam | null
  agent?: string | null
  /** #NEW-49: the root's `sessionWaiting` (the `waiting` word's labels). */
  waiting?: string | null
  /** #FEED-263: the row's wall (the `wall` word's text). */
  wall?: ChatWallWord | null
  /** #EDE-98: the title's glyphs (chats.json `chatMarks`). */
  marks?: readonly ChatMark[]
  onOpen?: (sessionId: string) => void
  /** #EXP-1388: the click with its modifiers (cmd/ctrl toggles, shift
   *  ranges); wins over `onOpen`. */
  onRowClick?: (sessionId: string, event: ReactMouseEvent<HTMLButtonElement>) => void
  /** #EXP-2027: the press that may start the row's drag onto a sidebar
   *  list (set = the row is a reorder source: `data-reorder-key`); a plain
   *  click still opens. */
  onRowPointerDown?: (sessionId: string, event: ReactPointerEvent<HTMLButtonElement>) => void
  /** #EXP-1388: the wide checkbox cell's click (shift = the range); set =
   *  the row is selectable. */
  onSelectToggle?: (sessionId: string, event: ReactMouseEvent<HTMLElement>) => void
  /** #EXP-1388: the list is selecting (every row leads with the glyph). */
  selecting?: boolean
  selected?: boolean
}) {
  const selectable = Boolean(onSelectToggle) || selecting
  const isSelected = selecting && selected
  return (
    <button
      type="button"
      data-testid={CHATS_TEST_IDS.chatRow}
      data-session-id={row.sessionId}
      data-selected={selecting ? selected : undefined}
      aria-pressed={selecting ? selected : undefined}
      {...menuProps(`chat`, row.sessionId)}
      data-reorder-key={onRowPointerDown ? row.sessionId : undefined}
      data-reorder-depth={onRowPointerDown ? `1` : undefined}
      data-reorder-indent={onRowPointerDown ? `0` : undefined}
      onDragStart={onRowPointerDown ? (event) => event.preventDefault() : undefined}
      onPointerDown={onRowPointerDown ? (event) => onRowPointerDown(row.sessionId, event) : undefined}
      {...props}
      // S-3: a DONE chat (every PR merged, nothing works) stays, dimmed as
      // a whole at `shell.dimOpacity`.
      data-dim={row.dim || undefined}
      style={row.dim ? { ...props.style, opacity: CHATS_SHELL.dimOpacity } : props.style}
      // Shift-click ranges: never the browser's text selection.
      onMouseDown={(event) => {
        if (event.shiftKey) event.preventDefault()
      }}
      onClick={
        onRowClick
          ? (event) => onRowClick(row.sessionId, event)
          : onOpen
            ? () => onOpen(row.sessionId)
            : undefined
      }
      className={cn(
        ROW_CLASS,
        // Phones: the row bleeds to the screen's edges (the page's px-4) so
        // the selected tint is full width; nothing inside moves.
        selectable && `group/row max-md:-mx-4 max-md:w-[calc(100%+2rem)] max-md:px-4 md:-mx-3 md:px-3 md:hover:bg-glass-row`,
        isSelected && `max-md:bg-glass-active`,
        className
      )}
    >
      {/* Wide: the issue rows' Checkbox column on every row (owner on
          #1283; hover-revealed like the issue row's; its recipe painted
          here: the row is already the button, a Radix button cannot
          nest). */}
      {selectable && (
        <span
          className="hidden shrink-0 items-center self-stretch md:flex"
          onMouseDown={(event) => {
            if (event.shiftKey) event.preventDefault()
          }}
          onClick={(event) => {
            event.stopPropagation()
            onSelectToggle?.(row.sessionId, event)
          }}
        >
          <span
            role="checkbox"
            aria-checked={selected}
            aria-label={`Select ${row.title}`}
            data-slot="checkbox"
            data-state={selected ? `checked` : `unchecked`}
            className={cn(
              CHECKBOX_CLASSES.root,
              `flex items-center justify-center transition-opacity`,
              selecting ? `opacity-100` : `opacity-0 group-hover/row:opacity-100`
            )}
          >
            {selected && <CheckIcon className={CHECKBOX_CLASSES.icon} />}
          </span>
        </span>
      )}
      <ChatLeadDisc
        lead={row.lead}
        agent={agent}
        selected={isSelected}
        team={team}
        badge={isSelected ? <ChatSelectBadge className="md:hidden" /> : undefined}
      />
      <ChatRowText
        title={row.title}
        time={row.time}
        needsYou={row.needsYou}
        unreadCount={row.unreadCount}
        preview={row.preview}
        word={row.word}
        waiting={waiting}
        wall={wall}
        marks={marks}
        className={isSelected ? `max-md:border-transparent` : undefined}
      />
    </button>
  )
}

/** #EXP-1388: the Archived entry, the list's first row while chats are
 *  archived (and the filter is All): the PLAIN `ui-archive` glyph (no disc)
 *  centred in the discs' column, `copy.archived.entry` and the count in
 *  the (muted) time slot, no preview line. It never moves. */
export function ChatArchivedRow({
  count,
  onOpen,
  aligned = false,
  className,
  ...props
}: Omit<ComponentProps<`button`>, `onClick`> & {
  count: number
  onOpen?: () => void
  /** Over selectable rows: the same inset and (wide) the checkbox column's
   *  room, so the discs line up. */
  aligned?: boolean
}) {
  return (
    <button
      type="button"
      data-testid={CHATS_TEST_IDS.chatArchived}
      {...props}
      onClick={onOpen}
      className={cn(
        ROW_CLASS,
        aligned && `max-md:-mx-4 max-md:w-[calc(100%+2rem)] max-md:px-4 md:-mx-3 md:px-3 md:hover:bg-glass-row`,
        className
      )}
    >
      {aligned && <span aria-hidden className="hidden size-4 shrink-0 md:block" />}
      <span
        data-slot="chat-archived-glyph"
        className="flex shrink-0 justify-center text-muted-foreground"
        style={{ width: CHATS_SHELL.leadDisc }}
      >
        <ArchiveIcon style={{ width: CHATS_SHELL.archivedGlyph, height: CHATS_SHELL.archivedGlyph }} />
      </span>
      <span className="flex min-w-0 flex-1 items-center gap-2 self-stretch border-b border-glass-stroke py-3">
        <span className="min-w-0 flex-1 truncate text-[15px] font-medium text-foreground">
          {CHATS_COPY.archived.entry}
        </span>
        <span className="shrink-0 text-xs tabular-nums text-muted-foreground">{count}</span>
      </span>
    </button>
  )
}

/** S-3: the agent rows' test id (no fixture id: web-only hook). */
export const CHAT_AGENT_ROW_TEST_ID = `chat-agent-row`

/** S-3 (chats.json AGENT ROWS): an agent pinned on top of the list: a chat
 *  row whose disc holds the agent's avatar (`AgentAvatar`), its name, the
 *  viewer's conversation's preview / time / unread; the amber needs-you
 *  badge on the avatar, busy only in the preview; never dim, never selectable. Right-click /
 *  long-press = the agent menu (`menuProps('agent', id)`). */
export function AgentChatRowButton({
  row,
  onOpen,
  team = null,
  aligned = false,
  className,
  ...props
}: Omit<ComponentProps<`button`>, `onClick`> & {
  row: AgentChatRow
  onOpen?: (agentId: string) => void
  /** #EXP-2027: the agent's team mark on a cross-team list . */
  team?: RowTeam | null
  /** Over selectable rows: the same inset and (wide) the checkbox column's
   *  room, so the discs line up. */
  aligned?: boolean
}) {
  // The avatar always (chats.json AGENT ROWS): needs you adds the amber
  // badge; busy reads in the preview (`working…`), never as the working mark.
  const lead: ChatLead = row.needsYou ? `needs_you` : `waiting`
  return (
    <button
      type="button"
      data-testid={CHAT_AGENT_ROW_TEST_ID}
      data-agent-id={row.agentId}
      data-assistant={row.assistant || undefined}
      {...menuProps(`agent`, row.agentId)}
      {...props}
      onClick={onOpen ? () => onOpen(row.agentId) : undefined}
      className={cn(
        ROW_CLASS,
        aligned && `max-md:-mx-4 max-md:w-[calc(100%+2rem)] max-md:px-4 md:-mx-3 md:px-3 md:hover:bg-glass-row`,
        className
      )}
    >
      {aligned && <span aria-hidden className="hidden size-4 shrink-0 md:block" />}
      <ChatLeadDisc lead={lead} agent={null} team={team} avatar={<AgentAvatar agent={row} className="size-6" />} />
      <ChatRowText
        title={row.name}
        time={row.time}
        needsYou={row.needsYou}
        unreadCount={row.unreadCount}
        preview={row.preview}
      />
    </button>
  )
}

/** An app's glyph (the web apps sidebar's `AppIcon`): its icon in its colour. */
function AppChatGlyph({ icon, color }: { icon: string | null; color: string | null }) {
  const Icon = getAppIcon({ icon })
  const ink = useInk()
  return <Icon className="size-6 shrink-0" style={{ color: ink(color) ?? undefined }} />
}

/** #EXP-1733: the app rows' test id (chats.json `testIds.appRow`). */
export const CHAT_APP_ROW_TEST_ID = CHATS_TEST_IDS.appRow

/** #EXP-1733 (chats.json APPS): an app's row between the Agents and the
 *  sessions: the agent row's look with the app's glyph in the disc, the
 *  viewer's session with the app for preview / time / unread; never
 *  selectable. A tap opens the app's chat. */
export function AppChatRowButton({
  row,
  onOpen,
  team = null,
  aligned = false,
  className,
  ...props
}: Omit<ComponentProps<`button`>, `onClick`> & {
  row: AppChatRow
  onOpen?: (slug: string) => void
  /** #EXP-2027: the app's team mark on a cross-team list . */
  team?: RowTeam | null
  aligned?: boolean
}) {
  const lead: ChatLead = row.needsYou ? `needs_you` : `waiting`
  return (
    <button
      type="button"
      data-testid={CHAT_APP_ROW_TEST_ID}
      data-app-id={row.appId}
      {...props}
      onClick={onOpen ? () => onOpen(row.slug) : undefined}
      className={cn(
        ROW_CLASS,
        aligned && `max-md:-mx-4 max-md:w-[calc(100%+2rem)] max-md:px-4 md:-mx-3 md:px-3 md:hover:bg-glass-row`,
        className
      )}
    >
      {aligned && <span aria-hidden className="hidden size-4 shrink-0 md:block" />}
      <ChatLeadDisc
        lead={lead}
        agent={null}
        team={team}
        avatar={<AppChatGlyph icon={row.icon} color={row.color} />}
      />
      <ChatRowText
        title={row.name}
        time={row.time}
        needsYou={row.needsYou}
        unreadCount={row.unreadCount}
        preview={row.preview}
      />
    </button>
  )
}

/** A section header of the list (`copy.sections`). */
/** #EXP-2423: past this many chat rows the list is windowed. */
export const CHAT_LIST_WINDOW_AT = 100
/** Estimated extents (px) before a row is measured. */
const CHAT_ROW_EXTENT = 64
const CHAT_HEADER_EXTENT = 32

interface ChatListItem {
  key: string
  node: () => ReactNode
  /** Estimated extent (px) before it is measured. */
  extent: number
}

/** #EXP-2423: a long chat list's rows and headers, windowed (eUI). */
function WindowedChatItems({ items }: { items: readonly ChatListItem[] }) {
  const itemKey = useCallback((index: number) => items[index]!.key, [items])
  const extent = useCallback((index: number) => items[index]!.extent, [items])
  const renderItem = useCallback((index: number) => items[index]!.node(), [items])
  return (
    <WindowedList
      className="relative w-full shrink-0 [&>.xui-list-item]:absolute [&>.xui-list-item]:inset-x-0 [&>.xui-list-item]:top-0"
      count={items.length}
      itemKey={itemKey}
      estimatedItemHeight={extent}
      renderItem={renderItem}
    />
  )
}

function ChatSectionHeader({ title }: { title: string }) {
  return (
    <div
      role="heading"
      aria-level={2}
      data-slot="chat-section"
      className="pt-2 pb-1 text-xs font-medium text-muted-foreground"
    >
      {title}
    </div>
  )
}

/** #FEED-191 (chats.json): THE list: `entry` (the phones' Needs you row), the
 *  agents, then `chatSections(rows)` under their headers, the Archived entry
 *  (when `archived` > 0) first under `chats`; `flat` (the Archived page) = the
 *  rows alone, no headers. The skeleton while the shapes load, else the empty
 *  state. `selection` non-null = the list SELECTS (#EXP-1388). */
export function ChatList({
  rows,
  agentRows = [],
  onOpenAgent,
  appRows = [],
  onOpenApp,
  agentOf,
  waitingOf,
  wallOf,
  marksOf,
  teamOf,
  agentTeamOf,
  appTeamOf,
  onRowPointerDown,
  loading = false,
  entering,
  emptyTitle,
  onOpen,
  archived = 0,
  onOpenArchived,
  selection = null,
  onRowClick,
  onSelectToggle,
  flat = false,
  entry,
  className,
}: {
  rows: readonly ChatRowModel[]
  /** S-3: the agents pinned on top (`agentChatRows`). */
  agentRows?: readonly AgentChatRow[]
  onOpenAgent?: (agentId: string) => void
  /** #EXP-1733: the team's apps between the agents and the sessions (`appChatRows`). */
  appRows?: readonly AppChatRow[]
  onOpenApp?: (slug: string) => void
  /** A root's agent CLI (its working mark). */
  agentOf?: (sessionId: string) => string | null
  /** #NEW-49: what a root waits on (`sessionWaiting`), else null. */
  waitingOf?: (sessionId: string) => string | null
  /** #FEED-263: a root's wall and its device's name, else null. */
  wallOf?: (sessionId: string) => ChatWallWord | null
  /** #EDE-98: a root's title glyphs (chats.json `chatMarks`). */
  marksOf?: (sessionId: string) => readonly ChatMark[]
  /** #EXP-2027: a row's team mark on a cross-team list, else null. */
  teamOf?: (sessionId: string) => RowTeam | null
  /** #EXP-2027: an agent row's team mark (by agent id), else null. */
  agentTeamOf?: (agentId: string) => RowTeam | null
  /** #EXP-2027: an app row's team mark (by app id), else null. */
  appTeamOf?: (appId: string) => RowTeam | null
  /** #EXP-2027: a chat row's press (its drag onto a sidebar list). */
  onRowPointerDown?: (sessionId: string, event: ReactPointerEvent<HTMLButtonElement>) => void
  loading?: boolean
  /** The `motion-enter` class for a row that arrived after the first paint. */
  entering?: (sessionId: string) => string
  emptyTitle?: string
  onOpen?: (sessionId: string) => void
  /** #EXP-1388: the archived count for the entry row (0 = no entry). */
  archived?: number
  onOpenArchived?: () => void
  /** #EXP-1388: the selected ids while selecting, else null. */
  selection?: ReadonlySet<string> | null
  onRowClick?: (sessionId: string, event: ReactMouseEvent<HTMLButtonElement>) => void
  /** #EXP-1388: the rows are selectable (the wide checkbox column). */
  onSelectToggle?: (sessionId: string, event: ReactMouseEvent<HTMLElement>) => void
  /** #FEED-191: no section headers (the Archived page). */
  flat?: boolean
  /** #FEED-191: what leads the list (the phones' `NeedsYouEntryRow`). */
  entry?: ReactNode
  className?: string
}) {
  if (loading) return <SkeletonRows rowHeight={76} />
  const empty = <EmptyState icon={ChatsIcon} title={emptyTitle ?? CHATS_LIST_COPY.empty} size="page" />
  if (rows.length === 0 && archived === 0 && agentRows.length === 0 && appRows.length === 0 && !entry) return empty
  const aligned = Boolean(onSelectToggle) || selection !== null
  const paint = (row: ChatRowModel) => (
    <ChatRow
      key={row.sessionId}
      row={row}
      agent={agentOf?.(row.sessionId) ?? null}
      waiting={waitingOf?.(row.sessionId) ?? null}
      wall={wallOf?.(row.sessionId) ?? null}
      marks={marksOf?.(row.sessionId)}
      team={teamOf?.(row.sessionId) ?? null}
      className={entering?.(row.sessionId)}
      onOpen={onOpen}
      onRowClick={onRowClick}
      onRowPointerDown={onRowPointerDown}
      onSelectToggle={onSelectToggle}
      selecting={selection !== null}
      selected={selection?.has(row.sessionId) ?? false}
    />
  )
  const archivedEntry =
    archived > 0 ? <ChatArchivedRow count={archived} onOpen={onOpenArchived} aligned={aligned} /> : null
  const sections = flat ? [] : chatSections(rows)
  if (rows.length > CHAT_LIST_WINDOW_AT) {
    // #EXP-2423: a long list paints only the rows near the viewport (the
    // eUI WindowedList), the same rows and headers in the same order.
    const items: ChatListItem[] = []
    const header = (key: string, title: string) =>
      items.push({ key: `h:${key}`, node: () => <ChatSectionHeader title={title} />, extent: CHAT_HEADER_EXTENT })
    if (entry) items.push({ key: `entry`, node: () => entry, extent: CHAT_ROW_EXTENT })
    if (agentRows.length > 0) {
      header(`agents`, CHATS_COPY.sections.agents)
      for (const row of agentRows)
        items.push({
          key: `a:${row.agentId}`,
          node: () => <AgentChatRowButton row={row} onOpen={onOpenAgent} team={agentTeamOf?.(row.agentId) ?? null} aligned={aligned} />,
          extent: CHAT_ROW_EXTENT,
        })
    }
    if (appRows.length > 0) {
      header(`apps`, CHATS_COPY.sections.apps)
      for (const row of appRows)
        items.push({
          key: `p:${row.appId}`,
          node: () => <AppChatRowButton row={row} onOpen={onOpenApp} team={appTeamOf?.(row.appId) ?? null} aligned={aligned} />,
          extent: CHAT_ROW_EXTENT,
        })
    }
    const pushRows = (own: readonly ChatRowModel[]) => {
      for (const row of own) items.push({ key: `s:${row.sessionId}`, node: () => paint(row), extent: CHAT_ROW_EXTENT })
    }
    if (flat) {
      if (archivedEntry) items.push({ key: `archived`, node: () => archivedEntry, extent: CHAT_HEADER_EXTENT })
      pushRows(rows)
    } else {
      for (const key of CHAT_SECTION_KEYS) {
        const own = sections.find((section) => section.key === key)?.rows ?? []
        const lead = key === `chats` ? archivedEntry : null
        if (own.length === 0 && !lead) continue
        header(key, CHATS_COPY.sections[key])
        if (lead) items.push({ key: `archived`, node: () => lead, extent: CHAT_HEADER_EXTENT })
        pushRows(own)
      }
    }
    return (
      <div data-slot="chat-list" data-testid="chat-list" data-windowed="" className={cn(`flex flex-col`, className)}>
        <WindowedChatItems items={items} />
      </div>
    )
  }
  return (
    <div data-slot="chat-list" data-testid="chat-list" className={cn(`flex flex-col`, className)}>
      {entry}
      {agentRows.length > 0 && (
        <>
          <ChatSectionHeader title={CHATS_COPY.sections.agents} />
          {agentRows.map((row) => (
            <AgentChatRowButton
              key={row.agentId}
              row={row}
              onOpen={onOpenAgent}
              team={agentTeamOf?.(row.agentId) ?? null}
              aligned={aligned}
            />
          ))}
        </>
      )}
      {appRows.length > 0 && (
        <>
          <ChatSectionHeader title={CHATS_COPY.sections.apps} />
          {appRows.map((row) => (
            <AppChatRowButton
              key={row.appId}
              row={row}
              onOpen={onOpenApp}
              team={appTeamOf?.(row.appId) ?? null}
              aligned={aligned}
            />
          ))}
        </>
      )}
      {rows.length === 0 && archived === 0 && empty}
      {flat ? (
        <>
          {archivedEntry}
          {rows.map(paint)}
        </>
      ) : (
        CHAT_SECTION_KEYS.map((key) => {
          const own = sections.find((section) => section.key === key)?.rows ?? []
          const lead = key === `chats` ? archivedEntry : null
          if (own.length === 0 && !lead) return null
          return (
            <div key={key} data-section={key} className="flex flex-col">
              <ChatSectionHeader title={CHATS_COPY.sections[key]} />
              {lead}
              {own.map(paint)}
            </div>
          )
        })
      )}
    </div>
  )
}
