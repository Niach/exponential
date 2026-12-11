// Round 4 `closeOnSubmit` (round4-contract.json) on Solid, like React's
// round4.test.tsx: a valid Form submit closes the nearest dismissible
// Dialog or Drawer; #VAPP-330: a submit that calls a host function closes
// only once the host's FunctionOutcome came back without failing, so a
// rollback keeps the overlay open with the typed input.

import { afterEach, describe, expect, it } from "vitest"
import { cleanup, fireEvent, render } from "@solidjs/testing-library"
import type { NestedNode } from "@exponential_app/eui"
import fixture from "@exponential_app/eui/fixtures/round4-contract.json"
import { createSurface, type SurfaceState } from "./create-surface"
import type { SurfaceActionEvent } from "./host"
import { ExponentialSurface } from "./surface"

afterEach(() => cleanup())

const settle = (ms = 20) => new Promise((resolve) => setTimeout(resolve, ms))

describe(`round4-contract.json closeOnSubmit`, () => {
  for (const [i, c] of fixture.closeOnSubmit.entries()) {
    it(c.name, async () => {
      const outcome = (c as { outcome?: unknown }).outcome
      let state!: SurfaceState
      const actions: SurfaceActionEvent[] = []
      const calls: string[] = []
      const onFunctionCall = outcome ? (call: { name: string }) => (calls.push(call.name), new Promise((r) => setTimeout(() => r(outcome), 0))) : undefined
      render(() => {
        state = createSurface({ surfaceId: `cs${i}`, data: structuredClone(c.data), initial: c.input as unknown as NestedNode })
        return <ExponentialSurface surface={state} theme="neutral" id={`cs${i}`} host={{ onAction: (e: SurfaceActionEvent) => void actions.push(e), onFunctionCall }} />
      })
      await settle()
      const form = () => document.querySelector(`[data-xui-id="${c.form}"]`)
      const find = () => document.querySelector<HTMLElement>(`[data-xui-id="${c.form}_go"] button, button[data-xui-id="${c.form}_go"]`) ?? document.querySelector<HTMLElement>(`[data-xui-id="${c.form}_go"]`)
      // A Popover open at mount inside a Dialog loses to the Dialog's focus:
      // open it again, as a person would.
      if (!find()) for (const t of document.querySelectorAll<HTMLElement>(`[data-xui-id$="_trigger"] button, button[data-xui-id$="_trigger"]`)) fireEvent.click(t)
      await settle()
      expect(find(), c.name).not.toBeNull()
      fireEvent.click(find()!)
      if (outcome) {
        expect(calls.length, `${c.name}: the call`).toBe(1)
        expect(form(), `${c.name}: open while the call runs`).not.toBeNull()
      }
      await settle()
      expect(actions.map((a) => a.name)).toEqual(c.actions)
      expect(Boolean(form()), `${c.name}: open`).toBe(!c.expected.overlay)
      for (const [k, v] of Object.entries(c.expected.data)) expect((state.data as Record<string, unknown>)[k], `${c.name}: /${k}`).toEqual(v)
      if (!c.expected.overlay && form()) expect(document.querySelector<HTMLInputElement>(`[data-xui-id="${c.form}_title"] input, input[data-xui-id="${c.form}_title"]`)?.value).toBe(c.expected.data.draft)
    })
  }
})
