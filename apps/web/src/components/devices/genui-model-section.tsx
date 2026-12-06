import {
  GENUI_MODEL_OFF,
  GENUI_MODEL_TEST_IDS,
  type GenuiChoice,
  type GenuiModelView,
} from "@exp/domain-contract/genui-model"
import type { IconName } from "@exp/icons"
import {
  Alert,
  AlertDescription,
  AlertTitle,
  GlassGroup,
  GlassSectionHeader,
  ICON_COMPONENTS,
  Picker,
  type PickerItem,
} from "@exp/ui"

// #EXP-2524 (fixtures/genui-model.json, LAYOUT): THE genUI block of a
// device's settings, directly after the Computer use block. The view is
// `genuiModelView(ctx)`; this only draws it: the header with the fixture's
// icon, the notice as an Alert, the model as one row picker (the same
// component as the Computer use rows) and, while a model is picked, the
// fallback as one more row picker with its subtitle.

/** The picker rows of a view's options (a disabled one keeps its reason). */
export function genuiPickerItems(options: GenuiChoice[]): PickerItem[] {
  return options.map((option) => ({
    value: option.value,
    label: option.label,
    disabled: option.disabled,
    ...(option.description ? { description: option.description } : {}),
  }))
}

/** The two `launchDefaults` keys a save sends (Off = an explicit clear;
 *  the fallback rides every save so the pick survives Off). */
export function genuiSavePayload(model: string, fallback: string) {
  return {
    genuiModel: model === GENUI_MODEL_OFF ? null : model,
    genuiFallback: fallback,
  }
}

export function GenuiModelSection({
  view,
  onModelChange,
  onFallbackChange,
}: {
  view: GenuiModelView
  onModelChange: (value: string) => void
  onFallbackChange: (value: string) => void
}) {
  const Glyph = ICON_COMPONENTS[view.icon as IconName]
  return (
    <div data-testid={GENUI_MODEL_TEST_IDS.section} className="flex w-full min-w-0 flex-col gap-2">
      <GlassSectionHeader
        label={view.title}
        leading={Glyph ? <Glyph aria-hidden className="size-4" /> : undefined}
      />
      {view.notice && (
        <Alert data-testid={GENUI_MODEL_TEST_IDS.notice} data-notice-type={view.notice.type}>
          <AlertTitle>{view.notice.title}</AlertTitle>
          <AlertDescription>{view.notice.message}</AlertDescription>
        </Alert>
      )}
      <GlassGroup>
        <Picker
          mode="single"
          triggerVariant="row"
          width="md"
          mobileTitle={view.model.label}
          data-testid={GENUI_MODEL_TEST_IDS.model}
          disabled={view.model.disabled}
          value={view.model.value}
          items={genuiPickerItems(view.model.options)}
          onChange={onModelChange}
        />
        {view.fallback && (
          <Picker
            mode="single"
            triggerVariant="row"
            width="md"
            mobileTitle={view.fallback.title}
            data-testid={GENUI_MODEL_TEST_IDS.fallback}
            disabled={view.fallback.disabled}
            value={view.fallback.value}
            items={genuiPickerItems(view.fallback.options)}
            onChange={onFallbackChange}
          />
        )}
      </GlassGroup>
      {view.fallback && (
        <p className="px-1 text-xs text-muted-foreground">{view.fallback.subtitle}</p>
      )}
    </div>
  )
}
