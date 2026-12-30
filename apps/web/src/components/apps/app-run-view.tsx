import { useState } from "react"
import { useNavigate, useRouter } from "@tanstack/react-router"
import { APPS_COPY, APPS_RUN, APPS_TEST_IDS, screenPath, screenStep } from "@exp/domain-contract/apps"
import { BoardGlyph, conceptIcon, EmptyState, getActionIcon, Menu, type MenuEntry, Prompt, useIsMobile } from "@exp/ui"
import { AppPreview } from "@/components/apps/app-preview"
import { AppExportDialog } from "@/components/apps/app-export-dialog"
import { HeaderAction, MobileDetailHeader } from "@/components/team/mobile-detail-header"
import type { AppListEntry } from "@/hooks/use-apps"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { useAppAccess } from "@/hooks/use-app-access"
import type { ScreenRequest } from "@/lib/app-screens"
import { appCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"

// VAPP-242 (fixtures/apps.json THE RUN VIEW): the app as a member uses it,
// FULL SCREEN: the PUBLISHED format 7 envelope (#VAPP-324) through THE SAME preview pieces and app
// host as the editor (records as the viewer, the published grants, the access
// level's read-only paint, the HostBanner, the consent card), with the
// `screens` shell; no toolbar. A screen tap REPLACES the route with
// `screenPath`; `app_navigate` pushes it, so Back returns through the app's
// own screens (#FEED-421, `screenStep`). Phones: the detail header with the `…` menu
// (`run.menu`: Edit app, Export, Delete app); web ≥ md: no header (the
// sidebar's app row is the active one).

const UiMoreIcon = conceptIcon(`ui-more`)
const UiEditIcon = conceptIcon(`ui-edit`)
const UiShareIcon = conceptIcon(`ui-share`)
const UiDeleteIcon = conceptIcon(`ui-delete`)

export function AppRunView({
  app,
  teamId,
  teamSlug,
  me,
  canManage,
  requestedScreen,
}: {
  app: AppListEntry
  teamId: string
  teamSlug: string
  me: string | null
  /** The creator or an owner: Edit app, Delete app. */
  canManage: boolean
  requestedScreen: ScreenRequest | null
}) {
  const navigate = useNavigate()
  const router = useRouter()
  const isMobile = useIsMobile()
  const access = useAppAccess(app.id)
  const [exportOpen, setExportOpen] = useState(false)
  const [deleteOpen, setDeleteOpen] = useState(false)
  const [deleting, setDeleting] = useState(false)

  // #VAPP-324: members run the PUBLISHED format 7 envelope, never `package`.
  const published = (app.row?.express as Record<string, unknown> | null | undefined) ?? null
  const openScreen = (request: ScreenRequest) =>
    void navigate({ href: screenPath(teamSlug, app.slug, request.screen, request.params), replace: true, state: true })
  // The screen Back returns to rides the history entry: a reload keeps it.
  const navigateScreen = (shown: ScreenRequest, target: ScreenRequest) => {
    const step = screenStep(shown, router.state.location.state.appOver ?? null, target)
    if (step === `back`) router.history.back()
    else if (step === `push`) void navigate({ href: screenPath(teamSlug, app.slug, target.screen, target.params), state: { appOver: shown } })
  }
  const edit = () => void navigate({ to: `/t/$teamSlug/app-editor/$appSlug`, params: { teamSlug, appSlug: app.slug } })

  const confirmDelete = async () => {
    setDeleting(true)
    try {
      const result = await trpc.apps.delete.mutate({ id: app.id }, SKIP_ERROR_TOAST)
      await appCollection.utils.awaitTxId(result.txid, 3000).catch(() => undefined)
      setDeleteOpen(false)
      void (isMobile
        ? navigate({ to: `/t/$teamSlug/team`, params: { teamSlug }, replace: true })
        : navigate({ to: `/t/$teamSlug`, params: { teamSlug }, replace: true }))
    } catch (error) {
      failedAction(`delete`, `the app`, error)
    } finally {
      setDeleting(false)
    }
  }

  const surface = published ? (
    <AppPreview
      variant="run"
      envelope={published}
      phone={isMobile}
      screen={requestedScreen}
      onScreen={openScreen}
      onNavigateScreen={navigateScreen}
      appId={app.id}
      teamId={teamId}
      me={me}
      grantedTools={app.row?.grantedTools ?? []}
      readOnly={access === `read`}
      glyph={getActionIcon({ icon: app.icon })}
    />
  ) : (
    <div className="flex min-h-0 flex-1 items-center justify-center" data-testid={APPS_TEST_IDS.run}>
      <EmptyState icon={getActionIcon({ icon: app.icon })} title={APPS_COPY.runEmpty} size="page" />
    </div>
  )

  const dialogs = (
    <>
      <AppExportDialog app={exportOpen ? app : null} onOpenChange={setExportOpen} />
      <Prompt
        open={deleteOpen}
        onOpenChange={(next) => !next && !deleting && setDeleteOpen(false)}
        title={APPS_COPY.deleteTitle.replace(`{name}`, app.name)}
        body={APPS_COPY.deleteBody}
        busy={deleting}
        onDismiss={() => setDeleteOpen(false)}
        actions={[
          { label: `Cancel`, role: `cancel` },
          { label: APPS_COPY.delete, role: `destructive`, onSelect: confirmDelete, testId: `app-delete-confirm` },
        ]}
      />
    </>
  )

  if (!isMobile) {
    return (
      <div className="flex h-full min-h-0 flex-col">
        {surface}
        {dialogs}
      </div>
    )
  }

  const items: Record<string, MenuEntry | null> = {
    edit: canManage ? { kind: `item`, id: `edit`, label: APPS_COPY.menu.edit, icon: UiEditIcon, onSelect: edit } : null,
    export: app.publishedVersion > 0 ? { kind: `item`, id: `export`, label: APPS_COPY.menu.export, icon: UiShareIcon, onSelect: () => setExportOpen(true) } : null,
    delete: canManage
      ? { kind: `item`, id: `delete`, label: APPS_COPY.menu.delete, icon: UiDeleteIcon, destructive: true, onSelect: () => setDeleteOpen(true) }
      : null,
  }
  const entries = APPS_RUN.menu.map((id) => items[id]).filter((entry): entry is MenuEntry => entry !== null)

  return (
    <div className="flex h-dvh min-h-0 flex-col">
      <MobileDetailHeader
        title={
          <span className="flex min-w-0 items-center gap-2">
            <BoardGlyph board={{ icon: app.icon, color: app.color }} className="size-5" />
            <span className="truncate">{app.name}</span>
          </span>
        }
        onBack={() => (router.state.location.state.appOver ? router.history.back() : void navigate({ to: `/t/$teamSlug/team`, params: { teamSlug } }))}
        menu={
          entries.length > 0 ? (
            <Menu
              align="end"
              aria-label={`${app.name} actions`}
              title={app.name}
              entries={entries}
              trigger={
                <HeaderAction aria-label={`Menu for ${app.name}`} data-testid={APPS_TEST_IDS.runMenu}>
                  <UiMoreIcon />
                </HeaderAction>
              }
            />
          ) : undefined
        }
      />
      {surface}
      {dialogs}
    </div>
  )
}
