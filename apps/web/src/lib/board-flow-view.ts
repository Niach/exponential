import type { NestedNode } from "@exponential_app/eui"
import flowFixture from "@exp/domain-contract/fixtures-runtime/board-flow.json"
import type { FlowWeek } from "@exp/domain-contract/board-flow"

// #EXP-2583 (domain-contract fixtures/board-flow.json `viewCases`): THE Flow
// page as one genUI tree (Segmented, Grid of StatTiles, line Chart), the same
// node for node ×4; desktop, iOS and Android build the same tree.

const FLOW = flowFixture as {
  weekOptions: number[]
  chartHeight: number
  phoneLabelEvery: number
  months: string[]
  events: { weeks: string }
  copy: { title: string; weeks: string; created: string; closed: string; open: string }
}

export const BOARD_FLOW_COPY = FLOW.copy
export const BOARD_FLOW_EVENTS = FLOW.events
export const BOARD_FLOW_WEEK_OPTIONS = FLOW.weekOptions

/** A week's Monday (`yyyy-mm-dd`) as `d MMM`. */
export function flowWeekLabel(weekStart: string): string {
  const [, month, day] = weekStart.split(`-`).map(Number)
  return `${day} ${FLOW.months[(month ?? 1) - 1]}`
}

export function boardFlowTree(flow: readonly FlowWeek[], weeks: number, phone = false): NestedNode {
  const sum = (key: `created` | `closed`) => flow.reduce((total, week) => total + week[key], 0)
  const tile = (id: string, label: string, value: number): NestedNode => ({
    id,
    component: `StatTile`,
    props: { label, value: String(value) },
  })
  return {
    id: `flow`,
    component: `Stack`,
    props: { gap: `md` },
    children: [
      {
        id: `flow-range`,
        component: `Segmented`,
        props: {
          items: FLOW.weekOptions.map((n) => ({ label: FLOW.copy.weeks.replace(`{n}`, String(n)), value: String(n) })),
          value: String(weeks),
        },
        on: { change: { event: { name: FLOW.events.weeks } } },
      },
      {
        id: `flow-tiles`,
        component: `Grid`,
        props: { columns: { base: 3 } },
        children: [
          tile(`flow-created`, FLOW.copy.created, sum(`created`)),
          tile(`flow-closed`, FLOW.copy.closed, sum(`closed`)),
          tile(`flow-open`, FLOW.copy.open, flow.at(-1)?.open ?? 0),
        ],
      },
      {
        id: `flow-chart`,
        component: `Chart`,
        props: {
          kind: `line`,
          // A phone keeps every `phoneLabelEvery`-th label, counted from the newest week.
          categories: flow.map((week, i) =>
            !phone || (flow.length - 1 - i) % FLOW.phoneLabelEvery === 0 ? flowWeekLabel(week.weekStart) : ``
          ),
          series: [
            { name: FLOW.copy.created, values: flow.map((week) => week.created), tone: `primary` },
            { name: FLOW.copy.closed, values: flow.map((week) => week.closed), tone: `success` },
          ],
          showLegend: true,
          height: FLOW.chartHeight,
        },
      },
    ],
  } as NestedNode
}
