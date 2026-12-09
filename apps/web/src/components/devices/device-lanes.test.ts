// #EXP-2582 (devices-list.json `lanes`): the Lanes section's document.
import devicesList from "@exp/domain-contract/fixtures/devices-list.json" with { type: "json" }
import { describe, expect, it } from "vitest"
import { deviceLanesTree, doctorLanes } from "./device-lanes"

describe(`device lanes`, () => {
  it(`draws the first case as a Section of Rows, a Badge trailing each job`, () => {
    const testCase = devicesList.lanes.cases[0]!
    const lanes = doctorLanes({ items: [], lanes: [...testCase.input.lanes!, 42, { state: `free` }] })
    const tree = deviceLanesTree(lanes, Date.parse(testCase.input.now))!
    expect(tree.component).toBe(`Section`)
    expect(tree.props).toEqual({ title: `Lanes`, count: 4 })
    const rows = tree.children as Array<{ props: Record<string, unknown>; slots?: { trailing: { props: unknown } } }>
    expect(rows).toHaveLength(6)
    expect(rows[0]!.props).toEqual({ title: `heavy`, subtitle: `d4ef444c`, icon: `cpu`, meta: `12m` })
    expect(rows[0]!.slots?.trailing.props).toEqual({ text: `Running`, variant: `secondary` })
    expect(rows[5]!.props).toEqual({ title: `android`, subtitle: `Free`, icon: `smartphone` })
    expect(rows[5]!.slots).toBeUndefined()
  })

  it(`no queue, no section`, () => {
    expect(doctorLanes({ items: [] })).toBeNull()
    expect(deviceLanesTree(null, 0)).toBeNull()
  })
})
