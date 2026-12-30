import { useMemo } from "react"
import { CORE_CATALOG_ID, DEFAULT_THEME_ID } from "@exponential_app/eui"
import type { NestedNode } from "@exponential_app/eui"
import specimens from "@exponential_app/eui/fixtures/specimens.json"
import { ExponentialSurface, useSurface, type HostPlugin } from "@exponential_app/eui-react"
import { specimenSampleUrl, useColorMode } from "@exp/ui"
import { exponentialUiIcons } from "@/lib/exponential-ui-icons"

// VAPP-93: one specimens.json entry painted alone on the page ground (the
// ui.exponential.at web shot of that component, view id = specimen id).
type Specimen = { id: string; component: string | null; title: string; node: NestedNode; states?: Record<string, string[]> }

const SPECIMENS = (specimens as unknown as { specimens: Specimen[] }).specimens

export const SPECIMEN_IDS: readonly string[] = SPECIMENS.map((s) => s.id)

export function isSpecimenId(v: unknown): v is string {
  return typeof v === `string` && SPECIMEN_IDS.includes(v)
}

type Props = { id: string; theme?: string; mode?: `light` | `dark`; width?: number; rtl?: boolean }

export function ExponentialUiSpecimen(props: Props) {
  // Keyed so switching ids builds a fresh surface.
  return <SpecimenSurface key={props.id} {...props} />
}

function SpecimenSurface({ id, theme, mode, width, rtl }: Props) {
  const specimen = SPECIMENS.find((s) => s.id === id)!
  const appMode = useColorMode()
  const surface = useSurface({ surfaceId: id, catalogId: CORE_CATALOG_ID, initial: specimen.node })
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
            resolve()
          }, 150)
        ),
    }),
    [surface]
  )
  return (
    <div className="min-h-dvh w-full overflow-y-auto bg-background">
      <div data-testid="exponential-ui-specimen" data-specimen={id}>
        {/* #EXP-1781: the specimen's state rows paint their forced states. */}
        <ExponentialSurface surface={surface} host={host} theme={theme ?? DEFAULT_THEME_ID} mode={mode ?? appMode} direction={rtl ? `rtl` : `ltr`} width={width} forcedStates={specimen.states} />
      </div>
    </div>
  )
}
