import { useMemo } from "react"
import {
  DESIGN_SYSTEM_PAGES_COPY as COPY,
  DESIGN_SYSTEM_PAGES_TEST_IDS as TEST_IDS,
  DESIGN_SYSTEM_SPECIMEN,
  DESIGN_SYSTEM_MODES,
  extensionWarning,
  stampTheme,
  warningCount,
  type DesignSystemMode,
  type DesignSystemVersionPick,
} from "@exp/domain-contract/design-system-pages"
import type { DesignSystemDocument, DesignSystemSource } from "@exp/domain-contract/design-systems"
import { resolveThemeInput } from "@exponential_app/eui-react"
import { Button, DesignSystemSurface, GlassSectionHeader, ListRow, Pill, SETTINGS_LIST_CLASS, conceptIcon, useColorMode } from "@exp/ui"
import { cn } from "@/lib/utils"
import { GenuiTabs } from "@/components/genui-tabs"

// #EXP-2329 (fixtures/design-system-pages.json SPECIMEN PAGE): the component
// specimen and the screen specimens of ONE document, painted by the genUI
// renderer with its stamped theme (`DesignSystemSurface`), then its sources
// (with their warnings) and extensions. The specimen page shows a version;
// the editor's Preview the edited draft.

const WarningIcon = conceptIcon(`ui-warning`)

export function ModeSwitch({ mode, onChange }: { mode: DesignSystemMode; onChange: (mode: DesignSystemMode) => void }) {
  return (
    <div data-testid={TEST_IDS.mode}>
      <GenuiTabs
        surfaceId="design-system-mode"
        value={mode}
        onChange={(next) => onChange(next as DesignSystemMode)}
        tabs={DESIGN_SYSTEM_MODES.map((id) => ({ value: id, label: COPY.modes[id] }))}
      />
    </div>
  )
}

/** The component + screen specimens of a document (`specimen`). */
export function DesignSystemSpecimens({
  document,
  systemId,
  name,
  version,
  mode,
}: {
  document: DesignSystemDocument
  systemId: string
  name: string
  version: DesignSystemVersionPick
  mode: DesignSystemMode
}) {
  const theme = useMemo(() => stampTheme(document, systemId, name, version), [document, systemId, name, version])
  const density = document.density ?? `default`
  const appMode = useColorMode()
  // A specimen in the other mode brings its own ground; in the app's mode it
  // sits on the page, as it always did.
  const ground = mode === appMode ? undefined : specimenGround(theme, mode)
  return (
    <div className="flex flex-col gap-6" data-testid={TEST_IDS.specimen}>
      <section className="flex flex-col gap-2">
        <GlassSectionHeader label={COPY.sections.components} />
        <SpecimenFrame padded ground={ground}>
          <DesignSystemSurface
            surface={DESIGN_SYSTEM_SPECIMEN.components}
            theme={theme}
            mode={mode}
            density={density}
            surfaceKey={`components-${systemId}`}
          />
        </SpecimenFrame>
      </section>
      <section className="flex flex-col gap-2">
        <GlassSectionHeader label={COPY.sections.screens} />
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          {DESIGN_SYSTEM_SPECIMEN.screens.map((screen) => (
            <div key={screen.id} className="flex min-w-0 flex-col gap-1.5">
              <div className="px-1 text-xs font-medium text-muted-foreground">{screen.title}</div>
              <SpecimenFrame height={DESIGN_SYSTEM_SPECIMEN.screenHeight} ground={ground}>
                <DesignSystemSurface
                  surface={screen.surface}
                  theme={theme}
                  mode={mode}
                  density={density}
                  surfaceKey={`${screen.id}-${systemId}`}
                />
              </SpecimenFrame>
            </div>
          ))}
        </div>
      </section>
    </div>
  )
}

/** The document's own `background` in `mode`. */
function specimenGround(theme: Record<string, unknown>, mode: DesignSystemMode): string | undefined {
  const color = resolveThemeInput(theme as never).theme?.modes[mode].color.background
  return typeof color === `string` ? color : undefined
}

/** The framed box a specimen surface paints in (the surface's own ground). */
function SpecimenFrame({ children, height, padded, ground }: { children: React.ReactNode; height?: number; padded?: boolean; ground?: string }) {
  // #EXP-2425: the component specimen sits 16 in from its frame ×4, never flush on the border.
  return (
    <div
      className={cn(`overflow-hidden rounded-xl border border-glass-stroke-card`, padded && `p-4`)}
      style={{ ...(height ? { height, overflowY: `auto` } : {}), ...(ground ? { background: ground } : {}) }}
    >
      {children}
    </div>
  )
}

/** The sources (each with its warnings) and the extensions of a document. */
export function DesignSystemProvenance({
  document,
  onUnlink,
}: {
  document: DesignSystemDocument
  /** The editor's Details: a linked source's Unlink. */
  onUnlink?: (source: DesignSystemSource) => void
}) {
  const sources = document.sources ?? []
  const extensions = document.extensions ?? []
  return (
    <>
      {sources.length > 0 && (
        <section className="flex flex-col gap-2" data-testid="design-system-sources">
          <GlassSectionHeader label={COPY.sections.sources} />
          <div className={SETTINGS_LIST_CLASS}>
            {sources.map((source, index) => (
              <div key={`${source.ref}-${index}`}>
                <ListRow className="gap-3 px-3 py-2">
                  <div className="min-w-0 flex-1">
                    <div className="flex min-w-0 items-baseline gap-1.5">
                      <span className="min-w-0 truncate text-sm font-medium">{source.ref}</span>
                      {source.linked && <Pill size="sm">{COPY.linked}</Pill>}
                    </div>
                    <div className="truncate text-xs text-muted-foreground">
                      {(COPY.sourceKinds as Record<string, string>)[source.kind] ?? source.kind}
                    </div>
                  </div>
                  {warningCount(source.warnings.length) && (
                    <span className="shrink-0 text-xs text-muted-foreground tabular-nums">{warningCount(source.warnings.length)}</span>
                  )}
                  {onUnlink && source.linked && (
                    <Button size="sm" variant="ghost" onClick={() => onUnlink(source)}>
                      {COPY.unlink}
                    </Button>
                  )}
                </ListRow>
                {source.warnings.map((warning, w) => (
                  <ListRow key={`${warning.path}-${w}`} className="gap-3 py-1.5 pr-3 pl-7">
                    <WarningIcon className="size-3.5 shrink-0 text-warning" />
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-xs">{warning.message}</div>
                      <div className="truncate font-mono text-caption text-muted-foreground">{warning.path}</div>
                    </div>
                  </ListRow>
                ))}
              </div>
            ))}
          </div>
        </section>
      )}
      {extensions.length > 0 && (
        <section className="flex flex-col gap-2" data-testid="design-system-extensions">
          <GlassSectionHeader label={COPY.sections.extensions} />
          <div className={SETTINGS_LIST_CLASS}>
            {extensions.map((extension) => {
              const warning = extensionWarning(extension)
              return (
                <ListRow key={extension.name} className="gap-3 px-3 py-2">
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-mono text-sm">{`${extension.name}@${extension.version}`}</div>
                    <div className="truncate text-xs text-muted-foreground">{(extension.components ?? []).join(`, `)}</div>
                    {warning && (
                      <div className="flex items-center gap-1 text-xs text-warning">
                        <WarningIcon className="size-3 shrink-0" />
                        <span className="truncate">{warning}</span>
                      </div>
                    )}
                  </div>
                  <span className="shrink-0 font-mono text-xs text-muted-foreground">{extension.requires}</span>
                </ListRow>
              )
            })}
          </div>
        </section>
      )}
    </>
  )
}
