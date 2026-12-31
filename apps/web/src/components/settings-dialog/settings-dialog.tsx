import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { createPortal } from "react-dom"
import { useNavigate } from "@tanstack/react-router"
import { DEFAULT_THEME_ID, type NestedNode } from "@exponential_app/eui"
import {
  defineReactExtension,
  ExponentialSurface,
  useSurface,
  type ExtensionComponentProps,
  type HostPlugin,
  type SurfaceActionEvent,
} from "@exponential_app/eui-react"
import { getDeviceIconName, useColorMode, useIsMobile } from "@exp/ui"
import {
  SETTINGS_DIALOG_FRAME,
  SETTINGS_DIALOG_HEAD,
  SETTINGS_DIALOG_PAGES,
  SETTINGS_DIALOG_PHONE,
  SETTINGS_DIALOG_TEST_IDS,
  SETTINGS_SEARCH_COPY,
  devicePageDevice,
  settingsDialogGroups,
  settingsPageHead,
  type SettingsPageHead,
  settingsSearch,
  settingsSearchHead,
  settingsSearchWords,
  type SettingsDialogGroup,
} from "@exp/domain-contract/settings-dialog"
import { sidebarTeams } from "@exp/domain-contract/sidebar-tree"
import type { Team } from "@/db/schema"
import { exponentialUiIcons } from "@/lib/exponential-ui-icons"
import { getRuntimeConfig } from "@/lib/runtime-config"
import { PERSONAL_SETTINGS_PAGES } from "@/lib/app-paths"
import { isAdminUser } from "@/lib/auth/app-user"
import {
  closeSettings,
  setSettingsQuery,
  setSettingsTeam,
  showSettingsPage,
  useSettingsDialog,
  type SettingsDialogState,
} from "@/lib/settings-dialog-state"
import { useSession } from "@/hooks/use-session"
import { useSignOut } from "@/hooks/use-sign-out"
import { useTeamMemberships } from "@/hooks/use-team-data"
import { useTeamPermissions } from "@/hooks/use-team-permissions"
import { useSidebarDevices } from "@/hooks/use-sidebar-tree"
import { ChangelogSheet } from "@/components/whats-new"
import { openFeedbackWidget } from "@/components/feedback-widget-provider"
import { useFeedbackWidgetAvailable } from "@/components/feedback-button"
import { GettingStartedDialog, useGettingStartedEntryVisible } from "@/components/getting-started/getting-started-button"
import { GETTING_STARTED_TITLE } from "@/components/getting-started/getting-started-copy"
import { SettingsFilter } from "@/components/settings-dialog/settings-filter"
import { SettingsPageBody } from "@/components/settings-dialog/pages"

// #EXP-2549 (Danny 2026-12-07, draft v2; settings-nav.json `dialog`):
// SETTINGS IS ONE DIALOG. A genUI tree painted by the core catalog like the
// other three clients: the Dialog `size: panel` (860×600, below `sm` the
// full-screen sheet) holding a Sidebar (search Input over the nav Sections
// of Rows, the Team band's caption carrying the team switcher) and the page
// (head = Heading + muted description, then the page's own body). The body
// is the app's page, mounted through the host-only `SettingsPane` node; in
// search it renders in filter mode under its result band. Phones: the list
// (Page "Settings") → a page (Page with back), the title once in the bar.

const EVENTS = {
  open: `settings-open`,
  team: `settings-team`,
  search: `settings-search`,
  dialog: `settings-dialog`,
  back: `settings-back`,
  extra: `settings-extra`,
} as const

/** The page body the tree places: a host-only node (never in the catalogue). */
interface PaneProps {
  page: string
  filter?: string
  teamSlug: string
  userId: string
  sub: string | null
  search: Record<string, unknown>
  onCount?: (page: string, count: number) => void
}

// The host's live callbacks/state the node cannot carry. The resolved team
// rides the node itself (`team`): #EXP-2616, a cold load renders before the
// teams sync, and a team read from here never repainted the pane.
const PaneContext = { current: null as null | Omit<PaneProps, `page` | `filter` | `teamSlug`> }

function PanePainter({ props, rootProps }: ExtensionComponentProps) {
  const host = PaneContext.current
  const page = typeof props.page === `string` ? props.page : ``
  const filter = typeof props.filter === `string` ? props.filter : ``
  const teamSlug = typeof props.team === `string` ? props.team : ``
  if (!host || !page) return null
  const words = settingsSearchWords(filter)
  const body = (
    <SettingsPageBody
      page={page}
      sub={filter ? null : host.sub}
      teamSlug={teamSlug}
      search={filter ? {} : host.search}
      userId={host.userId}
    />
  )
  return (
    <div {...(rootProps as Record<string, string>)} style={{ display: `flex`, flexDirection: `column`, minWidth: 0 }} data-testid={filter ? undefined : SETTINGS_DIALOG_TEST_IDS.page}>
      {filter ? (
        <SettingsFilter words={words} pageLabel={SETTINGS_DIALOG_PAGES[page]?.label ?? ``} onCount={(count) => host.onCount?.(page, count)}>
          {body}
        </SettingsFilter>
      ) : (
        body
      )}
    </div>
  )
}

const PANE_EXTENSION = defineReactExtension({
  catalog: {
    id: `https://ui.exponential.at/catalogs/exponential-settings-host/v1`,
    name: `Exponential settings host`,
    extends: `https://ui.exponential.at/catalogs/core/v1`,
    components: {
      SettingsPane: {
        kind: `native`,
        group: `layout`,
        children: `none`,
        description: `The web app's settings page body (host only).`,
        props: {
          page: { type: `string`, required: true, description: `The page id.` },
          filter: { type: `string`, description: `The search query (filter mode).` },
          team: { type: `string`, description: `The resolved team's slug ('' = not synced yet), so its arrival repaints.` },
          sub: { type: `string`, description: `The page's open sub-page ('' = none).` },
          route: { type: `string`, description: `The page's search params (JSON), so a change repaints.` },
        },
      },
    },
  } as never,
  components: { SettingsPane: PanePainter },
})
const EXTENSIONS = [PANE_EXTENSION]
const EXTENSION_DEFS = [PANE_EXTENSION.catalog!]
const HOST_CATALOG_ID = PANE_EXTENSION.catalog!.id

/** The window's width: the Dialog panel frames at `sm`+, a sheet below. */
function useWindowWidth(): number {
  const [width, setWidth] = useState(() => (typeof window === `undefined` ? 1280 : window.innerWidth))
  useEffect(() => {
    const onResize = () => setWidth(window.innerWidth)
    window.addEventListener(`resize`, onResize)
    return () => window.removeEventListener(`resize`, onResize)
  }, [])
  return width
}

const PERSONAL_TEAM = `personal`

type Extra = { id: string; title: string; icon: string }

interface TreeInput {
  phone: boolean
  state: SettingsDialogState
  page: string | null
  groups: SettingsDialogGroup[]
  teams: { slug: string; name: string }[]
  teamSlug: string | null
  teamName: string
  devices: Map<string, { name: string; icon: string }>
  results: { page: string; title: string }[] | null
  noMatch: boolean
  resultHead: { title: string; caption: string } | null
  extras: Extra[]
}

function pageLabel(id: string, devices: TreeInput[`devices`]): string {
  const device = devicePageDevice(id)
  if (device !== null) return devices.get(device)?.name ?? device
  return SETTINGS_DIALOG_PAGES[id]?.label ?? id
}

function pageIcon(id: string, devices: TreeInput[`devices`]): string {
  const device = devicePageDevice(id)
  if (device !== null) return devices.get(device)?.icon ?? `ui-device`
  return SETTINGS_DIALOG_PAGES[id]?.icon ?? `settings-general`
}

function searchInput(): NestedNode {
  return {
    id: SETTINGS_DIALOG_TEST_IDS.search,
    component: `Input`,
    props: {
      label: SETTINGS_SEARCH_COPY.placeholder,
      name: `q`,
      placeholder: SETTINGS_SEARCH_COPY.placeholder,
      type: `search`,
      variant: `box`,
      size: `sm`,
      value: { "@path": `/q` },
    },
    on: { change: { event: { name: EVENTS.search } } },
  } as NestedNode
}

function navGroups(input: TreeInput): NestedNode[] {
  return input.groups.map((group) => {
    const switcher =
      group.id === `team` && input.teams.length > 0
        ? {
            trailing: {
              id: SETTINGS_DIALOG_TEST_IDS.switcher,
              component: `Select`,
              props: {
                name: `team`,
                triggerVariant: `inline`,
                value: input.teamSlug ?? ``,
                options: input.teams.map((team) => ({ label: team.name, value: team.slug })),
              },
              on: { change: { event: { name: EVENTS.team } } },
            },
          }
        : undefined
    return {
      id: `settings-group-${group.id}`,
      component: `Section`,
      props: group.label ? { title: group.label } : {},
      ...(switcher ? { slots: switcher } : {}),
      children: group.items.map((id) => ({
        id: `${SETTINGS_DIALOG_TEST_IDS.navRow}-${id.replace(/[^a-zA-Z0-9]/g, `_`)}`,
        component: `Row`,
        props: {
          title: pageLabel(id, input.devices),
          icon: pageIcon(id, input.devices),
          pressable: true,
          selected: !input.phone && !input.results && input.page === id,
          chevron: input.phone ? `right` : `none`,
        },
        on: { press: { event: { name: EVENTS.open, context: { page: id } } } },
      })),
    } as NestedNode
  })
}

/** The search results' head (it scrolls with them). */
function resultsHead(title: string, description: string): NestedNode {
  return {
    id: `settings-head`,
    component: `Stack`,
    props: { direction: `vertical`, gap: `xs` },
    children: [
      { id: `settings-head-title`, component: `Heading`, props: { text: title, level: `h3` } },
      ...(description ? [{ id: `settings-head-description`, component: `Text`, props: { text: description, variant: `muted` } }] : []),
    ],
  } as NestedNode
}

/** #EXP-2998: a page's head, above its scroller: whose setting it is (the
 *  team's or the device's icon and name, plain text), then the page. */
function pageHead(head: SettingsPageHead, icon: string | null): NestedNode {
  return {
    id: `settings-head`,
    component: `Box`,
    style: { display: `flex`, flexDirection: `row`, alignItems: `center`, gap: 8, flexShrink: 0, minWidth: 0, paddingTop: 28, paddingBottom: 16, paddingLeft: 32, paddingRight: 56 },
    children: [
      ...(icon ? [{ id: `settings-head-icon`, component: `Icon`, props: { name: icon } }] : []),
      ...(head.scope
        ? [
            { id: `settings-head-scope`, component: `Text`, props: { text: head.scope, variant: `title`, lines: 1 }, style: { minWidth: 0, flexShrink: 1 } },
            { id: `settings-head-separator`, component: `Icon`, props: { name: `ui-chevron-right`, size: `sm`, tone: `neutral` } },
          ]
        : []),
      {
        id: `settings-head-title`,
        component: `Heading`,
        props: { text: head.title, level: `h3` },
        ...(head.scope ? { "@accessibility": { label: `${head.scope} ${SETTINGS_DIALOG_HEAD.separator} ${head.title}` } } : {}),
      },
    ],
  } as NestedNode
}

function headDescription(description: string, inset = 0): NestedNode[] {
  if (!description) return []
  return [{ id: `settings-head-description`, component: `Text`, props: { text: description, variant: `muted` }, style: { paddingHorizontal: inset } } as NestedNode]
}

function pane(page: string, team: string | null, filter?: string, state?: { sub: string | null; search: Record<string, unknown> }): NestedNode {
  // `team`, `sub` + `route` ride the node so the surface repaints the pane
  // when only the team resolves (a cold load, #EXP-2616), the sub-page or the
  // page's search changes (a board row inside All boards).
  const props = filter ? { page, team: team ?? ``, filter } : { page, team: team ?? ``, sub: state?.sub ?? ``, route: JSON.stringify(state?.search ?? {}) }
  return { id: `settings-pane-${page.replace(/[^a-zA-Z0-9]/g, `_`)}${filter ? `-f` : ``}`, component: `SettingsPane`, props } as NestedNode
}

function resultBody(input: TreeInput): NestedNode[] {
  if (!input.results || !input.resultHead) return []
  const empty: NestedNode[] = [
      {
        id: `settings-search-empty`,
        component: `EmptyState`,
        props: { icon: `search`, title: SETTINGS_SEARCH_COPY.empty.replace(`{query}`, input.state.query.trim()), size: `list` },
      } as NestedNode,
  ]
  const groups = input.results.map(
    (result) =>
      ({
        id: `${SETTINGS_DIALOG_TEST_IDS.resultGroup}-${result.page.replace(/[^a-zA-Z0-9]/g, `_`)}`,
        component: `Section`,
        props: { title: result.title, actionLabel: SETTINGS_SEARCH_COPY.open },
        on: { action: { event: { name: EVENTS.open, context: { page: result.page } } } },
        children: [pane(result.page, input.teamSlug, input.state.query)],
      }) as NestedNode
  )
  return input.noMatch ? [...empty, ...groups] : groups
}

function wideTree(input: TreeInput): NestedNode {
  const head = input.page && !input.results ? headOf(input, input.page) : null
  const right: NestedNode[] = input.results
    ? [resultsHead(input.resultHead!.title, input.noMatch ? `` : input.resultHead!.caption), ...resultBody(input)]
    : input.page
      ? [...headDescription(head!.description), pane(input.page, input.teamSlug, undefined, input.state)]
      : []
  return dialogFrame({
    id: `settings-shell`,
    component: `Sidebar`,
    props: { width: SETTINGS_DIALOG_FRAME.sidebar, collapseBelow: `never` },
    style: { height: `100%` },
    slots: {
      sidebar: {
        id: SETTINGS_DIALOG_TEST_IDS.nav,
        component: `Box`,
        style: { display: `flex`, flexDirection: `column`, gap: 4, padding: 12, height: `100%`, overflowY: `auto` },
        children: [searchInput(), ...navGroups(input)],
      },
    },
    children: [
      {
        id: `settings-column`,
        component: `Box`,
        style: { display: `flex`, flexDirection: `column`, height: `100%`, minHeight: 0 },
        children: [
          ...(head ? [pageHead(head, headIcon(input, head))] : []),
          {
            id: `settings-pane`,
            component: `Box`,
            style: { display: `flex`, flexDirection: `column`, flexGrow: 1, minHeight: 0, gap: 24, paddingTop: head ? 8 : 28, paddingBottom: 28, paddingHorizontal: 32, overflowY: `auto` },
            children: right,
          },
        ],
      },
    ],
  } as NestedNode)
}

function phoneTree(input: TreeInput): NestedNode {
  if (input.page && !input.results) {
    const head = headOf(input, input.page)
    const icon = headIcon(input, head)
    return dialogFrame({
      id: `settings-phone-page`,
      component: `Page`,
      props: { title: head.heading, back: true },
      ...(icon ? { slots: { leading: { id: `settings-head-icon`, component: `Icon`, props: { name: icon } } } } : {}),
      on: { back: { event: { name: EVENTS.back } } },
      children: [
        ...headDescription(head.description, 4),
        pane(input.page, input.teamSlug, undefined, input.state),
      ],
    } as NestedNode)
  }
  const extras: NestedNode[] = input.extras.length
    ? [
        {
          id: `settings-group-extras`,
          component: `Section`,
          children: input.extras.map((extra) => ({
            id: `settings-extra-${extra.id}`,
            component: `Row`,
            props: { title: extra.title, icon: extra.icon, pressable: true },
            on: { press: { event: { name: EVENTS.extra, context: { id: extra.id } } } },
          })),
        } as NestedNode,
      ]
    : []
  return dialogFrame({
    id: `settings-phone-list`,
    component: `Page`,
    props: { title: SETTINGS_DIALOG_PHONE.title, back: false },
    children: input.results
      ? [searchInput(), ...(!input.noMatch ? [{ id: `settings-results-caption`, component: `Text`, props: { text: input.resultHead!.caption, variant: `muted` } } as NestedNode] : []), ...resultBody(input)]
      : [searchInput(), ...navGroups(input), ...extras],
  } as NestedNode)
}

function headIcon(input: TreeInput, head: SettingsPageHead): string | null {
  if (!head.icon) return null
  return devicePageDevice(input.page ?? ``) !== null ? pageIcon(input.page!, input.devices) : head.icon
}

function headOf(input: TreeInput, page: string) {
  return settingsPageHead(page, { team: input.teamName || null, device: null, deviceName: pageLabel(page, input.devices) })
}

function dialogFrame(child: NestedNode): NestedNode {
  return {
    id: SETTINGS_DIALOG_TEST_IDS.dialog,
    component: `Dialog`,
    props: { title: SETTINGS_DIALOG_PHONE.title, size: `panel`, open: true },
    on: { change: { event: { name: EVENTS.dialog } } },
    children: [child],
  } as NestedNode
}

export function SettingsDialog({ routeTeamSlug, userId }: { routeTeamSlug: string | null; userId: string }) {
  const state = useSettingsDialog()
  if (!state.open) return null
  return <OpenSettingsDialog state={state} routeTeamSlug={routeTeamSlug} userId={userId} />
}

function OpenSettingsDialog({ state, routeTeamSlug, userId }: { state: SettingsDialogState; routeTeamSlug: string | null; userId: string }) {
  const phone = useIsMobile()
  const navigate = useNavigate()
  const { data: session } = useSession()
  const handleSignOut = useSignOut()
  const feedbackAvailable = useFeedbackWidgetAvailable()
  const { myTeams } = useTeamMemberships(userId)
  const teams = useMemo(() => {
    const byId = new Map((myTeams as Team[]).map((team) => [team.id, team]))
    return sidebarTeams((myTeams as Team[]).map((team) => ({ id: team.id, name: team.name, kind: team.kind ?? `` })))
      .map((id) => byId.get(id)!)
      .filter((team) => team.kind !== PERSONAL_TEAM)
  }, [myTeams])
  const teamSlug = (state.team && teams.some((team) => team.slug === state.team) ? state.team : null) ?? (routeTeamSlug && teams.some((team) => team.slug === routeTeamSlug) ? routeTeamSlug : null) ?? teams[0]?.slug ?? null
  const team = teams.find((row) => row.slug === teamSlug) ?? null
  const permissions = useTeamPermissions(team)
  const [isCloud, setIsCloud] = useState(false)
  useEffect(() => {
    void getRuntimeConfig().then((config) => setIsCloud(Boolean(config?.isCloud)))
  }, [])
  const sidebarDevices = useSidebarDevices(userId, [])
  const mine = useMemo(() => sidebarDevices.filter((device) => device.mine), [sidebarDevices])
  const devices = useMemo(
    () => new Map(mine.map((device) => [device.id, { name: device.name, icon: getDeviceIconName(device.device) as string }])),
    [mine]
  )
  const platform = phone ? (`web-mobile` as const) : (`web` as const)
  const viewer = useMemo(
    () => ({
      platform,
      isOwner: permissions.isOwner,
      isCloud,
      device: null,
      devices: mine.map((device) => ({ id: device.id, name: device.name })),
      teams: teams.map((row) => row.slug),
    }),
    [platform, permissions.isOwner, isCloud, mine, teams]
  )
  const groups = useMemo(() => settingsDialogGroups(viewer), [viewer])
  // Wide always shows a page (the list is the phones'); a page the viewer
  // cannot see (an owner page for a member) opens the group's first.
  const visible = useMemo(() => new Set(groups.flatMap((group) => group.items)), [groups])
  let page = state.page
  if (!phone && page === null) page = groups[0]?.items[0] ?? `account`
  const pageKnown = page === null || visible.has(page) || page === `agents` || page === `boards` || devicePageDevice(page) !== null
  const membersResolved = team === null || permissions.isMember || permissions.isOwner
  if (!pageKnown && membersResolved && page !== null) {
    const group = groups.find((row) => row.id === ((PERSONAL_SETTINGS_PAGES as readonly string[]).includes(page!) ? `personal` : `team`))
    page = group?.items[0] ?? groups[0]?.items[0] ?? `account`
  }

  // Search: the index picks the pages, the page's own render (filter mode)
  // says whether its rows still match.
  const [counts, setCounts] = useState<Record<string, number>>({})
  const query = state.query
  const words = settingsSearchWords(query)
  const indexed = useMemo(() => (words.length > 0 ? settingsSearch(query, viewer) : null), [query, viewer, words.length])
  useEffect(() => setCounts({}), [query])
  // Every indexed page keeps its band mounted (filter mode hides one whose
  // rows do not match after all); the head counts what is shown.
  const shown = indexed ? indexed.filter((group) => counts[group.page] !== 0) : null
  const results = indexed ? indexed.map((group) => ({ page: group.page, title: SETTINGS_DIALOG_PAGES[group.page]?.label ?? group.page })) : null
  const resultHead = shown
    ? settingsSearchHead(
        query,
        shown.map((group) => ({ page: group.page, rows: Array.from({ length: counts[group.page] ?? group.rows.length }, () => ({ label: `` })) }))
      )
    : null
  const noMatch = shown !== null && shown.length === 0

  const gettingStartedVisible = useGettingStartedEntryVisible(team)
  const [whatsNewOpen, setWhatsNewOpen] = useState(false)
  const [gettingStartedOpen, setGettingStartedOpen] = useState(false)
  const extras: Extra[] = phone
    ? [
        ...(gettingStartedVisible ? [{ id: `getting-started`, title: GETTING_STARTED_TITLE, icon: `nav-getting-started` }] : []),
        ...(isAdminUser(session?.user) ? [{ id: `admin`, title: `Admin`, icon: `nav-admin` }] : []),
        { id: `whats-new`, title: `What's new`, icon: `nav-changelog` },
        ...(feedbackAvailable ? [{ id: `report-bug`, title: `Report bug`, icon: `nav-report-bug` }] : []),
        { id: `sign-out`, title: `Sign out`, icon: `nav-sign-out` },
      ]
    : []

  const input: TreeInput = {
    phone,
    state,
    page,
    groups,
    teams: teams.map((row) => ({ slug: row.slug, name: row.name })),
    teamSlug,
    teamName: team?.name ?? ``,
    devices,
    results,
    noMatch,
    resultHead,
    extras,
  }
  const tree = phone ? phoneTree(input) : wideTree(input)

  const onCount = useCallback((id: string, count: number) => {
    setCounts((current) => (current[id] === count ? current : { ...current, [id]: count }))
  }, [])
  PaneContext.current = { userId, sub: state.sub, search: state.search, onCount }

  const onAction = (event: SurfaceActionEvent) => {
    const payload = (event.payload ?? {}) as Record<string, unknown>
    switch (event.name) {
      case EVENTS.open: {
        const target = event.context.page
        if (typeof target === `string`) showSettingsPage(target)
        return
      }
      case EVENTS.team:
        if (typeof payload.value === `string`) setSettingsTeam(payload.value)
        return
      case EVENTS.search:
        setSettingsQuery(typeof payload.value === `string` ? payload.value : ``)
        return
      case EVENTS.dialog:
        if (payload.open === false) closeSettings()
        return
      case EVENTS.back:
        showSettingsPage(null)
        return
      case EVENTS.extra:
        switch (event.context.id) {
          case `getting-started`:
            setGettingStartedOpen(true)
            return
          case `admin`:
            closeSettings()
            void navigate({ to: `/admin` })
            return
          case `whats-new`:
            setWhatsNewOpen(true)
            return
          case `report-bug`:
            closeSettings()
            openFeedbackWidget()
            return
          case `sign-out`:
            closeSettings()
            void handleSignOut()
            return
        }
    }
  }

  return (
    <>
      {/* FEED-366 / EXP-2615: the dialog is a <body> portal like every app
          overlay, so it stacks by OPENING order with them at z-50: what its
          pages open (Prompt, Dialog, Sheet, Picker, menus, tooltips) is
          appended after it and paints above it, and it paints above a dialog
          it was opened from. In the app tree it sat before every <body>
          portal whatever opened last. */}
      {createPortal(<SettingsSurface tree={tree} query={query} onAction={onAction} />, document.body)}
      <ChangelogSheet open={whatsNewOpen} onOpenChange={setWhatsNewOpen} />
      {team && phone && (
        <GettingStartedDialog team={team} teamSlug={team.slug} open={gettingStartedOpen} onOpenChange={setGettingStartedOpen} />
      )}
    </>
  )
}

function SettingsSurface({ tree, query, onAction }: { tree: NestedNode; query: string; onAction: (event: SurfaceActionEvent) => void }) {
  const surface = useSurface({ surfaceId: `settings-dialog`, catalogId: HOST_CATALOG_ID, extensions: EXTENSION_DEFS, initial: tree, data: { q: query } })
  const width = useWindowWidth()
  const { setNested, setData } = surface
  const painted = useRef(tree)
  useEffect(() => {
    if (painted.current === tree) return
    painted.current = tree
    setNested(tree)
  }, [setNested, tree])
  // The field is the dialog's: a cleared search (Open, a page) clears it.
  const shown = useRef(query)
  useEffect(() => {
    if (shown.current === query) return
    shown.current = query
    setData(`/q`, query)
  }, [query, setData])
  const actionRef = useRef(onAction)
  actionRef.current = onAction
  const host = useMemo<HostPlugin>(
    () => ({
      icons: exponentialUiIcons,
      onAction: (event) => {
        if (event.name === EVENTS.search) shown.current = typeof (event.payload as { value?: unknown } | undefined)?.value === `string` ? String((event.payload as { value: string }).value) : ``
        actionRef.current(event)
      },
    }),
    []
  )
  // `settings-dialog-surface` (styles.css): the overlay layer at z-50, the
  // app overlays' tier, so opening order (the <body> portal above) decides.
  return <ExponentialSurface surface={surface} host={host} theme={DEFAULT_THEME_ID} mode={useColorMode()} extensions={EXTENSIONS} width={width} className="settings-dialog-surface" />
}
