import { describe, expect, it, vi } from "vitest"
import { fireEvent, render, screen } from "@testing-library/react"

const signOut = vi.fn()
vi.mock(`@/hooks/use-sign-out`, () => ({ useSignOut: () => signOut }))
vi.mock(`@/hooks/use-session`, () => ({
  useSession: () => ({ data: { user: { email: `who@example.com` } } }),
}))
vi.mock(`@tanstack/react-router`, () => ({ useNavigate: () => vi.fn() }))

import { OnboardingWizard } from "./wizard"

// A team-less user has no sidebar and so no user menu: the wizard itself
// must carry the sign-out escape (the phones' persistent one), on every step.
describe(`OnboardingWizard sign-out escape`, () => {
  it(`names the signed-in account and signs out from the welcome`, () => {
    render(<OnboardingWizard entry="first" />)
    expect(screen.getByText(`Welcome to Exponential`)).toBeTruthy()
    expect(screen.getByTestId(`onboarding-signed-in-as`).textContent).toBe(
      `Signed in as who@example.com`
    )
    fireEvent.click(screen.getByRole(`button`, { name: /Sign out/ }))
    expect(signOut).toHaveBeenCalledTimes(1)
  })

  it(`keeps the escape on the join step`, () => {
    render(<OnboardingWizard entry="first" />)
    fireEvent.click(screen.getByRole(`button`, { name: /Join a team/ }))
    expect(screen.getByText(`Join a team`, { selector: `h2` })).toBeTruthy()
    expect(screen.getByRole(`button`, { name: /Sign out/ })).toBeTruthy()
  })
})

// #EXP-2277 (team-setup.json): the first run's team step goes Back to the
// welcome; a New team starts at the team step with a Close and no Back.
describe(`OnboardingWizard team setup frame`, () => {
  it(`goes from the welcome to the team step and back`, () => {
    render(<OnboardingWizard entry="first" />)
    fireEvent.click(screen.getByRole(`button`, { name: /Create a team/ }))
    expect(screen.getByText(`Create a team`, { selector: `h2` })).toBeTruthy()
    expect(screen.getByTestId(`team-setup-stepper`)).toBeTruthy()
    expect(screen.queryByTestId(`team-setup-close`)).toBeNull()
    fireEvent.click(screen.getByTestId(`team-setup-back`))
    expect(screen.getByText(`Welcome to Exponential`)).toBeTruthy()
  })

  it(`opens a New team on the team step with a Close`, () => {
    const onClose = vi.fn()
    render(<OnboardingWizard entry="newTeam" onClose={onClose} />)
    expect(screen.getByText(`New team`, { selector: `h2` })).toBeTruthy()
    expect(screen.queryByTestId(`team-setup-back`)).toBeNull()
    expect(screen.getByTestId(`team-setup-slug`).textContent).toMatch(/\/t\/team$/)
    fireEvent.change(screen.getByTestId(`team-setup-name`), { target: { value: `Acme Robotics` } })
    expect(screen.getByTestId(`team-setup-slug`).textContent).toMatch(/\/t\/acme-robotics$/)
    fireEvent.click(screen.getByTestId(`team-setup-close`))
    expect(onClose).toHaveBeenCalledTimes(1)
  })
})
