// VAPP-92: the theme loader, the resolver and the built-ins.

import { describe, expect, test } from "bun:test"
import { CORE_CATALOG_ID } from "./catalog"
import { reduceNested } from "./reducer"
import { RECIPE_KEYS, RECIPE_STATES, nativeRecipeProps, recipeParts } from "./recipes"
import { MODES, THEME_SCHEMA_ID, ThemeError, glyphGradient, isFontText, loadTheme, nodeRecipeQuery, resolveNodeStyle, resolveRecipe, resolveToken, tryLoadTheme, validateTheme } from "./theme"
import { BUILTIN_THEMES, BUILTIN_THEME_IDS, builtinTheme, builtinThemes } from "./themes"
import { STYLE_VISUAL_KEYS } from "./style"
import kitchenSink from "../fixtures/kitchen-sink.json" with { type: "json" }
import type { NestedNode, UiNode } from "./types"

describe(`built-in themes`, () => {
  test(`the four built-ins load, neutral is the root`, () => {
    expect(BUILTIN_THEME_IDS).toEqual([`neutral`, `exponential`, `playful`, `orange`])
    for (const theme of builtinThemes()) {
      expect(theme.chain[0]).toBe(`neutral`)
      expect(Object.keys(theme.modes.light.color).length).toBe(Object.keys(theme.modes.dark.color).length)
    }
    expect(builtinTheme(`playful`).chain).toEqual([`neutral`, `playful`])
    expect(builtinTheme(`exponential`).chain).toEqual([`neutral`, `exponential`])
  })

  test(`every built-in validates against the contract`, () => {
    for (const source of BUILTIN_THEMES) expect(validateTheme(source, { themes: BUILTIN_THEMES })).toEqual([])
  })

  test(`the exponential theme carries the app's values`, () => {
    const t = builtinTheme(`exponential`)
    expect(t.tokens.spacing.md).toBe(12)
    expect(t.tokens.radius.lg).toBe(12)
    expect(t.tokens.type.family.sans).toBe(`Inter`)
    // #EXP-2419: the app's Button ladder (shadcn h-8/h-9/h-10, icon size-9).
    expect([t.tokens.control.buttonSm, t.tokens.control.buttonMd, t.tokens.control.buttonLg, t.tokens.control.buttonIcon]).toEqual([32, 36, 40, 36])
    expect(t.modes.dark.color.secondaryFill).toBe(`#262626`)
    expect(t.modes.dark.color.destructiveFill).toBe(`#ff646799`)
    expect(t.modes.dark.color.destructiveForeground).toBe(`#ffffff`)
    expect(t.modes.dark.color.background).toBe(`#0a0a0a`)
    expect(t.modes.light.color.background).toBe(`#ffffff`)
    expect(t.modes.dark.color.card).toMatch(/^#ffffff[0-9a-f]{2}$/)
  })

  test(`playful differs from neutral where it says so and inherits the rest`, () => {
    const neutral = builtinTheme(`neutral`)
    const playful = builtinTheme(`playful`)
    expect(playful.tokens.radius.md).not.toBe(neutral.tokens.radius.md)
    expect(playful.tokens.spacing).toEqual(neutral.tokens.spacing)
    expect(playful.tokens.type.family.sans).toBe(`Nunito`)
    const button = (id: string) => resolveRecipe(builtinTheme(id), { component: `Button`, part: `root`, props: { variant: `default`, size: `default` } }, `light`)
    expect(button(`playful`).borderRadius).toBe(9999)
    expect(button(`neutral`).borderRadius).toBe(8)
    expect(button(`playful`).backgroundColor).toBe(`#7c3aed`)
  })
})

describe(`recipe contract`, () => {
  test(`recipe keys are a subset of the Box visual keys plus the box keys and native`, () => {
    const allowed = new Set([...STYLE_VISUAL_KEYS, `padding`, `paddingHorizontal`, `paddingVertical`, `gap`, `width`, `height`, `minWidth`, `minHeight`, `native`, `marginTop`, `marginBottom`, `maxWidth`, `backgroundClip`, `paddingTop`, `paddingBottom`, `textAlign`]) // #EXP-1629: backgroundClip is recipe-only
    for (const key of RECIPE_KEYS) expect(allowed.has(key), key).toBe(true)
    expect(RECIPE_STATES).toContain(`hover`)
  })

  test(`#EXP-2421: Button hasIcon is derived from its icon; an icon + label Button pads 12 / 10 / 16`, () => {
    expect(nativeRecipeProps(`Button`, { label: `Save`, icon: `ui-plus` }).hasIcon).toBe(true)
    expect(nativeRecipeProps(`Button`, { label: `Save` }).hasIcon).toBe(false)
    expect(nativeRecipeProps(`Button`, { label: `Save`, icon: `` }).hasIcon).toBe(false)
    const theme = builtinTheme(`exponential`)
    const pad = (props: Record<string, unknown>) => resolveRecipe(theme, { component: `Button`, part: `root`, props: nativeRecipeProps(`Button`, props) }, `dark`).paddingHorizontal
    expect(pad({ label: `Save` })).toBe(16)
    expect(pad({ label: `Save`, icon: `ui-plus` })).toBe(12)
    expect(pad({ label: `Save`, icon: `ui-plus`, size: `sm` })).toBe(10)
    expect(pad({ label: `Save`, icon: `ui-plus`, size: `lg` })).toBe(16)
    expect(pad({ label: `Add`, icon: `ui-plus`, size: `icon` })).toBe(0)
  })

  test(`every component has parts; macro parts come from the templates`, () => {
    const parts = recipeParts()
    expect(parts.Badge.parts).toEqual([`root`, `icon`, `label`])
    expect(parts.Badge.props).toEqual([`variant`])
    expect(parts.Meter.props).toEqual([`tone`])
    expect(parts.Row.props).toEqual([`selected`, `density`, `surface`, `depth`, `revealTrailing`, `open`]) // #VAPP-284: the foldIcon's `open`; #EXP-2685: + revealTrailing
    expect(parts.Section.props).toEqual([`tint`, `tree`, `open`, `collapsible`])
    expect(parts.Switch.parts).toContain(`track`)
    expect(parts.Button.props).toEqual([`variant`, `size`, `disabled`, `loading`, `tone`, `hasIcon`]) // #EXP-1629: + tone; #EXP-2421: + the derived hasIcon
    expect(Object.keys(parts).length).toBe(122) // #EDE-358: + Diff, Graph; #EXP-2204: + LogView, LogLines, JobGraph; round 4 (34282bdc): + NavBar, Footer, Hero, MediaCard, DayStrip, AvatarGroup, Board, MapPlaceholder; + AvatarBadge; #FEED-237: + MessageStatus; #FEED-232: + CountBadge; #EXP-1760: + IconPicker, ColorPicker; #EDE-65: + Embed; #EXP-1629: + KeyRecorder, KbdGroup; + Window; round 8: + Canvas; #VAPP-285: + Tree; VAPP-280: + SettingsRow; VAPP-217: + RecordForm, RecordTable; VAPP-232: + Calendar, Timeline; VAPP-162: + MessageBubble, CallSurface, Plan, QrCode, QrScanner; EXP-1495: + Outline, Mosaic; EXP-1586: + ZoomableImage; EXP-1604: + Motion
    // Round 1: a template-built slot part (AlertDialog's footer) and painter-supplied discriminators.
    expect(parts.AlertDialog.parts).toEqual([`root`, `footer`, `cancel`, `confirm`])
    expect(parts.CodeBlock.props).toContain(`kind`)
    expect(parts.Stepper.props).toEqual([`orientation`, `status`])
  })
})

describe(`resolution`, () => {
  const neutral = builtinTheme(`neutral`)

  test(`tokens resolve per mode`, () => {
    expect(resolveToken(neutral, `$color.primary`, `light`)).toBe(`#171717`)
    expect(resolveToken(neutral, `$color.primary`, `dark`)).toBe(`#e5e5e5`)
    expect(resolveToken(neutral, `$spacing.md`, `light`)).toBe(12)
    expect(resolveToken(neutral, `$type.family.sans`, `light`)).toBe(`Geist`)
    expect(resolveToken(neutral, `$shadow.none`, `light`)).toEqual([])
    expect(resolveToken(neutral, `nope`, `light`)).toBeUndefined()
  })

  test(`rules merge in order; variant, size and state compose`, () => {
    const q = (props: Record<string, unknown>, states: string[] = []) => resolveRecipe(neutral, { component: `Button`, part: `root`, props, states }, `light`)
    expect(q({ variant: `default`, size: `default` })).toMatchObject({ height: 36, backgroundColor: `#171717`, color: `#fafafa`, borderRadius: 8 })
    expect(q({ variant: `outline`, size: `sm` })).toMatchObject({ height: 32, borderWidth: 1, borderColor: `#e5e5e5`, backgroundColor: `#ffffff` })
    expect(q({ variant: `outline`, size: `sm` }, [`hover`])).toMatchObject({ backgroundColor: `#f5f5f5` })
    expect(q({ variant: `ghost`, size: `icon` })).toMatchObject({ width: 36, height: 36, backgroundColor: `#00000000`, boxShadow: [] })
    expect(q({ variant: `default`, size: `default` }, [`disabled`]).opacity).toBe(0.5)
    // #EXP-2421: hover tints only the fill (primary at 90 %), never the label.
    expect(q({ variant: `default`, size: `default` }, [`hover`])).toMatchObject({ backgroundColor: `#171717e6`, color: `#fafafa` })
    expect(q({ variant: `default`, size: `default` }, [`hover`]).opacity).toBeUndefined()
  })

  test(`a state rule needs every listed state; a list value matches any`, () => {
    const style = resolveRecipe(neutral, { component: `Badge`, part: `icon`, props: { variant: `outline` } }, `dark`)
    expect(style.color).toBe(`#fafafa`)
  })

  test(`node precedence: native recipe < node style < macro part recipe`, () => {
    const badge: NestedNode = { id: `b`, component: `Badge`, props: { text: `New`, variant: `destructive` } }
    const root = reduceNested(badge, { catalogId: CORE_CATALOG_ID }).root
    const label = root.children.find((n) => n.id === `b.label`) as UiNode
    expect(nodeRecipeQuery(label)).toEqual({ component: `Badge`, part: `label`, props: { variant: `destructive` } })
    const style = resolveNodeStyle(neutral, label, `light`)
    // Text/root caption gives the size, Badge/label the colour and weight.
    expect(style.fontSize).toBe(12)
    expect(style.color).toBe(neutral.modes.light.color.destructiveForeground)
    expect(style.fontWeight).toBe(500)
    // The root: template structure + the Badge/root recipe's fill.
    const rootStyle = resolveNodeStyle(neutral, root, `light`)
    expect(rootStyle.backgroundColor).toBe(`#e7000b`)
    expect(rootStyle.height).toBe(20)
    expect(rootStyle.display).toBe(`flex`)
  })

  test(`an author's style on a plain native wins over its recipe`, () => {
    const text: NestedNode = { id: `t`, component: `Text`, props: { text: `x`, variant: `muted` }, style: { color: `#ff0000` } }
    const root = reduceNested(text, { catalogId: CORE_CATALOG_ID }).root
    expect(resolveNodeStyle(neutral, root, `light`).color).toBe(`#ff0000`)
  })

  describe(`VAPP-163: an author's style on a macro node wins over its part recipes`, () => {
    const playful = builtinTheme(`playful`)
    const expand = (node: NestedNode) => reduceNested(node, { catalogId: CORE_CATALOG_ID }).root
    const heading = expand({ id: `h`, component: `Heading`, props: { text: `Hi`, level: `h1` }, style: { fontSize: 40, color: `$color.primaryForeground` } })

    test(`the expander lists the author's keys, sorted, on the root's recipe`, () => {
      expect(heading.recipe?.authored).toEqual([`color`, `fontSize`])
      expect(expand({ id: `h`, component: `Heading`, props: { text: `Hi` } }).recipe?.authored).toBeUndefined()
    })

    test(`Heading: the author's colour and size beat Heading/root under playful and neutral`, () => {
      for (const theme of [playful, neutral]) {
        const style = resolveNodeStyle(theme, heading, `light`)
        expect(style.fontSize).toBe(40)
        expect(style.color).toBe(theme.modes.light.color.primaryForeground)
        // An unauthored key keeps the part recipe's value.
        expect(style.fontWeight).toBe(resolveRecipe(theme, { component: `Heading`, part: `root`, props: { level: `h1` } }, `light`).fontWeight)
      }
    })

    test(`Badge: the author's backgroundColor beats Badge/root; the template's structure still loses to the recipe`, () => {
      const badge = expand({ id: `b`, component: `Badge`, props: { text: `New` }, style: { backgroundColor: `#123456` } })
      expect(badge.recipe?.authored).toEqual([`backgroundColor`])
      expect(resolveNodeStyle(neutral, badge, `light`).backgroundColor).toBe(`#123456`)
      const style = resolveNodeStyle(playful, badge, `light`)
      expect(style.backgroundColor).toBe(`#123456`)
      const recipe = resolveRecipe(playful, { component: `Badge`, part: `root`, props: { variant: `default` } }, `light`)
      expect(badge.style?.borderRadius).not.toBeUndefined()
      expect(style.borderRadius).toBe(recipe.borderRadius)
    })

    test(`an authored condition block wins too (its media key resolved)`, () => {
      const node = expand({ id: `h`, component: `Heading`, props: { text: `Hi` }, style: { "@media (min-width: $breakpoint.md)": { color: `#00ff00` } } })
      expect(node.recipe?.authored).toEqual([`@media (min-width: $breakpoint.md)`])
      const style = resolveNodeStyle(playful, node, `light`) as Record<string, unknown>
      expect(style[`@media (min-width: ${playful.tokens.breakpoint.md}px)`]).toEqual({ color: `#00ff00` })
    })
  })

  test(`every kitchen-sink node resolves under every built-in without a leftover token`, () => {
    const root = reduceNested(kitchenSink as unknown as NestedNode, { catalogId: CORE_CATALOG_ID }).root
    const walk = (n: UiNode, f: (n: UiNode) => void) => { f(n); n.children.forEach((c) => walk(c, f)); Object.values(n.slots ?? {}).forEach((s) => walk(s, f)) }
    let count = 0
    for (const theme of builtinThemes()) {
      for (const mode of [`light`, `dark`] as const) {
        walk(root, (n) => {
          const style = resolveNodeStyle(theme, n, mode)
          count++
          for (const [k, v] of Object.entries(style)) {
            if (typeof v === `string` && v.startsWith(`$`)) throw new Error(`${theme.id}/${mode} ${n.id}.${k} = ${v}`)
          }
        })
      }
    }
    expect(count).toBeGreaterThan(1000)
  })
})

describe(`extends`, () => {
  test(`a theme that changes primary and the button radius works everywhere`, () => {
    const brand = loadTheme(
      { $schema: THEME_SCHEMA_ID, id: `brand`, name: `Brand`, extends: `neutral`, modes: { light: { color: { primary: `#2563eb` } } }, recipes: { Button: { root: [{ style: { borderRadius: `$radius.full` } }] } } },
      { themes: BUILTIN_THEMES }
    )
    expect(brand.chain).toEqual([`neutral`, `brand`])
    expect(brand.modes.light.color.primary).toBe(`#2563eb`)
    expect(brand.modes.dark.color.primary).toBe(`#e5e5e5`)
    expect(brand.modes.light.color.secondary).toBe(`#f5f5f5`)
    const button = resolveRecipe(brand, { component: `Button`, part: `root`, props: { variant: `default`, size: `sm` } }, `light`)
    expect(button).toMatchObject({ backgroundColor: `#2563eb`, borderRadius: 9999, height: 32 })
    expect(resolveRecipe(brand, { component: `Badge`, part: `root`, props: { variant: `default` } }, `light`).backgroundColor).toBe(`#2563eb`)
    expect(resolveRecipe(brand, { component: `Text`, part: `root`, props: { variant: `title`, tone: `primary` } }, `light`).color).toBe(`#2563eb`)
  })

  test(`chains of chains and resolved parents`, () => {
    const playful = builtinTheme(`playful`)
    const child = loadTheme({ $schema: THEME_SCHEMA_ID, id: `c`, name: `C`, extends: `playful`, tokens: { spacing: { md: 20 } } }, { themes: [playful] })
    expect(child.chain).toEqual([`neutral`, `playful`, `c`])
    expect(child.tokens.spacing.md).toBe(20)
    expect(child.tokens.radius.md).toBe(14)
  })
})

describe(`errors`, () => {
  test(`an invalid theme fails with every issue listed, never a crash`, () => {
    expect(() => loadTheme(null, { themes: BUILTIN_THEMES })).toThrow(ThemeError)
    expect(() => loadTheme(42)).toThrow(/expected a theme object/)
    const bad = { $schema: THEME_SCHEMA_ID, id: `bad`, name: `Bad`, extends: `neutral`, tokens: { spacing: { huge: 1 } }, recipes: { Button: { root: [{ style: { display: `flex` } }] } } }
    try {
      loadTheme(bad, { themes: BUILTIN_THEMES })
      throw new Error(`loaded`)
    } catch (error) {
      expect(error).toBeInstanceOf(ThemeError)
      const e = error as ThemeError
      expect(e.issues.map((i) => i.path)).toEqual([`tokens.spacing.huge`, `recipes.Button.root[0].style.display`])
      expect(e.message).toContain(`Theme "bad" is invalid:`)
      expect(e.message).toContain(`not a recipe key`)
    }
    expect(tryLoadTheme({ $schema: THEME_SCHEMA_ID, id: `x`, name: `X`, extends: `nope` }, { themes: BUILTIN_THEMES }).issues[0].message).toContain(`unknown theme "nope"`)
    expect(validateTheme(`neutral`)).toHaveLength(1)
  })

  test(`font text that could break out of a stylesheet is refused (F50)`, () => {
    const withFamily = (sans: string, fallback?: string) => {
      const source = JSON.parse(JSON.stringify(BUILTIN_THEMES[0])) as Record<string, any>
      source.tokens.type.family.sans = sans
      source.fonts = { ...source.fonts, [sans]: { fallback: fallback ?? `sans-serif` } }
      return source
    }
    const paths = (source: unknown) => validateTheme(source, { themes: BUILTIN_THEMES }).map((i) => `${i.path}: ${i.message}`)
    expect(paths(withFamily(`Inter`))).toEqual([])
    expect(paths(withFamily(`Segoe UI`, `"Helvetica Neue", 'Noto Sans', sans-serif`))).toEqual([])
    for (const bad of [`a"}`, `Inter; background:url(x)`, `Inter}body{color:red`, `Inter\\`, `"Inter`, `Inter(1)`]) {
      const issues = paths(withFamily(bad))
      expect(issues.some((i) => i.startsWith(`tokens.type.family.sans: expected a font family name: letters`))).toBe(true)
    }
    for (const bad of [`red;background:url(x)`, `sans-serif}`, `'Noto Sans, serif`, ``]) {
      const issues = paths(withFamily(`Inter`, bad))
      expect(issues).toContain(`fonts.Inter.fallback: expected a font fallback list: letters, digits, spaces, hyphens, commas and balanced quotes only`)
    }
    expect(isFontText(`Comic Neue`)).toBe(true)
    expect(isFontText(`ui-monospace, SFMono-Regular, Menlo, monospace`)).toBe(true)
    expect(isFontText(`a"b"c`)).toBe(true)
    expect(isFontText(`a"b`)).toBe(false)
    expect(isFontText(42)).toBe(false)
  })

  test(`a root theme must give every token a value`, () => {
    const { theme, issues } = tryLoadTheme({ $schema: THEME_SCHEMA_ID, id: `bare`, name: `Bare`, modes: {}, tokens: {}, recipes: {} })
    expect(theme).toBeNull()
    expect(issues.length).toBeGreaterThan(100)
    expect(issues[0].message).toMatch(/missing value for \$color\./)
  })
})

test(`#EXP-2941 switchTrack: a solid grey under a white knob in light, the active fill in dark; accent under foreground elsewhere`, () => {
  const exp = builtinTheme(`exponential`)
  expect(exp.modes.dark.color.switchTrack).toBe(exp.modes.dark.color.accent)
  expect(exp.modes.dark.color.switchThumb).toBe(exp.modes.dark.color.foreground)
  expect(exp.modes.light.color.switchTrack).toBe(`#8a8a90`)
  expect(exp.modes.light.color.switchThumb).toBe(`#ffffff`)
  for (const [id, modes] of [[`neutral`, MODES], [`playful`, MODES], [`orange`, [`dark`]]] as const) {
    for (const mode of modes) {
      const { color } = builtinTheme(id).modes[mode]
      expect(color.switchTrack).toBe(color.accent)
      expect(color.switchThumb).toBe(color.foreground)
    }
  }
})

describe(`#EDE-65 the IDE's chat bubble`, () => {
  test(`borderStrong: the IDE's STROKE_STRONG in exponential, border elsewhere`, () => {
    const exp = builtinTheme(`exponential`)
    expect(exp.modes.dark.color.borderStrong).toBe(`#ffffff1f`)
    expect(exp.modes.light.color.borderStrong).toBe(`#0000002e`)
    for (const id of [`neutral`, `playful`])
      for (const mode of [`light`, `dark`] as const) expect(builtinTheme(id).modes[mode].color.borderStrong).toBe(builtinTheme(id).modes[mode].color.border)
    expect(builtinTheme(`orange`).modes.dark.color.borderStrong).toBe(`#ffffff1f`) // orange extends exponential
    const child = loadTheme({ $schema: THEME_SCHEMA_ID, id: `c`, name: `C`, extends: `neutral`, modes: { dark: { color: { border: `#123456` } } } }, { themes: BUILTIN_THEMES })
    expect(child.modes.dark.color.borderStrong).toBe(`#123456`)
  })

  test(`#EXP-1629 ghostHover: gpui-component's ghost hover in exponential, accent elsewhere`, () => {
    const exp = builtinTheme(`exponential`)
    expect(exp.modes.dark.color.ghostHover).toBe(`#ffffff0e`)
    expect(exp.modes.light.color.ghostHover).toBe(`#0000000a`)
    for (const id of [`neutral`, `playful`])
      for (const mode of [`light`, `dark`] as const) expect(builtinTheme(id).modes[mode].color.ghostHover).toBe(builtinTheme(id).modes[mode].color.accent)
    expect(builtinTheme(`orange`).modes.dark.color.ghostHover).toBe(`#ffffff0e`)
  })

  test(`#EXP-1760 popoverRing: gpui-component's popover surface in exponential, popover elsewhere`, () => {
    const ring = builtinTheme(`exponential`).modes.dark.shadow.popoverRing!
    expect(ring[0]).toEqual({ x: 0, y: 0, blur: 0, spread: 1, color: `#fafafa1a` })
    expect(ring).toHaveLength(3)
    for (const id of [`neutral`, `playful`])
      for (const mode of [`light`, `dark`] as const) expect(builtinTheme(id).modes[mode].shadow.popoverRing).toEqual(builtinTheme(id).modes[mode].shadow.popover)
  })

  test(`#EXP-1629 a destructive Menu item: web's destructive DropdownMenuItem (text, glyph and its highlight)`, () => {
    for (const id of [`neutral`, `exponential`, `playful`]) {
      const t = builtinTheme(id)
      expect(t.modes.light.color.destructiveHover as string).toBe(`${t.modes.light.color.destructive.slice(0, 7)}1a`)
      expect(t.modes.dark.color.destructiveHover as string).toBe(`${t.modes.dark.color.destructive.slice(0, 7)}33`)
      const item = (destructive: boolean, states: string[]) => resolveRecipe(t, { component: `Menu`, part: `item`, props: { openOn: `press`, destructive }, states }, `dark`)
      expect(item(true, []).color).toBe(t.modes.dark.color.destructive)
      expect(item(true, [`hover`]).backgroundColor).toBe(t.modes.dark.color.destructiveHover)
      expect(item(true, [`hover`]).color).toBe(t.modes.dark.color.destructive)
      expect(item(true, [`selected`]).backgroundColor).toBe(t.modes.dark.color.destructiveHover)
      expect(item(false, []).color).not.toBe(t.modes.dark.color.destructive)
    }
  })

  test(`strokeActive: the glass active stroke in exponential, ring elsewhere; a focused box Input takes it`, () => {
    const exp = builtinTheme(`exponential`)
    expect(exp.modes.dark.color.strokeActive).toBe(`#ffffff29`)
    expect(exp.modes.light.color.strokeActive).toBe(`#00000073`)
    for (const id of [`neutral`, `playful`])
      for (const mode of [`light`, `dark`] as const) expect(builtinTheme(id).modes[mode].color.strokeActive).toBe(builtinTheme(id).modes[mode].color.ring)
    const field = (states: string[]) => resolveRecipe(exp, { component: `Input`, part: `field`, props: { variant: `box` }, states }, `dark`)
    expect(field([]).borderColor).toBe(`#ffffff1a`)
    expect(field([`focus`]).borderColor).toBe(`#ffffff29`)
  })

  test(`the exponential MessageBubble is the IDE's message_bubble`, () => {
    const exp = builtinTheme(`exponential`)
    const bubble = (side: string) => resolveRecipe(exp, { component: `MessageBubble`, part: `bubble`, props: { side } }, `dark`)
    const box = { borderRadius: 16, borderTopLeftRadius: 16, paddingHorizontal: 14, paddingVertical: 10, maxWidth: `62%`, borderWidth: 1 }
    // `in` = the opaque card fill (dock::card_fill = popover over the glass card) + STROKE_CARD.
    expect(bubble(`in`)).toMatchObject({ ...box, backgroundColor: exp.modes.dark.color.popover, borderColor: `#ffffff1a` })
    expect(exp.modes.dark.color.popover).toMatch(/^#[0-9a-f]{6}$/)
    // #EXP-1864: `out` wears the same fill + stroke; #FEED-239: no leading inset, it may take the whole row left of its avatar.
    expect(bubble(`out`)).toMatchObject({ ...box, maxWidth: `100%`, backgroundColor: `#132034`, borderColor: `#ffffff1a` })
    expect(exp.modes.light.color.bubbleOwn).toBe(`#e7f0fe`)
    // A chain that sets none takes `popover`.
    expect(builtinTheme(`neutral`).modes.dark.color.bubbleOwn).toBe(builtinTheme(`neutral`).modes.dark.color.popover)
    expect(resolveRecipe(exp, { component: `MessageBubble`, part: `time`, props: {} }, `dark`).fontSize).toBe(10)
    // Neutral keeps the macro's own box (no width cap or corner from the theme).
    expect(resolveRecipe(builtinTheme(`neutral`), { component: `MessageBubble`, part: `bubble`, props: { side: `in` } }, `dark`).maxWidth).toBeUndefined()
  })

  test(`maxWidth takes a percentage; borderTopLeftRadius a radius`, () => {
    const theme = (style: Record<string, unknown>) => ({ $schema: THEME_SCHEMA_ID, id: `t`, name: `T`, extends: `neutral`, recipes: { MessageBubble: { bubble: [{ style }] } } })
    const issues = (style: Record<string, unknown>) => validateTheme(theme(style), { themes: BUILTIN_THEMES }).map((i) => i.message)
    expect(issues({ maxWidth: `62%`, borderTopLeftRadius: `$radius.xl` })).toEqual([])
    expect(issues({ maxWidth: 320 })).toEqual([])
    expect(issues({ maxWidth: `$spacing.xl` })).toEqual([])
    for (const bad of [`120%`, `62`, `wide`, `.5%`, `62 %`]) expect(issues({ maxWidth: bad })[0]).toMatch(/expected a number, a percentage/)
    expect(issues({ borderTopLeftRadius: `16%` })[0]).toMatch(/expected a number or a \$radius\|\$spacing token/)
  })

  test(`#EXP-1876: the fab lg mark button = a 60 px raised circle, its glyph a 36 px mark with the sheen`, () => {
    for (const id of [`neutral`, `exponential`]) {
      const theme = builtinTheme(id)
      const q = (part: string, states: string[] = []) => resolveRecipe(theme, { component: `Button`, part, props: { variant: `fab`, size: `lg` }, states }, `dark`)
      expect(q(`root`)).toMatchObject({ width: 60, height: 60, borderWidth: 1, borderRadius: 9999, backgroundColor: theme.modes.dark.color.popover, color: theme.modes.dark.color.foreground, boxShadow: theme.modes.dark.shadow.lg })
      expect(q(`icon`)).toMatchObject({ width: 36, height: 36, backgroundClip: `text` })
      const dark = glyphGradient(q(`icon`))
      expect(dark).toEqual({ x1: 0.5, y1: 0, x2: 0.5, y2: 1, stops: [{ color: `#ffffff`, offset: 0 }, { color: `#c4c4cc`, offset: 1 }] })
      const light = glyphGradient(resolveRecipe(theme, { component: `Button`, part: `icon`, props: { variant: `fab`, size: `lg` } }, `light`))
      expect(light?.stops.map((s) => s.color)).toEqual([`#52525b`, `#0a0a0a`])
      // The plain fab keeps its glass circle and a flat glyph.
      expect(glyphGradient(resolveRecipe(theme, { component: `Button`, part: `icon`, props: { variant: `fab`, size: `default` } }, `dark`))).toBeNull()
    }
    // A theme extending neutral inherits its sheen.
    expect(builtinTheme(`playful`).modes.dark.color.sheenTo).toBe(`#c4c4cc`)
  })

  test(`#EXP-1876: backgroundGradient + backgroundClip text on a recipe`, () => {
    const theme = (style: Record<string, unknown>) => ({ $schema: THEME_SCHEMA_ID, id: `t`, name: `T`, extends: `neutral`, recipes: { Button: { icon: [{ style }] } } })
    const issues = (style: Record<string, unknown>) => validateTheme(theme(style), { themes: BUILTIN_THEMES }).map((i) => i.message)
    const stops = [{ color: `$color.sheenFrom`, offset: 0 }, { color: `#0a0a0a`, offset: 1 }]
    expect(issues({ backgroundGradient: { angle: 180, stops }, backgroundClip: `text` })).toEqual([])
    expect(issues({ backgroundGradient: { angle: 180, stops: stops.slice(1) } })[0]).toMatch(/two or more stops/)
    expect(issues({ backgroundGradient: { angle: 180, stops: [{ color: `$color.nope`, offset: 0 }, stops[1]] } })[0]).toMatch(/two or more stops/)
    expect(issues({ backgroundGradient: { angle: 180, stops: [{ color: `red`, offset: 2 }, stops[1]] } })[0]).toMatch(/two or more stops/)
    // 90deg = left → right.
    expect(glyphGradient({ backgroundClip: `text`, backgroundGradient: { angle: 90, stops } })).toMatchObject({ x1: 0, y1: 0.5, x2: 1, y2: 0.5 })
    expect(glyphGradient({ backgroundGradient: { angle: 90, stops } })).toBeNull()
  })
})
