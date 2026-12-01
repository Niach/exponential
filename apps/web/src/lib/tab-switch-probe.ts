// #EXP-2241: the tab-switch timing probe. OFF unless the browser's
// localStorage holds `exp.probe.tabSwitch` = `1` (one read at boot, nothing
// else runs). On, every navigation records how long it took from its start
// (`onBeforeNavigate`: the press) to the router resolving the new page
// (`gateMs`: the layout gates and the route chunk) and to the first frame
// whose page shows content: text in `<main>` and no placeholder
// (`contentMs`). The samples sit on `window.__expTabSwitches` (a script or
// the console reads them); no UI.

export const TAB_SWITCH_PROBE_KEY = `exp.probe.tabSwitch`

/** How long a switch may stay without content before the sample gives up. */
const GIVE_UP_MS = 30_000

export interface TabSwitchSample {
  from: string
  to: string
  /** Switch start → the router resolved the new location. */
  gateMs: number
  /** Switch start → first frame with content (null = gave up or left). */
  contentMs: number | null
  /** Frames a placeholder was on screen before the content. */
  placeholderMs: number
}

interface ProbeRouter {
  subscribe: (
    event: `onBeforeNavigate` | `onResolved`,
    listener: (event: { fromLocation?: { pathname: string }; toLocation: { pathname: string }; pathChanged: boolean }) => void
  ) => () => void
}

/** The page shows content: text in `<main>`, no placeholder in it. */
export function pageHasContent(main: Pick<Element, `querySelector`> & { innerText?: string } | null): boolean {
  if (!main) return false
  if (main.querySelector(`[aria-busy="true"]`)) return false
  return (main.innerText ?? ``).trim().length > 0
}

export function probeEnabled(): boolean {
  try {
    return typeof window !== `undefined` && window.localStorage.getItem(TAB_SWITCH_PROBE_KEY) === `1`
  } catch {
    return false
  }
}

export function installTabSwitchProbe(router: ProbeRouter): void {
  if (!probeEnabled()) return
  const samples: TabSwitchSample[] = []
  ;(window as unknown as { __expTabSwitches: TabSwitchSample[] }).__expTabSwitches = samples
  let run = 0
  let startedAt = 0
  router.subscribe(`onBeforeNavigate`, (event) => {
    if (!event.pathChanged) return
    run += 1
    startedAt = performance.now()
  })
  router.subscribe(`onResolved`, (event) => {
    if (!event.pathChanged || startedAt === 0) return
    const mine = run
    const t0 = startedAt
    const sample: TabSwitchSample = {
      from: event.fromLocation?.pathname ?? ``,
      to: event.toLocation.pathname,
      gateMs: Math.round(performance.now() - t0),
      contentMs: null,
      placeholderMs: 0,
    }
    samples.push(sample)
    let placeholderSince: number | null = null
    const frame = () => {
      if (mine !== run) return
      const now = performance.now()
      const main = document.querySelector(`main`)
      if (pageHasContent(main)) {
        if (placeholderSince !== null) sample.placeholderMs = Math.round(now - placeholderSince)
        sample.contentMs = Math.round(now - t0)
        return
      }
      if (placeholderSince === null && main?.querySelector(`[aria-busy="true"]`)) placeholderSince = now
      if (now - t0 < GIVE_UP_MS) requestAnimationFrame(frame)
    }
    requestAnimationFrame(frame)
  })
}
