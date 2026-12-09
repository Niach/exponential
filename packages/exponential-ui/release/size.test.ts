// VAPP-106: the root-entry split as a rule over a bundle's inputs: a
// renderer entry (the root, the host API, the web layer, both web
// renderers) carries neither the described catalog nor the conformance
// suite's fixtures; the prompt, schema and conformance entries may. The
// real bundles are checked by `size.ts npm` in CI (exponential-ui.yml).

import { describe, expect, test } from "bun:test"
import { ABSORB_ROUND, RENDERER_ENTRIES, SPLIT_RULES, absorbBudget, budgetFor, overBudget, readBudget, splitViolations } from "./size"

const clean = [
  `packages/exponential-ui/src/index.ts`,
  `packages/exponential-ui/generated/core.runtime.json`,
  `packages/exponential-ui/catalog/macros.json`,
  `packages/exponential-ui/themes/exponential.theme.json`,
  `packages/exponential-ui/src/web/primitives/toast.ts`,
  `packages/exponential-ui-solid/src/natives/overlays.tsx`,
]

describe(`the root-entry split (VAPP-106)`, () => {
  test(`a renderer entry on runtime inputs is clean`, () => {
    for (const entry of RENDERER_ENTRIES) expect(splitViolations(entry, clean)).toEqual([])
  })

  test(`every rule names what it catches`, () => {
    const caught = [
      `packages/exponential-ui/generated/core.descriptions.json`,
      `packages/exponential-ui/src/catalog.described.ts`,
      `packages/exponential-ui/src/prompt.ts`,
      `packages/exponential-ui/src/schema.ts`,
      `packages/exponential-ui/vendor/a2ui/v1_0/catalogs/basic/v1/catalog.json`,
      `packages/exponential-ui/src/conformance.ts`,
      `packages/exponential-ui/conformance/manifest.json`,
      `packages/exponential-ui/fixtures/toast-stack.json`,
    ]
    expect(caught).toHaveLength(SPLIT_RULES.length)
    const problems = splitViolations(`@exponential_app/eui/web/primitives`, [...clean, ...caught])
    expect(problems).toHaveLength(caught.length)
    for (const rule of SPLIT_RULES) expect(problems.some((p) => p.includes(rule.name)), rule.name).toBe(true)
  })

  test(`the prompt, schema and conformance entries may carry what they are for`, () => {
    expect(splitViolations(`@exponential_app/eui/prompt`, [`packages/exponential-ui/generated/core.descriptions.json`])).toEqual([])
    expect(splitViolations(`@exponential_app/eui/schema`, [`packages/exponential-ui/vendor/a2ui/v1_0/catalogs/basic/v1/catalog.json`])).toEqual([])
    expect(splitViolations(`@exponential_app/eui/conformance`, [`packages/exponential-ui/fixtures/theme-recipes.json`])).toEqual([])
  })

  test(`the web layer, the Solid renderer and the element are renderer entries`, () => {
    for (const e of [`@exponential_app/eui/web`, `@exponential_app/eui/web/primitives`, `@exponential_app/eui-solid/index`, `@exponential_app/eui-solid/primitives`, `@exponential_app/eui-element/index`, `@exponential_app/eui-element/define`, `@exponential_app/eui-element/standalone.js`]) expect(RENDERER_ENTRIES).toContain(e)
  })
})

describe(`the budget (VAPP-106)`, () => {
  test(`over on bytes or gzip fails, an entry without a budget is reported only`, () => {
    const budget = { "a/index": { bytes: 100, gzip: 50 }, "a/styles.css": { bytes: 10 } }
    expect(overBudget({ "a/index": { bytes: 100, gzip: 50 }, "a/styles.css": { bytes: 10 }, "b/index": { bytes: 10 ** 9 } }, budget)).toEqual([])
    expect(overBudget({ "a/index": { bytes: 101, gzip: 50 } }, budget)).toEqual([`a/index: 101 bytes, budget 100 (+1)`])
    expect(overBudget({ "a/index": { bytes: 90, gzip: 51 } }, budget)).toEqual([`a/index: 51 bytes gzipped, budget 50 (+1)`])
  })
})

describe(`the budget per build machine (EXP-1371)`, () => {
  const file = {
    $comment: `x`,
    "a/index": { bytes: 100 },
    "xcframework/ios-arm64": { bytes: 10 },
    $machines: { $comment: `y`, "github-macos-26": { "xcframework/ios-arm64": { bytes: 13 } } },
  }
  test(`no machine = the base budgets`, () => {
    expect(budgetFor(file)).toEqual({ "a/index": { bytes: 100 }, "xcframework/ios-arm64": { bytes: 10 } })
  })
  test(`a machine overrides only its own entries`, () => {
    expect(budgetFor(file, `github-macos-26`)).toEqual({ "a/index": { bytes: 100 }, "xcframework/ios-arm64": { bytes: 13 } })
  })
  test(`an unknown machine fails loudly instead of gating on the wrong numbers`, () => {
    expect(() => budgetFor(file, `nope`)).toThrow(`$machines.nope`)
  })
  test(`the committed file has every xcframework slice for github-macos-26`, () => {
    const gh = readBudget(`github-macos-26`)
    const base = readBudget(``)
    for (const key of Object.keys(base).filter((k) => k.startsWith(`xcframework/`))) expect(gh[key].bytes).toBeGreaterThan(base[key].bytes)
  })
})

describe(`--absorb on the merge train's composed tree (#EXP-2580)`, () => {
  const file = {
    $comment: `x.`,
    "a/index": { bytes: 10_000, gzip: 3_000 },
    "b/index": { bytes: 10_000 },
    "xcframework/ios-arm64": { bytes: 1_000 },
    $machines: { "github-macos-26": { "xcframework/ios-arm64": { bytes: 2_000 } } },
  }
  test(`within budget = the file as is`, () => {
    const r = absorbBudget(file, { "a/index": { bytes: 10_000, gzip: 3_000 }, "c/new": { bytes: 1 } })
    expect(r).toEqual({ file, raised: [], left: [] })
  })
  test(`an overage up to 2% is raised to the measure rounded up, and said in $comment`, () => {
    const r = absorbBudget(file, { "a/index": { bytes: 10_150, gzip: 3_001 }, "b/index": { bytes: 9_000 } })
    expect(r.file[`a/index`]).toEqual({ bytes: 10_200, gzip: 3_100 })
    expect(r.file[`b/index`]).toEqual({ bytes: 10_000 })
    expect(r.raised).toEqual([`a/index 10000 → 10200 (+150 over)`, `a/index gzip 3000 → 3100 (+1 over)`])
    expect(r.file.$comment).toBe(`x. #EXP-2580 merge train: the composed tree measured over the summed budgets, raised: ${r.raised.join(`, `)}.`)
    expect(file[`a/index`]).toEqual({ bytes: 10_000, gzip: 3_000 })
    expect(ABSORB_ROUND).toBe(100)
  })
  test(`past 2% stays over: a real blow-up keeps the gate red`, () => {
    const r = absorbBudget(file, { "a/index": { bytes: 10_201, gzip: 3_000 } })
    expect(r.raised).toEqual([])
    expect(r.file).toBe(file)
    expect(r.left).toEqual([`a/index: 10201, budget 10000 (+201, past 2%)`])
  })
  test(`a machine's own override is the one raised`, () => {
    const r = absorbBudget(file, { "xcframework/ios-arm64": { bytes: 2_010 } }, `github-macos-26`)
    expect((r.file.$machines as Record<string, Record<string, unknown>>)[`github-macos-26`]![`xcframework/ios-arm64`]).toEqual({ bytes: 2_100 })
    expect(r.file[`xcframework/ios-arm64`]).toEqual({ bytes: 1_000 })
  })
})
