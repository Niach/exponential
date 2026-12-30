import { render, screen } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import { DesignSystemRoutePage } from "@/components/design-systems/design-system-page"
import { Route as OldList } from "../settings_.design-systems/index"
import { Route as OldPage } from "../settings_.design-systems/$designSystemId"

// #EXP-3001: design systems are pages of their own; the old settings links
// open them, never the dialog.

const h = vi.hoisted(() => ({ system: null as Record<string, unknown> | null, isReady: true, phone: false }))
vi.mock(`@/hooks/use-team-data`, () => ({ useTeamBySlug: () => ({ id: `t1`, slug: `acme` }) }))
vi.mock(`@/hooks/use-design-systems`, () => ({
  useDesignSystem: () => ({ system: h.system, isReady: h.isReady }),
  useDesignSystems: () => ({ rows: [], isReady: true }),
  useDesignSystemDocument: () => ({ document: null, loading: false, failed: false }),
  useTeamDefaultDesignSystem: () => null,
}))
vi.mock(`@tanstack/react-router`, async (original) => ({
  ...(await original<typeof import("@tanstack/react-router")>()),
  useNavigate: () => () => {},
  useRouter: () => ({ history: { canGoBack: () => false, back: () => {} } }),
}))
vi.mock(`@exp/ui`, async (original) => ({ ...(await original<typeof import("@exp/ui")>()), useIsMobile: () => h.phone }))

const redirectOf = (route: { options: unknown }, params: Record<string, string>) => {
  try {
    ;(route.options as { beforeLoad: (input: unknown) => void }).beforeLoad({ params })
  } catch (thrown) {
    return (thrown as { options: unknown }).options
  }
}
const system = (teamId: string) => ({ id: `y-1`, teamId, name: `Invoice`, description: ``, draft: null, revision: 1, publishedVersion: 0 })
const show = () => render(<DesignSystemRoutePage teamSlug="acme" designSystemId="y-1" />)

describe(`design system pages (#EXP-3001)`, () => {
  beforeEach(() => {
    h.system = null
    h.isReady = true
    h.phone = false
  })

  it(`the old settings links open the new pages`, () => {
    expect(redirectOf(OldList, { teamSlug: `acme` })).toMatchObject({ to: `/t/$teamSlug/design-systems`, params: { teamSlug: `acme` }, replace: true })
    expect(redirectOf(OldPage, { teamSlug: `acme`, designSystemId: `y-1` })).toMatchObject({
      to: `/t/$teamSlug/design-systems/$designSystemId`,
      params: { teamSlug: `acme`, designSystemId: `y-1` },
      replace: true,
    })
  })

  it.each([false, true])(`shows the system by name with its actions (phone: %s)`, (phone) => {
    h.phone = phone
    h.system = system(`t1`)
    show()
    expect(screen.getByText(`Invoice`)).toBeTruthy()
    expect(screen.getByTestId(`design-system-edit`)).toBeTruthy()
    expect(screen.getByTestId(`design-system-menu`)).toBeTruthy()
  })

  it(`says not found for a deleted system and one of another team, not while it syncs`, () => {
    show().unmount()
    h.system = system(`t2`)
    const other = show()
    expect(screen.getByText(`Design system not found`)).toBeTruthy()
    other.unmount()
    h.system = null
    h.isReady = false
    show()
    expect(screen.queryByText(`Design system not found`)).toBeNull()
  })
})
