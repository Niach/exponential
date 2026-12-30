import { useMemo, useState } from "react"
import type * as React from "react"
import type { IconConcept } from "@exp/icons"
import { useNavigate, useRouterState } from "@tanstack/react-router"
import { inArray, useLiveQuery } from "@tanstack/react-db"
import type { App, Board, Device, Issue, SyncedRepository } from "@/db/schema"
import {
  appCollection,
  designSystemCollection,
  deviceCollection,
  issueCollection,
  repositoryCollection,
  sessionCollection,
} from "@/lib/collections"
import {
  AgentRunMark,
  conceptIcon,
  getBoardIcon,
  LiveDot,
  Menu,
  MenuGestureHost,
  menuProps,
  type MenuAnchor,
  type MenuEntry,
  type MenuSessionProps,
  useInk,
} from "@exp/ui"
import { DESIGN_SYSTEM_PAGES_COPY } from "@exp/domain-contract/design-system-pages"
import { repositoryName, SIDEBAR_DESIGN_SYSTEM_GLYPH, SIDEBAR_TREE_COPY, sidebarTeams } from "@exp/domain-contract/sidebar-tree"
import { NEEDS_YOU_COPY } from "@exp/domain-contract/needs-you"
import { CHATS_COPY } from "@exp/domain-contract/chats"
import type { Team } from "@/db/schema"
import { useTeamMemberships } from "@/hooks/use-team-data"
import { newTabMenuEntries } from "@/components/team/sidebar-menus"
import { useSidebarAssistant } from "@/hooks/use-sidebar-assistant"
import {
  closeTabs,
  isNewRunPath,
  NEW_RUN_TAB_KEY,
  routePathFromLocation,
  tabHref,
  tabKey,
  tabTeam,
  type WorkTab,
  type WorkTabPage,
  type WorkTabsState,
} from "@/lib/work-tabs"
import { GenuiTabs } from "@/components/genui-tabs"
import {
  updateWorkTabs,
  useWorkTabs,
} from "@/hooks/use-work-tabs"
import { useAgents, useSessionTitles, useChatsList } from "@/hooks/use-session-tree"
import { useSession } from "@/hooks/use-session"
import {
  sessionState,
  toTreeSession,
  type SessionRow,
  type ChatsListRow,
} from "@/lib/session-tree"
import { IssueStatusIcon } from "@/components/issue-properties/status-dropdown"
import { ChatRunMark, chatRunMarkState } from "@/components/team/sidebar-running"
import { AgentIcon } from "@/components/team/sidebar-agents"
import { AppIcon } from "@/components/team/sidebar-apps"
import { DRAFTS_LABEL, NavCiIcon, NavDraftsIcon } from "@/components/team/sidebar-nav-entries"
import { CI_PAGE_COPY } from "@exp/domain-contract/ci-page"
import { useDeviceGlyphs } from "@/hooks/use-device-glyphs"
import type { WorkTabsTeam } from "@/components/team/work-tabs-sync"

// EXP-870: the WORK TABS strip — browser-like tabs on the bare ground above
// the content card, md+ only (the desktop's title-band strip; phones keep
// their tab bar). The model is `lib/work-tabs.ts`, the writer
// `work-tabs-sync.tsx` (route-driven, EXP-1293); this only draws it:
//
//   * #EXP-2027: ONE strip across every member team (md+ has no active
//     team); each tab links with its own team's slug;
//   * a FLAT chip list in stored order: issues (status glyph + identifier +
//     title), chats (the agent mark — the spark while it works, amber
//     while it needs you — + the chat title), agents' channels (the
//     agent's icon in its color + its name) and raw sessions (the mark +
//     the session's name); #EXP-2124: pages too — Home (the New session
//     tab: the Home nav icon + `Home`), Needs you, Chats, Drafts (their nav
//     icon + label), a device (its glyph + name), a board (its icon in its
//     color + name), an app (its icon + name) and (#EXP-2171) a repository
//     (the repository glyph, muted, + its name);
//   * the ACTIVE chip is derived from the URL — never stored;
//   * every chip closes — its ×, a middle click, and Close / Close others /
//     Close all all reach it;
//   * #EXP-2696: the strip IS THE genUI Tabs `strip` (`GenuiTabs`): each
//     chip's lead a host glyph, the mono identifier leading its label; tabs
//     that do not fit fold into its "+N" (THE menu of the folded tabs);
//     a drag (or Ctrl/Cmd+Shift+arrow) reorders the stored tabs;
//   * EXP-1255: a chip's × shows only while the tab is hovered (or the × has
//     keyboard focus, `closable: hover`); #EXP-2124: the "+" after the last
//     tab opens THE new-tab menu (the Assistant, then New › per team);
//     Alt/Option+T opens Home's tab directly (`openNewRunPage`).

/** The work-tab chips' context-menu kind (`menuProps`). */
const TAB_MENU_KIND = `work-tab`

// #EXP-2124: the New session tab IS Home's: the Home nav concept (the
// sidebar's).
const NewRunIcon = conceptIcon(`nav-home`)
const DeviceDefaultIcon = conceptIcon(`ui-device-default`)
const RepositoryIcon = conceptIcon(`action-repository`)
const DesignSystemIcon = conceptIcon(SIDEBAR_DESIGN_SYSTEM_GLYPH as IconConcept)

/** The page tabs' leads + titles: the sidebar's nav entries. */
const PAGE_CHIPS: Record<WorkTabPage, { icon: React.ComponentType<{ className?: string }>; title: string }> = {
  "needs-you": { icon: conceptIcon(`nav-needs-you`), title: NEEDS_YOU_COPY.entry },
  chats: { icon: conceptIcon(`nav-chats`), title: CHATS_COPY.title },
  drafts: { icon: NavDraftsIcon, title: DRAFTS_LABEL },
  ci: { icon: NavCiIcon, title: CI_PAGE_COPY.title },
}

/** EXP-1255: the New session chip's title (#EXP-2124: Home's). */
export const NEW_RUN_TAB_TITLE = SIDEBAR_TREE_COPY.home
/** #EXP-2124: the + of the strip opens THE new-tab menu. */
export const NEW_TAB_MENU_TITLE = `New tab`

interface ChipModel {
  key: string
  tab: WorkTab
  identifier: string | null
  /** null = the tab's subject has not loaded yet (D8: a placeholder bar). */
  title: string | null
  lead: React.ReactNode
}

/** A chip's title, or the skeleton's short muted bar while its subject loads
 *  (D8: never the text "Loading…"). */
function ChipTitle({ title }: { title: string | null }) {
  if (title !== null) return <>{title}</>
  return (
    <span
      aria-hidden
      data-testid="work-tab-title-placeholder"
      className="inline-block h-2 w-16 rounded bg-muted align-middle"
    />
  )
}

export function WorkTabsStrip({
  teams,
  boards,
  team,
  teamSlug,
}: {
  /** The layout's team: the Assistant's chat route runs under it. */
  team: Team | null | undefined
  teamSlug: string
  /** Every member team. */
  teams: readonly WorkTabsTeam[]
  /** Every member team's boards. */
  boards: Board[] | undefined
}) {
  const ink = useInk()
  const navigate = useNavigate()
  const state = useWorkTabs()
  // The teams the open tabs belong to: the chats and agents lists read
  // only those.
  const tabTeamIds = useMemo(
    () =>
      [
        ...new Set(state.tabs.flatMap((tab) => tabTeam(tab)?.teamId ?? [])),
      ].sort(),
    [state.tabs]
  )
  const slugByTeam = useMemo(
    () => new Map(teams.map((team) => [team.id, team.slug])),
    [teams]
  )

  const issueIds = useMemo(
    () =>
      [
        ...new Set(
          state.tabs.flatMap((tab) => (tab.kind === `issue` ? [tab.issueId] : []))
        ),
      ].sort(),
    [state.tabs]
  )
  const sessionIds = useMemo(
    () =>
      [
        ...new Set(
          state.tabs.flatMap((tab) => (tab.kind === `session` ? [tab.sessionId] : []))
        ),
      ].sort(),
    [state.tabs]
  )
  const { data: issueRows } = useLiveQuery(
    (query) =>
      issueIds.length > 0
        ? query
            .from({ i: issueCollection })
            .where(({ i }) => inArray(i.id, issueIds))
        : undefined
  )
  const { data: sessionRows } = useLiveQuery(
    (query) =>
      sessionIds.length > 0
        ? query
            .from({ s: sessionCollection })
            .where(({ s }) => inArray(s.id, sessionIds))
        : undefined
  )
  const appIds = useMemo(
    () => [...new Set(state.tabs.flatMap((tab) => (tab.kind === `app` ? [tab.appId] : [])))].sort(),
    [state.tabs]
  )
  const { data: appRows } = useLiveQuery(
    (query) =>
      appIds.length > 0
        ? query.from({ a: appCollection }).where(({ a }) => inArray(a.id, appIds))
        : undefined
  )
  const appsById = useMemo(
    () => new Map(((appRows ?? []) as App[]).filter((row) => !row.deletedAt).map((row) => [row.id, row])),
    [appRows]
  )
  const designSystemIds = useMemo(
    () => [...new Set(state.tabs.flatMap((tab) => (tab.kind === `design-system` ? [tab.designSystemId] : [])))].sort(),
    [state.tabs]
  )
  const { data: designSystemRows } = useLiveQuery(
    (query) =>
      designSystemIds.length > 0
        ? query
            .from({ d: designSystemCollection })
            .where(({ d }) => inArray(d.id, designSystemIds))
            .select(({ d }) => ({ id: d.id, name: d.name }))
        : undefined
  )
  const designSystemNames = useMemo(
    () => new Map(((designSystemRows ?? []) as { id: string; name: string }[]).map((row) => [row.id, row.name])),
    [designSystemRows]
  )
  const repositoryIds = useMemo(
    () =>
      [
        ...new Set(state.tabs.flatMap((tab) => (tab.kind === `repository` ? [tab.repositoryId] : []))),
      ].sort(),
    [state.tabs]
  )
  const { data: repositoryRows } = useLiveQuery(
    (query) =>
      repositoryIds.length > 0
        ? query.from({ r: repositoryCollection }).where(({ r }) => inArray(r.id, repositoryIds))
        : undefined
  )
  const repositoriesById = useMemo(
    () => new Map(((repositoryRows ?? []) as SyncedRepository[]).map((row) => [row.id, row])),
    [repositoryRows]
  )
  const hasDeviceTabs = state.tabs.some((tab) => tab.kind === `device`)
  const { data: deviceRows } = useLiveQuery(
    (query) => (hasDeviceTabs ? query.from({ d: deviceCollection }) : undefined)
  )
  /** A device by its LOGICAL id (the device page's param; the row id too). */
  const devicesById = useMemo(() => {
    const map = new Map<string, Device>()
    const rows = (deviceRows ?? []) as Device[]
    for (const row of rows) map.set(row.id, row)
    for (const row of rows) map.set(row.deviceId, row)
    return map
  }, [deviceRows])
  const deviceGlyph = useDeviceGlyphs()
  const issuesById = useMemo(
    () => new Map(((issueRows ?? []) as Issue[]).map((row) => [row.id, row])),
    [issueRows]
  )
  const sessionList = useMemo(() => (sessionRows ?? []) as SessionRow[], [sessionRows])
  const sessionsById = useMemo(
    () => new Map(sessionList.map((row) => [row.id, row])),
    [sessionList]
  )
  // EXP-1341: a session tab reads THE display title (`sessionTitle`); a
  // held one (its shapes still loading) shows the placeholder.
  const { titles: sessionTitles } = useSessionTitles(sessionList)
  // Chat chips read their title + state off the Chats list (the ONE
  // model, `partitionChats`); agent chips off the Agents list. Neither
  // query runs while no such tab is open.
  const hasChatTabs = state.tabs.some((tab) => tab.kind === `chat`)
  const hasAgentTabs = state.tabs.some((tab) => tab.kind === `agent`)
  const { groups } = useChatsList(hasChatTabs ? tabTeamIds : null)
  const chatsById = useMemo(() => {
    const map = new Map<string, { row: ChatsListRow; live: boolean }>()
    for (const group of groups) {
      for (const row of group.rows) {
        map.set(row.sessionId, { row, live: group.key !== `recent` })
      }
    }
    return map
  }, [groups])
  const { data: authSession } = useSession()
  const { agents } = useAgents(hasAgentTabs ? tabTeamIds : null, authSession?.user?.id)
  const agentsById = useMemo(
    () => new Map(agents.map((agent) => [agent.agentId, agent])),
    [agents]
  )
  const boardSlugById = useMemo(
    () => new Map((boards ?? []).map((board) => [board.id, board.slug])),
    [boards]
  )
  const boardsById = useMemo(
    () => new Map((boards ?? []).map((board) => [board.id, board])),
    [boards]
  )
  /** A tab's team slug: the team's current one, else the one it opened under. */
  const tabTeamSlug = (tab: WorkTab): string | null => {
    const owner = tabTeam(tab)
    return owner ? (slugByTeam.get(owner.teamId) ?? (owner.teamSlug || null)) : null
  }

  const tabs = state.tabs

  // The active tab, off the URL alone.
  const pathname = useRouterState({ select: (s) => s.location.pathname })
  const activeKey = useMemo(() => {
    if (isNewRunPath(pathname)) {
      return tabs.some((tab) => tab.kind === `new`) ? NEW_RUN_TAB_KEY : null
    }
    const path = routePathFromLocation(pathname, null)
    if (!path) return null
    const match = tabs.find((tab) => {
      switch (path.kind) {
        case `agent`:
          return tab.kind === `agent` && tab.agentId === path.agentId
        case `session`:
          // EXP-1733: a root's `/sessions/<id>` is its chat's tab.
          return (
            (tab.kind === `chat` && tab.chatId === path.sessionId) ||
            (tab.kind === `session` && tab.sessionId === path.sessionId)
          )
        case `issue`: {
          if (tab.kind !== `issue`) return false
          const issue = issuesById.get(tab.issueId)
          return (
            issue?.identifier === path.identifier &&
            boardSlugById.get(issue.boardId) === path.boardSlug &&
            tabTeamSlug(tab) === path.teamSlug
          )
        }
        case `page`:
          return tab.kind === `page` && tab.page === path.page
        case `device`:
          return (
            tab.kind === `device` &&
            (tab.deviceId === path.deviceId || devicesById.get(path.deviceId)?.deviceId === tab.deviceId)
          )
        case `board`:
          return (
            tab.kind === `board` &&
            boardSlugById.get(tab.boardId) === path.boardSlug &&
            tabTeamSlug(tab) === path.teamSlug
          )
        case `app`:
          return (
            tab.kind === `app` &&
            appsById.get(tab.appId)?.slug === path.appSlug &&
            tabTeamSlug(tab) === path.teamSlug
          )
        case `repository`:
          return (
            tab.kind === `repository` &&
            repositoriesById.get(tab.repositoryId)?.slug === path.repoSlug &&
            tabTeamSlug(tab) === path.teamSlug
          )
        case `design-systems`:
          return tab.kind === `design-systems` && tabTeamSlug(tab) === path.teamSlug
        case `design-system`:
          return (
            tab.kind === `design-system` &&
            tab.designSystemId === path.designSystemId &&
            tabTeamSlug(tab) === path.teamSlug
          )
      }
    })
    return match ? tabKey(match) : null
    // `tabTeamSlug` reads `slugByTeam`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pathname, tabs, issuesById, boardSlugById, slugByTeam, devicesById, appsById, repositoriesById])

  const chipOf = (tab: WorkTab): ChipModel => {
    const key = tabKey(tab)
    switch (tab.kind) {
      case `new`:
        return {
          key,
          tab,
          identifier: null,
          title: NEW_RUN_TAB_TITLE,
          lead: <NewRunIcon className="size-3.5 text-muted-foreground" />,
        }
      case `page`: {
        const page = PAGE_CHIPS[tab.page]
        return {
          key,
          tab,
          identifier: null,
          title: page.title,
          lead: <page.icon className="size-3.5 text-muted-foreground" />,
        }
      }
      case `device`: {
        const device = devicesById.get(tab.deviceId)
        const Glyph = deviceGlyph(tab.deviceId)?.icon ?? DeviceDefaultIcon
        return {
          key,
          tab,
          identifier: null,
          title: device ? device.label || device.deviceId : null,
          lead: device ? (
            <Glyph className="size-3.5 text-muted-foreground" />
          ) : (
            <LiveDot tone="muted" />
          ),
        }
      }
      case `board`: {
        const board = boardsById.get(tab.boardId)
        const BoardGlyph = board ? getBoardIcon(board) : null
        return {
          key,
          tab,
          identifier: null,
          title: board ? board.name : null,
          lead:
            board && BoardGlyph ? (
              <BoardGlyph className="size-3.5 shrink-0" style={{ color: ink(board.color) }} />
            ) : (
              <LiveDot tone="muted" />
            ),
        }
      }
      case `app`: {
        const app = appsById.get(tab.appId)
        return {
          key,
          tab,
          identifier: null,
          title: app ? app.name : null,
          lead: app ? <AppIcon app={app} className="size-3.5" /> : <LiveDot tone="muted" />,
        }
      }
      case `repository`: {
        const repository = repositoriesById.get(tab.repositoryId)
        return {
          key,
          tab,
          identifier: null,
          title: repository ? repositoryName(repository.fullName) : null,
          lead: repository ? (
            <RepositoryIcon className="size-3.5 shrink-0 text-muted-foreground" />
          ) : (
            <LiveDot tone="muted" />
          ),
        }
      }
      case `design-systems`:
        return {
          key,
          tab,
          identifier: null,
          title: DESIGN_SYSTEM_PAGES_COPY.title,
          lead: <DesignSystemIcon className="size-3.5 shrink-0 text-muted-foreground" />,
        }
      case `design-system`: {
        const name = designSystemNames.get(tab.designSystemId)
        return {
          key,
          tab,
          identifier: null,
          title: name ?? null,
          lead: name !== undefined ? (
            <DesignSystemIcon className="size-3.5 shrink-0 text-muted-foreground" />
          ) : (
            <LiveDot tone="muted" />
          ),
        }
      }
      case `chat`: {
        const entry = chatsById.get(tab.chatId)
        return {
          key,
          tab,
          identifier: null,
          title: entry ? entry.row.title : null,
          lead: !entry ? (
            <LiveDot tone="muted" />
          ) : entry.live ? (
            <ChatRunMark row={entry.row} ringClassName="ring-background" />
          ) : (
            <AgentRunMark
              agent={sessionCollection.get(tab.chatId)?.cli ?? null}
              state="ended"
            />
          ),
        }
      }
      case `agent`: {
        const agent = agentsById.get(tab.agentId)
        return {
          key,
          tab,
          identifier: null,
          title: agent ? agent.name : null,
          lead: agent ? (
            <AgentIcon agent={agent} className="size-3.5" />
          ) : (
            <LiveDot tone="muted" />
          ),
        }
      }
      case `session`: {
        const row = sessionsById.get(tab.sessionId)
        return {
          key,
          tab,
          identifier: null,
          title: row ? (sessionTitles.get(row.id) ?? null) : null,
          lead: row ? <SessionMark row={row} /> : <LiveDot tone="muted" />,
        }
      }
      case `issue`: {
        const issue = issuesById.get(tab.issueId)
        return {
          key,
          tab,
          identifier: issue?.identifier ?? null,
          title: issue?.title ?? null,
          lead: issue ? (
            <IssueStatusIcon issue={issue} className="size-3.5!" />
          ) : (
            <LiveDot tone="muted" />
          ),
        }
      }
    }
  }

  const chips = tabs.map(chipOf)

  const close = (keys: string[]) =>
    updateWorkTabs((current) => closeTabs(current, keys))

  const open = (tab: WorkTab) => {
    const href = tabHref(
      tab,
      (issueId) => {
        const issue = issuesById.get(issueId)
        const boardSlug = issue ? boardSlugById.get(issue.boardId) : undefined
        return issue && boardSlug
          ? { boardSlug, identifier: issue.identifier }
          : null
      },
      (teamId) => slugByTeam.get(teamId) ?? null,
      (boardId) => boardSlugById.get(boardId) ?? null,
      (appId) => appsById.get(appId)?.slug ?? null,
      (repositoryId) => repositoriesById.get(repositoryId)?.slug ?? null
    )
    if (href) void navigate(href as never)
  }

  // #EXP-2124: THE new-tab menu: the Assistant, then New › per team in the
  // sidebar's order (a chat for every member; agent, app, board for owners).
  const me = authSession?.user?.id
  const assistant = useSidebarAssistant(team, teamSlug, me)
  const { myTeams, memberships } = useTeamMemberships(me)
  const newTabEntries = useMemo((): MenuEntry[] => {
    const byId = new Map(myTeams.map((row) => [row.id, row as Team]))
    const order = sidebarTeams(
      myTeams.map((row) => ({ id: row.id, name: row.name, kind: (row as { kind?: string }).kind ?? `team` }))
    )
    return newTabMenuEntries({
      assistant,
      teams: order.flatMap((id) => (byId.has(id) ? [byId.get(id) as Team] : [])),
      owners: new Set(memberships.filter((m) => m.role === `owner`).map((m) => m.teamId)),
      go: (href) => void navigate({ href }),
    })
  }, [assistant, myTeams, memberships, navigate])

  const allKeys = chips.map((chip) => chip.key)
  const chipsByKey = new Map(chips.map((chip) => [chip.key, chip]))
  // The menus the strip's + and +N open, at the button's box.
  const [newMenu, setNewMenu] = useState<MenuAnchor | null>(null)
  const [moreMenu, setMoreMenu] = useState<{ keys: string[]; anchor: MenuAnchor } | null>(null)
  const anchorOf = (box: DOMRect | null): MenuAnchor =>
    box ? { x: box.left, y: box.top, width: box.width, height: box.height } : { x: 0, y: 0, width: 0, height: 0 }

  // #EXP-2696: THE genUI Tabs `strip`: each chip's lead is a host glyph
  // (the live status / run mark), the mono identifier leads the label.
  const glyphs = Object.fromEntries(chips.map((chip) => [`work-tab:${chip.key}`, chip.lead]))
  const genuiTabs = chips.map((chip) => ({
    value: chip.key,
    label: [chip.identifier, chip.title].filter(Boolean).join(` `),
    icon: `work-tab:${chip.key}`,
    testId: `work-tab-${chip.key}`,
    // A right-click (or long-press) opens the tab menu through the strip's
    // gesture host, the way issue rows open theirs.
    attrs: menuProps(TAB_MENU_KIND, chip.key) as unknown as Record<`data-${string}`, string>,
  }))

  /** The work tab under a pointer event (its header's `data-value`). */
  const keyAt = (target: EventTarget) =>
    (target as HTMLElement).closest?.(`[role="tab"][data-value]`)?.getAttribute(`data-value`) ?? null

  const tabMenu = ({ target, open: menuOpen, onOpenChange }: MenuSessionProps) => {
    const others = allKeys.filter((key) => key !== target.id)
    return (
      <Menu
        mode="pointer"
        anchor={target.anchor}
        open={menuOpen}
        onOpenChange={onOpenChange}
        returnFocus={target.origin}
        aria-label="Tab actions"
        title="Tab"
        entries={[
          { kind: `item`, id: `close`, label: `Close`, onSelect: () => close([target.id]) },
          {
            kind: `item`,
            id: `close-others`,
            label: `Close others`,
            disabled: others.length === 0,
            onSelect: () => close(others),
          },
          { kind: `item`, id: `close-all`, label: `Close all`, onSelect: () => close(allKeys) },
        ]}
      />
    )
  }

  return (
    <MenuGestureHost menus={{ [TAB_MENU_KIND]: tabMenu }}>
      <div
        className="relative flex h-full min-w-0 flex-1 items-center"
        data-testid="work-tabs-strip"
        // EXP-907: the browser gesture — a MIDDLE click anywhere on a tab
        // closes it, exactly like its ×. The mousedown is swallowed too, or
        // Chrome opens its autoscroll cursor before the auxclick lands.
        onMouseDown={(event) => {
          if (event.button === 1 && keyAt(event.target)) event.preventDefault()
        }}
        onAuxClick={(event) => {
          if (event.button !== 1) return
          const key = keyAt(event.target)
          if (!key) return
          event.preventDefault()
          event.stopPropagation()
          close([key])
        }}
      >
        <GenuiTabs
          surfaceId="work-tabs"
          variant="strip"
          className="min-w-0 flex-1"
          // No tab of the strip = none selected (never the first).
          value={activeKey ?? NO_ACTIVE_TAB}
          tabs={genuiTabs}
          glyphs={glyphs}
          onChange={(key) => {
            const chip = chipsByKey.get(key)
            if (chip) open(chip.tab)
          }}
          // The active tab opens again (an app's root from one of its screens).
          onReselect={(key) => {
            const chip = chipsByKey.get(key)
            if (chip) open(chip.tab)
          }}
          // EXP-1255: a tab's × shows only while it is hovered (or focused).
          closable="hover"
          onClose={(key) => close([key])}
          onReorder={(order) =>
            updateWorkTabs((current) => reorderTabs(current, order))
          }
          onMore={(keys, box) => setMoreMenu({ keys, anchor: anchorOf(box) })}
          onNew={(box) => setNewMenu(anchorOf(box))}
          newTestId="work-tabs-new-run"
        />
        {newMenu && (
          <Menu
            mode="pointer"
            anchor={newMenu}
            open
            onOpenChange={(next) => {
              if (!next) setNewMenu(null)
            }}
            aria-label={NEW_TAB_MENU_TITLE}
            title={NEW_TAB_MENU_TITLE}
            data-testid="work-tabs-new-menu"
            entries={newTabEntries}
          />
        )}
        {moreMenu && (
          <Menu
            mode="pointer"
            anchor={moreMenu.anchor}
            open
            onOpenChange={(next) => {
              if (!next) setMoreMenu(null)
            }}
            aria-label="More tabs"
            title="Tabs"
            contentClassName="w-72"
            entries={moreMenu.keys.flatMap((key) => {
              const chip = chipsByKey.get(key)
              if (!chip) return []
              return [
                {
                  kind: `item` as const,
                  id: chip.key,
                  icon: (
                    <span className="flex size-3.5 shrink-0 items-center justify-center">
                      {chip.lead}
                    </span>
                  ),
                  label: (
                    <>
                      {chip.identifier && (
                        <span className="mr-1.5 font-mono text-xs text-muted-foreground">
                          {chip.identifier}
                        </span>
                      )}
                      <ChipTitle title={chip.title} />
                    </>
                  ),
                  onSelect: () => open(chip.tab),
                },
              ]
            })}
          />
        )}
      </div>
    </MenuGestureHost>
  )
}

/** The value no work tab has: the strip shows none selected. */
const NO_ACTIVE_TAB = `:none`

/** #EXP-2696: a strip drag / keyboard move: the tabs in the strip's new
 *  order (the keys it reports; a key it does not name keeps its place at
 *  the end). */
function reorderTabs(state: WorkTabsState, order: readonly string[]): WorkTabsState {
  const byKey = new Map(state.tabs.map((tab) => [tabKey(tab), tab]))
  const moved = order.flatMap((key) => byKey.get(key) ?? [])
  const rest = state.tabs.filter((tab) => !order.includes(tabKey(tab)))
  return { ...state, tabs: [...moved, ...rest] }
}

/** A raw session's mark: the working spark, amber while it needs you, the
 *  dimmed brand mark once it ended. */
function SessionMark({ row }: { row: SessionRow }) {
  const state = sessionState(toTreeSession(row))
  return (
    <AgentRunMark
      agent={row.cli}
      state={
        state === `done`
          ? `ended`
          : chatRunMarkState({
              needsYou: state === `needs_you`,
              busy: state === `working`,
            })
      }
      ringClassName="ring-background"
    />
  )
}
