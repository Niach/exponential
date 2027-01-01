import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/step-up.json"
import { DeleteAccountSection } from "@/components/account/delete-account-section"

// fixtures/step-up.json on deleting the account: a server that asks for a
// fresh sign-in gets it in place and the deletion goes on by itself; one that
// does not ask deletes at once.

const mock = vi.hoisted(() => ({
  remove: vi.fn(),
  signOut: vi.fn(async () => ({})),
  toastError: vi.fn(),
  methods: [`email`] as string[],
}))

vi.mock(`sonner`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("sonner")>()),
  toast: { success: vi.fn(), error: mock.toastError },
}))
vi.mock(`@/lib/trpc-client`, () => ({ trpc: { users: { deleteAccount: { mutate: mock.remove } } } }))
vi.mock(`@/lib/auth/client`, () => ({ authClient: { signOut: mock.signOut }, invalidateSessionCache: vi.fn() }))
vi.mock(`@/lib/enet/sealed-files`, () => ({ signOutSealedFiles: vi.fn(async () => {}) }))
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => ({ data: { user: { email: `me@example.com` } } }) }))

const NOT_FRESH = Object.assign(new Error(fixture.copy.notFresh), { data: { code: `FORBIDDEN` } })
const paths: string[] = []

beforeEach(() => {
  paths.length = 0
  mock.remove.mockReset()
  mock.signOut.mockClear()
  mock.toastError.mockReset()
  mock.methods = [`email`]
  vi.stubGlobal(`location`, { ...window.location, href: `/t/x/settings` })
  vi.stubGlobal(
    `fetch`,
    vi.fn(async (url: string) => {
      paths.push(String(url).replace(`/api/auth`, ``))
      return Response.json(String(url).endsWith(`/step-up/methods`) ? { methods: mock.methods, email: `me@example.com` } : {})
    })
  )
})
afterEach(() => vi.unstubAllGlobals())

const typed = () => document.getElementById(`delete-account-confirm`) as HTMLInputElement | null
const confirmButton = () => screen.getByRole(`button`, { name: `Delete` }) as HTMLButtonElement
const askToDelete = () => {
  render(<DeleteAccountSection />)
  fireEvent.click(screen.getByRole(`button`, { name: `Delete account` }))
  fireEvent.change(typed()!, { target: { value: `me@example.com` } })
  fireEvent.click(confirmButton())
}
const gone = () => waitFor(() => expect(window.location.href).toBe(`/auth/login`))

describe(`deleting the account`, () => {
  it(`deletes at once when the server does not ask`, async () => {
    mock.remove.mockResolvedValue({ ok: true })
    askToDelete()
    await gone()
    expect(mock.remove).toHaveBeenCalledTimes(1)
    expect(paths).toEqual([])
  })

  it.each([
    [`email`, `/step-up/email/verify`],
    [`password`, `/step-up/password`],
  ])(`confirms it's you with the %s, then deletes by itself`, async (method, path) => {
    mock.methods = [method]
    mock.remove.mockRejectedValueOnce(NOT_FRESH).mockResolvedValueOnce({ ok: true })
    askToDelete()
    expect(await screen.findByText(fixture.copy.title)).toBeTruthy()
    expect(mock.signOut).not.toHaveBeenCalled()
    fireEvent.change(document.getElementById(`step-up-secret`)!, { target: { value: `123456` } })
    fireEvent.click(screen.getByRole(`button`, { name: fixture.copy.confirm }))
    await gone()
    expect(mock.remove).toHaveBeenCalledTimes(2)
    expect(paths).toContain(path)
    expect(mock.toastError).not.toHaveBeenCalled()
  })

  it(`Cancel in the sheet deletes nothing and leaves the dialog as typed`, async () => {
    mock.remove.mockRejectedValue(NOT_FRESH)
    askToDelete()
    const title = await screen.findByText(fixture.copy.title)
    fireEvent.click(Array.from(title.closest(`[role=dialog]`)!.querySelectorAll(`button`)).find((b) => b.textContent === `Cancel`)!)
    await waitFor(() => expect(screen.queryByText(fixture.copy.title)).toBeNull())
    expect(typed()!.value).toBe(`me@example.com`)
    await waitFor(() => expect(confirmButton().disabled).toBe(false))
    expect(mock.remove).toHaveBeenCalledTimes(1)
    expect(mock.signOut).not.toHaveBeenCalled()
    expect(mock.toastError).not.toHaveBeenCalled()
  })

  it.each([
    [`nothing to confirm with`, [] as string[], 1],
    [`asked again after the proof`, [`password`], 2],
  ])(`%s: says so and deletes nothing`, async (_name, methods, calls) => {
    mock.methods = methods
    mock.remove.mockRejectedValue(NOT_FRESH)
    askToDelete()
    if (methods.length > 0) {
      await screen.findByText(fixture.copy.title)
      fireEvent.change(document.getElementById(`step-up-secret`)!, { target: { value: `secret` } })
      fireEvent.click(screen.getByRole(`button`, { name: fixture.copy.confirm }))
    }
    await waitFor(() => expect(mock.toastError).toHaveBeenCalledTimes(1))
    expect(JSON.stringify(mock.toastError.mock.calls[0])).toContain(fixture.copy.notFresh)
    expect(mock.remove).toHaveBeenCalledTimes(calls)
    expect(mock.signOut).not.toHaveBeenCalled()
    await waitFor(() => expect(confirmButton().disabled).toBe(false))
  })

  it(`another refusal never opens the sheet`, async () => {
    mock.remove.mockRejectedValue(Object.assign(new Error(`You are the last admin.`), { data: { code: `FORBIDDEN` } }))
    askToDelete()
    await waitFor(() => expect(mock.toastError).toHaveBeenCalledTimes(1))
    expect(paths).toEqual([])
  })
})
