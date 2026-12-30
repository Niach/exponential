import { APPEARANCE, type AppearanceChoice } from "@exp/domain-contract/appearance"
import { GlassGroup, Picker } from "@exp/ui"
import { APPEARANCE_AVAILABLE, setAppearance, useAppearance } from "@/lib/appearance"

const ITEMS = APPEARANCE.options.map((option) => ({ value: option.value as AppearanceChoice, label: option.label }))

/** #EXP-2976: Light / Dark / System, for this browser (appearance.json). */
export function AppearanceRow() {
  const choice = useAppearance()
  if (!APPEARANCE_AVAILABLE) return null
  return (
    <GlassGroup data-testid={APPEARANCE.testIds.row}>
      <Picker
        mode="single"
        triggerVariant="row"
        mobileTitle={APPEARANCE.label}
        value={choice}
        onChange={(next) => {
          if (next !== null) setAppearance(next)
        }}
        items={ITEMS}
      />
    </GlassGroup>
  )
}
