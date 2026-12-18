// #EDE-358: fixtures/graph.json replays (eui-core, Swift and Kotlin replay the
// same file); the geometry equals catalog/style.json graph and the app's
// blocks graph (packages/domain-contract issue-graph-geometry.json).

import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/graph.json"
import styleJson from "../catalog/style.json" with { type: "json" }
import appGeometry from "../../domain-contract/fixtures/issue-graph-geometry.json"
import { GRAPH, graphLayout } from "./graph"

const plain = (v: unknown) => JSON.parse(JSON.stringify(v))

describe(`fixtures/graph.json`, () => {
  test(`the geometry is style.json graph, the app's blocks graph`, () => {
    const { $comment: _, ...geometry } = styleJson.graph
    expect(plain(GRAPH)).toEqual(geometry)
    expect(fixture.geometry).toEqual(geometry)
    const app = appGeometry.constants
    for (const key of [`nodeWidth`, `compactNodeWidth`, `nodeHeight`, `waveGap`, `laneGap`, `inset`, `ringWidth`] as const) expect(GRAPH[key], key).toBe(app[key])
    expect(GRAPH.edgeWidth).toBe(app.edgeStroke)
  })

  test(`every case: vertical, horizontal, compact`, () => {
    expect(fixture.cases.length).toBeGreaterThan(5)
    for (const c of fixture.cases) {
      expect(plain(graphLayout(c.nodes, c.edges, { orientation: `vertical` })), c.name).toEqual(c.vertical)
      expect(plain(graphLayout(c.nodes, c.edges, { orientation: `horizontal` })), c.name).toEqual(c.horizontal)
      expect(plain(graphLayout(c.nodes, c.edges, { compact: true })), c.name).toEqual(c.compact)
    }
  })
})

describe(`graphLayout`, () => {
  test(`the app's sizes: a grid plus the inset`, () => {
    for (const size of appGeometry.sizes) {
      const nodes = []
      for (let wave = 0; wave < size.waves; wave++) for (let lane = 0; lane < size.lanes; lane++) nodes.push({ id: `${wave}.${lane}`, wave, lane })
      const layout = graphLayout(nodes, [])
      expect([layout.width, layout.height], size.name).toEqual([size.width, size.height])
    }
  })
})
