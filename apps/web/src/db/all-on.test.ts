// #EXP-2165: a transaction's queries run one at a time; the pool's side by side.
import { describe, expect, it } from "vitest"
import { allOn } from "@/db/all-on"

function recorder() {
  let running = 0
  let most = 0
  const order: string[] = []
  const query = (name: string) => async () => {
    running += 1
    most = Math.max(most, running)
    order.push(`start ${name}`)
    await new Promise((resolve) => setTimeout(resolve, 5))
    order.push(`end ${name}`)
    running -= 1
    return name
  }
  return { query, order, most: () => most }
}

describe(`allOn`, () => {
  it(`runs a transaction's queries one after the other, in order`, async () => {
    const r = recorder()
    const tx = { rollback: () => {} }
    expect(await allOn(tx, [r.query(`a`), r.query(`b`), r.query(`c`)])).toEqual([`a`, `b`, `c`])
    expect(r.most()).toBe(1)
    expect(r.order).toEqual([`start a`, `end a`, `start b`, `end b`, `start c`, `end c`])
  })

  it(`runs the pool's side by side`, async () => {
    const r = recorder()
    expect(await allOn({}, [r.query(`a`), r.query(`b`), r.query(`c`)])).toEqual([`a`, `b`, `c`])
    expect(r.most()).toBe(3)
  })
})
