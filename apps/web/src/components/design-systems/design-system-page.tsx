import { useEffect, useMemo, useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import {
  DESIGN_SYSTEM_DEFAULT_MODE,
  DESIGN_SYSTEM_PAGES_COPY as COPY,
  DESIGN_SYSTEM_PAGES_TEST_IDS as TEST_IDS,
  versionOptions,
  type DesignSystemMode,
  type DesignSystemVersionPick,
} from "@exp/domain-contract/design-system-pages"
import { Button, EmptyState, GlassSectionHeader, Select, SelectContent, SelectItem, SelectTrigger, SelectValue, SkeletonRows, conceptIcon } from "@exp/ui"
import { useDesignSystemDocument, useTeamDefaultDesignSystem, type DesignSystemRow } from "@/hooks/use-design-systems"
import { failedAction } from "@/lib/action-error"
import { DesignSystemIcon, DesignSystemMenu } from "./design-systems-list"
import { DesignSystemProvenance, DesignSystemSpecimens, ModeSwitch } from "./specimen"

// #EXP-2329 (fixtures/design-system-pages.json SPECIMEN PAGE): one design
// system: Edit + the `…`, the version Select and Light/Dark, the component
// and screen specimens painted with that version's theme, its sources and
// extensions.

const EditIcon = conceptIcon(`ui-edit`)

export function DesignSystemPage({ system, teamId, teamSlug }: { system: DesignSystemRow; teamId: string; teamSlug: string }) {
  const navigate = useNavigate()
  const teamDefaultId = useTeamDefaultDesignSystem(teamId)
  const options = useMemo(() => versionOptions(system.publishedVersion, system.draft !== null), [system.publishedVersion, system.draft])
  const [picked, setPicked] = useState<DesignSystemVersionPick | null>(null)
  // The FIRST option unless the picked one still exists (a publish clears the draft).
  const version = picked !== null && options.some((option) => option.value === picked) ? picked : (options[0]?.value ?? null)
  const [mode, setMode] = useState<DesignSystemMode>(DESIGN_SYSTEM_DEFAULT_MODE)
  const { document, loading, failed } = useDesignSystemDocument(system, version)
  useEffect(() => {
    if (failed) failedAction(`load`, `the version`)
  }, [failed])
  const openEditor = () =>
    void navigate({ to: `/t/$teamSlug/design-system-editor/$designSystemId`, params: { teamSlug, designSystemId: system.id } })
  return (
    <div className="flex flex-col gap-4" data-testid={TEST_IDS.page}>
      <GlassSectionHeader
        label={system.name}
        trailing={
          <div className="flex items-center gap-1.5">
            <Button size="sm" onClick={openEditor} data-testid={TEST_IDS.edit}>
              <EditIcon />
              {COPY.edit}
            </Button>
            <DesignSystemMenu
              system={system}
              teamId={teamId}
              isDefault={teamDefaultId === system.id}
              editor={false}
              onDeleted={() => void navigate({ to: `/t/$teamSlug/settings/design-systems`, params: { teamSlug }, replace: true })}
            />
          </div>
        }
      />
      <div className="flex flex-wrap items-center gap-3">
        {options.length > 0 && version !== null && (
          <Select value={String(version)} onValueChange={(value) => setPicked(value === `draft` ? `draft` : Number(value))}>
            <SelectTrigger className="min-w-28" data-testid={TEST_IDS.version}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {options.map((option) => (
                <SelectItem key={String(option.value)} value={String(option.value)}>
                  {option.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
        <ModeSwitch mode={mode} onChange={setMode} />
      </div>
      {loading ? (
        <SkeletonRows rowHeight={52} />
      ) : document && version !== null ? (
        <>
          <DesignSystemSpecimens document={document} systemId={system.id} name={system.name} version={version} mode={mode} />
          <DesignSystemProvenance document={document} />
        </>
      ) : (
        <EmptyState icon={DesignSystemIcon} title={COPY.empty} size="list" />
      )}
    </div>
  )
}
