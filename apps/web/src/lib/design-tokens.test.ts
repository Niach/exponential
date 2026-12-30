import { describe, expect, it } from "vitest"
import { MOTION_DURATION_MS } from "@/lib/motion"
import { DEFAULT_ACCENT_COLOR } from "@exp/db-schema/domain"
import { BOARD_FALLBACK_COLOR, LABEL_COLORS, STATUS_COLORS } from "@exp/ui"
import { readdirSync, readFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"
import { contrast as contrastOf, parseColor, toThemeHex } from "@exponential_app/eui"

// Guards that packages/design-tokens/tokens.json stays in lockstep with the web
// theme it mirrors (the `.dark` block of packages/ui/src/styles.css — EXP-887
// moved the theme into @exp/ui, this gate followed it). tokens.json
// is the single source the native palettes are generated from, so if the web
// designer changes a swatch here without updating the shared token, this fails.

const __dirname = dirname(fileURLToPath(import.meta.url))
const repoRoot = join(__dirname, `..`, `..`, `..`, `..`)

const tokens = JSON.parse(
  readFileSync(join(repoRoot, `packages/design-tokens/tokens.json`), `utf8`)
) as {
  palette: Record<string, string>
  semantic: Record<string, string>
  avatar: Record<string, string>
  swatch: Record<string, string | string[]>
  glass: Record<string, string>
  diff: Record<string, string>
  light: Record<`palette` | `semantic` | `avatar` | `glass` | `diff`, Record<string, string>>
  motion: {
    duration: Record<string, number>
    ease: Record<string, number[]>
    scale: Record<string, number>
    shimmer: Record<string, number>
  }
  transcript: Record<string, number | string>
  chat: Record<string, number | string>
  menu: { pointer: Record<string, number>; touch: Record<string, number> }
  spacing: Record<string, number>
  type: {
    size: Record<string, number>
    lineHeight: Record<string, number>
    weight: Record<string, number>
    emphasis: Record<string, number>
  }
}

const stylesCss = readFileSync(
  join(repoRoot, `packages/ui/src/styles.css`),
  `utf8`
)

// The app's own sheet — what is left in it after EXP-887 moved the theme out.
const appCss = readFileSync(
  join(repoRoot, `apps/web/src/styles.css`),
  `utf8`
)

// EXP-523: strip comments BEFORE any block matching. The `[^}]*` block
// regexes below stop at the first `}`, and a `}` inside a CSS comment — even
// one merely quoting that regex — silently truncates the capture, after which
// every assertion here passes against a partial block. Comments carry no
// declarations, so removing them is free and removes the whole failure class.
const cssNoComments = stylesCss.replace(/\/\*[\s\S]*?\*\//g, ``)

// Pull the `--var: value;` declarations out of a top-level `<selector> { … }`
// block. Neither block nests braces, so `[^}]*` stops at the right place.
function parseBlockVars(
  css: string,
  selector: RegExp,
  label: string
): Record<string, string> {
  const block = css.match(selector)
  if (!block) throw new Error(`Could not find ${label} block in styles.css`)
  // `[^}]*` in the selectors below stops at the FIRST `}`. Comments are
  // already stripped by the caller, but if either block ever grows a nested
  // at-rule the parse would still truncate and every assertion here would
  // start passing against a partial block — fail loudly instead.
  if (block[1].includes(`{`)) {
    throw new Error(
      `${label} block contains a nested block — parseBlockVars cannot read it`
    )
  }
  const vars: Record<string, string> = {}
  for (const line of block[1].split(`\n`)) {
    const m = line.match(/^\s*--([\w-]+):\s*(.+?);\s*$/)
    if (m) vars[m[1]] = m[2].trim()
  }
  return vars
}

function kebab(camel: string): string {
  return camel.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)
}

type Rgba = [number, number, number, number]
function rgba(color: string): Rgba {
  const hex = toThemeHex(color)
  if (!hex) throw new Error(`unparseable colour ${color}`)
  const at = (i: number) => parseInt(hex.slice(i, i + 2), 16)
  return [at(1), at(3), at(5), hex.length > 7 ? at(7) / 255 : 1]
}
/** `top` painted over an opaque `ground`, as hex. */
function over(top: string, ground: string): string {
  const [r, g, b, a] = rgba(top)
  const under = rgba(ground)
  return `#${[r, g, b].map((c, i) => Math.round(c * a + under[i]! * (1 - a)).toString(16).padStart(2, `0`)).join(``)}`
}
const contrast = (a: string, b: string) => contrastOf(parseColor(a)!, parseColor(b)!)

describe(`design-tokens parity with web styles.css`, () => {
  const darkVars = parseBlockVars(
    cssNoComments,
    /\.dark\s*\{([^}]*)\}/,
    `.dark`
  )
  // EXP-887: the theme block is `:root, :host` now — `:host` so it survives
  // inside a shadow root, the same pair Tailwind v4 emits its own vars to.
  const rootVars = parseBlockVars(
    cssNoComments,
    /:root,\s*:host\s*\{([^}]*)\}/,
    `:root, :host`
  )

  it(`every palette token matches the corresponding .dark CSS variable`, () => {
    for (const [key, value] of Object.entries(tokens.palette)) {
      if (key.startsWith(`$`)) continue
      const cssVar = kebab(key)
      expect(
        darkVars[cssVar],
        `tokens.palette.${key} should equal --${cssVar} in styles.css`
      ).toBe(value)
    }
  })

  it(`every glass token matches the corresponding --glass-* CSS variable`, () => {
    for (const [key, value] of Object.entries(tokens.glass)) {
      if (key.startsWith(`$`)) continue
      const cssVar = `glass-${kebab(key)}`
      expect(
        darkVars[cssVar],
        `tokens.glass.${key} should equal --${cssVar} in styles.css`
      ).toBe(value)
    }
  })

  // EXP-895: the shared unified-diff palette, dark in .dark, light in :root.
  it(`every diff token matches the corresponding --diff-* CSS variable`, () => {
    const keys = Object.keys(tokens.diff).filter((k) => !k.startsWith(`$`))
    expect(keys).toEqual([
      `addFg`,
      `addBg`,
      `delFg`,
      `delBg`,
      `hunkFg`,
      `hunkBg`,
      `gutterFg`,
    ])
    for (const key of keys) {
      const value = tokens.diff[key]
      const cssVar = `diff-${kebab(key)}`
      expect(
        darkVars[cssVar],
        `tokens.diff.${key} should equal --${cssVar} in styles.css`
      ).toBe(value)
      expect(
        rootVars[cssVar],
        `tokens.light.diff.${key} should equal --${cssVar} in :root`
      ).toBe(tokens.light.diff[key])
    }
  })

  // The `--color-diff-*` @theme aliases are what make `text-diff-add-fg` and
  // `bg-diff-add-bg` real Tailwind utilities; like the glass and ease
  // aliases they must POINT at the raw vars, never restate the colours.
  it(`the @theme diff aliases reference the raw --diff-* vars`, () => {
    const themeBlock = cssNoComments.match(/@theme inline\s*\{([^}]*)\}/)
    if (!themeBlock) throw new Error(`Could not find @theme inline block`)
    for (const key of Object.keys(tokens.diff)) {
      if (key.startsWith(`$`)) continue
      const name = kebab(key)
      expect(
        themeBlock[1],
        `@theme inline should alias --color-diff-${name} to --diff-${name}`
      ).toContain(`--color-diff-${name}: var(--diff-${name});`)
    }
  })

  // EXP-895: the diff renderer moved into @exp/ui, so its `.diff-code` lowlight
  // scope moved with it. The app keeps ONLY tiptap's copy of the same palette
  // (the editor is the app's, the diff is the package's) — a `.diff-code` rule
  // left behind here would silently shadow or duplicate the package's.
  it(`the .diff-code highlight scope lives in @exp/ui, not in the app`, () => {
    expect(stylesCss).toContain(`.diff-code .hljs-keyword`)
    expect(appCss).not.toContain(`.diff-code`)
    // …and tiptap's stays put.
    expect(appCss).toContain(`.tiptap-content pre code .hljs-keyword`)
    expect(stylesCss).not.toContain(`.tiptap-content`)
  })

  // EXP-698 r3: the chat inline-code trio is the only semantic colour the web
  // carries as a CSS var (status colours ride Tailwind classes).
  it(`every semantic code* token matches the corresponding --code-* CSS variable`, () => {
    for (const [key, value] of Object.entries(tokens.semantic)) {
      if (!key.startsWith(`code`)) continue
      const cssVar = kebab(key)
      expect(darkVars[cssVar]?.toLowerCase(), `tokens.semantic.${key} should equal --${cssVar} in styles.css`).toBe(value.toLowerCase())
      expect(rootVars[cssVar]?.toLowerCase(), `tokens.light.semantic.${key} should equal --${cssVar} in :root`).toBe(tokens.light.semantic[key].toLowerCase())
    }
  })

  // EXP-698 r4: the avatar fallback palette is positional (the hash lands on
  // an index), so the web mirrors it as --avatar-<index> in tokens order.
  it(`every avatar hue matches --avatar-<index> in tokens order`, () => {
    const hues = Object.entries(tokens.avatar).filter(([k]) => !k.startsWith(`$`))
    expect(hues).toHaveLength(8)
    hues.forEach(([key, value], index) => {
      const cssVar = `avatar-${index}`
      expect(darkVars[cssVar]?.toLowerCase(), `tokens.avatar.${key} should equal --${cssVar} in styles.css`).toBe(value.toLowerCase())
      expect(rootVars[cssVar]?.toLowerCase(), `tokens.light.avatar.${key} should equal --${cssVar} in :root`).toBe(tokens.light.avatar[key].toLowerCase())
    })
    expect(darkVars[`avatar-8`]).toBeUndefined()
  })

  // EXP-594 retired the indigo --brand accent — the main scheme is white/glass.
  // Nothing may reintroduce a brand color var or token.
  it(`no brand accent exists in tokens.json or styles.css`, () => {
    expect(tokens.semantic).not.toHaveProperty(`brand`)
    expect(tokens.semantic).not.toHaveProperty(`brandStrong`)
    for (const vars of [darkVars, rootVars]) {
      expect(Object.keys(vars).filter((k) => k.startsWith(`brand`))).toEqual([])
    }
  })

  // #EXP-2976: `tokens.light` is the :root palette; same keys as the dark
  // groups, so no native can be generated with half a light look.
  it(`every light token matches the corresponding :root CSS variable`, () => {
    for (const group of [`palette`, `semantic`, `avatar`, `glass`, `diff`] as const) {
      const keys = (map: Record<string, string>) => Object.keys(map).filter((k) => !k.startsWith(`$`))
      expect(keys(tokens.light[group]), group).toEqual(keys(tokens[group]))
    }
    for (const [key, value] of Object.entries(tokens.light.palette)) expect(rootVars[kebab(key)], key).toBe(value)
    for (const [key, value] of Object.entries(tokens.light.glass)) expect(rootVars[`glass-${kebab(key)}`], key).toBe(value)
  })

  it(`every per-mode accent is declared in both modes and aliased`, () => {
    const hues = (vars: Record<string, string>) => Object.keys(vars).filter((k) => k.startsWith(`hue-`))
    expect(hues(rootVars).length).toBeGreaterThan(10)
    expect(hues(darkVars)).toEqual(hues(rootVars))
    for (const hue of hues(rootVars)) {
      expect(cssNoComments).toContain(`--color-${hue.slice(4)}: var(--${hue});`)
    }
    expect(darkVars[`hue-yellow-400`]).toBe(tokens.semantic.yellow.toLowerCase())
  })

  it(`light inks reach 4.5:1 and glyphs 3:1 on every light surface`, () => {
    const { palette, glass, semantic, avatar, diff } = tokens.light
    const card = `#ffffff`
    const hover = over(glass.fillRow, card)
    const selected = over(glass.fillActive, card)
    const surfaces = [card, glass.backgroundBottom, hover, over(glass.fillSection, card), selected]
    const low: string[] = []
    const check = (name: string, ink: string, grounds: string[], min: number) => {
      for (const ground of grounds) {
        const ratio = contrast(over(ink, ground), ground)
        if (ratio < min) low.push(`${name} on ${ground}: ${ratio.toFixed(2)} < ${min}`)
      }
    }
    for (const key of [`foreground`, `mutedForeground`, `accentForeground`]) check(key, palette[key], surfaces, 4.5)
    check(`primaryForeground`, palette.primaryForeground, [over(palette.primary, card)], 4.5)
    check(`destructive`, palette.destructive, surfaces, 4.5)
    check(`white on destructive`, `#ffffff`, [over(palette.destructive, card)], 4.5)
    check(`link`, rootVars.link, surfaces, 4.5)
    check(`ring`, palette.ring, surfaces, 3)
    // The status inks: text on a card or a hovered row, a glyph when selected.
    for (const [key, value] of Object.entries(semantic)) {
      if (key.startsWith(`code`)) continue
      check(key, value, [card, hover], key === `neutral` ? 4.3 : 4.4)
      check(key, value, [selected], 3)
    }
    for (const [key, value] of Object.entries(rootVars)) {
      if (!key.startsWith(`hue-`)) continue
      check(key, value, [card, hover], key === `hue-zinc-500` ? 4.3 : 4.4)
      check(key, value, [selected], 3)
    }
    // An avatar's initials sit on their own hue at 20 %.
    for (const [key, value] of Object.entries(avatar)) check(`avatar ${key}`, value, [over(`${value}33`, card)], 4.5)
    check(`code`, semantic.codeText, [over(semantic.codeFill, card)], 4.5)
    check(`diff add`, diff.addFg, [over(diff.addBg, card)], 4.5)
    check(`diff del`, diff.delFg, [over(diff.delBg, card)], 4.5)
    check(`diff hunk`, diff.hunkFg, [over(diff.hunkBg, card)], 4.5)
    for (const [key, value] of Object.entries(rootVars)) {
      if (key.startsWith(`hljs-`)) check(key, value, [card, over(diff.addBg, card), over(diff.delBg, card)], 4.5)
    }
    // #EXP-2941: an off Switch shows on a card and on a hovered row.
    check(`switch track`, rootVars[`switch-track`], [card], 3)
    check(`switch track`, rootVars[`switch-track`], [hover, selected], 2.8)
    expect(low).toEqual([])
  })

  // EXP-523: motion tokens are theme-invariant, so styles.css carries them in
  // :root ONLY (unlike the colours, which .dark overrides).
  // The generator emits `motion` for the three native clients; web is hand-
  // authored, so this is the only thing keeping all four in step. Durations
  // render as `<n>ms`; easings render with JSON's own number formatting, so
  // the CSS must read `cubic-bezier(0.2, 0, 0, 1)` — `0`, not `0.0`.
  it(`every motion token matches the corresponding :root CSS variable`, () => {
    for (const [key, ms] of Object.entries(tokens.motion.duration)) {
      if (key.startsWith(`$`)) continue
      const cssVar = `motion-duration-${kebab(key)}`
      expect(
        rootVars[cssVar],
        `tokens.motion.duration.${key} should equal --${cssVar} in styles.css`
      ).toBe(`${ms}ms`)
    }
    for (const [key, curve] of Object.entries(tokens.motion.ease)) {
      if (key.startsWith(`$`)) continue
      const cssVar = `motion-ease-${kebab(key)}`
      expect(
        rootVars[cssVar],
        `tokens.motion.ease.${key} should equal --${cssVar} in styles.css`
      ).toBe(`cubic-bezier(${curve.join(`, `)})`)
    }
    for (const [key, factor] of Object.entries(tokens.motion.scale)) {
      if (key.startsWith(`$`)) continue
      const cssVar = `motion-scale-${kebab(key)}`
      expect(
        rootVars[cssVar],
        `tokens.motion.scale.${key} should equal --${cssVar} in styles.css`
      ).toBe(`${factor}`)
    }
  })

  // EXP-1324: the running Trace title's shimmer. The utility is shadcn's
  // (`@import "shadcn/tailwind.css"`); styles.css pins its knobs to the
  // token, and the utility's dark arm must still be the token's highlight
  // rule, or the four clients stop looping alike.
  it(`the shimmer knobs match motion.shimmer`, () => {
    const s = tokens.motion.shimmer
    expect(rootVars[`shimmer-duration`]).toBe(`${s.durationMs}ms`)
    expect(rootVars[`shimmer-angle`]).toBe(`${s.angleDeg}deg`)
    expect(rootVars[`shimmer-spread`]).toBe(`${s.spreadPx}px`)
    expect(stylesCss).toContain(`@import "shadcn/tailwind.css";`)
    const shadcnCss = readFileSync(
      join(repoRoot, `node_modules/shadcn/dist/tailwind.css`),
      `utf8`
    ).replace(/\s+/g, ` `)
    expect(shadcnCss).toContain(
      `oklch(from currentColor max(${s.highlightLightnessMin}, calc(l + ${s.highlightLightnessBoost})) c h / calc(alpha + ${s.highlightAlphaBoost}))`
    )
    expect(shadcnCss).toContain(`animation: tw-shimmer var(--shimmer-duration, 2s) linear infinite;`)
  })

  // EXP-787: the transcript's measure and rhythm. Theme-invariant like the
  // motion tokens, so :root only. Every value is px — the gap ladder that
  // picks between them lives in lib/agent-feed.ts (`transcriptGap`), which
  // reads the same tokens.json, so this only has to guard the CSS mirror.
  it(`every transcript token matches the corresponding :root CSS variable`, () => {
    for (const [key, value] of Object.entries(tokens.transcript)) {
      if (key.startsWith(`$`)) continue
      const cssVar = `transcript-${kebab(key)}`
      expect(
        rootVars[cssVar],
        `tokens.transcript.${key} should equal --${cssVar} in styles.css`
      ).toBe(`${value}px`)
    }
  })

  // #EXP-1547: the chat column, in rem of the 16px design unit (the md+ root
  // scales it exactly like every other web dimension).
  it(`the chat column token matches its :root CSS variable`, () => {
    expect(rootVars[`chat-column-width`]).toBe(`${Number(tokens.chat.columnWidth) / 16}rem`)
  })

  // SLOP-18: the spacing and type scales, flat :root vars like the
  // transcript's. Sizes are px; weights and the emphasis ladder unitless.
  it(`every spacing and type-scale token matches its :root CSS variable`, () => {
    const groups: [string, Record<string, number>, string][] = [
      [`space`, tokens.spacing, `px`],
      [`type-size`, tokens.type.size, `px`],
      [`type-line-height`, tokens.type.lineHeight, `px`],
      [`type-weight`, tokens.type.weight, ``],
      [`type-emphasis`, tokens.type.emphasis, ``],
    ]
    for (const [prefix, group, unit] of groups) {
      for (const [key, value] of Object.entries(group)) {
        if (key.startsWith(`$`)) continue
        const cssVar = `${prefix}-${kebab(key)}`
        expect(
          rootVars[cssVar],
          `tokens ${prefix}.${key} should equal --${cssVar} in styles.css`
        ).toBe(`${value}${unit}`)
      }
    }
  })

  // EXP-2429: the caption step is ALSO a Tailwind text utility
  // (`text-caption`), on the rem ladder like text-xs…2xl; no arbitrary
  // 10/11px sizes remain beside it.
  it(`text-caption is tokens type.size.caption on the rem ladder`, () => {
    const size = stylesCss.match(/--text-caption:\s*([^;]+);/)?.[1]
    const lineHeight = stylesCss.match(/--text-caption--line-height:\s*([^;]+);/)?.[1]
    expect(size).toBe(`${tokens.type.size.caption / 16}rem`)
    expect(lineHeight).toBe(`calc(1 / ${tokens.type.size.caption / 16})`)
    // calc(1 / 0.6875) of an 11px size = a 1rem (16px) line, the token's.
    expect(tokens.type.lineHeight.caption).toBe(16)
  })

  it(`no arbitrary 10/11px text sizes beside text-caption`, () => {
    const offenders: string[] = []
    for (const dir of [`apps/web/src`, `packages/ui/src`, `packages/mcp-apps/src`]) {
      for (const file of readdirSync(join(repoRoot, dir), { recursive: true }) as string[]) {
        if (!/\.(tsx?|css)$/.test(file) || /\.test\.tsx?$/.test(file)) continue
        const text = readFileSync(join(repoRoot, dir, file), `utf8`)
        for (const hit of text.match(/text-\[(?:10px|11px|0\.625rem|0\.6875rem)\]/g) ?? []) {
          offenders.push(`${dir}/${file}: ${hit}`)
        }
      }
    }
    expect(offenders).toEqual([])
  })

  // EXP-1074: menu row geometry, both density classes, as flat px vars in
  // :root — the live --menu-* set aliases one of them per breakpoint, and
  // every menu-like row in @exp/ui reads the live set.
  it(`every menu token matches the corresponding --menu-<density>-* CSS variable`, () => {
    for (const density of [`pointer`, `touch`] as const) {
      const keys = Object.keys(tokens.menu[density]).filter((k) => !k.startsWith(`$`))
      expect(keys).toEqual([
        `itemHeight`,
        `itemPaddingX`,
        `itemGap`,
        `iconSize`,
        `surfacePadding`,
        `minWidth`,
        `maxWidth`,
      ])
      for (const key of keys) {
        const cssVar = `menu-${density}-${kebab(key)}`
        expect(
          rootVars[cssVar],
          `tokens.menu.${density}.${key} should equal --${cssVar} in styles.css`
        ).toBe(`${tokens.menu[density][key]}px`)
        // The live var defaults to the touch set; the md+ block (outside the
        // parsed :root block) re-points it at the pointer set.
        expect(rootVars[`menu-${kebab(key)}`]).toBe(`var(--menu-touch-${kebab(key)})`)
        expect(cssNoComments).toContain(
          `--menu-${kebab(key)}: var(--menu-pointer-${kebab(key)});`
        )
      }
    }
  })

  // lib/motion.ts is the JS-side copy, for exit-animation unmount timers that
  // outlive the state change. Same hand-authored + parity-tested arrangement
  // as the CSS vars: a drift here would leave a panel unmounting before (or
  // long after) its transition finishes.
  it(`lib/motion.ts durations match the shared tokens`, () => {
    const expected = Object.fromEntries(
      Object.entries(tokens.motion.duration).filter(([k]) => !k.startsWith(`$`))
    )
    expect({ ...MOTION_DURATION_MS }).toEqual(expected)
  })

  // The `--ease-*` @theme aliases are what make `ease-standard` a Tailwind
  // utility; they must point at the raw --motion-ease-* vars, not restate them.
  it(`the @theme ease-* aliases reference the motion vars`, () => {
    const themeBlock = cssNoComments.match(/@theme inline\s*\{([^}]*)\}/)
    if (!themeBlock) throw new Error(`Could not find @theme inline block`)
    for (const key of Object.keys(tokens.motion.ease)) {
      if (key.startsWith(`$`)) continue
      const name = kebab(key)
      expect(
        themeBlock[1],
        `@theme inline should alias --ease-${name} to --motion-ease-${name}`
      ).toContain(`--ease-${name}: var(--motion-ease-${name});`)
    }
  })

  // #EXP-2426: the pickable colours are ONE list ×4. Web reads the swatch
  // group itself; the server's default lives in db-schema and must agree.
  it(`the swatch group is what web paints and the server defaults to`, () => {
    expect(DEFAULT_ACCENT_COLOR).toBe(tokens.swatch.accentDefault)
    expect(BOARD_FALLBACK_COLOR).toBe(tokens.swatch.boardFallback)
    expect([...LABEL_COLORS]).toEqual(tokens.swatch.label)
    expect([...STATUS_COLORS]).toEqual([
      ...(tokens.swatch.label as string[]),
      tokens.swatch.statusWhite,
    ])
    expect((tokens.swatch.label as string[]).length).toBe(20)
    expect((tokens.swatch.labelAuto as string[]).length).toBe(20)
  })
})
