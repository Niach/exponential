// Round 9 §9.1: fixtures/markdown-inline.json.

import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/markdown-inline.json"
import { markdownInlineRecipes } from "./recipes"
import { recipeStyle } from "./theme"
import { BUILTIN_THEME_IDS, builtinTheme } from "./themes"
import { BASE_CSS } from "./web/base-css"
import { fontStack } from "./web/font-stack"

describe(`fixtures/markdown-inline.json`, () => {
  const neutral = builtinTheme(`neutral`)
  for (const c of fixture.cases) {
    test(`${c.part} ${c.variant ?? c.level}`, () => {
      const recipes = markdownInlineRecipes(c.part as `paragraph` | `heading`, c)
      expect(recipes).toEqual(c.recipes)
      expect(Object.assign({}, ...recipes.map((q) => recipeStyle(neutral, q)))).toEqual(c.neutral)
    })
  }

  test(`documentPaint: inline code is the recipe, lists are base-css`, () => {
    const { code, list } = fixture.documentPaint
    expect(recipeStyle(neutral, { component: `Markdown`, part: `code` })).toEqual(code.neutral)
    expect(BASE_CSS).toContain(`padding-inline-start:${list.indentEm}em`)
    expect(BASE_CSS).toContain(`.xui-md ul{list-style:disc}`)
    expect(recipeStyle(neutral, { component: `Markdown`, part: `listItem` })).toEqual({})
    expect(list.itemGap).toBe(0)
  })

  // #VAPP-305: a missing mono face falls back to a monospace, never the
  // sans. The web's half: every built-in theme's code font is a CSS stack
  // ending in the theme's fallback, and that fallback ends in `monospace`.
  test(`documentPaint.codeFallback: the web's code stack ends in monospace under every built-in theme`, () => {
    expect(fixture.documentPaint.codeFallback.paints).toBe(`monospace`)
    for (const id of BUILTIN_THEME_IDS) {
      const theme = builtinTheme(id)
      // The code part names the mono token, `--xui-font-mono` = its stack.
      expect(recipeStyle(theme, { component: `Markdown`, part: `code` }).fontFamily ?? `$type.family.mono`, id).toBe(`$type.family.mono`)
      expect(fontStack(theme.tokens.type.family.mono, theme.fonts), id).toMatch(/(^|, )monospace$/)
    }
  })
})
