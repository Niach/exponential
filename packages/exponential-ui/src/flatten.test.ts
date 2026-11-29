// #VAPP-308, round 9 §5.1: fixtures/flatten.json: the nested form's
// node-level mixins land on the flat entry's `@` keys; a bare props.checks
// stays bare and refused. apps/desktop/crates/eui-core/tests/flatten.rs twins it.
import { describe, expect, it } from "bun:test"
import { readFileSync } from "node:fs"
import { CORE_CATALOG_ID, flattenSurface, reduceNested, reduceSurface } from "./index"
import type { SurfaceNode } from "./define"
import type { FlatComponent, NestedNode } from "./types"

const read = (name: string) => JSON.parse(readFileSync(new URL(`../fixtures/${name}`, import.meta.url), `utf8`))
const fixture = read(`flatten.json`) as { cases: { name: string; tree: NestedNode; components: FlatComponent[]; issues: unknown[] }[] }
const options = { catalogId: CORE_CATALOG_ID, expand: false }

describe(`flatten.json`, () => {
  for (const c of fixture.cases) {
    it(c.name, () => {
      expect(flattenSurface(c.tree as unknown as SurfaceNode)).toEqual(c.components)
      const nested = reduceNested(c.tree, options)
      const flat = reduceSurface(c.components, options)
      expect(nested.issues).toEqual(c.issues as never)
      expect(flat.issues).toEqual(c.issues as never)
      expect(flat.root).toEqual(nested.root)
    })
  }
  it(`the sample fixtures keep every node-level @checks`, () => {
    for (const name of [`dashboard.json`, `kitchen-sink.json`]) {
      const tree = read(name) as NestedNode
      const want: Record<string, unknown> = {}
      const walk = (n: NestedNode) => {
        if (n[`@checks`] !== undefined) want[n.id] = n[`@checks`]
        for (const c of n.children ?? []) walk(c)
        for (const c of Object.values(n.slots ?? {})) walk(c)
      }
      walk(tree)
      expect(Object.keys(want).length).toBeGreaterThan(0)
      const got = Object.fromEntries(flattenSurface(tree as unknown as SurfaceNode).filter((f) => f[`@checks`] !== undefined).map((f) => [f.id, f[`@checks`]]))
      expect(got).toEqual(want)
    }
  })
})
