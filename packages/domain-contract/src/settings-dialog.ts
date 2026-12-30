// #EXP-2549 (Danny 2026-12-07, draft v2): SETTINGS IS ONE DIALOG ×4.
// Locked by `fixtures/settings-nav.json` `dialog` (its `$comment` is the
// spec): the groups of the nav (web md+ / desktop: the dialog's Sidebar;
// phones: the full-screen list), every page's head, the deep links and the
// search over every row. Mirrors: desktop `domain::settings_dialog`, iOS
// ExpCore `SettingsDialog`, Android `domain.SettingsDialog`; every platform's
// test replays `dialogCases`, `linkCases` and `searchCases`.

import fixture from "../fixtures-runtime/settings-nav.json" with { type: "json" }

export type SettingsDialogPlatform = `web` | `web-mobile` | `desktop` | `ios` | `android`
export type SettingsDialogVisibility = `all` | `owner` | `ownerCloud`

export interface SettingsDialogPage {
  label: string
  icon: string
  /** Personal pages and About: the muted line under the head. */
  description?: string
  /** Whose setting it is: the head names that team / this device. */
  scope?: `team` | `device`
  visible: SettingsDialogVisibility
  platforms?: SettingsDialogPlatform[]
}

export interface SettingsDialogGroupSpec {
  id: string
  label: string | null
  platforms?: SettingsDialogPlatform[]
  switcher?: boolean
  items: string[]
}

export interface SettingsDialogGroup {
  id: string
  /** The caption, `{device}` filled; null = no caption. */
  label: string | null
  /** Page ids; a remote device = `device:<deviceId>`. */
  items: string[]
}

export interface SettingsDialogViewer {
  platform: SettingsDialogPlatform
  isOwner: boolean
  isCloud: boolean
  /** The viewer's THIS device (desktop only). */
  device?: { id: string; name: string } | null
  /** The viewer's own devices, in the devices list's order. */
  devices: ReadonlyArray<{ id: string; name: string }>
  /** The viewer's teams (slugs); none = no Team group. */
  teams: ReadonlyArray<string>
}

export interface SettingsIndexRow {
  label: string
  description?: string
}

const DIALOG = fixture.dialog as unknown as {
  frame: { sidebar: number }
  pages: Record<string, SettingsDialogPage>
  groups: SettingsDialogGroupSpec[]
  phone: { title: string; groups: SettingsDialogGroupSpec[]; webOnly: string[] }
  head: { teamIcon: string; deviceIcon: string; separator: string; scopeMax: number }
  links: { aliases: Record<string, string>; phoneAliases: Record<string, string>; subs: Record<string, string> }
  search: {
    placeholder: string
    title: string
    caption: string
    rowsWord: { one: string; other: string }
    pagesWord: { one: string; other: string }
    empty: string
    open: string
    render: `page`
  }
  testIds: Record<
    `dialog` | `nav` | `navRow` | `search` | `page` | `results` | `resultGroup` | `switcher` | `close`,
    string
  >
  index: Record<string, { sections?: string[]; rows: SettingsIndexRow[] }>
}

export const SETTINGS_DIALOG_FRAME = DIALOG.frame
export const SETTINGS_DIALOG_PAGES = DIALOG.pages
export const SETTINGS_DIALOG_GROUPS = DIALOG.groups
export const SETTINGS_DIALOG_PHONE = DIALOG.phone
export const SETTINGS_DIALOG_HEAD = DIALOG.head
export const SETTINGS_DIALOG_LINKS = DIALOG.links
export const SETTINGS_SEARCH_COPY = DIALOG.search
export const SETTINGS_DIALOG_TEST_IDS = DIALOG.testIds
export const SETTINGS_SEARCH_INDEX = DIALOG.index

/** The personal and This device pages: no team in their scope. */
export const SETTINGS_PERSONAL_PAGES = [`account`, `assistant`, `notifications`, `security`, `about`] as const
export const SETTINGS_DEVICE_PAGES = SETTINGS_DIALOG_GROUPS.find((g) => g.id === `this-device`)?.items ?? []

export const isPhonePlatform = (platform: SettingsDialogPlatform) =>
  platform === `ios` || platform === `android` || platform === `web-mobile`

/** A remote device's page id. */
export const devicePageId = (deviceId: string) => `device:${deviceId}`
/** The device id of a `device:<id>` page, else null. */
export const devicePageDevice = (page: string): string | null =>
  page.startsWith(`device:`) ? page.slice(`device:`.length) : null

/** Whether a page shows for a viewer on a platform (`visible` + `platforms`). */
export function settingsPageVisible(
  id: string,
  viewer: Pick<SettingsDialogViewer, `platform` | `isOwner` | `isCloud`>
): boolean {
  const page = SETTINGS_DIALOG_PAGES[id]
  if (!page) return false
  if (page.platforms && !page.platforms.includes(viewer.platform)) return false
  switch (page.visible) {
    case `all`:
      return true
    case `owner`:
      return viewer.isOwner
    case `ownerCloud`:
      return viewer.isOwner && viewer.isCloud
  }
}

/** THE nav: the groups a viewer sees, in order (an empty group is dropped). */
export function settingsDialogGroups(viewer: SettingsDialogViewer): SettingsDialogGroup[] {
  const phone = isPhonePlatform(viewer.platform)
  const specs = phone ? SETTINGS_DIALOG_PHONE.groups : SETTINGS_DIALOG_GROUPS
  const out: SettingsDialogGroup[] = []
  for (const group of specs) {
    if (group.platforms && !group.platforms.includes(viewer.platform)) continue
    if (group.id === `team` && viewer.teams.length === 0) continue
    const items: string[] = []
    for (const item of group.items) {
      if (item === `@devices`) {
        for (const device of viewer.devices) if (device.id !== viewer.device?.id) items.push(devicePageId(device.id))
        continue
      }
      if (phone && viewer.platform !== `web-mobile` && SETTINGS_DIALOG_PHONE.webOnly.includes(item)) continue
      if (settingsPageVisible(item, viewer)) items.push(item)
    }
    if (items.length === 0) continue
    const label = group.label && viewer.device ? group.label.replace(`{device}`, viewer.device.name) : group.label
    out.push({ id: group.id, label, items })
  }
  return out
}

export interface SettingsPageHead {
  title: string
  /** The muted line (personal pages and About), else empty. */
  description: string
  /** The team or device the page changes; null = none, or not synced yet. */
  scope: string | null
  /** The scope's icon; a remote device's page: the device's. */
  icon: string | null
  /** The whole head as one line (the phones' top bar). */
  heading: string
}

/** `text` in at most `max` characters, a longer one clipped with `…`. */
export function clipText(text: string, max: number): string {
  const chars = [...text]
  return chars.length <= max ? text : `${chars.slice(0, max - 1).join(``).trimEnd()}…`
}

/** A page's head (`headCases`): whose setting it is, then its label. */
export function settingsPageHead(
  id: string,
  context: { team?: string | null; device?: string | null; deviceName?: string | null } = {}
): SettingsPageHead {
  const { teamIcon, deviceIcon, separator, scopeMax } = SETTINGS_DIALOG_HEAD
  if (devicePageDevice(id) !== null) {
    const name = context.deviceName ?? ``
    return { title: name, description: ``, scope: null, icon: deviceIcon, heading: name }
  }
  const page = SETTINGS_DIALOG_PAGES[id]
  const title = page?.label ?? ``
  const name = page?.scope === `team` ? context.team : page?.scope === `device` ? context.device : null
  if (!name) return { title, description: page?.description ?? ``, scope: null, icon: null, heading: title }
  return {
    title,
    description: ``,
    scope: name,
    icon: page?.scope === `team` ? teamIcon : deviceIcon,
    heading: `${clipText(name, scopeMax)} ${separator} ${title}`,
  }
}

export interface SettingsTarget {
  /** null = the phones' list. */
  page: string | null
  /** The team slug in the switcher. */
  team: string | null
  /** A page's own sub-page (`b-1`, `new`, `activity`…). */
  sub: string | null
}

const PERSONAL_SET = new Set<string>([...SETTINGS_PERSONAL_PAGES, ...SETTINGS_DEVICE_PAGES])

function firstVisible(items: readonly string[], viewer: Pick<SettingsDialogViewer, `platform` | `isOwner` | `isCloud`>) {
  return items.find((id) => settingsPageVisible(id, viewer)) ?? null
}

/**
 * DEEP LINKS (`linkCases`): a settings URL → the page the dialog opens on.
 * `/settings[/<id>]`, `/t/<team>/settings[/<id>[/<sub>]]`,
 * `/devices/<id>/settings`, `~/settings/<id>` (the current team). Null = not
 * a settings link.
 */
export function settingsLinkTarget(
  path: string,
  viewer: Pick<SettingsDialogViewer, `platform` | `isOwner` | `isCloud`> & {
    currentTeam: string | null
    thisDevice?: string | null
  }
): SettingsTarget | null {
  const phone = isPhonePlatform(viewer.platform)
  const clean = path.trim().split(/[?#]/)[0]!.replace(/\/+$/, ``)
  let team: string | null
  let segments: string[]
  let teamIndex = false
  const device = /^\/devices\/([^/]+)\/settings$/.exec(clean)
  if (device) {
    const id = decodeURIComponent(device[1]!)
    const own = viewer.platform === `desktop` && viewer.thisDevice != null && id === viewer.thisDevice
    return { page: own ? `device` : devicePageId(id), team: viewer.currentTeam, sub: null }
  }
  const teamPath = /^\/t\/([^/]+)\/settings(?:\/(.*))?$/.exec(clean)
  if (clean === `~/settings` || clean.startsWith(`~/settings/`)) {
    team = viewer.currentTeam
    segments = clean.slice(`~/settings`.length).split(`/`).filter(Boolean)
  } else if (clean === `/settings` || clean.startsWith(`/settings/`)) {
    team = viewer.currentTeam
    segments = clean.slice(`/settings`.length).split(`/`).filter(Boolean)
  } else if (teamPath) {
    team = decodeURIComponent(teamPath[1]!)
    segments = (teamPath[2] ?? ``).split(`/`).filter(Boolean)
    teamIndex = true
  } else {
    return null
  }
  if (segments.length === 0) {
    if (phone) return { page: null, team, sub: null }
    const teamItems = SETTINGS_DIALOG_GROUPS.find((g) => g.id === `team`)!.items
    return { page: teamIndex ? firstVisible(teamItems, viewer) : `account`, team, sub: null }
  }
  let id = SETTINGS_DIALOG_LINKS.aliases[segments[0]!] ?? segments[0]!
  if (phone) id = SETTINGS_DIALOG_LINKS.phoneAliases[id] ?? id
  let sub: string | null = segments.length > 1 ? segments.slice(1).join(`/`) : null
  if (!settingsPageVisible(id, viewer)) {
    const group = PERSONAL_SET.has(id) ? `personal` : `team`
    id = firstVisible(SETTINGS_DIALOG_GROUPS.find((g) => g.id === group)!.items, viewer) ?? `account`
    sub = null
  }
  return { page: id, team, sub }
}

// ── Search ────────────────────────────────────────────────────────────────

/** Case- and diacritic-folded, as the search compares. */
export function foldSearchText(text: string): string {
  return text.normalize(`NFKD`).replace(/\p{M}/gu, ``).toLowerCase()
}

/** The query's words (empty = no search). */
export function settingsSearchWords(query: string): string[] {
  return foldSearchText(query).split(/\s+/).filter(Boolean)
}

/** Whether ONE row matches: every word in its label, description or page label. */
export function settingsRowMatches(
  words: readonly string[],
  row: { label: string; description?: string | null },
  pageLabel: string
): boolean {
  if (words.length === 0) return false
  const haystack = foldSearchText(`${row.label} ${row.description ?? ``} ${pageLabel}`)
  return words.every((word) => haystack.includes(word))
}

export interface SettingsSearchGroup {
  page: string
  rows: SettingsIndexRow[]
}

/** THE results over the index (`searchCases`): the pages with matching
 *  rows, in nav order (remote devices excluded), each with its rows in
 *  page order. */
export function settingsSearch(query: string, viewer: SettingsDialogViewer): SettingsSearchGroup[] {
  const words = settingsSearchWords(query)
  if (words.length === 0) return []
  const out: SettingsSearchGroup[] = []
  for (const group of settingsDialogGroups(viewer)) {
    for (const page of group.items) {
      if (devicePageDevice(page) !== null) continue
      const label = SETTINGS_DIALOG_PAGES[page]?.label ?? page
      const rows = (SETTINGS_SEARCH_INDEX[page]?.rows ?? []).filter((row) => settingsRowMatches(words, row, label))
      if (rows.length > 0) out.push({ page, rows })
    }
  }
  return out
}

/** The results head: `Results for “q”` over `4 settings on 2 pages`. */
export function settingsSearchHead(query: string, groups: readonly SettingsSearchGroup[]): { title: string; caption: string } {
  const rows = groups.reduce((sum, group) => sum + group.rows.length, 0)
  const copy = SETTINGS_SEARCH_COPY
  return {
    title: copy.title.replace(`{query}`, query.trim()),
    caption: copy.caption
      .replace(`{rows}`, String(rows))
      .replace(`{rowsWord}`, rows === 1 ? copy.rowsWord.one : copy.rowsWord.other)
      .replace(`{pages}`, String(groups.length))
      .replace(`{pagesWord}`, groups.length === 1 ? copy.pagesWord.one : copy.pagesWord.other),
  }
}

export interface SettingsSearchSection {
  page: string
  /** The band's caption: the page's label. */
  title: string
  /** The band's action (`search.open`): opens the page, clears the search. */
  action: string
  /** The band's node id (`testIds.resultGroup`-<page>). */
  id: string
  /** What the band holds: `page` = the PAGE ITSELF in filter mode (its
   *  matching rows, live controls and all), never index rows. */
  render: `page`
}

export interface SettingsSearchView {
  title: string
  /** The muted count line ('' when nothing matches). */
  caption: string
  sections: SettingsSearchSection[]
  /** The EmptyState title when nothing matches, else null. */
  empty: string | null
}

/** THE results pane (`searchCases[].view`): head, then one band per page
 *  with matches (nav order) holding the page in filter mode; null = no
 *  search (an empty query). Counts are the index's; a renderer re-counts
 *  what its filtered pages really show. */
export function settingsSearchView(query: string, viewer: SettingsDialogViewer): SettingsSearchView | null {
  if (settingsSearchWords(query).length === 0) return null
  const groups = settingsSearch(query, viewer)
  const head = settingsSearchHead(query, groups)
  return {
    title: head.title,
    caption: groups.length === 0 ? `` : head.caption,
    sections: groups.map((group) => ({
      page: group.page,
      title: SETTINGS_DIALOG_PAGES[group.page]?.label ?? group.page,
      action: SETTINGS_SEARCH_COPY.open,
      id: `${SETTINGS_DIALOG_TEST_IDS.resultGroup}-${group.page.replace(/[^a-zA-Z0-9]/g, `_`)}`,
      render: SETTINGS_SEARCH_COPY.render,
    })),
    empty: groups.length === 0 ? SETTINGS_SEARCH_COPY.empty.replace(`{query}`, query.trim()) : null,
  }
}
