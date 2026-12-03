// #VAPP-328 (scripts/express-browser-check.ts, express-gallery-paint.test.tsx): what a walk of a format 7 app visits,
// read from its projected view (`hostView(envelope).view`) and nothing else:
// every screen (`screens`, nav: false ones too; none = the first template),
// and per template every ACTION's form: a Form whose submit runs an engine
// action (`actions_<name>` or `Event(name)`), inside a Dialog/Drawer opened
// by a press that sets the overlay's bound `open` (or its `trigger` slot),
// inline on the screen, or a plain press (never pressed by a walk).
// Pure: the unit test and the walk share it.

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

export interface WalkScreen {
  /** The screen's template name (the route's `$screen`); null = no `screens`: the app's own URL. */
  screen: string | null
  template: string
  params: Record<string, string>
  title: string
}

/** The screens a walk opens, in the package's order. */
export function walkScreens(view: Record<string, unknown>): WalkScreen[] {
  const templates = isObject(view.templates) ? Object.keys(view.templates) : []
  const screens = Array.isArray(view.screens) ? view.screens.filter(isObject) : []
  const out: WalkScreen[] = []
  for (const s of screens) {
    if (typeof s.template !== `string` || !templates.includes(s.template)) continue
    const params: Record<string, string> = {}
    if (isObject(s.params)) for (const [k, v] of Object.entries(s.params)) if (typeof v === `string`) params[k] = v
    out.push({ screen: s.template, template: s.template, params, title: typeof s.title === `string` ? s.title : s.template })
  }
  if (out.length === 0 && templates.length) {
    // No screens: the run view opens the package's first template by id.
    const first = [...templates].sort()[0]!
    out.push({ screen: null, template: first, params: {}, title: first })
  }
  return out
}

/** How a walk reaches an action's form. */
export type ActionReach =
  /** A Form in a Dialog/Drawer: the walk presses `opener` (a static label) and expects the overlay. */
  | { action: string; template: string; kind: `overlay`; form: string; overlay: string; opener: { id: string; component: string; label: string } }
  /** A Form in a Dialog/Drawer whose opener has no static label (a list row, a bound label): not reachable without records. */
  | { action: string; template: string; kind: `unreached`; form: string; overlay: string; why: string }
  /** A Form painted with the screen. */
  | { action: string; template: string; kind: `inline`; form: string }
  /** A press with no form (a button, a switch): never pressed by a walk. */
  | { action: string; template: string; kind: `press`; component: string }

const OVERLAYS = new Set([`Dialog`, `Drawer`])

type Component = Record<string, unknown> & { id: string; component: string }

/** The engine action an `on` entry runs (`actions_<name>` or `Event(name)`), or null. */
export function actionOf(entry: unknown, actions: readonly string[]): string | null {
  if (!isObject(entry)) return null
  const call = isObject(entry.functionCall) ? entry.functionCall[`@call`] : undefined
  if (typeof call === `string` && call.startsWith(`actions_`) && actions.includes(call.slice(8))) return call.slice(8)
  const event = isObject(entry.event) ? entry.event.name : undefined
  if (typeof event === `string` && actions.includes(event)) return event
  return null
}

/** Each child id of a component: `children` (a list, or a template's `componentId`) and `slots`. */
function childIds(c: Component): string[] {
  const out: string[] = []
  if (Array.isArray(c.children)) for (const id of c.children) if (typeof id === `string`) out.push(id)
  if (isObject(c.children) && typeof c.children.componentId === `string`) out.push(c.children.componentId)
  if (isObject(c.slots)) for (const id of Object.values(c.slots)) if (typeof id === `string`) out.push(id)
  return out
}

/** Does pressing `c` set `openPath` true (a `set` of the path itself, or of a parent with `open: true` in its value)? */
function opensPath(c: Component, openPath: string): boolean {
  const press = isObject(c.on) ? c.on.press : undefined
  const fc = isObject(press) && isObject(press.functionCall) ? press.functionCall : null
  if (!fc || fc[`@call`] !== `set` || !isObject(fc.args)) return false
  const { path, value } = fc.args
  if (typeof path !== `string`) return false
  if (path === openPath) return value === true
  if (!openPath.startsWith(`${path === `/` ? `` : path}/`)) return false
  let v: unknown = value
  for (const key of openPath.slice(path === `/` ? 1 : path.length + 1).split(`/`)) v = isObject(v) ? v[key] : undefined
  return v === true
}

const labelOf = (c: Component): string | null => (typeof c.label === `string` && c.label ? c.label : typeof c.title === `string` && c.title ? c.title : null)

/** Every action a template's components reach, with how a walk opens its form. */
export function actionReaches(view: Record<string, unknown>): ActionReach[] {
  const actions = isObject(view.express) && Array.isArray(view.express.actions) ? (view.express.actions as unknown[]).filter((a): a is string => typeof a === `string`) : []
  const templates = isObject(view.templates) ? view.templates : {}
  const out: ActionReach[] = []
  for (const [template, t] of Object.entries(templates)) {
    const components = (isObject(t) && Array.isArray(t.components) ? t.components : []).filter((c): c is Component => isObject(c) && typeof c.id === `string` && typeof c.component === `string`)
    const byId = new Map(components.map((c) => [c.id, c]))
    const parent = new Map<string, string>()
    // Children of a list template (`{componentId, path}`) repeat per item: never a static opener.
    const repeated = new Set<string>()
    for (const c of components) {
      for (const id of childIds(c)) parent.set(id, c.id)
      if (isObject(c.children) && typeof c.children.componentId === `string`) repeated.add(c.children.componentId)
    }
    const ancestors = (id: string): Component[] => {
      const list: Component[] = []
      const seen = new Set<string>()
      for (let p = parent.get(id); p && !seen.has(p); p = parent.get(p)) {
        seen.add(p)
        const c = byId.get(p)
        if (c) list.push(c)
      }
      return list
    }
    const inRepeat = (id: string) => repeated.has(id) || ancestors(id).some((a) => repeated.has(a.id))
    const seenForms = new Set<string>()
    for (const c of components) {
      const on = isObject(c.on) ? c.on : {}
      if (c.component === `Form`) {
        const action = actionOf(on.submit, actions)
        if (!action || seenForms.has(c.id)) continue
        seenForms.add(c.id)
        const overlay = ancestors(c.id).find((a) => OVERLAYS.has(a.component))
        if (!overlay) {
          out.push({ action, template, kind: `inline`, form: c.id })
          continue
        }
        const openPath = isObject(overlay.open) && typeof overlay.open[`@path`] === `string` ? overlay.open[`@path`] : null
        const trigger = isObject(overlay.slots) && typeof overlay.slots.trigger === `string` ? byId.get(overlay.slots.trigger) : undefined
        const candidates = [...(trigger ? [trigger] : []), ...(openPath ? components.filter((o) => opensPath(o, openPath)) : [])]
        const opener = candidates.find((o) => labelOf(o) && !inRepeat(o.id))
        if (opener) out.push({ action, template, kind: `overlay`, form: c.id, overlay: overlay.id, opener: { id: opener.id, component: opener.component, label: labelOf(opener)! } })
        else out.push({ action, template, kind: `unreached`, form: c.id, overlay: overlay.id, why: candidates.length ? `its opener repeats per record or has no static label` : `no press opens ${openPath ?? overlay.id}` })
        continue
      }
      for (const entry of Object.values(on)) {
        const action = actionOf(entry, actions)
        if (action) out.push({ action, template, kind: `press`, component: c.id })
      }
    }
  }
  return out
}
