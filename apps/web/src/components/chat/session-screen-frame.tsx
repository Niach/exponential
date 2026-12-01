import type { MouseEvent, ReactNode } from "react"
import {
  SESSION_SCREEN_BESIDE,
  SESSION_SCREEN_COPY,
  SESSION_SCREEN_TEST_IDS,
  type SessionScreen,
  type SessionScreenTab,
} from "@exp/domain-contract/session-screen"
import {
  HeaderBack,
  HeaderFoldContext,
  MOBILE_DETAIL_SCREEN_CLASS,
  MobileDetailHeader,
  PhoneHeaderTitle,
  SegmentedControl,
  useHeaderCollapse,
  useIsMobile,
} from "@exp/ui"
import { BackStackButton } from "@/components/chat/session-body"
import { cn } from "@/lib/utils"

// #EXP-1732 (fixtures/session-screen.json, its `$comment` = the spec): THE
// session screen's frame ×web, the same for every kind (a chat, an agent's
// or the Assistant's conversation, an app's editor session). It draws:
//
//   HEADER   the lead avatar, the title over ONE subtitle line, then the
//            tabs (#EXP-1762: ONE SegmentedControl `session-tabs` ON the
//            title row on wide, each label followed by its muted count;
//            phones keep it under the header, scrolling sideways), the
//            trailing slot (merge pill / Publish / call) and THE `…` (THE
//            session screen menu, #FEED-239: no gear).
//   BODY     `sessionScreen().layout` (#EXP-2295: NO RIGHT SIDEBAR): `chat`
//            = the chat full width, `tab` = the tab's body as the whole
//            content, `item` = the opened item as a PUSHED PAGE at every
//            width (its own header, `‹` + the item's title, replaces the
//            screen header AND the tabs); `beside` = ONLY an app's Preview
//            on wide: the chat (5fr, min 360px) : the live preview (7fr).
//
// The hosts (`chat-screen.tsx`, `apps/app-editor.tsx`) own the bodies and
// the route search; nothing here queries.


export interface SessionScreenFrameProps {
  /** `sessionScreen(...)` for this screen. */
  screen: SessionScreen
  /** The root's test id (`chat-page`, the app editor's). */
  testId: string
  /** The lead avatar (the chat's lead disc, the agent's disc, the brand
   *  mark, an app's BoardGlyph). */
  avatar: ReactNode
  title: string
  /** After the title (the private lock, an app's version pill). */
  titleTrailing?: ReactNode
  /** `sessionScreenSubtitle(...)`; blank = no line. */
  subtitle: string
  /** #EXP-1729: the subtitle's tone class (the app editor's `editorHeader`
   *  tone); absent = muted. */
  subtitleClass?: string
  /** #FEED-257 (session-screen.json): while the word is needs input, the
   *  line opens the waiting item (`sessionScreenWaiting`); absent = text. */
  onSubtitlePress?: (() => void) | null
  /** Before the `…`: the merge pill, an app's Publish, the call button. */
  trailing?: ReactNode
  /** THE `…` (THE session screen menu); gets the header button class. */
  menu?: (className: string) => ReactNode
  /** Phones: the header's back (to the list). */
  onBack?: () => void
  /** Wide: the inter-session back stack's `‹` (absent = none). */
  onPop?: () => void
  onTab: (tab: SessionScreenTab) => void
  /** THE chat body (the transcript, the Dock, the composer). */
  chat: ReactNode
  /** The active tab's body (unused while the active tab is chat). */
  pane: ReactNode
  /** The opened item's body (an issue, a session, a plan, settings). */
  item?: ReactNode
  /** The opened item's `‹` back (to the tab it came from). */
  onCloseItem?: () => void
  /** The opened item's title (its pushed page's header). */
  itemTitle?: string
  /** #EXP-1943: the opened item's muted second header line (the call
   *  view's date and agent, `Agent settings`, `Session details`); absent =
   *  the title alone. */
  itemSubtitle?: string | null
  /** Over the body (the voice call card). */
  overlay?: ReactNode
  /** #EDE-129 (find-in-chat.json WHERE THE BAR SITS): wide = the band over
   *  the chat column, compact = it replaces the phone header while open. */
  find?: { open: boolean; wide: ReactNode; compact: ReactNode }
  /** #EDE-99: the opened child session's own find (same places, over the item). */
  itemFind?: { open: boolean; wide: ReactNode; compact: ReactNode }
}

/** THE tab strip: the existing SegmentedControl, each label followed by its
 *  count as a muted number (none for null). #FEED-239: pressing ANY tab,
 *  the active one too, closes the opened item; a wide app's strip has no
 *  Chat segment, so while the chat is full width none is selected. */
export function SessionScreenTabs({
  screen,
  onTab,
  phone,
}: {
  screen: SessionScreen
  onTab: (tab: SessionScreenTab) => void
  phone: boolean
}) {
  // The SegmentedControl reports a CHANGE only: the active segment's press
  // reaches the host here (it closes an item over it).
  const pressActive = (event: MouseEvent<HTMLDivElement>) => {
    if (screen.open === null) return
    const trigger = (event.target as HTMLElement).closest(`[role="tab"]`)
    const id = trigger?.querySelector(`[data-tab]`)?.getAttribute(`data-tab`)
    if (id && id === screen.active) onTab(id as SessionScreenTab)
  }
  return (
    <div
      data-testid={SESSION_SCREEN_TEST_IDS.tabs}
      className={cn(`min-w-0`, phone && `-mx-3 overflow-x-auto px-3 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden`)}
      onClick={pressActive}
    >
      <SegmentedControl
        value={screen.active}
        onValueChange={onTab}
        className={phone ? `w-max` : undefined}
        options={screen.tabs.map((tab) => ({
          value: tab.id,
          disabled: tab.disabled,
          label: (
            <span className="flex items-center gap-1.5 whitespace-nowrap" data-tab={tab.id}>
              {tab.label}
              {tab.count !== null && (
                <span data-slot="session-tab-count" className="text-muted-foreground tabular-nums">
                  {tab.count}
                </span>
              )}
            </span>
          ),
        }))}
      />
    </div>
  )
}

export function SessionScreenFrame({
  screen,
  testId,
  avatar,
  title,
  titleTrailing,
  subtitle,
  subtitleClass = `text-muted-foreground`,
  onSubtitlePress,
  trailing,
  menu,
  onBack,
  onPop,
  onTab,
  chat,
  pane,
  item,
  onCloseItem,
  itemTitle,
  itemSubtitle,
  overlay,
  find,
  itemFind,
}: SessionScreenFrameProps) {
  const phone = useIsMobile()
  const collapse = useHeaderCollapse()
  const findBand = find?.open && !phone ? find.wide : null
  const itemFindBand = itemFind?.open && !phone ? itemFind.wide : null
  // #FEED-271: no tabs (an agent, the Assistant) = no strip at all.
  const tabs = screen.tabs.length > 0 ? <SessionScreenTabs screen={screen} onTab={onTab} phone={phone} /> : null

  const opened = item ? (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col" data-testid="session-item">
      {itemFindBand}
      {item}
    </div>
  ) : null
  const paneBody = opened ?? <div className="flex min-h-0 min-w-0 flex-1 flex-col">{pane}</div>

  let body: ReactNode
  if (screen.layout === `beside`) {
    // #EXP-2295: the ONE beside left: an app's Preview on wide.
    body = (
      <div
        data-testid={SESSION_SCREEN_TEST_IDS.beside}
        className="grid min-h-0 flex-1"
        style={{
          gridTemplateColumns: `minmax(${SESSION_SCREEN_BESIDE.chatMinWidth}px, ${SESSION_SCREEN_BESIDE.chat}fr) ${SESSION_SCREEN_BESIDE.pane}fr`,
        }}
      >
        <div className="flex min-h-0 min-w-0 flex-col border-r border-border">
          {findBand}
          {chat}
        </div>
        <div data-testid={SESSION_SCREEN_TEST_IDS.pane} className="flex min-h-0 min-w-0 flex-col">
          {paneBody}
        </div>
      </div>
    )
  } else if (screen.layout === `item` || screen.layout === `tab`) {
    body = <div data-testid={SESSION_SCREEN_TEST_IDS.pane} className="flex min-h-0 min-w-0 flex-1 flex-col">{paneBody}</div>
  } else {
    body = (
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        {findBand}
        {chat}
      </div>
    )
  }

  // #EXP-2295 (session-screen.json OPENED ITEM, wide = phones, only wider):
  // an opened item is a pushed page: ‹ + its title replace the screen
  // header and the tabs.
  if (!phone && screen.layout === `item` && item) {
    return (
      <div className="flex h-full min-h-0 flex-col" data-testid={testId} data-layout={screen.layout}>
        <div className="shrink-0 border-b border-border px-6 py-3">
          <div className="flex items-center gap-3">
            <HeaderBack label={SESSION_SCREEN_COPY.back} onClick={onCloseItem} data-testid="session-item-back" />
            <div className="min-w-0 flex-1">
              <h1 data-testid="session-item-title" className="truncate text-lg font-semibold tracking-tight">
                {itemTitle ?? ``}
              </h1>
              {itemSubtitle && <p className="truncate text-xs text-muted-foreground">{itemSubtitle}</p>}
            </div>
          </div>
        </div>
        {overlay}
        {opened}
      </div>
    )
  }

  // session-screen.json OPENED ITEM (phones): an opened item is a pushed page; its
  // own header (‹ + the item's title) replaces the screen header and tabs.
  if (phone && screen.layout === `item` && item) {
    return (
      <div className={MOBILE_DETAIL_SCREEN_CLASS} data-testid={testId} data-layout={screen.layout}>
        {itemFind?.open ? (
          itemFind.compact
        ) : (
          <MobileDetailHeader
            title={
              itemSubtitle ? (
                <PhoneHeaderTitle
                  disc={null}
                  title={<span data-testid="session-item-title">{itemTitle ?? ``}</span>}
                  subtitle={<span className="text-muted-foreground">{itemSubtitle}</span>}
                />
              ) : (
                <span data-testid="session-item-title">{itemTitle ?? ``}</span>
              )
            }
            onBack={onCloseItem}
            backLabel={SESSION_SCREEN_COPY.back}
          />
        )}
        {overlay}
        <div className="flex min-h-0 min-w-0 flex-1 flex-col" data-testid="session-item">
          {item}
        </div>
      </div>
    )
  }

  if (phone) {
    return (
      <div className={MOBILE_DETAIL_SCREEN_CLASS} data-testid={testId} data-layout={screen.layout}>
        {find?.open ? find.compact : <MobileDetailHeader
          title={
            <PhoneHeaderTitle
              disc={avatar}
              title={
                <span className="flex min-w-0 items-center gap-1.5">
                  <span className="truncate" data-testid="chat-title" data-header-title>
                    {title}
                  </span>
                  {titleTrailing}
                </span>
              }
              subtitle={
                subtitle ? (
                  onSubtitlePress ? (
                    <button
                      type="button"
                      data-testid="chat-header-subtitle"
                      className={cn(`max-w-full truncate text-left`, subtitleClass)}
                      onClick={(event) => {
                        event.stopPropagation()
                        onSubtitlePress()
                      }}
                    >
                      {subtitle}
                    </button>
                  ) : (
                    <span className={subtitleClass}>{subtitle}</span>
                  )
                ) : null
              }
            />
          }
          onBack={onBack}
          ref={collapse.ref}
          menu={
            // #EXP-2183 (header-actions.json COLLAPSE): the title keeps its
            // share of the bar, the Merge pill then the waiting chip fold.
            <HeaderFoldContext.Provider value={collapse.folded}>
              <span className="flex shrink-0 items-center gap-2">
                {trailing}
                {menu?.(``)}
              </span>
            </HeaderFoldContext.Provider>
          }
          below={tabs && <div className="px-3 pb-2">{tabs}</div>}
        />}
        {overlay}
        <div className="flex min-h-0 flex-1 flex-col">{body}</div>
      </div>
    )
  }

  return (
    <div className="flex h-full min-h-0 flex-col" data-testid={testId} data-layout={screen.layout}>
      <div className="shrink-0 border-b border-border px-6 py-3">
        <div className="flex items-center gap-3">
          <BackStackButton onPop={onPop} />
          {avatar}
          <div className="min-w-40 flex-1">
            <div className="flex min-w-0 items-center gap-2">
              <h1 data-testid="chat-title" className="min-w-0 truncate text-lg font-semibold tracking-tight">
                {title}
              </h1>
              {titleTrailing}
            </div>
            {subtitle &&
              (onSubtitlePress ? (
                <button
                  type="button"
                  data-testid="chat-header-subtitle"
                  className={cn(`block max-w-full cursor-pointer truncate text-left text-xs`, subtitleClass)}
                  onClick={onSubtitlePress}
                >
                  {subtitle}
                </button>
              ) : (
                <p data-testid="chat-header-subtitle" className={cn(`truncate text-xs`, subtitleClass)}>
                  {subtitle}
                </p>
              ))}
          </div>
          {/* #EXP-1762: ONE header line on wide: the tabs sit on the title
              row, before the merge pill and the `…`. */}
          {tabs && <div className="shrink-0">{tabs}</div>}
          <span className="flex shrink-0 items-center gap-2">
            {trailing}
            {menu?.(``)}
          </span>
        </div>
      </div>
      {overlay}
      {body}
    </div>
  )
}
