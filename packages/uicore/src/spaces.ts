// #EXP-2024: the live view of an agent's space on Exponential Desktop, the
// TypeScript reference of fixtures/spaces.json (its $comment is the spec);
// the uicore-model crate replays the same cases (spaces.rs).

import fixture from "../fixtures/spaces.json" with { type: "json" }
import { LAYOUT } from "./layout"

/** A space the compositor lists: its id (`space-<n>`) and its grant's session. */
export interface SpaceInput {
  id: string
  session: string
}

/** A session row one of the shell's signed-in accounts holds, its title resolved from what the machine can read; null = no title can be read (#EDE-194). */
export interface SpaceSession {
  id: string
  title?: string | null
  parentId?: string | null
  rootId?: string | null
}

export interface SpaceRow {
  id: string
  session: string
  number: number | null
  title: string
  subtitle: string | null
}

export interface Extent {
  width: number
  height: number
}

export interface SpaceDisplay extends Extent {
  scale: number
}

/** #EDE-369: the Agent spaces window's box (its content, logical px) and its display's scale. */
export interface SpaceBox extends Extent {
  scale: number
}

/** A tile's picture in the window (logical px, from the content's top left). */
export interface SpaceRect extends Extent {
  x: number
  y: number
}

/** #EDE-369: the grid of live tiles. */
export interface SpaceGrid {
  columns: number
  rows: number
  scroll: boolean
  x: number
  y: number
  width: number
  height: number
  tile: Extent
  picture: Extent
  pixels: Extent
  rects: SpaceRect[]
}

/** #EDE-369: one space full screen. */
export interface SpaceFull {
  index: number
  count: number
  position: string
  previous: string | null
  next: string | null
  picture: SpaceRect
  pixels: Extent
}

/** A space's number: the `n` of `space-<n>`, 1 to 15 digits (exact as a number). */
export function spaceNumber(id: string): number | null {
  const m = /^space-(\d{1,15})$/.exec(id)
  return m ? Number(m[1]) : null
}

/** Trimmed of white space as both twins read it (JavaScript's and Unicode's White_Space: U+0085 too). */
function trimmed(s: string): string {
  return s.replace(/^[\s\u0085]+|[\s\u0085]+$/g, ``)
}

function untitled(id: string, n: number | null): string {
  return fixture.copy.untitled.replaceAll(`{n}`, () => (n === null ? id : String(n)))
}

/** The list's rows in the order of the spaces' numbers. */
export function spaceRows(spaces: SpaceInput[], sessions: SpaceSession[]): SpaceRow[] {
  const byId = new Map(sessions.map((s) => [s.id, s]))
  const rows = spaces.map((space) => {
    const number = spaceNumber(space.id)
    const session = byId.get(space.session)
    const own = trimmed(session?.title ?? ``)
    const root = session?.parentId && session.rootId ? byId.get(session.rootId) : undefined
    const chat = trimmed(root?.title ?? ``)
    return { id: space.id, session: space.session, number, title: own || untitled(space.id, number), subtitle: chat || null }
  })
  return rows.sort((a, b) => {
    if (a.number !== null && b.number !== null) return a.number - b.number
    if (a.number !== null) return -1
    if (b.number !== null) return 1
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0
  })
}

/** The pinned view's box for a space of `space` on `display`; #EDE-353: `fullscreen` = the whole display. */
/** #EDE-369: the size the Agent spaces window opens at on `display`. */
export function spaceWindow(display: SpaceDisplay): Extent {
  const { window } = fixture.constants
  const roomW = Math.max(display.width - 2 * LAYOUT.panelMargin, 0)
  const roomH = Math.max(display.height - LAYOUT.taskbarHeight - 2 * LAYOUT.panelMargin, 0)
  return { width: Math.min(window.width, roomW), height: Math.min(window.height, roomH) }
}

/** #EDE-369: the grid of `count` live tiles in the window's `box`. */
export function spaceGrid(count: number, box: SpaceBox): SpaceGrid {
  const { gridPadding: pad, gridGap: gap, tileBorder: border, tileFooter: footer, tileAspect: aspect, gridColumns: most } = fixture.constants
  const zero = { width: 0, height: 0 }
  if (count <= 0) return { columns: 0, rows: 0, scroll: false, x: 0, y: 0, width: 0, height: 0, tile: zero, picture: zero, pixels: zero, rects: [] }
  const roomW = Math.max(box.width - 2 * pad, 0)
  const roomH = Math.max(box.height - 2 * pad, 0)
  const sized = (columns: number) => {
    const width = Math.floor(Math.max(roomW - (columns - 1) * gap, 0) / columns)
    const picture = { width: Math.max(width - 2 * border, 0), height: Math.round(Math.max(width - 2 * border, 0) * aspect) }
    const rows = Math.ceil(count / columns)
    const tile = { width, height: picture.height + footer + 2 * border }
    return { columns, rows, picture, tile, height: rows * tile.height + (rows - 1) * gap }
  }
  const last = Math.min(count, most)
  let pick = sized(last)
  for (let columns = 1; columns <= last; columns++) {
    const s = sized(columns)
    if (s.height <= roomH) {
      pick = s
      break
    }
  }
  const { columns, rows, picture, tile, height } = pick
  const scroll = height > roomH
  const width = columns * tile.width + (columns - 1) * gap
  const rects: SpaceRect[] = scroll
    ? []
    : Array.from({ length: count }, (_, i) => ({ x: pad + (i % columns) * (tile.width + gap) + border, y: pad + Math.floor(i / columns) * (tile.height + gap) + border, ...picture }))
  const pixels = { width: Math.round(picture.width * box.scale), height: Math.round(picture.height * box.scale) }
  return { columns, rows, scroll, x: pad, y: pad, width, height, tile, picture, pixels, rects }
}

/** #EDE-369: space `current` of `ids` (the rows' order) full screen in the window's `box`; null = not listed. */
export function spaceFull(ids: string[], current: string, box: SpaceBox): SpaceFull | null {
  const { copy, constants } = fixture
  const at = ids.indexOf(current)
  if (at < 0) return null
  const picture = { x: 0, y: constants.fullBar, width: box.width, height: Math.max(box.height - constants.fullBar, 0) }
  return {
    index: at + 1,
    count: ids.length,
    position: copy.position.replaceAll(`{i}`, () => String(at + 1)).replaceAll(`{n}`, () => String(ids.length)),
    previous: at > 0 ? ids[at - 1] : null,
    next: at + 1 < ids.length ? ids[at + 1] : null,
    picture,
    pixels: { width: Math.round(picture.width * box.scale), height: Math.round(picture.height * box.scale) },
  }
}

/** #EDE-266: who drives a space (the compositor's `control`). */
export type SpaceControl = `agent` | `paused` | `person`

/** A trace line of the holder's session feed (`{title, icon, status}`). */
export interface TraceLine {
  title: string
  icon: string
  status: string
}

/** An entry of the holder's `sessions` feed: the chat `id`, its working sessions (`stop`) and their `trace`. */
export interface TraySession {
  id: string
  stop?: string[]
  trace?: TraceLine[]
}

export interface TrayInput {
  rows: SpaceRow[]
  /** The space the person picked; absent or gone = the first row. */
  selected?: string | null
  controls?: Record<string, SpaceControl>
  sessions?: TraySession[]
  /** #EDE-272: the sessions the person stopped (parked), oldest first. */
  stopped?: StoppedInput[]
  /** #EDE-340: the screen permissions in force, in the compositor's order. */
  screens?: ScreenInput[]
}

/** A screen permission in force: its chat (the pinned root) and that chat's title as the shell reads it (null = it cannot be read). */
export interface ScreenInput {
  session: string
  title?: string | null
}

export interface TrayScreen {
  session: string
  title: string
  subtitle: string
  stop: TrayAction
}

/** A parked session as the shell resolved it (a row's title and chat). */
export interface StoppedInput {
  session: string
  title?: string | null
  subtitle?: string | null
}

export interface TrayStopped {
  session: string
  title: string
  subtitle: string | null
  allow: TrayAction
}

export interface TrayAction {
  label: string
  icon: string
  value: string
}

export interface TrayMenuItem {
  label?: string
  value?: string
  icon?: string
  kind?: `separator`
  destructive?: boolean
  detail?: string
}

/** #EDE-369: a space's tile (the window's grid, its full screen, the tray's selection). */
export interface SpaceTile {
  id: string
  session: string
  title: string
  subtitle: string | null
  control: SpaceControl
  state: { label: string; icon: string; variant: string }
  now: string | null
  pause: TrayAction | null
  take: TrayAction
}

export interface TraySelected extends SpaceTile {
  trace: TraceLine[]
  open: TrayAction
}

export interface Tray {
  count: number
  shown: boolean
  badge: string
  list: boolean
  rows: (SpaceRow & { selected: boolean })[]
  selected: TraySelected | null
  menu: TrayMenuItem[]
  stopped: TrayStopped[]
  screens: TrayScreen[]
}

const action = (key: keyof typeof fixture.constants.trayIcons): TrayAction => ({ label: fixture.copy[key], icon: fixture.constants.trayIcons[key], value: key })

/** The holder's steps of a row's session: its entry's last `trayTrace` lines. */
function traceOf(row: SpaceRow, sessions: TraySession[]): TraceLine[] {
  const entry = sessions.find((s) => s.id === row.session || (s.stop ?? []).includes(row.session))
  return (entry?.trace ?? []).slice(-fixture.constants.trayTrace)
}

function tileOf(row: SpaceRow, input: TrayInput): SpaceTile {
  const { copy, constants } = fixture
  const control: SpaceControl = input.controls?.[row.id] ?? `agent`
  const running = [...traceOf(row, input.sessions ?? [])].reverse().find((line) => line.status === `running`)
  return {
    id: row.id,
    session: row.session,
    title: row.title,
    subtitle: row.subtitle,
    control,
    state: { label: copy[control], icon: constants.trayIcons[control], variant: constants.trayVariants[control] },
    now: running ? running.title : null,
    pause: control === `agent` ? action(`pause`) : control === `paused` ? action(`resume`) : null,
    take: action(control === `person` ? `handBack` : `takeOver`),
  }
}

/** #EDE-369: every space's tile, in the rows' order (`selected` is not read). */
export function spaceTiles(input: TrayInput): SpaceTile[] {
  return input.rows.map((row) => tileOf(row, input))
}

/** #EDE-266: the computer-use tray's popup and applet menu. */
export function cuTray(input: TrayInput): Tray {
  const { copy } = fixture
  const rows = input.rows
  const pick = rows.find((r) => r.id === input.selected) ?? rows[0]
  const count = rows.length
  const badge = count === 0 ? `` : count === 1 ? copy.spaceOne : copy.spaceMany.replaceAll(`{n}`, () => String(count))
  const selected: TraySelected | null = pick ? { ...tileOf(pick, input), trace: traceOf(pick, input.sessions ?? []), open: action(`open`) } : null
  const item = (a: TrayAction): TrayMenuItem => ({ label: a.label, value: a.value, icon: a.icon })
  const menu: TrayMenuItem[] = selected
    ? [item(selected.open), ...(selected.pause ? [item(selected.pause)] : []), item(selected.take), { kind: `separator` }, { ...item(action(`stop`)), destructive: true }]
    : []
  // #EDE-340: one row per chat with a screen permission in force (its first entry), each with Stop.
  const screens: TrayScreen[] = []
  for (const s of input.screens ?? []) {
    if (screens.some((r) => r.session === s.session)) continue
    screens.push({ session: s.session, title: trimmed(s.title ?? ``) || copy.chatUntitled, subtitle: copy.screenAllowed, stop: { ...action(`stop`), value: `takeBack` } })
  }
  if (screens.length > 0 && menu.length > 0) menu.push({ kind: `separator` })
  for (const s of screens) menu.push({ label: s.stop.label, value: `takeBack:${s.session}`, icon: s.stop.icon, destructive: true, detail: s.title })
  // #EDE-272: the parked sessions, each with Allow computer use again.
  const stopped: TrayStopped[] = (input.stopped ?? []).map((s) => ({ session: s.session, title: trimmed(s.title ?? ``) || copy.stoppedUntitled, subtitle: s.subtitle ?? null, allow: action(`allow`) }))
  if (stopped.length > 0 && menu.length > 0) menu.push({ kind: `separator` })
  for (const s of stopped) menu.push({ label: s.allow.label, value: `allow:${s.session}`, icon: s.allow.icon, detail: s.title })
  return { count, shown: count > 0 || stopped.length > 0 || screens.length > 0, badge, list: count > 1, rows: rows.map((r) => ({ ...r, selected: r.id === selected?.id })), selected, menu, stopped, screens }
}
