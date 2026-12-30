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
import { Button, EmptyState, Select, SelectContent, SelectItem, SelectTrigger, SelectValue, SkeletonRows, conceptIcon } from "@exp/ui"
import { useDesignSystem, useDesignSystemDocument, useTeamDefaultDesignSystem, type DesignSystemRow } from "@/hooks/use-design-systems"
import { useTeamBySlug } from "@/hooks/use-team-data"
import { failedAction } from "@/lib/action-error"
import { DesignSystemFrame, DesignSystemIcon } from "./design-system-frame"
import { DesignSystemMenu } from "./design-systems-list"
import { DesignSystemProvenance, DesignSystemSpecimens, ModeSwitch } from "./specimen"
import { pageTitle, usePageTitle } from "@/lib/page-title"

// #EXP-2329 (fixtures/design-system-pages.json SPECIMEN PAGE): one design
// system: Edit + the `…`, the version Select and Light/Dark, the component
// and screen specimens painted with that version's theme, its sources and
// extensions.

const EditIcon = conceptIcon(`ui-edit`)

/** The route's page: the synced system, its skeleton, or not found (deleted
 *  or not readable). */
export function DesignSystemRoutePage({ teamSlug, designSystemId }: { teamSlug: string; designSystemId: string }) {
  const navigate = useNavigate()
  const team = useTeamBySlug(teamSlug)
  const { system: row, isReady } = useDesignSystem(designSystemId)
  const system = row && team && row.teamId === team.id ? row : null
  usePageTitle(system ? pageTitle(system.name, COPY.title) : undefined)
  const toList = () => void navigate({ to: `/t/$teamSlug/design-systems`, params: { teamSlug } })
  if (team && system) return <DesignSystemPage system={system} teamId={team.id} teamSlug={teamSlug} onBackFallback={toList} />
  return (
    <DesignSystemFrame title={COPY.title} onBackFallback={toList} testId={TEST_IDS.page}>
      {team && isReady ? (
        <EmptyState icon={DesignSystemIcon} title="Design system not found" size="list" />
      ) : (
        <SkeletonRows rowHeight={52} />
      )}
    </DesignSystemFrame>
  )
}

export function DesignSystemPage({ system, teamId, teamSlug, onBackFallback }: { system: DesignSystemRow; teamId: string; teamSlug: string; onBackFallback: () => void }) {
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
    <DesignSystemFrame
      title={system.name}
      onBackFallback={onBackFallback}
      testId={TEST_IDS.page}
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
              onDeleted={() => void navigate({ to: `/t/$teamSlug/design-systems`, params: { teamSlug }, replace: true })}
            />
          </div>
      }
    >
      <div className="flex flex-wrap items-center gap-3 max-md:justify-between">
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
    </DesignSystemFrame>
  )
}
