// @vitest-environment jsdom
import { render } from "@testing-library/react"
import { beforeEach, expect, it, vi } from "vitest"

// #EXP-2969: files of encrypted chats follow the server's word on the sign-in.

const mocks = vi.hoisted(() => ({ session: {} as Record<string, unknown>, start: vi.fn(() => false), over: vi.fn(), close: vi.fn(async () => {}) }))
vi.mock(`@/lib/auth/client`, () => ({ authClient: { useSession: () => mocks.session }, lastKnownSession: () => null, startOverAs: mocks.over }))
vi.mock(`@/lib/enet/sealed-files`, () => ({ startSealedFiles: mocks.start, closeSealedFiles: mocks.close }))

const { SessionProvider } = await import(`./use-session`)
const signedIn = (session: string) => ({ data: { user: { id: `u1` }, session: { id: session } }, isPending: false, error: null })
const ended = { data: null, isPending: false, error: null }

beforeEach(() => vi.clearAllMocks())

it(`closes them when the sign-in ends and opens them with the next one, on the same page`, () => {
  mocks.session = signedIn(`s1`)
  const { rerender } = render(<SessionProvider>x</SessionProvider>)
  const show = (session: Record<string, unknown>) => {
    mocks.session = session
    rerender(<SessionProvider>x</SessionProvider>)
  }
  expect(mocks.start).toHaveBeenCalledTimes(1)
  show(ended)
  expect(mocks.close).toHaveBeenCalledTimes(1)
  show(signedIn(`s2`))
  expect(mocks.start).toHaveBeenCalledTimes(2)
  // Signed out and in again before this page asked: another session.
  show(signedIn(`s3`))
  expect(mocks.start).toHaveBeenCalledTimes(3)
  expect(mocks.close).toHaveBeenCalledTimes(1)
  expect(mocks.over).not.toHaveBeenCalled()
})

it(`somebody else's sign-in starts the page over, once`, () => {
  mocks.session = signedIn(`s1`)
  const { rerender } = render(<SessionProvider>x</SessionProvider>)
  mocks.start.mockReturnValueOnce(true)
  mocks.session = signedIn(`s2`)
  rerender(<SessionProvider>x</SessionProvider>)
  rerender(<SessionProvider>x</SessionProvider>)
  expect(mocks.over).toHaveBeenCalledTimes(1)
  expect(mocks.over).toHaveBeenCalledWith(mocks.session.data)
})

it(`no answer yet, or a server that cannot be reached, ends nothing`, () => {
  mocks.session = { data: null, isPending: true, error: null }
  const { rerender } = render(<SessionProvider>x</SessionProvider>)
  mocks.session = { data: null, isPending: false, error: new Error(`offline`) }
  rerender(<SessionProvider>x</SessionProvider>)
  expect(mocks.close).not.toHaveBeenCalled()
  expect(mocks.start).not.toHaveBeenCalled()
})
