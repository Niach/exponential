import { cleanup, render, screen, waitFor } from "@testing-library/react"
import { afterEach, describe, expect, it, vi } from "vitest"

const h = vi.hoisted(() => ({ query: vi.fn() }))
vi.mock(`@/lib/trpc-client`, () => ({ trpc: { issues: { resolveLink: { query: h.query } } } }))
vi.mock(`@tanstack/react-router`, () => ({
  Navigate: ({ params, search }: { params: Record<string, string>; search: object }) => (
    <div data-testid="to">{JSON.stringify({ ...params, search })}</div>
  ),
}))

import { MovedIssueRedirect } from "./moved-issue-redirect"

const view = () =>
  render(
    <MovedIssueRedirect
      teamSlug="acme"
      boardSlug="app"
      identifier="APP-9"
      search={{ comment: `c1` }}
      fallback={<p>not found</p>}
    />
  )

afterEach(cleanup)

describe(`MovedIssueRedirect`, () => {
  it(`opens the issue where it is now, keeping the search`, async () => {
    h.query.mockResolvedValue({ issueId: `i1`, identifier: `OPS-3`, teamSlug: `ops`, boardSlug: `desk` })
    view()
    expect(JSON.parse((await screen.findByTestId(`to`)).textContent!)).toEqual({
      teamSlug: `ops`,
      boardSlug: `desk`,
      issueIdentifier: `OPS-3`,
      search: { comment: `c1` },
    })
    expect(h.query).toHaveBeenCalledWith({ teamSlug: `acme`, identifier: `APP-9` })
  })

  it.each([
    [`nothing visible`, async () => null],
    [`this very page`, async () => ({ issueId: `i1`, identifier: `APP-9`, teamSlug: `acme`, boardSlug: `app` })],
    [`a failed request`, async () => Promise.reject(new Error(`offline`))],
  ])(`%s shows not found`, async (_, answer) => {
    h.query.mockImplementation(answer)
    view()
    await waitFor(() => expect(screen.getByText(`not found`)).toBeTruthy())
    expect(screen.queryByTestId(`to`)).toBeNull()
  })
})
