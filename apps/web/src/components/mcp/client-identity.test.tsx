import { render, screen } from "@testing-library/react"
import { describe, expect, it } from "vitest"
import { ClientIdentity } from "@/components/mcp/client-identity"

describe(`who asks on the consent page`, () => {
  it(`shows the proven address, else that there is none, and where the answer goes`, () => {
    const { rerender } = render(<ClientIdentity client={{ name: `Claude`, host: `claude.ai`, answersTo: `claude.ai` }} />)
    expect(screen.getByTestId(`consent-client`).textContent).toBe(`ClaudeSends you back to claude.aiclaude.ai`)
    rerender(<ClientIdentity client={{ name: `Claude (claude.ai)`, host: null, answersTo: `other.example` }} />)
    expect(screen.getByTestId(`consent-client`).textContent).toBe(`Claude (claude.ai)Sends you back to other.exampleNot verified`)
  })
})
