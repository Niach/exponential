// #VAPP-358 (docs/spec/apps.md §7.6, home-widgets.json APP): the home-screen
// widgets an app offers. The package body's `widgets` (a host key like
// `events`: the engine never reads it) say what a widget shows and offers;
// the server computes the value from the app's records as the member reads
// them, and a button runs on THE path of a notification's button
// (`runMemberAction`): no agent, no session, no tokens.
import { createHash } from "node:crypto"
import { TRPCError } from "@trpc/server"
import { and, eq, inArray, isNull } from "drizzle-orm"
import { fillQueryTemplates, parseRecordsJson } from "@exponential_app/eui/host/query"
import { navigateTarget } from "@exponential_app/eui/host"
import type { AppWidgetCard } from "@exp/domain-contract/home-widgets"
import { db } from "@/db/connection"
import { apps, teamMembers, teams, type App, type AppNotificationAction } from "@/db/schema"
import { appAccessLevel, readAppRecordRows, runToday, serverRecordsValue, storedKindOf, teamMemberNames } from "@/lib/apps/records-service"
import { APP_NOTIFICATION_LIMITS, notificationActionsError, screenParams } from "@/lib/apps/app-notifications"
import { publishedReader } from "@/lib/apps/app-reader"
import { memberActionArgs, runMemberAction } from "@/lib/apps/member-action"

export const APP_WIDGET_LIMITS = { widgets: 12, title: 40, label: 40, unit: 8, value: 24, placeholder: 40 } as const

type Json = Record<string, unknown>

/** One entry of the body's `widgets`, checked. */
export interface AppWidgetDecl {
  name: string
  title: string
  icon?: string
  color?: string
  /** A records query (JSON), or the name of one of the app's `queries`. */
  query: string | Json
  /** The aggregate of `query` the widget shows, or `count`. */
  value: string
  unit?: string
  label?: string
  screen?: string
  params?: Json
  actions?: AppNotificationAction[]
  /** Rows here = today is logged: the buttons give way to "Logged". */
  done?: string | Json
}

const isObject = (v: unknown): v is Json => !!v && typeof v === `object` && !Array.isArray(v)
const NAME = /^[a-z][a-z0-9_]{0,47}$/
const COLOR = /^#[0-9a-fA-F]{6}$/
const KEYS = new Set([`name`, `title`, `icon`, `color`, `query`, `value`, `unit`, `label`, `screen`, `params`, `actions`, `done`])
const ACTION_KEYS = new Set([`title`, `action`, `args`, `input`])
const INPUT_KEYS = new Set([`param`, `kind`, `placeholder`])

const textError = (v: unknown, max: number): string | null => (typeof v === `string` && v.trim() !== `` && v.length <= max ? null : `is a text of 1 to ${max} characters`)

/** The query JSON of a declaration, its `${today}`, `${me}` and `${param}` filled. */
function filledQuery(body: Json, query: unknown, vars: Record<string, string>): Json | null {
  const named = typeof query === `string` ? (isObject(body.queries) && Object.hasOwn(body.queries, query) ? body.queries[query] : null) : query
  return isObject(named) ? (fillQueryTemplates(named, vars) as Json) : null
}

function queryError(body: Json, query: unknown, params: Record<string, string>): string | null {
  const json = filledQuery(body, query, { ...params, today: `2026-01-01`, me: `me` })
  if (!json) return typeof query === `string` ? `names no query of the app (${query})` : `is a records query or the name of one`
  const { query: parsed, issues } = parseRecordsJson(json)
  if (issues.length) return `${issues[0]!.path || `/`}: ${issues[0]!.message}`
  if (parsed.app) return `/app: a widget reads only its own app's records`
  if (!parsed.from || !isObject(body.records) || !Object.hasOwn(body.records, parsed.from)) return `/from: ${parsed.from ?? `(none)`} is not a record kind of the app`
  return null
}

function actionError(a: unknown): string | null {
  if (!isObject(a) || Object.keys(a).some((k) => !ACTION_KEYS.has(k))) return `is {title, action, args?, input?}`
  const title = textError(a.title, APP_NOTIFICATION_LIMITS.actionTitle)
  if (title) return `title ${title}`
  if (typeof a.action !== `string`) return `action is the name of an action`
  if (a.args !== undefined && !isObject(a.args)) return `args is an object`
  if (a.input === undefined) return null
  const input = a.input
  if (!isObject(input) || Object.keys(input).some((k) => !INPUT_KEYS.has(k)) || typeof input.param !== `string` || (input.kind !== `number` && input.kind !== `text`)) return `input is {param, kind: "number" | "text", placeholder?}`
  return input.placeholder === undefined ? null : ((e) => (e ? `placeholder ${e}` : null))(textError(input.placeholder, APP_WIDGET_LIMITS.placeholder))
}

/** What is wrong with a body's `widgets`, or null. `view` = the screens'
 *  package (`hostView`). The first problem, with its pointer. */
export function widgetsError(body: Json, view: unknown): string | null {
  if (body.widgets === undefined) return null
  if (!Array.isArray(body.widgets)) return `/widgets is a list`
  if (body.widgets.length > APP_WIDGET_LIMITS.widgets) return `/widgets holds at most ${APP_WIDGET_LIMITS.widgets}`
  const seen = new Set<string>()
  for (const [i, w] of body.widgets.entries()) {
    const at = `/widgets/${i}`
    if (!isObject(w)) return `${at} is an object`
    const unknown = Object.keys(w).find((k) => !KEYS.has(k))
    if (unknown) return `${at}/${unknown} is unknown`
    if (typeof w.name !== `string` || !NAME.test(w.name)) return `${at}/name is lowercase letters, digits and _`
    if (seen.has(w.name)) return `${at}/name is a duplicate`
    seen.add(w.name)
    for (const [key, max] of [[`title`, APP_WIDGET_LIMITS.title], [`label`, APP_WIDGET_LIMITS.label], [`unit`, APP_WIDGET_LIMITS.unit], [`icon`, 64]] as const) {
      if (w[key] === undefined && key !== `title`) continue
      const error = textError(w[key], max)
      if (error) return `${at}/${key} ${error}`
    }
    if (w.color !== undefined && !(typeof w.color === `string` && COLOR.test(w.color))) return `${at}/color is #RRGGBB`
    if (w.params !== undefined && !isObject(w.params)) return `${at}/params is an object`
    let params: Record<string, string>
    try {
      params = screenParams(w.params as Json | undefined)
    } catch (e) {
      return `${at}/${(e as Error).message}`
    }
    if (w.screen !== undefined) {
      if (typeof w.screen !== `string` || `error` in navigateTarget(view as never, { screen: w.screen, params })) return `${at}/screen: ${String(w.screen)} is not a screen of the app`
    }
    const query = queryError(body, w.query, params)
    if (query) return `${at}/query ${query}`
    const aggregates = parseRecordsJson(filledQuery(body, w.query, { ...params, today: `2026-01-01`, me: `me` })).query.aggregate.map((a) => a.name)
    if (typeof w.value !== `string` || (w.value !== `count` && !aggregates.includes(w.value))) return `${at}/value is "count" or an aggregate of its query${aggregates.length ? ` (${aggregates.join(`, `)})` : ``}`
    if (w.done !== undefined) {
      const done = queryError(body, w.done, params)
      if (done) return `${at}/done ${done}`
    }
    if (w.actions === undefined) continue
    if (!Array.isArray(w.actions) || w.actions.length > APP_NOTIFICATION_LIMITS.actions) return `${at}/actions is a list of at most ${APP_NOTIFICATION_LIMITS.actions}`
    for (const [j, a] of w.actions.entries()) {
      const error = actionError(a) ?? notificationActionsError((isObject(body.actions) ? body.actions : {}) as never, [a as AppNotificationAction])
      if (error) return `${at}/actions/${j} ${error}`
    }
  }
  return null
}

/** The published version's widgets (a draft offers none yet). */
export function publishedWidgets(app: Pick<App, `package` | `draftPackage` | `express` | `expressDraft`>): AppWidgetDecl[] {
  const body = publishedReader(app)?.express?.body
  return isObject(body) && Array.isArray(body.widgets) ? (body.widgets as AppWidgetDecl[]) : []
}

/** A value as the card says it: a number grouped with at most two decimals. */
export function widgetValueText(value: unknown): string | null {
  if (typeof value === `number` && Number.isFinite(value)) return value.toLocaleString(`en-US`, { maximumFractionDigits: 2 })
  if (typeof value === `string` && value.trim()) return value.trim().slice(0, APP_WIDGET_LIMITS.value)
  return null
}

export interface AppWidgetRef {
  appId: string
  name: string
}

export interface AppWidgetOffer extends AppWidgetRef {
  appName: string
  teamId: string
  teamName: string
  title: string
  icon: string | null
  color: string | null
}

export interface AppWidgetAnswer extends AppWidgetRef {
  appName: string
  teamId: string
  screen: string | null
  params: Record<string, string>
  card: AppWidgetCard
}

const COLUMNS = { id: apps.id, name: apps.name, teamId: apps.teamId, icon: apps.icon, color: apps.color, package: apps.package, draftPackage: apps.draftPackage, express: apps.express, expressDraft: apps.expressDraft }

/** Every widget the member's apps offer, in every team, by app then declared order. */
export async function listAppWidgets(userId: string): Promise<AppWidgetOffer[]> {
  const rows = await db
    .select({ ...COLUMNS, teamName: teams.name })
    .from(apps)
    .innerJoin(teams, eq(teams.id, apps.teamId))
    .innerJoin(teamMembers, and(eq(teamMembers.teamId, apps.teamId), eq(teamMembers.userId, userId)))
    .where(isNull(apps.deletedAt))
    .orderBy(apps.name, apps.id)
  const out: AppWidgetOffer[] = []
  for (const app of rows) {
    const widgets = publishedWidgets(app)
    if (!widgets.length || (await appAccessLevel(db, app.id, userId)) === `none`) continue
    for (const w of widgets) out.push({ appId: app.id, name: w.name, appName: app.name, teamId: app.teamId, teamName: app.teamName, title: w.title, icon: w.icon ?? app.icon, color: w.color ?? app.color })
  }
  return out
}

type WidgetApp = Pick<App, `id` | `name` | `teamId` | `icon` | `color` | `package` | `draftPackage` | `express` | `expressDraft`>

async function widgetAnswer(userId: string, app: WidgetApp, w: AppWidgetDecl): Promise<AppWidgetAnswer> {
  const body = publishedReader(app)!.express!.body as Json
  const today = await runToday(app.teamId, userId)
  const params = screenParams(w.params)
  const names = await teamMemberNames(app.teamId)
  const read = async (query: string | Json) => {
    const json = filledQuery(body, query, { ...params, today, me: userId })
    const kind = json && storedKindOf(app, String(json.from ?? ``))
    if (!json || !kind) return null
    const { rows } = await readAppRecordRows(app, kind, {}, userId)
    // The rows are the card's business only as a value: none is returned.
    return serverRecordsValue(rows, kind, { ...json, from: kind, limit: 1 }, { me: userId, names, today }).value
  }
  const value = await read(w.query)
  const done = w.done === undefined ? null : await read(w.done)
  return {
    appId: app.id,
    name: w.name,
    appName: app.name,
    teamId: app.teamId,
    screen: w.screen ?? null,
    params,
    card: {
      title: w.title,
      icon: w.icon ?? app.icon,
      color: w.color ?? app.color,
      value: widgetValueText(w.value === `count` ? value?.count : value?.totals?.[w.value]),
      unit: w.unit ?? null,
      label: w.label ?? null,
      done: (done?.count ?? 0) > 0,
      actions: (w.actions ?? []).map((a) => ({ title: a.title, input: a.input ? { kind: a.input.kind, placeholder: a.input.placeholder ?? null } : null })),
    },
  }
}

/** The app and declaration behind a placed widget; null = gone, or not the member's. */
async function placedWidget(userId: string, ref: AppWidgetRef, rows?: readonly WidgetApp[]): Promise<{ app: WidgetApp; widget: AppWidgetDecl } | null> {
  const app = (rows ?? (await memberApps(userId, [ref.appId]))).find((a) => a.id === ref.appId)
  const widget = app && publishedWidgets(app).find((w) => w.name === ref.name)
  if (!app || !widget || (await appAccessLevel(db, app.id, userId)) === `none`) return null
  return { app, widget }
}

const memberApps = (userId: string, ids: string[]) =>
  db
    .select(COLUMNS)
    .from(apps)
    .innerJoin(teamMembers, and(eq(teamMembers.teamId, apps.teamId), eq(teamMembers.userId, userId)))
    .where(and(inArray(apps.id, ids), isNull(apps.deletedAt)))

/** The placed widgets' cards, index for index; null = gone, or not the member's. */
export async function readAppWidgets(userId: string, refs: readonly AppWidgetRef[]): Promise<(AppWidgetAnswer | null)[]> {
  if (!refs.length) return []
  const rows = await memberApps(userId, [...new Set(refs.map((r) => r.appId))])
  const out: (AppWidgetAnswer | null)[] = []
  for (const ref of refs) {
    const placed = await placedWidget(userId, ref, rows)
    out.push(placed ? await widgetAnswer(userId, placed.app, placed.widget) : null)
  }
  return out
}

/** The records write id of one tap: the client's uuid bound to its member and
 *  widget, so nobody else's tap can answer for it. */
export function widgetWriteId(userId: string, ref: AppWidgetRef, tap: string): string {
  const hex = createHash(`sha256`).update(`widget:${userId}:${ref.appId}:${ref.name}:${tap}`).digest(`hex`)
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-4${hex.slice(13, 16)}-8${hex.slice(17, 20)}-${hex.slice(20, 32)}`
}

/** One tap on a widget's button → the new card. `title` = the button as the
 *  phone drew it: a version published since may offer another one there. */
export async function runAppWidget(userId: string, input: AppWidgetRef & { action: number; title: string; writeId: string; value?: string }): Promise<AppWidgetAnswer> {
  const placed = await placedWidget(userId, input)
  if (!placed) throw new TRPCError({ code: `NOT_FOUND`, message: `Widget not found` })
  const action = placed.widget.actions?.[input.action]
  if (!action || action.title !== input.title) throw new TRPCError({ code: `PRECONDITION_FAILED`, message: `${placed.app.name} changed this widget` })
  const args = memberActionArgs(action, input.value)
  // Today is logged already (another device, a tap from an old card, or this
  // tap's own retry): the card says so, nothing is written.
  const before = await widgetAnswer(userId, placed.app, placed.widget)
  if (before.card.done) return before
  await runMemberAction(userId, placed.app.id, action.action, args, widgetWriteId(userId, input, input.writeId))
  return widgetAnswer(userId, placed.app, placed.widget)
}
