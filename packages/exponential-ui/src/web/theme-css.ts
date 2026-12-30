// VAPP-87: a RESOLVED theme → one scoped stylesheet. The theme compiles to
//   1. a CSS-variable block on the surface root (`--xui-*` for every token,
//      per mode under `data-xui-mode`, plus the shadcn aliases `--primary`…
//      and the app's `--glass-*` set so the Tailwind-built primitives inside a
//      surface wear the same theme), and
//   2. one class per component PART (`xui-<Component>-<part>`) whose rules
//      are the theme's recipes: a `when` on recipe props becomes a
//      `[data-r-<prop>="…"]` attribute selector, a `when` on `state` the
//      pseudo-class (`:hover`, `:active`, `:focus-visible`, `:disabled`) or
//      the Radix state attribute, and in every case the forced-state marker
//      `[data-xs~="<state>"]` the recipe sheet uses.
// Token references stay `var(--xui-…)`, so a mode switch is one attribute
// flip and never a recompile; the cascade layers (`xui-recipe` <
// `xui-node` < `xui-part` < `xui-author`) ARE the painter precedence of
// `resolveNodeStyle` (native recipe < node style < macro part recipe < the
// style keys authored ON a macro node, VAPP-163).
// Everything is scoped by a class derived from the theme's content, so two
// surfaces on one page can wear two themes and a host page's own
// Tailwind/shadcn variables are never touched.

import { ANIMATIONS, animatesOpacity, coreCatalog, easingCss, parseTokenRef, shadowCss } from "@exponential_app/eui"
import type { Easing, FontSpec, RecipeRule, ResolvedTheme, Shadow } from "@exponential_app/eui"
import { fontStack } from "./font-stack"
import { INTER_SYMBOLS_FONT_FACES } from "./inter-symbols.generated"

export const LAYERS = `@layer xui-base, xui-recipe, xui-node, xui-part, xui-author;`

/** Keys whose numbers carry no unit. */
const UNITLESS = new Set([`flexGrow`, `flexShrink`, `opacity`, `fontWeight`, `aspectRatio`, `zIndex`])

const kebab = (key: string) => key.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)

/** `$color.primary` → `--xui-color-primary`; `$type.lineHeight.sm` →
 *  `--xui-type-lineHeight-sm` (the group path verbatim); `$type.family.sans`
 *  → `--xui-font-sans`. */
export function tokenVarName(ref: string): string | null {
  const parsed = parseTokenRef(ref)
  if (!parsed) return null
  const { group, name } = parsed
  if (group === `type.family`) return `--xui-font-${name}`
  return `--xui-${group.replace(/\./g, `-`)}-${name}`
}

export function tokenVar(ref: string): string | null {
  const name = tokenVarName(ref)
  return name ? `var(${name})` : null
}

/** #EXP-1629: a colour-typed prop (a menu item's `iconColor`) as CSS: a
 *  `$color.<name>` token → its variable, the host's resolved `#hex` (bound
 *  data) as is, anything else `undefined`. */
export function propColor(value: unknown): string | undefined {
  if (typeof value !== `string`) return undefined
  if (value.startsWith(`$`)) return tokenVar(value) ?? undefined
  return /^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(value) ? value : undefined
}

/** One style value → its CSS text; `null` = nothing to emit. */
export function cssValue(key: string, value: unknown, fonts: Record<string, FontSpec> = {}): string | null {
  if (value === undefined || value === null || typeof value === `boolean`) return null
  // A dynamic node-style value: the variable `NodeView` sets (box-css.ts).
  if (typeof value === `string` && value.startsWith(`var(--xd-`)) return value
  if (typeof value === `string` && value.startsWith(`$`)) {
    const v = tokenVar(value)
    if (v) return v
  }
  if (key === `boxShadow`) return Array.isArray(value) ? shadowCss(value as Shadow[]) : String(value)
  if (key === `fontFamily`) return fontStack(String(value), fonts)
  if (key === `gridTemplateAreas` && Array.isArray(value)) return value.map((row) => `"${row}"`).join(` `)
  if (key === `backgroundGradient`) return gradientValue(value)
  if (key === `transitionEasing`) return Array.isArray(value) ? easingCss(value as Easing) : String(value)
  if (key === `transition`) return typeof value === `number` ? `${value}ms` : String(value)
  if (typeof value === `object`) return null
  if (typeof value === `number`) return UNITLESS.has(key) ? String(value) : `${value}px`
  if ((key === `overflow` || key === `overflowX` || key === `overflowY`) && value === `hidden`) return `clip`
  return String(value)
}

/** `backgroundGradient` `{kind?, angle, centre?, stops}` → `linear-gradient(…)`
 *  or (genUI round 4) `radial-gradient(circle farthest-corner at x y, …)`,
 *  token colours as variables (painted over `backgroundColor`, contract §2). */
function gradientValue(value: unknown): string | null {
  if (typeof value !== `object` || value === null) return null
  const g = value as { kind?: unknown; angle?: unknown; centre?: { x?: unknown; y?: unknown }; stops?: { color?: unknown; offset?: unknown }[] }
  if (!Array.isArray(g.stops) || g.stops.length < 2) return null
  const stops = g.stops.map((s) => {
    const color = typeof s.color === `string` && s.color.startsWith(`$`) ? (tokenVar(s.color) ?? s.color) : String(s.color)
    return `${color} ${pct(Number(s.offset ?? 0))}`
  })
  if (g.kind === `radial`) return `radial-gradient(circle farthest-corner at ${pct(Number(g.centre?.x ?? 0.5))} ${pct(Number(g.centre?.y ?? 0.5))}, ${stops.join(`, `)})`
  return `linear-gradient(${Number(g.angle ?? 180)}deg, ${stops.join(`, `)})`
}

const pct = (fraction: number): string => `${Math.round(fraction * 10000) / 100}%`

/** genUI round 4: the CSS variable a node with a `backgroundImage` sets on
 *  its element (`url(…)` once the picture decoded, else the placeholder
 *  fill); never inherited usefully: every such node sets its own. */
export const BACKGROUND_IMAGE_VAR = `--xui-bgi`

/** The `--xui-bgi` value of a picture that has not painted (loading,
 *  failed, refused, no src): the `Image/fallback` fill, else muted. */
export function backgroundPlaceholder(fill?: string | null): string {
  const c = fill ?? tokenVar(`$color.muted`) ?? `transparent`
  return `linear-gradient(${c}, ${c})`
}

/** The `--xui-bgi` value of a decoded picture. */
export function backgroundPicture(url: string): string {
  return `url(${JSON.stringify(url)})`
}

/** genUI round 4: the background LAYERS of a Box (top first): its
 *  `backgroundGradient`, the `backgroundImage` scrim, the picture (the
 *  `--xui-bgi` variable), all over `backgroundColor`. `style` = the block
 *  being emitted, `base` = the node's base style (the picture is base-only,
 *  so a block that changes only the gradient keeps it). */
function backgroundDeclarations(style: Record<string, unknown>, base: Record<string, unknown> | undefined, fonts: Record<string, FontSpec>): [string, string][] {
  const gradient = `backgroundGradient` in style ? style.backgroundGradient : base?.backgroundGradient
  const picture = (base?.backgroundImage ?? style.backgroundImage) as { fit?: unknown; focalX?: unknown; focalY?: unknown; scrim?: { color?: unknown; opacity?: unknown } } | undefined
  const g = gradient === undefined ? null : cssValue(`backgroundGradient`, gradient, fonts)
  if (!picture || typeof picture !== `object`) return g === null ? [] : [[`background-image`, g]]
  const images: string[] = []
  const sizes: string[] = []
  const positions: string[] = []
  if (g !== null) images.push(g), sizes.push(`auto`), positions.push(`0 0`)
  const scrim = picture.scrim
  if (scrim && typeof scrim === `object`) {
    const color = cssValue(`backgroundColor`, scrim.color, fonts)
    const opacity = Math.max(0, Math.min(1, Number(scrim.opacity ?? 0)))
    if (color) {
      const tint = `color-mix(in srgb, ${color} ${pct(opacity)}, transparent)`
      images.push(`linear-gradient(${tint}, ${tint})`), sizes.push(`auto`), positions.push(`0 0`)
    }
  }
  images.push(`var(${BACKGROUND_IMAGE_VAR}, ${backgroundPlaceholder()})`)
  sizes.push(picture.fit === `contain` ? `contain` : `cover`)
  const unit = (v: unknown) => Math.max(0, Math.min(1, typeof v === `number` ? v : 0.5))
  positions.push(`${pct(unit(picture.focalX))} ${pct(unit(picture.focalY))}`)
  return [[`background-image`, images.join(`, `)], [`background-size`, sizes.join(`, `)], [`background-position`, positions.join(`, `)], [`background-repeat`, `no-repeat`]]
}

/** The logical/shorthand keys the Box whitelist has that CSS does not. */
const SHORTHANDS: Record<string, string[]> = {
  paddingHorizontal: [`padding-left`, `padding-right`],
  paddingVertical: [`padding-top`, `padding-bottom`],
  marginHorizontal: [`margin-left`, `margin-right`],
  marginVertical: [`margin-top`, `margin-bottom`],
  // `transition` = the duration of an `all` transition; the easing is its
  // own longhand so a state rule may change one without the other.
  transition: [`transition-property:all`, `transition-duration`],
  transitionEasing: [`transition-timing-function`],
}

const BORDER_WIDTHS = [`borderWidth`, `borderTopWidth`, `borderRightWidth`, `borderBottomWidth`, `borderLeftWidth`]

/** Flat declarations (`prop:value` pairs) for one condition-free style. A
 *  border width without a `borderStyle` is solid (contract §2). An
 *  animation that moves opacity MULTIPLIES the node's own (round 2 §2): the
 *  keyframes move `--xui-a-opacity` and `opacity` = own ×
 *  `var(--xui-a-opacity, 1)`. `base` = the style a condition block cascades
 *  over, so a block that adds only the animation (or only the opacity)
 *  still multiplies the other's value. */
export function declarations(style: Record<string, unknown>, fonts: Record<string, FontSpec> = {}, base?: Record<string, unknown>): [string, string][] {
  const out: [string, string][] = []
  const animation = `animation` in style ? style.animation : base?.animation
  const multiply = typeof animation === `string` && animatesOpacity(animation) && (`animation` in style || `opacity` in style)
  let layered = false
  for (const [key, value] of Object.entries(style)) {
    if (key === `native` || key.startsWith(`@`) || key.startsWith(`:`)) continue
    // #EXP-1876: a glyph part's sheen is painted by the renderer (the glyph
    // as a mask over the gradient, `glyphGradient`), never as the box's background.
    if ((key === `backgroundGradient` || key === `backgroundClip`) && (`backgroundClip` in style ? style.backgroundClip : base?.backgroundClip) === `text`) continue
    // genUI round 4: the gradient and the picture are background LAYERS (below).
    if (key === `backgroundGradient` || key === `backgroundImage`) {
      if (!layered) out.push(...backgroundDeclarations(style, base, fonts))
      layered = true
      continue
    }
    if (typeof value === `object` && value !== null && !Array.isArray(value)) continue
    // Round 2 §2: `backdropBlur` ($blur token), `animation` (a keyframe set
    // of style.json, timed by the motion tokens) + `animationDuration`.
    // #EXP-1876: `tail` paints through pseudo-elements (box-css `tailRules`).
    if (key === `tail`) continue
    if (key === `backdropBlur`) {
      const v = cssValue(key, value, fonts)
      if (v) out.push([`-webkit-backdrop-filter`, `blur(${v})`], [`backdrop-filter`, `blur(${v})`])
      continue
    }
    if (key === `animation`) {
      out.push(...animationDeclarations(value, style.animationDuration))
      continue
    }
    // Round 4 motion: the exit and the stagger are the renderer's (presence,
    // inline delays); the own delay shifts the enter animation.
    if (key === `exitAnimation` || key === `animationStagger`) continue
    if (key === `animationDelay`) {
      if (typeof value === `number` && Number.isFinite(value) && value > 0) out.push([`animation-delay`, `${value}ms`])
      continue
    }
    if (key === `animationDuration`) {
      // Alone (a state or media block): the duration, the set's factor kept
      // through `--xui-anim-factor`.
      const v = typeof value === `string` ? tokenVar(value) : null
      if (v && !(`animation` in style)) out.push([`animation-duration`, `calc(${v} * var(--xui-anim-factor, 1))`])
      continue
    }
    // VAPP-250: a pinned node paints above its siblings, as on the natives (every `.xui-el` is positioned, so tree order alone would run them over it).
    if (key === `position` && value === `sticky`) out.push([`z-index`, `1`])
    const css = cssValue(key, value, fonts)
    if (css === null) continue
    for (const target of SHORTHANDS[key] ?? [kebab(key)]) {
      const fixed = target.indexOf(`:`)
      if (fixed > 0) out.push([target.slice(0, fixed), target.slice(fixed + 1)])
      else out.push([target, css])
    }
  }
  if (multiply) {
    const at = out.findIndex(([p]) => p === `opacity`)
    const ownStyle = `opacity` in style ? style : base && `opacity` in base ? base : null
    const own = at >= 0 ? out[at]![1] : ownStyle ? cssValue(`opacity`, ownStyle.opacity, fonts) : null
    const value = own === null ? `var(--xui-a-opacity, 1)` : `calc(${own} * var(--xui-a-opacity, 1))`
    if (at >= 0) out[at] = [`opacity`, value]
    else out.push([`opacity`, value])
  }
  // Per-side widths alone keep the cascaded others (a part's UA `medium` is
  // reset in the base layer, base-css.ts).
  if (!(`borderStyle` in style) && BORDER_WIDTHS.some((k) => k in style)) out.push([`border-style`, `solid`])
  return out
}

/** `animation: <name>` as CSS longhands over `@keyframes xui-<name>`
 *  (base-css.ts): duration = the motion token × the set's factor (an
 *  `animationDuration` token replaces the token, the factor kept), easing
 *  per segment = `animation-timing-function`, fill both. An unknown name =
 *  no animation. Reduced motion zeroes the duration (base-css.ts), which
 *  shows each set's rest frame. */
export function animationDeclarations(name: unknown, durationToken?: unknown): [string, string][] {
  const def = typeof name === `string` ? ANIMATIONS[name] : undefined
  if (!def) return [[`animation-name`, `none`]]
  const token = (typeof durationToken === `string` && parseTokenRef(durationToken)?.group === `motion` ? durationToken : def.duration) as string
  const ease = def.easing === `linear` ? `linear` : (tokenVar(def.easing) ?? `linear`)
  return [
    [`--xui-anim-factor`, String(def.factor)],
    [`animation-name`, `xui-${name as string}`],
    [`animation-duration`, `calc(${tokenVar(token) ?? `0ms`} * ${def.factor})`],
    [`animation-timing-function`, ease],
    [`animation-iteration-count`, def.iterations === `infinite` ? `infinite` : String(def.iterations)],
    [`animation-fill-mode`, `both`],
  ]
}

/** The shimmer BAND of `animation: shimmer` (style.json `animations.shimmer`
 *  `band`): an `::after` over the box, a gradient of the band colour at
 *  alpha 0 → .5 → 0, one box wide, at `--xui-band` box widths (the
 *  keyframes move it −1 → 1), clipped to the box. Empty for anything else. */
export function shimmerRule(selector: string, style: Record<string, unknown>): string {
  if (style.animation !== `shimmer`) return ``
  const band = ANIMATIONS.shimmer?.band
  const color = (band && tokenVar(band.color)) ?? `var(--xui-color-background)`
  const stops = (band?.stops ?? [{ offset: 0, alpha: 0 }, { offset: 0.5, alpha: 0.5 }, { offset: 1, alpha: 0 }]).map((s) => `color-mix(in srgb, ${color} ${Math.round(s.alpha * 100)}%, transparent) calc(var(--xui-band, 1) * 100% + ${Math.round(s.offset * 100)}%)`)
  const sel = selector.split(`,`).map((x) => `${x}::after`).join(`,`)
  return `${sel}{content:"";position:absolute;inset:0;pointer-events:none;border-radius:inherit;background-image:linear-gradient(90deg, ${stops.join(`, `)})}`
}

export const rule = (selector: string, decls: [string, string][]): string =>
  decls.length === 0 ? `` : `${selector}{${decls.map(([p, v]) => `${p}:${v}`).join(`;`)}}`

// ---------------------------------------------------------------------------
// Interaction states → selectors
// ---------------------------------------------------------------------------

/** Every way an element can be in a state: the pseudo-class or the attribute
 *  Radix sets, plus the forced marker the recipe sheet writes. */
export const STATE_SELECTORS: Record<string, string[]> = {
  hover: [`:hover`, `[data-xs~="hover"]`],
  pressed: [`:active`, `[data-xs~="pressed"]`],
  // EXP-1556: a pointer-opened overlay's focus stays quiet (web/focus.ts).
  focus: [`:focus-visible:not([data-xui-quiet-focus])`, `[data-xs~="focus"]`],
  disabled: [`:disabled`, `[data-disabled]`, `[aria-disabled="true"]`, `[data-xs~="disabled"]`],
  checked: [`[data-state="checked"]`, `[data-xs~="checked"]`],
  open: [`[data-state="open"]`, `[data-xs~="open"]`],
  // #EXP-1629: a Select item's `data-highlighted` is the CURSOR (its
  // painter reports it as `hover`); `selected` there = chosen only.
  selected: [`[data-state="active"]`, `[data-state="on"]`, `[data-highlighted]:where(:not(.xui-Select-item))`, `[data-xs~="selected"]`],
  // Round 1: a field whose checks failed; a drop zone a drag hovers.
  invalid: [`[aria-invalid="true"]`, `[data-xs~="invalid"]`],
  dragover: [`[data-dragover]`, `[data-xs~="dragover"]`],
}

function stateSuffixes(states: string[]): string[] {
  let out = [``]
  for (const state of states) {
    const alts = STATE_SELECTORS[state] ?? [`[data-xs~="${state}"]`]
    out = out.flatMap((prefix) => alts.map((alt) => prefix + alt))
  }
  return out
}

/** A native's recipe props ride as `data-r-<prop>`, a macro part's as
 *  `data-m-<prop>`: a Badge's label is a Text, and both key on `variant`. */
export const propAttribute = (macro: boolean, prop: string): string => `data-${macro ? `m` : `r`}-${kebab(prop)}`

function propSelector(when: Record<string, unknown> | undefined, macro: boolean): string[] {
  if (!when) return [``]
  let out = [``]
  for (const [key, want] of Object.entries(when)) {
    if (key === `state`) continue
    const values = Array.isArray(want) ? want : [want]
    out = out.flatMap((prefix) => values.map((v) => `${prefix}[${propAttribute(macro, key)}="${String(v)}"]`))
  }
  return out
}

/** The selectors one recipe rule applies to, for the part's class. */
export function ruleSelectors(base: string, rule: RecipeRule, macro = false): string[] {
  const states = rule.when?.state === undefined ? [] : Array.isArray(rule.when.state) ? rule.when.state.map(String) : [String(rule.when.state)]
  const props = propSelector(rule.when, macro)
  const suffixes = stateSuffixes(states)
  return props.flatMap((p) => suffixes.map((s) => `${base}${p}${s}`))
}

// ---------------------------------------------------------------------------
// The compiled theme
// ---------------------------------------------------------------------------

export interface CompiledTheme {
  /** The class on the surface root AND on every element it paints. */
  scope: string
  /** The whole sheet: layer order, variables (both modes), recipes. */
  css: string
  theme: ResolvedTheme
}

/** FNV-1a over the resolved theme, so two different themes with one id get
 *  two scopes and the same theme always gets the same one (stable DOM). */
function hash(text: string): string {
  let h = 0x811c9dc5
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i)
    h = Math.imul(h, 0x01000193)
  }
  return (h >>> 0).toString(36)
}

export function themeScope(theme: ResolvedTheme): string {
  return `xui-t-${theme.id.replace(/[^a-z0-9-]/gi, `-`)}-${hash(JSON.stringify(theme))}`
}

/** The shadcn variable names a Tailwind-built primitive reads, mapped onto
 *  the theme's colour tokens (`--primary: var(--xui-color-primary)`). */
const SHADCN_ALIASES: [string, string][] = [
  [`--background`, `background`],
  [`--foreground`, `foreground`],
  [`--card`, `card`],
  [`--card-foreground`, `cardForeground`],
  [`--popover`, `popover`],
  [`--popover-foreground`, `popoverForeground`],
  [`--primary`, `primary`],
  [`--primary-foreground`, `primaryForeground`],
  [`--secondary`, `secondary`],
  [`--secondary-foreground`, `secondaryForeground`],
  [`--muted`, `muted`],
  [`--muted-foreground`, `mutedForeground`],
  [`--accent`, `accent`],
  [`--accent-foreground`, `accentForeground`],
  [`--destructive`, `destructive`],
  [`--destructive-foreground`, `destructiveForeground`],
  [`--success`, `success`],
  [`--success-foreground`, `successForeground`],
  [`--warning`, `warning`],
  [`--warning-foreground`, `warningForeground`],
  [`--info`, `info`],
  [`--info-foreground`, `infoForeground`],
  [`--border`, `border`],
  [`--input`, `input`],
  [`--ring`, `ring`],
  [`--chart-1`, `chart1`],
  [`--chart-2`, `chart2`],
  [`--chart-3`, `chart3`],
  [`--chart-4`, `chart4`],
  [`--chart-5`, `chart5`],
  [`--chart-6`, `chart6`],
  [`--chart-7`, `chart7`],
  [`--chart-8`, `chart8`],
  [`--sidebar`, `background`],
  [`--sidebar-foreground`, `foreground`],
  [`--sidebar-primary`, `primary`],
  [`--sidebar-primary-foreground`, `primaryForeground`],
  [`--sidebar-accent`, `accent`],
  [`--sidebar-accent-foreground`, `accentForeground`],
  [`--sidebar-border`, `border`],
  [`--sidebar-ring`, `ring`],
  // The app's glass set (packages/ui/src/styles.css), so the moved
  // primitives keep their look from the theme's semantic colours.
  [`--glass-fill-section`, `muted`],
  [`--glass-fill-row`, `muted`],
  [`--glass-fill-card`, `card`],
  [`--glass-fill-panel`, `popover`],
  [`--glass-fill-active`, `accent`],
  [`--glass-stroke-row`, `border`],
  [`--glass-stroke-section`, `border`],
  [`--glass-stroke-card`, `border`],
  [`--glass-stroke-strong`, `input`],
  [`--glass-stroke-active`, `ring`],
  [`--switch-track`, `switchTrack`],
  [`--glass-background-top`, `background`],
  [`--glass-background-bottom`, `background`],
]

function tokenBlock(theme: ResolvedTheme): string {
  const decls: [string, string][] = []
  const tokens = theme.tokens as unknown as Record<string, Record<string, number | string>>
  for (const group of [`spacing`, `radius`, `control`, `opacity`, `border`, `motion`]) {
    for (const [name, value] of Object.entries(tokens[group] ?? {})) {
      const unit = group === `opacity` ? `` : group === `motion` ? `ms` : `px`
      decls.push([`--xui-${group}-${name}`, `${value}${unit}`])
    }
  }
  for (const [name, px] of Object.entries(theme.tokens.blur ?? {})) decls.push([`--xui-blur-${name}`, `${px}px`])
  // EXP-1259: the press / popover-enter scale (unitless).
  for (const [name, value] of Object.entries(theme.tokens.scale ?? {})) decls.push([`--xui-scale-${name}`, String(value)])
  for (const [name, curve] of Object.entries(theme.tokens.ease ?? {})) decls.push([`--xui-ease-${name}`, easingCss(curve as Easing)])
  for (const [name, px] of Object.entries(theme.tokens.breakpoint ?? {})) decls.push([`--xui-breakpoint-${name}`, `${px}px`])
  for (const [name, value] of Object.entries(theme.tokens.type.size)) decls.push([`--xui-type-size-${name}`, `${value}px`])
  for (const [name, value] of Object.entries(theme.tokens.type.lineHeight)) decls.push([`--xui-type-lineHeight-${name}`, `${value}px`])
  for (const [name, value] of Object.entries(theme.tokens.type.weight)) decls.push([`--xui-type-weight-${name}`, String(value)])
  for (const [name, family] of Object.entries(theme.tokens.type.family)) decls.push([`--xui-font-${name}`, fontStack(family, theme.fonts)])
  decls.push([`--radius`, `var(--xui-radius-lg)`], [`--font-sans`, `var(--xui-font-sans)`], [`--font-mono`, `var(--xui-font-mono)`])
  decls.push([`--xui-duration-fast`, `var(--xui-motion-fast)`], [`--xui-duration-standard`, `var(--xui-motion-standard)`])
  return decls.map(([p, v]) => `${p}:${v}`).join(`;`)
}

function modeBlock(theme: ResolvedTheme, mode: `light` | `dark`): string {
  const decls: [string, string][] = []
  for (const [name, hex] of Object.entries(theme.modes[mode].color)) decls.push([`--xui-color-${name}`, hex])
  for (const [name, layers] of Object.entries(theme.modes[mode].shadow)) decls.push([`--xui-shadow-${name}`, shadowCss(layers)])
  for (const [alias, token] of SHADCN_ALIASES) decls.push([alias, `var(--xui-color-${token})`])
  decls.push([`color-scheme`, mode])
  return decls.map(([p, v]) => `${p}:${v}`).join(`;`)
}

const MACROS = new Set(Object.entries(coreCatalog.components).filter(([, d]) => d.kind === `macro`).map(([n]) => n))

/** Whether a component's parts go in the `xui-part` layer (macro parts win
 *  over an author's style) or the `xui-recipe` layer (a native's own look
 *  yields to it). Extension macros are listed by the caller. */
export function isMacroComponent(component: string, extensionMacros: ReadonlySet<string> = new Set()): boolean {
  return MACROS.has(component) || extensionMacros.has(component)
}

export const partClass = (component: string, part: string): string => `xui-${component}-${part}`

export function compileTheme(theme: ResolvedTheme, options: { extensionMacros?: ReadonlySet<string> } = {}): CompiledTheme {
  const scope = themeScope(theme)
  const root = `.xui-surface.${scope}`
  // The key-symbol face every font stack names (`fontStack`), inlined: no host setup.
  const chunks: string[] = [LAYERS, ...INTER_SYMBOLS_FONT_FACES]
  chunks.push(`${root}{${tokenBlock(theme)}}`)
  chunks.push(`${root}[data-xui-mode="light"]{${modeBlock(theme, `light`)}}`)
  chunks.push(`${root}[data-xui-mode="dark"]{${modeBlock(theme, `dark`)}}`)
  const recipe: string[] = []
  const part: string[] = []
  for (const [component, parts] of Object.entries(theme.recipes)) {
    const macro = isMacroComponent(component, options.extensionMacros)
    const target = macro ? part : recipe
    for (const [partName, rules] of Object.entries(parts)) {
      const base = `.${scope}.${partClass(component, partName)}`
      for (const r of rules) {
        const decls = declarations(r.style as Record<string, unknown>, theme.fonts)
        if (decls.length === 0) continue
        const selector = ruleSelectors(base, r, macro).join(`,`)
        target.push(rule(selector, decls) + shimmerRule(selector, r.style as Record<string, unknown>))
      }
    }
  }
  chunks.push(`@layer xui-recipe{${recipe.join(``)}}`)
  chunks.push(`@layer xui-part{${part.join(``)}}`)
  return { scope, css: chunks.join(`\n`), theme }
}

const cache = new WeakMap<ResolvedTheme, CompiledTheme>()

/** `compileTheme`, memoized per resolved theme object (the common case:
 *  a built-in or a theme the host loaded once). */
export function compiledTheme(theme: ResolvedTheme, options?: { extensionMacros?: ReadonlySet<string> }): CompiledTheme {
  if (options?.extensionMacros && options.extensionMacros.size > 0) return compileTheme(theme, options)
  let hit = cache.get(theme)
  if (!hit) {
    hit = compileTheme(theme)
    cache.set(theme, hit)
  }
  return hit
}

/** FEED-128: the theme as an app's UNSCOPED shadcn globals: the shadcn /
 *  Tailwind variable names (the same `SHADCN_ALIASES` the surface sheet
 *  maps) with LITERAL values (hex colours, px radius, font stacks; never a
 *  `var(--xui-*)`), light under `:root` and dark under `.dark` by default.
 *  A non-Exponential-UI app (shadcn-solid, plain Tailwind) pastes it as its
 *  globals.css and wears the theme. */
export function globalsCss(theme: ResolvedTheme, options: { light?: string; dark?: string } = {}): string {
  const block = (mode: `light` | `dark`, shared: boolean): string => {
    const color = theme.modes[mode].color as Record<string, string>
    const decls: [string, string][] = []
    for (const [alias, token] of SHADCN_ALIASES) if (color[token] !== undefined) decls.push([alias, color[token]])
    if (shared) {
      const radius = (theme.tokens.radius as Record<string, number>).lg
      if (radius !== undefined) decls.push([`--radius`, `${radius}px`])
      for (const name of [`sans`, `mono`]) {
        const family = (theme.tokens.type.family as Record<string, string>)[name]
        if (family) decls.push([`--font-${name}`, fontStack(family, theme.fonts)])
      }
    }
    return decls.map(([p, v]) => `  ${p}: ${v};`).join(`\n`)
  }
  return `${options.light ?? `:root`} {\n${block(`light`, true)}\n}\n\n${options.dark ?? `.dark`} {\n${block(`dark`, false)}\n}\n`
}
