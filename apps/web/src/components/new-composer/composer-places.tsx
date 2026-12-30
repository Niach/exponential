import { useMemo, type ElementType } from "react"
import { NEW_COMPOSER, type ComposerPlace, type ComposerTab } from "@exp/domain-contract/new-composer"
import { conceptIcon, genuiTabIcons } from "@exp/ui"
import { GenuiSelectAt } from "@/components/genui-select"

// new-composer.json #EXP-2974: the GROUPED top row: Issue · the agent picker
// · the device picker, always in that order. A press on Issue selects it; a
// press on a picker only opens its menu (THE genUI Select, on phones its
// sheet), a pick there selects the target. The look is the quiet Tabs' tab
// (theme recipe `Tabs.tab` `variant: quiet`; rem, as the surface scales its
// points with the root font) with a chevron, host-drawn like
// `SubtleTrigger`: a tab has no menu of its own.

const ChevronIcon = conceptIcon(`ui-chevron-down`)

export interface PlaceGlyph {
  icon: string
  color?: string
}

const PLACE = `inline-flex h-7 w-full min-w-0 cursor-pointer items-center justify-center gap-1 rounded-[0.5625rem] px-2.5 text-sm font-medium whitespace-nowrap text-muted-foreground outline-none transition-colors duration-standard ease-standard hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-inset focus-visible:ring-ring/50 data-[selected]:bg-black/[0.055] dark:data-[selected]:bg-white/[0.055] data-[selected]:text-foreground`

function Glyph({ glyph }: { glyph: PlaceGlyph }) {
  const Icon = (genuiTabIcons as (name: string) => ElementType | undefined)(glyph.icon)
  return Icon ? <Icon aria-hidden className="size-4 shrink-0" style={glyph.color ? { color: glyph.color } : undefined} /> : null
}

export function ComposerPlaces({
  places,
  tabs,
  glyphOf,
  onPick,
}: {
  /** `composerRow(…).places` of a grouped row. */
  places: readonly ComposerPlace[]
  tabs: readonly ComposerTab[]
  glyphOf: (tab: Pick<ComposerTab, `kind` | `value`>) => PlaceGlyph
  onPick: (value: string) => void
}) {
  return (
    // Issue keeps its width; the pickers share the rest, a short one giving
    // its spare room to the other (the grid's track maximizing), so a long
    // device name never pushes another place out.
    <div
      role="group"
      data-testid={NEW_COMPOSER.testIds.tabs}
      data-grouped
      className="grid min-w-0 items-center justify-start gap-0.5"
      style={{ gridTemplateColumns: places.map((place) => (place.menu ? `minmax(0, max-content)` : `max-content`)).join(` `) }}
    >
      {places.map((place) =>
        place.menu ? (
          <PlacePicker key={place.kind} place={place} tabs={tabs} glyphOf={glyphOf} onPick={onPick} />
        ) : (
          <button
            key={place.kind}
            type="button"
            className={PLACE}
            aria-pressed={place.selected}
            data-selected={place.selected || undefined}
            onClick={() => onPick(place.value!)}
          >
            <Glyph glyph={glyphOf({ kind: place.kind, value: place.value! })} />
            {place.label}
          </button>
        )
      )}
    </div>
  )
}

function PlacePicker({
  place,
  tabs,
  glyphOf,
  onPick,
}: {
  place: ComposerPlace
  tabs: readonly ComposerTab[]
  glyphOf: (tab: Pick<ComposerTab, `kind` | `value`>) => PlaceGlyph
  onPick: (value: string) => void
}) {
  const title = place.kind === `agent` ? NEW_COMPOSER.copy.agent : NEW_COMPOSER.copy.device
  const options = useMemo(
    () =>
      place.menu!.flatMap((value) => {
        const tab = tabs.find((candidate) => candidate.value === value)
        if (!tab) return []
        const glyph = glyphOf(tab)
        return [{ value, label: tab.label, icon: glyph.icon, ...(glyph.color ? { iconColor: glyph.color } : {}) }]
      }),
    [place.menu, tabs, glyphOf]
  )
  return (
    // At the document's top layer: a phone's sheet opened inside the composer's
    // card had the card's later rows painted over it, taking its taps.
    <GenuiSelectAt
      surfaceId={`new-composer-${place.kind}-place`}
      icons={genuiTabIcons}
      // An empty menu never opens (the only device went offline).
      disabled={options.length === 0}
      className="flex"
      trigger={
        <button
          type="button"
          className={PLACE}
          data-testid={place.kind === `agent` ? NEW_COMPOSER.testIds.agentPlace : NEW_COMPOSER.testIds.devicePlace}
          aria-haspopup="listbox"
          aria-label={place.label === title ? title : `${title}: ${place.label}`}
          aria-pressed={place.selected}
          data-selected={place.selected || undefined}
          title={place.label}
        >
          <Glyph glyph={glyphOf({ kind: place.kind, value: place.value ?? `${place.kind}:` })} />
          <span className="min-w-0 truncate">{place.label}</span>
          <ChevronIcon aria-hidden className="size-3 shrink-0 opacity-80" />
        </button>
      }
      props={{
        name: place.kind,
        label: title,
        title,
        // The hidden trigger anchors the popup: this variant paints no label
        // over it, which would push the menu down.
        triggerVariant: `subtle`,
        align: `start`,
        popupMinWidth: 240,
        // The tick is the recipient's: an unselected place has none, so its
        // default is a pick like any other row.
        value: place.selected ? (place.value ?? ``) : ``,
        options,
      }}
      onChange={(next) => {
        const value = Array.isArray(next) ? next[0] : next
        if (value) onPick(value)
      }}
    />
  )
}
