import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/step-up.json"
import { CHANGE_ENDS, ChangeEmailDialog } from "@/components/account/change-email-dialog"

// fixtures/step-up.json on the web's email change: a sign-in older than a day
// confirms it in place, and the typed address goes out by itself afterwards.

const mock = vi.hoisted(() => ({ request: vi.fn(), change: vi.fn(), methods: [`email`] as string[] }))

vi.mock(`@/lib/auth/client`, () => ({
  authClient: { emailOtp: { requestEmailChange: mock.request, changeEmail: mock.change } },
  invalidateSessionCache: vi.fn(),
}))
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => ({ refetch: vi.fn() }) }))

const NOT_FRESH = { data: null, error: { code: `SESSION_NOT_FRESH`, message: `x` } }

beforeEach(() => {
  mock.request.mockReset()
  mock.methods = [`email`]
  vi.stubGlobal(
    `fetch`,
    vi.fn(async (url: string) =>
      Response.json(String(url).endsWith(`/step-up/methods`) ? { methods: mock.methods, email: `old@example.com` } : {})
    )
  )
})

const askForCode = () => {
  render(<ChangeEmailDialog open currentEmail="old@example.com" onOpenChange={vi.fn()} onChanged={vi.fn()} />)
  fireEvent.change(screen.getByLabelText(`New email`), { target: { value: `new@example.com` } })
  fireEvent.click(screen.getByRole(`button`, { name: `Send code` }))
}

describe(`changing the email on an older sign-in`, () => {
  it(`confirms it's you, then sends the code to the typed address`, async () => {
    mock.request.mockResolvedValueOnce(NOT_FRESH).mockResolvedValueOnce({ data: {}, error: null })
    askForCode()
    expect(await screen.findByText(fixture.copy.title)).toBeTruthy()
    expect(screen.getByText(`Enter the code we sent to old@example.com.`)).toBeTruthy()
    fireEvent.change(document.getElementById(`step-up-secret`)!, { target: { value: `123456` } })
    fireEvent.click(screen.getByRole(`button`, { name: fixture.copy.confirm }))
    await waitFor(() => expect(mock.request).toHaveBeenCalledTimes(2))
    expect(mock.request.mock.calls[1]![0]).toEqual({ newEmail: `new@example.com` })
    expect(await screen.findByText(/code we sent to new@example.com/)).toBeTruthy()
    expect(screen.getByText(CHANGE_ENDS)).toBeTruthy()
  })

  it(`too many password tries read the server's message`, async () => {
    const message = `Too many attempts. Try again in 12 minutes.`
    mock.methods = [`password`]
    mock.request.mockResolvedValue(NOT_FRESH)
    askForCode()
    await screen.findByText(fixture.copy.title)
    vi.mocked(fetch).mockResolvedValueOnce(Response.json({ code: `TOO_MANY_TRIES`, message }, { status: 429 }))
    fireEvent.change(document.getElementById(`step-up-secret`)!, { target: { value: `wrong` } })
    fireEvent.click(screen.getByRole(`button`, { name: fixture.copy.confirm }))
    expect(await screen.findByText(message)).toBeTruthy()
  })

  it(`with nothing to confirm with, says so under the address`, async () => {
    mock.methods = []
    mock.request.mockResolvedValue(NOT_FRESH)
    askForCode()
    expect(await screen.findByText(fixture.copy.notFresh)).toBeTruthy()
    expect((screen.getByLabelText(`New email`) as HTMLInputElement).value).toBe(`new@example.com`)
  })
})
