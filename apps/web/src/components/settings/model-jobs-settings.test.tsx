// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react"
import { afterEach, expect, test, vi } from "vitest"

const update = vi.hoisted(() => vi.fn())
const failed = vi.hoisted(() => vi.fn())
const devices = vi.hoisted(() => ({ rows: [] as unknown[] }))
vi.mock(`@/lib/trpc-client`, () => ({ trpc: { modelJobs: { update: { mutate: update } } } }))
vi.mock(`@/lib/action-error`, () => ({ failedAction: failed, SKIP_ERROR_TOAST: { context: { skipErrorToast: true } } }))
vi.mock(`@/lib/collections`, () => ({ deviceCollection: {} }))
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => ({ data: { user: { id: `u1` } } }) }))
vi.mock(`@tanstack/react-db`, () => ({ eq: () => true, useLiveQuery: () => ({ data: devices.rows }) }))
vi.mock(`@/lib/steer-devices`, () => ({ listedDevices: (rows: unknown[]) => rows }))

import { ModelJobsSettingsBody } from "./model-jobs-settings"

Element.prototype.scrollIntoView ??= () => {}

afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

const laptop = { deviceId: `d1`, userId: `u1`, agentAccounts: { claude: { signedIn: true, email: `sam@example.com` } } }

const pick = async (name: RegExp, option: RegExp) => {
  fireEvent.click(screen.getByText(name))
  const row = await waitFor(() => screen.getAllByRole(`option`).find((node) => option.test(node.textContent ?? ``))!)
  await act(async () => {
    fireEvent.click(row)
  })
}

test(`no local model: two jobs, a pick is saved at once and shown`, async () => {
  devices.rows = [laptop]
  update.mockResolvedValue({})
  render(<ModelJobsSettingsBody data={{ jobs: {}, models: [] }} />)
  expect(screen.queryByText(`Emergency fallback`)).toBeNull()
  await pick(/^Off$/, /Claude Opus/)
  expect(update).toHaveBeenCalledWith({
    jobs: { interface: { kind: `account`, agent: `claude`, email: `sam@example.com`, model: `opus` } },
  }, { context: { skipErrorToast: true } })
  await waitFor(() => expect(screen.getByText(`Claude Opus · sam@example.com`)).toBeTruthy())
})

test(`a computer's local model brings the Emergency fallback; a failed save goes back`, async () => {
  devices.rows = [laptop]
  update.mockRejectedValue(new Error(`offline`))
  const item = { id: `qwen3.5-4b`, kind: `ui`, role: `ui`, name: `Qwen3.5 4B`, bytes: 1, state: `installed` }
  render(<ModelJobsSettingsBody data={{ jobs: {}, models: [{ deviceId: `d1`, items: [item] }] }} />)
  expect(screen.getByText(`Emergency fallback`)).toBeTruthy()
  expect(screen.getByText(`Qwen3.5 4B · On your computers`)).toBeTruthy()
  await pick(/^Claude Haiku$/, /Claude Fable/)
  await waitFor(() => expect(failed).toHaveBeenCalled())
  expect(screen.getByText(`Claude Haiku`)).toBeTruthy()
})

test(`two picks in a row fail: the page shows the saved one again`, async () => {
  devices.rows = [laptop]
  const fail: ((error: Error) => void)[] = []
  update.mockImplementation(() => new Promise((_, reject) => fail.push(reject)))
  render(<ModelJobsSettingsBody data={{ jobs: { interface: { kind: `off` } }, models: [] }} />)
  await pick(/^Off$/, /Claude Opus/)
  await waitFor(() => expect(screen.getByText(`Claude Opus · sam@example.com`)).toBeTruthy())
  await pick(/^Claude Opus · /, /Claude Fable/)
  await waitFor(() => expect(screen.getByText(`Claude Fable · sam@example.com`)).toBeTruthy())
  await act(async () => fail[0](new Error(`offline`)))
  expect(screen.getByText(`Claude Fable · sam@example.com`)).toBeTruthy()
  await act(async () => fail[1](new Error(`offline`)))
  await waitFor(() => expect(screen.getByText(/^Off$/)).toBeTruthy())
  expect(screen.queryByText(/Claude (Opus|Fable) · /)).toBeNull()
})
