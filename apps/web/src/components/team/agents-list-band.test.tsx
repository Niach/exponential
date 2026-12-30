// #EXP-2997 (agent-settings.json `listRow`): an agent's row says what starts
// it and, when the viewer's list holds it, the device it runs on.
import { cleanup, render, screen, within } from "@testing-library/react"
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import type { Team } from "@/db/schema"
import type { AgentRow } from "@/lib/session-tree"

const mocks = vi.hoisted(() => ({
  isMobile: false,
  agents: [] as unknown[],
  devices: [] as unknown[],
}))
vi.mock(`@exp/ui`, async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useIsMobile: () => mocks.isMobile,
}))
vi.mock(`@/lib/trpc-client`, () => ({ trpc: {} }))
vi.mock(`@/lib/collections`, () => ({ deviceCollection: {}, userCollection: {}, agentCollection: {} }))
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => ({ data: { user: { id: `me` } } }) }))
vi.mock(`@/hooks/use-apps`, () => ({ useApps: () => ({ apps: [] }) }))
vi.mock(`@/hooks/use-agent-row`, () => ({ useAllAgentRows: () => mocks.agents }))
vi.mock(`@/lib/steer-devices`, async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  composeDeviceList: () => mocks.devices,
}))
vi.mock(`@tanstack/react-router`, () => ({ useNavigate: () => vi.fn() }))
vi.mock(`@tanstack/react-db`, async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useLiveQuery: () => ({ data: [] }),
}))

const { AgentsListBand } = await import(`@/components/team/agents-section`)

const row = (agentId: string): AgentRow =>
  ({ agentId, name: agentId, icon: `bot`, color: `#a855f7`, assistant: false }) as unknown as AgentRow
const event = (name: string, enabled = true) => ({ id: name, kind: `event`, name, enabled })

beforeEach(() => {
  mocks.isMobile = false
  mocks.devices = [{ deviceId: `d1`, deviceLabel: `buildbox` }]
  mocks.agents = [
    { id: `two`, triggers: [event(`pr.merged`), event(`issue.created`)], defaults: { deviceId: `d1` } },
    { id: `paused`, triggers: [event(`pr.merged`, false)], defaults: { deviceId: `not-mine` } },
    { id: `none`, triggers: [], defaults: {} },
  ]
})
afterEach(cleanup)

const show = () => {
  render(
    <AgentsListBand
      team={{ id: `t`, slug: `acme` } as Team}
      isOwner
      agents={[row(`two`), row(`paused`), row(`none`)]}
    />
  )
  return (id: string) => within(screen.getByTestId(`agents-list-row-${id}`))
}

it(`reads the first enabled trigger, how many more, and the device`, () => {
  const at = show()
  expect(at(`two`).getByTestId(`agent-row-trigger`).textContent).toBe(`When a pull request merges`)
  expect(at(`two`).getByTestId(`agent-row-more`).textContent).toBe(`+1`)
  expect(at(`two`).getByTestId(`agent-row-device`).textContent).toBe(`buildbox`)
})

it(`tells paused from none, and never names a device the viewer does not see`, () => {
  const at = show()
  expect(at(`paused`).getByTestId(`agent-row-trigger`).textContent).toBe(`Triggers paused`)
  expect(at(`paused`).queryByTestId(`agent-row-device`)).toBeNull()
  expect(at(`none`).getByTestId(`agent-row-trigger`).textContent).toBe(`No triggers`)
  expect(at(`none`).queryByTestId(`agent-row-more`)).toBeNull()
})

it(`a phone reads the device as a line under the trigger`, () => {
  mocks.isMobile = true
  const at = show()
  const device = at(`two`).getByTestId(`agent-row-device`)
  expect(device.parentElement).toBe(at(`two`).getByText(`two`).parentElement)
})
