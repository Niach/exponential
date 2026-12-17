// A sign-out the server did not confirm changes nothing here.
import { beforeEach, describe, expect, it, vi } from "vitest"

const m = vi.hoisted(() => ({
  signOut: vi.fn(),
  navigate: vi.fn(),
  toastError: vi.fn(),
  wiped: vi.fn(),
  getSession: vi.fn(),
  steer: vi.fn(),
  install: vi.fn(),
}))
vi.mock(`@tanstack/react-router`, () => ({ useNavigate: () => m.navigate }))
vi.mock(`@exp/ui`, () => ({ blockingLabel: (x: string) => x, whileBlocking: (_: string, work: () => Promise<unknown>) => work(), toast: { error: m.toastError } }))
vi.mock(`@/lib/auth/client`, () => ({ authClient: { signOut: m.signOut, getSession: m.getSession }, invalidateSessionCache: () => m.wiped(`session`) }))
vi.mock(`@/lib/cached-query`, () => ({ clearCachedQueries: () => m.wiped(`queries`) }))
vi.mock(`@/lib/collections`, () => ({ dropSyncedCollections: async () => m.wiped(`collections`) }))
vi.mock(`@/lib/shared-live-query`, () => ({ dropSharedLiveQueries: async () => m.wiped(`live`) }))
vi.mock(`@/lib/steer-session-store`, () => ({ disposeAllSteerSessions: m.steer }))
vi.mock(`@/lib/enet/use-web-install`, () => ({ signOutWebInstall: async () => m.install() }))
vi.mock(`@/lib/share/pending-share`, () => ({ clearPendingShare: async () => m.wiped(`share`) }))
vi.mock(`@/lib/chat-store/client`, () => ({ signOutChatStore: async () => m.wiped(`chats`) }))
vi.mock(`@/lib/sync-store/account`, () => ({ signOutSyncStore: async () => m.wiped(`store`), syncStorePlanned: () => false }))
vi.mock(`@/lib/team-route-gate`, () => ({ forgetGateMemory: () => m.wiped(`gate`) }))

const { useSignOut, SIGN_OUT_FAILED } = await import(`./use-sign-out`)

beforeEach(() => {
  for (const fn of Object.values(m)) fn.mockReset()
  m.getSession.mockResolvedValue({ data: { session: {} }, error: null })
})

describe(`signing out`, () => {
  it.each([
    [`the server says no`, () => m.signOut.mockResolvedValue({ data: null, error: { status: 503 } })],
    [`the request fails`, () => m.signOut.mockRejectedValue(new TypeError(`fetch failed`))],
  ])(`%s: a toast, the person stays signed in, nothing is wiped`, async (_, answer) => {
    answer()
    await useSignOut()()
    expect(m.toastError).toHaveBeenCalledWith(SIGN_OUT_FAILED, expect.objectContaining({ action: expect.objectContaining({ label: `Retry` }) }))
    expect(m.wiped).not.toHaveBeenCalled()
    expect(m.navigate).not.toHaveBeenCalled()
  })

  it(`the server can't answer before: nothing at all is stopped`, async () => {
    m.getSession.mockResolvedValue({ data: null, error: { status: 503 } })
    await useSignOut()()
    expect(m.toastError).toHaveBeenCalledWith(SIGN_OUT_FAILED, expect.anything())
    expect([m.signOut, m.steer, m.install, m.wiped, m.navigate].filter((fn) => fn.mock.calls.length > 0)).toEqual([])
  })

  it(`confirmed: everything goes and the login page opens`, async () => {
    m.signOut.mockResolvedValue({ data: { success: true }, error: null })
    await useSignOut()()
    expect(m.toastError).not.toHaveBeenCalled()
    expect(m.wiped.mock.calls.map(([what]) => what)).toEqual(expect.arrayContaining([`share`, `chats`, `session`, `store`, `collections`]))
    expect(m.navigate).toHaveBeenCalledWith(expect.objectContaining({ to: `/auth/login` }))
  })
})
