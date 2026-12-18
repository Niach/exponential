// #EDE-358: DOM parity of Diff and Graph (natives/diff-graph.tsx) with
// React: every catalog-components.json case of both, the specimens (the
// file states, the blocks graph, compact, a cycle), forced states, a
// bound open + maxLines + previousPath, a bound selection, dark + rtl.

import { describe, it } from "vitest"
import fixture from "@exponential_app/eui/fixtures/catalog-components.json"
import specimens from "@exponential_app/eui/fixtures/specimens.json"
import type { NestedNode } from "@exponential_app/eui"
import { expectDomParity } from "../test/parity"

const cases = (fixture as unknown as { cases: { name: string; node: NestedNode }[] }).cases.filter((c) => c.node.component === `Diff` || c.node.component === `Graph`)
const specimen = (id: string) => (specimens as unknown as { specimens: { id: string; node: NestedNode }[] }).specimens.find((s) => s.id === id)!.node

const PATCH = `@@ -4,4 +4,5 @@ x\n a\n-b\n+c\n+d\n e\n\\ No newline at end of file\n@@ -20,2 +21,2 @@\n-f\n+g\n h`

describe(`DOM parity: Diff + Graph`, { timeout: 60_000 }, () => {
  for (const c of cases) it(c.name, async () => expectDomParity({ tree: c.node }))
  it(`Diff specimen`, async () => expectDomParity({ tree: specimen(`exponential-ui-diff`), theme: `exponential`, mode: `dark` }))
  it(`Graph specimen`, async () => expectDomParity({ tree: specimen(`exponential-ui-graph`), theme: `exponential`, mode: `dark` }))
  it(`forced states`, async () => {
    await expectDomParity({ tree: cases.find((c) => c.node.component === `Diff`)!.node, states: [`hover`, `focus`, `pressed`] })
    await expectDomParity({ tree: cases.find((c) => c.node.component === `Graph`)!.node, states: [`hover`, `focus`, `selected`] })
  })
  it(`a bound open, maxLines, a previous path; a bound graph selection; dark + rtl`, async () => {
    const diff = { id: `d`, component: `Diff`, props: { path: `src/a/b.rs`, previousPath: `src/b.rs`, status: `renamed`, patch: PATCH, open: { "@path": `/open` }, maxLines: 4 } } as unknown as NestedNode
    await expectDomParity({ tree: diff, data: { open: true } })
    await expectDomParity({ tree: diff, data: { open: false }, theme: `exponential`, mode: `dark`, direction: `rtl`, locale: `de-AT` })
    const graph = { id: `g`, component: `Graph`, props: { nodes: [{ id: `a`, title: `A`, icon: `status-done`, iconColor: `$color.success`, wave: 0, lane: 0 }, { id: `b`, identifier: `X-2`, title: `B`, wave: 1, lane: 1, ring: `destructive` }], edges: [{ from: `a`, to: `b`, tone: `warning`, dashed: true }], orientation: `horizontal`, value: { "@path": `/sel` } } } as unknown as NestedNode
    await expectDomParity({ tree: graph, data: { sel: `b` } })
    await expectDomParity({ tree: graph, data: { sel: `a` }, theme: `exponential`, mode: `dark`, direction: `rtl` })
  })
})
