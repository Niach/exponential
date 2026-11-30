// VAPP-91: the Exponential APP extension (exponential-ui/extension.json) as a
// React extension: the app's own components paint its natives inside an
// Exponential UI surface, registered through the SDK's public API like any
// third party's. #FEED-325: every other component of the extension is a MACRO
// over the core (the core paints it ×4); only LiveDot and IconDisc stay
// natives, painted here and by the iOS, Android and desktop hosts alike
// (extension.json `painted`, drift-gated).

import { defineExtension, type ExtensionDef } from "@exponential_app/eui"
import { defineReactExtension, type ExtensionComponentProps } from "@exponential_app/eui-react"
import type { IconConcept, IconName } from "@exp/icons"
import { SEMANTIC_ICONS } from "@exp/icons"
import extensionJson from "../exponential-ui/extension.json"
import devicesPackageJson from "../exponential-ui/templates/devices.json"
import { ICON_COMPONENTS } from "./icons.generated"
import { LIVE_DOT_TONE, LiveDot, type LiveDotTone } from "./live-dot"

/** The app extension catalog, validated. */
export const appExtensionCatalog: ExtensionDef = defineExtension(extensionJson as unknown as ExtensionDef)

/** The declarative packages the app ships (VAPP-83's Devices template). */
export const devicesPackage = devicesPackageJson

const iconOf = (name: unknown): IconName | undefined => {
  if (typeof name !== `string`) return undefined
  const concept = SEMANTIC_ICONS[name as IconConcept] as IconName | undefined
  const resolved = (concept ?? name) as IconName
  return resolved in ICON_COMPONENTS ? resolved : undefined
}

function LiveDotPainter({ props, rootProps }: ExtensionComponentProps) {
  const tone = (typeof props.tone === `string` && props.tone in LIVE_DOT_TONE ? props.tone : `muted`) as LiveDotTone
  return (
    <span {...rootProps} style={{ alignItems: `center`, justifyContent: `center` }}>
      <LiveDot tone={tone} ping={props.ping === true} label={typeof props.label === `string` ? props.label : undefined} />
    </span>
  )
}

const DISC_TONE: Record<string, string> = { primary: `primary`, success: `success`, danger: `destructive`, muted: `mutedForeground` }

function IconDiscPainter({ props, rootProps, theme, mode }: ExtensionComponentProps) {
  const icon = iconOf(props.icon)
  const Icon = icon ? ICON_COMPONENTS[icon] : undefined
  const colors = theme.modes[mode].color as Record<string, string>
  const color = colors[DISC_TONE[String(props.tone ?? `primary`)] ?? `primary`] ?? colors.primary
  // The disc = the tone at 15% (theme colours are #rrggbb[aa]).
  const disc = `${color.slice(0, 7)}26`
  return (
    <span {...rootProps} style={{ width: 32, height: 32, flexShrink: 0, alignItems: `center`, justifyContent: `center`, borderRadius: 9999, backgroundColor: disc, color }}>
      {Icon ? <Icon width={16} height={16} aria-hidden /> : null}
    </span>
  )
}

/** Register with `<ExponentialSurface extensions={[appReactExtension]}>`
 *  or the host's `registerExtension(appExtensionCatalog)`. */
export const appReactExtension = defineReactExtension({
  catalog: appExtensionCatalog,
  components: {
    LiveDot: LiveDotPainter,
    IconDisc: IconDiscPainter,
  },
})
