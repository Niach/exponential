// @vitest-environment node
// #EXP-2744: the sessions view = the roots (synced whole) + the children a
// reader loaded; a row stays while either source holds it.

import { describe, expect, it } from "vitest"
import { createCollection, localOnlyCollectionOptions } from "@tanstack/react-db"
import { unionSync } from "./session-union"

type Row = { id: string; rootId: string; title: string }

function source(id: string, rows: Row[] = []) {
  return createCollection(localOnlyCollectionOptions<Row>({ id, getKey: (row) => row.id, initialData: rows }))
}

function view(roots: ReturnType<typeof source>, children: ReturnType<typeof source>, ready: Promise<unknown> = Promise.resolve()) {
  return createCollection<Row, string>({
    id: `view-${Math.random()}`,
    getKey: (row) => row.id,
    sync: { sync: unionSync<Row>(roots as never, children as never, (row) => row.id, () => ready) as never },
  })
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0))

describe(`unionSync`, () => {
  it(`holds the roots and the children loaded so far, and follows both`, async () => {
    const roots = source(`roots-1`, [{ id: `r1`, rootId: `r1`, title: `Root` }])
    const children = source(`children-1`, [{ id: `c1`, rootId: `r1`, title: `Live child` }])
    const sessions = view(roots, children)
    await sessions.toArrayWhenReady()
    expect(sessions.get(`r1`)?.title).toBe(`Root`)
    expect(sessions.get(`c1`)?.title).toBe(`Live child`)

    children.insert({ id: `c2`, rootId: `r1`, title: `Ended child` })
    roots.update(`r1`, (row) => void (row.title = `Renamed`))
    await settle()
    expect(sessions.get(`c2`)?.title).toBe(`Ended child`)
    expect(sessions.get(`r1`)?.title).toBe(`Renamed`)

    children.delete(`c2`)
    await settle()
    expect(sessions.has(`c2`)).toBe(false)
  })

  it(`keeps a row the other source still holds`, async () => {
    const roots = source(`roots-2`, [{ id: `r1`, rootId: `r1`, title: `Root` }])
    const children = source(`children-2`)
    const sessions = view(roots, children)
    await sessions.toArrayWhenReady()
    children.insert({ id: `r1`, rootId: `r1`, title: `Root (streamed)` })
    await settle()
    children.delete(`r1`)
    await settle()
    expect(sessions.get(`r1`)?.title).toBe(`Root`)
  })

  it(`is ready only once the roots are`, async () => {
    let release: () => void = () => undefined
    const sessions = view(source(`roots-3`), source(`children-3`), new Promise<void>((resolve) => (release = resolve)))
    sessions.preload()
    await settle()
    expect(sessions.isReady()).toBe(false)
    release()
    await sessions.toArrayWhenReady()
    expect(sessions.isReady()).toBe(true)
  })
})
