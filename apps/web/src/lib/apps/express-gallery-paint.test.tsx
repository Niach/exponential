// #VAPP-328: the CHEAP browser check of every signed `samples/apps/v7`
// envelope, in the gate. The flag day's dry run and acceptance passed while
// CRM and Leave planner showed "This app needs an update" in the browser.
// Here each envelope goes through what the web run view does: `expressApp`
// (hostView) → `createAppHost` (the renderer's package check) → for every
// screen `applyTemplate` with its params → `HostSurface` painted (the real
// React renderer, jsdom) with no console error and something on it → each
// action's form opened once by its button (express-walk.ts), never
// submitted. The full walk (a real browser, a real server, both form
// factors) is `scripts/express-browser-check.ts`.
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest"
import { readdirSync, readFileSync } from "node:fs"
import { resolve } from "node:path"
import { act, cleanup, fireEvent, render, screen as dom, waitFor } from "@testing-library/react"

vi.mock(`@/lib/collections`, () => {
  const collection = () => ({
    get toArray() {
      return []
    },
    get: () => undefined,
    subscribeChanges: () => ({ unsubscribe: () => {} }),
    preload: () => Promise.resolve(),
    utils: { awaitTxId: () => Promise.resolve() },
  })
  const names = [`deviceCollection`, `issueCollection`, `boardCollection`, `teamCollection`, `appCollection`, `appRecordCollection`, `userCollection`, `teamMemberCollection`, `sessionCollection`, `commentCollection`, `attachmentCollection`, `issueEventCollection`, `sessionIssueCollection`]
  return Object.fromEntries(names.map((n) => [n, collection()]))
})
vi.mock(`@/lib/trpc-client`, () => ({ trpc: { apps: { upstreamRead: { query: async () => ({ ok: true, value: null }) } } } }))

import { resolveScreen, screenData } from "@exponential_app/eui"
import { HostSurface } from "@exponential_app/eui-react"
import { appReactExtension } from "@exp/ui"
import { createAppHost, createConsentGate } from "@/lib/exponential-ui-host"
import { exponentialUiIcons } from "@/lib/exponential-ui-icons"
import { APP_PACKAGE_MAX_BYTES } from "@exp/domain-contract/apps"
import { expressApp } from "@exp/eengine/express-run"
import { actionReaches, walkScreens } from "./express-walk"

const V7 = resolve(__dirname, `../../../../../samples/apps/v7`)
const APP = `0b5c9a52-6f43-4c1e-9a8e-2f7c2d1e3a40`
const TEAM = `7d0f4c1e-2b3a-4c5d-8e9f-0a1b2c3d4e5f`
const ME = `user-check`

/** Envelopes the web cannot paint yet, each with the issue that fixes it.
 *  This test FAILS once one paints: then drop it from here. */
const KNOWN_BROKEN: Record<string, string> = {}

const samples = readdirSync(V7, { withFileTypes: true })
  .filter((d) => d.isDirectory())
  .map((d) => d.name)
  .sort()

/** Paint every screen of one envelope and open each action's form; the first problem, or null. */
async function paintAll(id: string): Promise<string | null> {
  return paintEnvelope(JSON.parse(readFileSync(resolve(V7, id, `package.json`), `utf8`)))
}

async function paintEnvelope(envelope: Record<string, unknown>): Promise<string | null> {
  const app = expressApp(envelope)
  if (!app) return `hostView refuses the envelope`
  let host
  try {
    host = createAppHost({ consent: createConsentGate(), navigate: () => {}, packages: [app.view as never], appId: APP, teamId: TEAM, me: ME, express: app })
  } catch (error) {
    return error instanceof Error ? error.message : String(error)
  }
  try {
    const reaches = actionReaches(app.view)
    for (const s of walkScreens(app.view)) {
      const resolved = resolveScreen(app.view, s.screen, s.params)
      const surfaceId = host.freshSurfaceId(`check`)
      act(() => host.applyTemplate({ surfaceId, templateId: s.template, packageId: app.id, ...(resolved ? { data: screenData(resolved) } : {}) }))
      if (!host.surface(surfaceId)) return `screen ${s.template} made no surface: ${host.issues.map((i) => i.message).join(`; `)}`
      const { container, unmount } = render(<HostSurface host={host} surfaceId={surfaceId} plugin={{ icons: exponentialUiIcons }} extensions={[appReactExtension]} theme="default" mode="dark" />)
      if (!(container.textContent ?? ``).trim()) return `screen ${s.template} painted nothing`
      for (const r of reaches) {
        if (r.template !== s.template || r.kind !== `overlay`) continue
        const opener = dom.queryAllByText(r.opener.label, { exact: true })[0]
        if (!opener) return `screen ${s.template}: no "${r.opener.label}" to open ${r.action}'s form`
        fireEvent.click(opener.closest(`button,[role=button],a`) ?? opener)
        const dialog = await waitFor(() => dom.getByRole(`dialog`), { timeout: 2_000 }).catch(() => null)
        if (!dialog) return `screen ${s.template}: "${r.opener.label}" opened no dialog for ${r.action}`
        if (!(dialog.textContent ?? ``).trim()) return `screen ${s.template}: ${r.action}'s dialog is empty`
        fireEvent.keyDown(dialog, { key: `Escape` })
      }
      unmount()
      cleanup()
    }
    return null
  } finally {
    host.close()
  }
}

describe(`every samples/apps/v7 envelope paints on the web (#VAPP-328)`, () => {
  let errors: string[] = []
  beforeEach(() => {
    errors = []
    // jsdom has none; a Switch (rechnungen's) measures itself with one, as every browser has.
    vi.stubGlobal(
      `ResizeObserver`,
      class {
        observe() {}
        unobserve() {}
        disconnect() {}
      }
    )
    vi.spyOn(console, `error`).mockImplementation((...args: unknown[]) => void errors.push(args.map(String).join(` `)))
  })
  afterEach(() => {
    vi.restoreAllMocks()
    cleanup()
  })

  // #VAPP-328: the package cap is a write rule; an envelope the flag-day
  // migration grew past it (prod `arbeitsstunden`, 134,539 B) is published
  // whole and must paint like any other.
  test(`an over-cap envelope paints (the cap is no load rule)`, async () => {
    const envelope = JSON.parse(readFileSync(resolve(V7, `time-tracker`, `package.json`), `utf8`))
    const { hash: _hash, signature: _signature, ...unsigned } = envelope
    const body = unsigned.body as { templates: Record<string, unknown> }
    const big = { ...unsigned, body: { ...body, templates: { ...body.templates, pad: { components: [{ id: `root`, component: `Text`, text: `x`.repeat(APP_PACKAGE_MAX_BYTES) }] } } } }
    expect(new TextEncoder().encode(JSON.stringify(big)).byteLength).toBeGreaterThan(APP_PACKAGE_MAX_BYTES)
    expect((await paintEnvelope(big)) ?? (errors.length ? `console.error: ${errors[0]!.slice(0, 400)}` : null)).toBeNull()
  })

  for (const id of samples) {
    test(id, async () => {
      const problem = (await paintAll(id)) ?? (errors.length ? `console.error: ${errors[0]!.slice(0, 400)}` : null)
      if (KNOWN_BROKEN[id]) {
        // Still broken for the known reason; once this fails, the fix landed: drop the entry.
        expect(problem ?? `paints now: drop ${id} from KNOWN_BROKEN`).toContain(KNOWN_BROKEN[id])
      } else expect(problem).toBeNull()
    })
  }
})
