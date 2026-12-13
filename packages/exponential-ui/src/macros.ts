// VAPP-85: the macro expander — applies catalog/macros.json (plus extension
// macros) to a normalized tree until every node is native. The rules are in
// the table's `$comment`; fixtures/catalog-macros.json locks the output and
// the Rust core replays the same table.
//
// Round 1 (docs/round-1-contract.md): a `$if`/`$any` that cannot be decided
// at expansion time (a bound input) emits the part WITH `visible` = the
// bound condition; `"$slot:name"` children splice an author slot in place
// and a template `slots` entry may be a template node; a RESPONSIVE prop
// (`{base, sm?, md?…}`) is expanded per breakpoint into `@media (min-width:
// $breakpoint.<bp>)` blocks on every part whose style it changes; a `$set`
// on a part whose macro prop is BOUND adds the `set` write-back to that
// part's action (two-way binding without a host round trip); a part's
// `$a11y` becomes the node's `accessibility` (role, states, name: §6).

import { TOKEN_GROUPS, sharedCatalogView } from "./catalog"
import { applyTreeGuides } from "./tree-guides"
import type { CatalogView } from "./catalog"
import { evalConditionValue, evalValue, isBinding, isDynamic, presenceOperand, present, type ExprContext } from "./expr"
import type { Action, ExtensionDef, MacroChild, MacroDef, MacroTemplate, ReduceIssue, UiNode, Visible } from "./types"

const MAX_DEPTH = 16
/** The breakpoint names in ascending order (tokens.json). */
export const BREAKPOINTS: readonly string[] = TOKEN_GROUPS.breakpoint

interface Variant {
  breakpoint: string
  props: Record<string, unknown>
}

interface Expansion {
  view: CatalogView
  macro: string
  def: MacroDef
  source: UiNode
  /** The author's props with every responsive value at its `base`. */
  baseProps: Record<string, unknown>
  /** One per breakpoint a responsive prop names, ascending. */
  variants: Variant[]
  claimed: Set<string>
  /** Where expansion problems go (the reducer's issue list), if anyone listens. */
  issues?: ReduceIssue[]
  /** eApps U3: the item nodes `$template` parts built, by id (expanded later). */
  built: UiNode[]
}

function clone<T>(value: T): T {
  return value === undefined ? value : (JSON.parse(JSON.stringify(value)) as T)
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === `object` && v !== null && !Array.isArray(v)

/** `{base, sm?, md?, lg?, xl?}`: an object with `base` and only breakpoint
 *  keys besides. */
export function isResponsiveValue(value: unknown): value is Record<string, unknown> & { base: unknown } {
  if (!isObj(value) || !(`base` in value)) return false
  return Object.keys(value).every((k) => k === `base` || BREAKPOINTS.includes(k))
}

/** The value a responsive prop takes at a breakpoint: the nearest defined
 *  key at or below it, `base` under the first one. `null` = the base. */
export function responsiveAt(value: Record<string, unknown> & { base: unknown }, breakpoint: string | null): unknown {
  let out = value.base
  if (breakpoint === null) return out
  for (const bp of BREAKPOINTS) {
    if (bp in value) out = value[bp]
    if (bp === breakpoint) break
  }
  return out
}

/** The author's props with every responsive object replaced by its value at
 *  `breakpoint`. */
export function propsAt(props: Record<string, unknown>, breakpoint: string | null): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(props)) out[k] = isResponsiveValue(v) ? responsiveAt(v, breakpoint) : v
  return out
}

function responsiveVariants(props: Record<string, unknown>): Variant[] {
  const used = new Set<string>()
  for (const v of Object.values(props)) if (isResponsiveValue(v)) for (const k of Object.keys(v)) if (k !== `base`) used.add(k)
  return BREAKPOINTS.filter((bp) => used.has(bp)).map((bp) => ({ breakpoint: bp, props: propsAt(props, bp) }))
}

function mergeStyle(
  base: Record<string, unknown> | undefined,
  over: Record<string, unknown> | undefined
): Record<string, unknown> | undefined {
  if (!base && !over) return undefined
  const out: Record<string, unknown> = { ...(base ?? {}) }
  for (const [k, v] of Object.entries(over ?? {})) {
    const nested = typeof v === `object` && v !== null && !Array.isArray(v)
    out[k] = nested
      ? { ...((out[k] as Record<string, unknown>) ?? {}), ...(v as Record<string, unknown>) }
      : v
  }
  return out
}

function routedAction(
  action: Action,
  context: Record<string, unknown> | undefined
): Action {
  const out = clone(action)
  if (context && out.event) {
    out.event.context = { ...(out.event.context ?? {}), ...context }
  }
  return out
}

/** The macro's recipe discriminators: the author's value, else the prop's
 *  catalog default, so a theme always sees a concrete value. */
function recipeProps(exp: Expansion, ctx: ExprContext, extra: unknown): Record<string, unknown> {
  const props: Record<string, unknown> = {}
  const schema = exp.view.components[exp.macro]?.props ?? {}
  for (const name of exp.def.recipeProps) {
    const value = exp.baseProps[name] ?? schema[name]?.default
    if (value !== undefined) props[name] = value
  }
  if (extra) {
    const evaluated = evalValue(extra, ctx) as Record<string, unknown>
    for (const [k, v] of Object.entries(evaluated)) props[k] = v
  }
  return props
}

/** #VAPP-285: an event name of `$on` / `$set` (a key or a routed name):
 *  literal, or interpolated (`{node.press}`); not a string = none. */
function eventName(name: string, ctx: ExprContext): string {
  if (!name.includes(`{`)) return name
  const value = evalValue(name, ctx)
  return typeof value === `string` ? value : ``
}

function andOf(conditions: unknown[], op: `and` | `or`): Visible {
  if (conditions.length === 1) return conditions[0] as Visible
  return { "@call": op, args: { values: conditions } }
}

/** The part's `$if`/`$any`: `false` = leave it out, `true` = emit it, a
 *  dynamic value = emit it with that as `visible`. */
function decideConditions(tpl: Pick<MacroTemplate, `$if` | `$any`>, ctx: ExprContext): boolean | Visible {
  const bound: unknown[] = []
  if (tpl.$if !== undefined) {
    const conds = Array.isArray(tpl.$if) ? tpl.$if : [tpl.$if]
    for (const c of conds) {
      const r = evalConditionValue(c, ctx)
      if (r === false) return false
      if (r !== true) bound.push(r)
    }
  }
  if (tpl.$any !== undefined) {
    let decided = false
    const any: unknown[] = []
    for (const c of tpl.$any) {
      const r = evalConditionValue(c, ctx)
      if (r === true) {
        decided = true
        break
      }
      if (r !== false) any.push(r)
    }
    if (!decided) {
      if (any.length === 0) return false
      bound.push(andOf(any, `or`))
    }
  }
  return bound.length === 0 ? true : andOf(bound, `and`)
}

function expandTemplate(
  tpl: MacroTemplate,
  exp: Expansion,
  ctx: ExprContext,
  parentId: string
): UiNode[] {
  if (tpl.$each !== undefined) {
    const items = Array.isArray(tpl.$each) ? tpl.$each : evalValue(`{${tpl.$each}}`, ctx)
    if (!Array.isArray(items)) return []
    const as = tpl.$as ?? `item`
    // #VAPP-285: under `$each` the part's `$if`/`$any` are decided PER ITEM
    // (they see the item; a Tree row's `{node.shown}`); ids keep the index.
    const out: UiNode[] = []
    items.forEach((item, index) => {
      const itemCtx = { ...ctx, vars: { ...ctx.vars, [as]: item, index } }
      const decided = decideConditions(tpl, itemCtx)
      if (decided === false) return
      out.push(buildNode(tpl, exp, itemCtx, `${parentId}.${tpl.part}.${index}`, decided === true ? undefined : decided))
    })
    return out
  }
  const decided = decideConditions(tpl, ctx)
  if (decided === false) return []
  // #EXP-2216: a `$wrap` that decides false leaves the part out; its built
  // children take its place (ids as if they were the parent's own parts).
  if (tpl.$wrap !== undefined && decideConditions({ $if: tpl.$wrap }, ctx) === false) return buildNode(tpl, exp, ctx, parentId, undefined).children
  const visible = decided === true ? undefined : decided
  const id = tpl.part === `root` ? exp.source.id : `${parentId}.${tpl.part}`
  const node = buildNode(tpl, exp, ctx, id, visible)
  if (tpl.$wrap !== undefined) hoistWrappedVisible(node)
  return [node]
}

/** #EXP-2622: a kept `$wrap` part whose every child carries a `visible`
 *  (a slot child hidden by a dynamic or literal condition) takes it too
 *  (`or{values}` over several, and-ed with its own), so a hidden child
 *  leaves no empty wrapper (and no gap) in its row. */
function hoistWrappedVisible(node: UiNode) {
  if (node.children.length === 0) return
  const conds: unknown[] = []
  for (const child of node.children) {
    if (child.visible === undefined || child.visible === true) return
    conds.push(child.visible)
  }
  const hoisted = andOf(conds, `or`)
  node.visible = node.visible === undefined ? hoisted : andOf([node.visible, hoisted], `and`)
}

const canon = (v: unknown) => JSON.stringify(v)

/** The part's style: evaluated with the base props, then once per
 *  breakpoint variant; every key a variant changes lands in its media block. */
function partStyle(tpl: MacroTemplate, exp: Expansion, ctx: ExprContext): Record<string, unknown> | undefined {
  if (!tpl.style) return undefined
  const style = evalValue(tpl.style, ctx) as Record<string, unknown>
  let previous = style
  for (const variant of exp.variants) {
    const at = evalValue(tpl.style, { ...ctx, props: variant.props }) as Record<string, unknown>
    const diff: Record<string, unknown> = {}
    for (const [k, v] of Object.entries(at)) if (!k.startsWith(`@`) && !k.startsWith(`:`) && canon(previous[k]) !== canon(v)) diff[k] = v
    if (Object.keys(diff).length > 0) {
      const key = `@media (min-width: $breakpoint.${variant.breakpoint})`
      style[key] = { ...((style[key] as Record<string, unknown>) ?? {}), ...diff }
    }
    previous = at
  }
  return Object.keys(style).length > 0 ? style : undefined
}

function buildNode(
  tpl: MacroTemplate,
  exp: Expansion,
  ctx: ExprContext,
  id: string,
  visible: Visible | undefined
): UiNode {
  const props = (evalValue(tpl.props ?? {}, ctx) as Record<string, unknown>) ?? {}
  const style = partStyle(tpl, exp, ctx)
  const node: UiNode = { id, component: tpl.component, props, children: [] }
  if (style) node.style = style
  if (visible !== undefined) node.visible = visible
  node.recipe = { macro: exp.macro, part: tpl.part, props: recipeProps(exp, ctx, tpl.$recipe) }
  if (tpl.$on) {
    const on: Record<string, Action> = {}
    for (const [key, route] of Object.entries(tpl.$on)) {
      // #VAPP-285: a part event (key) or a routed event name may interpolate
      // (a Tree row's `{node.press}`); an empty one routes nothing.
      const partEvent = eventName(key, ctx)
      // #VAPP-284: `{event, context}` routes with its own context.
      const macroEvent = eventName(typeof route === `string` ? route : route.event, ctx)
      if (!partEvent || !macroEvent) continue
      const action = exp.source.on?.[macroEvent]
      if (!action) continue
      exp.claimed.add(macroEvent)
      const raw = typeof route === `string` ? tpl.$context : route.context
      const context = raw ? (evalValue(raw, ctx) as Record<string, unknown>) : undefined
      on[partEvent] = routedAction(action, context)
    }
    if (Object.keys(on).length > 0) node.on = on
  }
  if (tpl.$set) {
    for (const [key, spec] of Object.entries(tpl.$set)) {
      const partEvent = eventName(key, ctx)
      if (!partEvent) continue
      const bound = exp.baseProps[spec.prop]
      if (!isBinding(bound)) continue
      const on = (node.on ??= {})
      if (on[partEvent]?.functionCall) {
        // An Action carries ONE `functionCall`: the author's routed function call
        // wins and the bound prop is not written back (reported, never lost
        // silently). Route an `event` to keep the two-way write.
        const route = tpl.$on?.[key]
        const macroEvent = route === undefined ? partEvent : eventName(typeof route === `string` ? route : route.event, ctx)
        const message = `on.${macroEvent}: a function action replaces the two-way set of props.${spec.prop}; write it in that function's handler or use an event`
        if (!exp.issues?.some((i) => i.id === exp.source.id && i.message === message)) exp.issues?.push({ id: exp.source.id, message, code: `VALIDATION_FAILED`, path: `/components/${exp.source.id.replace(/~/g, `~0`).replace(/\//g, `~1`)}/on/${macroEvent.replace(/~/g, `~0`).replace(/\//g, `~1`)}` })
        continue
      }
      const value = evalValue(spec.value, ctx)
      on[partEvent] = { ...(on[partEvent] ?? {}), functionCall: { "@call": `set`, args: value === undefined ? { path: bound[`@path`] } : { path: bound[`@path`], value } } }
    }
  }
  if (tpl.$a11y) {
    const a11y = evalValue(tpl.$a11y, ctx) as Record<string, unknown>
    if (Object.keys(a11y).length > 0) node.accessibility = a11y
  }
  if (tpl.slots) {
    for (const [slot, ref] of Object.entries(tpl.slots)) {
      if (typeof ref === `string`) {
        const name = ref.startsWith(`$slot:`) ? ref.slice(6) : null
        const value = name ? exp.source.slots?.[name] : undefined
        if (value) (node.slots ??= {})[slot] = value
        continue
      }
      const [built] = expandTemplate(ref, exp, ctx, id)
      if (built) (node.slots ??= {})[slot] = built
    }
  }
  if (tpl.$template) {
    // eApps U3: a data template: the item is built now, lifted into the
    // reducer's `templates` (expandMacro expands it like any tree).
    const path = evalValue(tpl.$template.path, ctx)
    const key = tpl.$template.key === undefined ? undefined : evalValue(tpl.$template.key, ctx)
    const [item] = typeof path === `string` && path ? expandTemplate(tpl.$template.item, exp, ctx, id) : []
    if (item) {
      exp.built.push(item)
      node.template = typeof key === `string` && key ? { component: item.id, path: path as string, key } : { component: item.id, path: path as string }
    }
  }
  for (const child of tpl.children ?? []) {
    if (child === `$children`) {
      node.children.push(...exp.source.children)
      if (exp.source.template) node.template = exp.source.template
      continue
    }
    if (typeof child === `string`) {
      if (child.startsWith(`$slot:`)) {
        const value = exp.source.slots?.[child.slice(6)]
        if (value) node.children.push(value)
      }
      continue
    }
    if (`$slot` in child) {
      // #VAPP-277: a CONDITIONAL slot splice: left out when its `$if`/`$any`
      // fails, spliced with `visible` (and-ed with the slot's own) when bound.
      const value = exp.source.slots?.[child.$slot]
      const decided = decideConditions(child, ctx)
      if (!value || decided === false) continue
      if (decided === true) node.children.push(value)
      else node.children.push({ ...value, visible: value.visible === undefined ? decided : andOf([value.visible, decided], `and`) })
      continue
    }
    node.children.push(...expandTemplate(child, exp, ctx, id))
  }
  return node
}

/** Expand one macro node (children already native) into its template. */
function expandMacro(node: UiNode, macro: string, def: MacroDef, view: CatalogView, depth: number, issues: ReduceIssue[] | undefined, templates: UiNode[]): UiNode {
  if (depth > MAX_DEPTH) throw new Error(`macro ${macro}: expansion deeper than ${MAX_DEPTH}`)
  const baseProps = propsAt(node.props, null)
  // Round 3: an `on.press` implies `pressable` on a macro that offers it (Row, Chip).
  // #EXP-1674: so does an `href` (Row). #EDE-65: a BOUND href only while it
  // resolves to a non-empty value (`cond {if: href}`, presence: null,
  // undefined and "" leave it plain).
  if (baseProps.pressable === undefined && view.components[macro]?.props.pressable) {
    const href = baseProps.href
    if (node.on?.press || (href && !isDynamic(href))) baseProps.pressable = true
    else if (isDynamic(href)) baseProps.pressable = presenceOperand(href, undefined, { id: node.id, props: {}, vars: {} })
  }
  const exp: Expansion = { view, macro, def, source: node, baseProps, variants: responsiveVariants(node.props), claimed: new Set(), issues, built: [] }
  // #VAPP-284: `{childCount}` = the author's children (an alternative root's test);
  // `{slotCount}` = the author's slots; #EXP-2216: `{hasSlot.<name>}` = true per author slot.
  const slotNames = Object.keys(node.slots ?? {})
  const ctx: ExprContext = { id: node.id, props: baseProps, vars: { childCount: node.children.length, slotCount: slotNames.length, hasSlot: Object.fromEntries(slotNames.map((name) => [name, true])) }, types: view.components[macro]?.props }
  const alternative = def.alternatives?.find((a) => evalConditionValue(a.$if, ctx) === true)
  const [root] = alternative ? [buildNode(alternative.root, exp, ctx, node.id, undefined)] : expandTemplate(def.root, exp, ctx, node.id)
  root.style = mergeStyle(root.style, node.style)
  if (root.style && Object.keys(root.style).length === 0) delete root.style
  // VAPP-163: the style written ON the macro node wins over the macro's part
  // recipes: its top-level keys (condition blocks included), SORTED, ride on
  // the root's recipe as `authored`. Only the AUTHOR's keys count: a node an
  // outer template drew (it carries a recipe) passes on just the keys its
  // own author wrote (a template root's `authored`), never template style.
  const authored = node.recipe ? [...(node.recipe.authored ?? [])] : Object.keys(node.style ?? {}).sort()
  if (authored.length > 0 && root.recipe) root.recipe = { ...root.recipe, authored }
  if (node.visible !== undefined) root.visible = node.visible
  // The author's label/description (or an outer macro part's $a11y) win
  // over the root part's own.
  if (node.accessibility) root.accessibility = { ...(root.accessibility ?? {}), ...node.accessibility }
  const remaining: Record<string, Action> = { ...(root.on ?? {}) }
  for (const [event, action] of Object.entries(node.on ?? {})) {
    if (!exp.claimed.has(event)) remaining[event] = action
  }
  if (Object.keys(remaining).length > 0) root.on = remaining
  else delete root.on
  const expanded = expandTree(root, view, depth + 1, issues, templates)
  // eApps U3: the data-template items, expanded like the root, in build order.
  for (const item of exp.built) templates.push(expandTree(item, view, depth + 1, issues, templates))
  return expanded
}

/** #VAPP-277: hand `props` to every `component` node under `node` (a nested
 *  `macro` node ends the walk), never over an
 *  author-set prop (`style` the same, key by key). */
function passDown(node: UiNode, macro: string, component: string, props: Record<string, unknown>, style: Record<string, unknown> | undefined): UiNode {
  if (node.component === macro) return node
  const out: UiNode = { ...node, children: node.children.map((c) => passDown(c, macro, component, props, style)) }
  if (node.slots) out.slots = Object.fromEntries(Object.entries(node.slots).map(([k, v]) => [k, passDown(v, macro, component, props, style)]))
  if (node.component === component) {
    const merged = { ...node.props }
    for (const [k, v] of Object.entries(props)) if (merged[k] === undefined && v !== undefined) merged[k] = v
    out.props = merged
    if (style) out.style = mergeStyle(style, node.style)
  }
  return out
}

/** The macro's `$pass` entries applied to its author slots (before they expand). */
function applyPasses(node: UiNode, def: MacroDef): UiNode {
  if (!def.$pass || !node.slots) return node
  const ctx: ExprContext = { id: node.id, props: propsAt(node.props, null), vars: {}, types: undefined }
  let slots = node.slots
  for (const pass of def.$pass) {
    const target = slots[pass.slot]
    if (!target) continue
    if (pass.$if !== undefined && evalConditionValue(pass.$if, ctx) !== true) continue
    const props = (evalValue(pass.props, ctx) as Record<string, unknown>) ?? {}
    const style = pass.style ? (evalValue(pass.style, ctx) as Record<string, unknown>) : undefined
    slots = { ...slots, [pass.slot]: passDown(target, node.component, pass.component, props, style) }
  }
  return { ...node, slots }
}

function expandTree(input: UiNode, view: CatalogView, depth: number, issues: ReduceIssue[] | undefined, templates: UiNode[]): UiNode {
  const passing = view.macros[input.component]
  const node = passing && view.components[input.component]?.kind === `macro` ? applyPasses(input, passing) : input
  const out: UiNode = { ...node, children: node.children.map((c) => expandTree(c, view, depth, issues, templates)) }
  if (node.slots) {
    out.slots = {}
    for (const [slot, child] of Object.entries(node.slots)) out.slots[slot] = expandTree(child, view, depth, issues, templates)
  }
  const def = view.macros[out.component]
  if (def && view.components[out.component]?.kind === `macro`) {
    return expandMacro(out, out.component, def, view, depth, issues, templates)
  }
  return out
}

/** The normalized tree with every macro (core + extensions) expanded into
 *  natives, recipes attached. Pure: the input is not mutated; expansion
 *  problems (an author function that replaces a `$set` write) are pushed to
 *  `options.issues` when given. */
export function expandMacros(
  root: UiNode,
  options: { extensions?: readonly ExtensionDef[]; issues?: ReduceIssue[]; templates?: UiNode[] } = {}
): UiNode {
  // Round 3: the tree guides of nested Rows come from their siblings, so
  // they are filled AFTER the whole tree is native (src/tree-guides.ts).
  // eApps U3: the items `$template` parts built land in `options.templates`
  // (native, guides filled), for the reducer's `templates`.
  const built: UiNode[] = []
  const out = applyTreeGuides(expandTree(clone(root), sharedCatalogView(options.extensions), 0, options.issues, built))
  for (const t of built) options.templates?.push(applyTreeGuides(t))
  return out
}

/** True for a value the expander would keep (see expr.ts). */
export const keeps = present
export { isDynamic }
export type { MacroChild }
