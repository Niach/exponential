import { useMemo, useState } from "react"
import { createFileRoute } from "@tanstack/react-router"
import { CORE_CATALOG_ID, BUILTIN_THEME_IDS, DEFAULT_THEME_ID } from "@exponential_app/eui"
import type { NestedNode } from "@exponential_app/eui"
import kitchenSink from "@exponential_app/eui/fixtures/kitchen-sink.json"
import kitchenSinkData from "@exponential_app/eui-react/fixtures/kitchen-sink.data.json"
import { ExponentialSurface, useSurface, type HostPlugin } from "@exponential_app/eui-react"
import { specimenSampleUrl } from "@exp/ui"
import { exponentialUiIcons } from "@/lib/exponential-ui-icons"
import { pageTitle } from "@/lib/page-title"
import { ExponentialUiSpecimen, isSpecimenId } from "@/components/exponential-ui-specimen"

// VAPP-87: the Exponential UI kitchen sink rendered by the React renderer
// inside the app (view `exponential-ui-kitchen-sink`, the web reference shot
// every painter is compared against). `?theme=` picks a built-in,
// `?mode=light|dark`, `?width=N` forces the surface width, `?rtl=1` flips
// it. `?specimen=<id>` paints ONE fixtures/specimens.json entry alone
// (VAPP-93: the ui.exponential.at per-component web shots). The host stub
// echoes every input edit back after 150 ms and logs actions to the console.
// Round 1: the sink renders against the renderer's shared data model
// (`kitchen-sink.data.json`: the template list, bound macros, form fields).
type SinkSearch = { specimen?: string; theme?: string; mode?: `light` | `dark`; width?: number; rtl?: boolean }

const flag = (v: unknown) => v === 1 || v === `1` || v === true || v === `true`

export const Route = createFileRoute(`/_authenticated/exponential-ui-kitchen-sink`)({
  head: () => ({ meta: [{ title: pageTitle(`Exponential UI kitchen sink`) }] }),
  ssr: false,
  validateSearch: (search: Record<string, unknown>): SinkSearch => {
    const width = Number(search.width)
    return {
      // The page checks the id (`isSpecimenId` reads specimens.json, which
      // stays out of the route tree, #EXP-2422).
      specimen: typeof search.specimen === `string` && search.specimen ? search.specimen : undefined,
      // The page checks the theme too (#EXP-2422: the genUI package entry
      // stays out of the route tree).
      theme: typeof search.theme === `string` && search.theme ? search.theme : undefined,
      mode: search.mode === `light` ? `light` : undefined,
      width: Number.isFinite(width) && width > 0 ? width : undefined,
      rtl: flag(search.rtl) || undefined,
    }
  },
  component: KitchenSinkPage,
})

function KitchenSinkPage() {
  const { specimen, theme: asked, mode, width, rtl } = Route.useSearch()
  const theme = asked && BUILTIN_THEME_IDS.includes(asked) ? asked : undefined
  if (specimen && isSpecimenId(specimen)) return <ExponentialUiSpecimen id={specimen} theme={theme} mode={mode} width={width} rtl={rtl} />
  return <KitchenSink theme={theme} mode={mode} width={width} rtl={rtl} />
}

function KitchenSink({ theme, mode, width, rtl }: Omit<SinkSearch, `specimen`>) {
  const data = useMemo(() => {
    const { $comment: _comment, ...rest } = kitchenSinkData as Record<string, unknown>
    return rest
  }, [])
  const surface = useSurface({ surfaceId: `kitchen-sink`, catalogId: CORE_CATALOG_ID, initial: kitchenSink as unknown as NestedNode, data })
  const [echo, setEcho] = useState(``)
  const host = useMemo<HostPlugin>(
    () => ({
      icons: exponentialUiIcons,
      // EXP-1654: an example src paints its committed sample picture.
      resolveUrl: specimenSampleUrl,
      onAction: (e) => {
        console.info(`[exponential-ui] action`, e.name, e.componentId, e.context, e.payload)
        return new Promise((r) => setTimeout(r, 150))
      },
      onInput: (e) =>
        new Promise<void>((resolve) =>
          setTimeout(() => {
            if (e.path) surface.setData(e.path, e.value)
            setEcho(String(e.value ?? ``))
            resolve()
          }, 150)
        ),
    }),
    [surface]
  )
  return (
    <div className="min-h-dvh w-full overflow-y-auto bg-background" data-testid="exponential-ui-kitchen-sink">
      <ExponentialSurface surface={surface} host={host} theme={theme ?? DEFAULT_THEME_ID} mode={mode ?? `dark`} direction={rtl ? `rtl` : `ltr`} width={width} />
      <p className="px-4 py-2 font-mono text-xs text-muted-foreground" data-testid="host-echo">
        host: {echo}
      </p>
    </div>
  )
}
