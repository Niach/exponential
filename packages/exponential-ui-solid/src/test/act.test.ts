// #EXP-2167: a test that vitest abandons inside `act(async …)` (a timeout
// under load) must not take the React side of the tests after it down.
// With React's own `act` the next test's scope overlaps the abandoned one,
// ends first, restores a stale queue at depth 1 and the React render never
// flushes (the surface root is null); src/test/act.ts runs one scope at a
// time.

import { describe, expect, it } from "vitest"
import type { NestedNode } from "@exponential_app/eui"
import { act } from "./act"
import { renderReact } from "./parity"

const text = (t: string) => ({ tree: { id: `t`, component: `Text`, props: { text: t } } as NestedNode })

async function rendersReact(t: string) {
  const r = await renderReact(text(t))
  try {
    expect(r.root?.textContent ?? `(no React surface)`).toContain(t)
  } finally {
    r.cleanup()
  }
}

describe(`act: an abandoned test's scope never overlaps the next`, () => {
  let abandoned: Promise<unknown> = Promise.resolve()
  it(`a test leaves an act scope open (as a timed-out one does)`, () => {
    let release = () => {}
    abandoned = act(() => new Promise<void>((res) => (release = res)))
    // It ends while the NEXT test is inside its own act.
    setTimeout(() => release(), 20)
  })
  it(`the next test's React render still lands`, async () => {
    await rendersReact(`next`)
    await abandoned
  })
  it(`and every test after it`, async () => {
    await rendersReact(`after`)
  })
})
