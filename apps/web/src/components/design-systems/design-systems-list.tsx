import { useRef, useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import {
  DESIGN_SYSTEM_PAGES,
  DESIGN_SYSTEM_PAGES_COPY as COPY,
  DESIGN_SYSTEM_PAGES_TEST_IDS as TEST_IDS,
  detailMenu,
} from "@exp/domain-contract/design-system-pages"
import type { DesignSystemImportKind } from "@exp/domain-contract/design-system-imports"
import {
  Button,
  Dialog,
  DialogBody,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  EmptyState,
  HeaderAction,
  Input,
  ListRow,
  Pill,
  Prompt,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  SETTINGS_LIST_CLASS,
  SkeletonRows,
  Textarea,
  conceptIcon,
  toast,
} from "@exp/ui"
import { useDesignSystems, type DesignSystemRow } from "@/hooks/use-design-systems"
import { useApps } from "@/hooks/use-apps"
import { useTeamBySlug } from "@/hooks/use-team-data"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { designSystemCollection, designSystemDefaultCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"
import { DesignSystemFrame, DesignSystemIcon } from "./design-system-frame"
import { setPendingScreenshot } from "./pending-screenshot"
import { createDesignSystem } from "./create-design-system"

// #EXP-2329 (fixtures/design-system-pages.json THE LIST): a page of its own
// (#EXP-3001): the title with New (THE Menu of new + the imports) over one row
// per system (`listRows`); a row opens THE SPECIMEN PAGE. Every member writes.

const AddIcon = conceptIcon(`ui-add`)
const MENU_ICONS = Object.fromEntries(
  Object.entries(DESIGN_SYSTEM_PAGES.newMenuIcons).map(([id, concept]) => [id, conceptIcon(concept as never)])
) as Record<string, ReturnType<typeof conceptIcon>>
const ITEM_ICONS = Object.fromEntries(
  Object.entries(DESIGN_SYSTEM_PAGES.menuIcons).map(([id, concept]) => [id, conceptIcon(concept as never)])
) as Record<string, ReturnType<typeof conceptIcon>>

type PasteKind = Exclude<DesignSystemImportKind, `screenshot`>

export function DesignSystemsPage({ teamSlug }: { teamSlug: string }) {
  const navigate = useNavigate()
  const team = useTeamBySlug(teamSlug)
  const toTeams = () => void navigate({ to: `/teams` })
  if (!team) {
    return (
      <DesignSystemFrame title={COPY.title} onBackFallback={toTeams} testId="design-systems-page">
        <SkeletonRows rowHeight={52} />
      </DesignSystemFrame>
    )
  }
  return <DesignSystemsList teamId={team.id} teamSlug={teamSlug} onBackFallback={toTeams} />
}

function DesignSystemsList({ teamId, teamSlug, onBackFallback }: { teamId: string; teamSlug: string; onBackFallback: () => void }) {
  const navigate = useNavigate()
  const { rows, isReady } = useDesignSystems(teamId)
  const [importing, setImporting] = useState<PasteKind | null>(null)
  const [creating, setCreating] = useState(false)
  const fileRef = useRef<HTMLInputElement>(null)
  const openEditor = (designSystemId: string, tab?: string) =>
    void navigate({
      to: `/t/$teamSlug/design-system-editor/$designSystemId`,
      params: { teamSlug, designSystemId },
      search: tab ? { tab } : {},
    })
  const createNew = async () => {
    if (creating) return
    setCreating(true)
    const id = await createDesignSystem(teamId)
    setCreating(false)
    if (id) openEditor(id)
  }
  const importScreenshot = async (file: File) => {
    try {
      const { designSystem, txId } = await trpc.designSystems.import.mutate({ teamId, kind: `screenshot`, fileName: file.name }, SKIP_ERROR_TOAST)
      await designSystemCollection.utils.awaitTxId(txId, 3000).catch(() => undefined)
      setPendingScreenshot(designSystem.id, file)
      openEditor(designSystem.id, `chat`)
    } catch (error) {
      failedAction(`import`, `the screenshot`, error)
    }
  }
  const pick = (id: string) => {
    if (id === `new`) void createNew()
    else if (id === `screenshot`) fileRef.current?.click()
    else setImporting(id as PasteKind)
  }
  return (
    <DesignSystemFrame
      title={COPY.title}
      onBackFallback={onBackFallback}
      testId={TEST_IDS.list}
      trailing={
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Pill mode="action" data-testid={TEST_IDS.new}>
                <AddIcon className="size-3" />
                {COPY.new}
              </Pill>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {DESIGN_SYSTEM_PAGES.newMenu.map((id) => {
                if (id === `separator`) return <DropdownMenuSeparator key={id} />
                const Icon = MENU_ICONS[id]
                return (
                  <DropdownMenuItem key={id} onSelect={() => pick(id)} data-testid={`design-systems-new-${id}`}>
                    {Icon && <Icon />}
                    {(COPY.newMenu as Record<string, string>)[id]}
                  </DropdownMenuItem>
                )
              })}
            </DropdownMenuContent>
          </DropdownMenu>
      }
    >
      <input
        ref={fileRef}
        type="file"
        accept="image/*"
        className="hidden"
        onChange={(event) => {
          const file = event.target.files?.[0]
          event.target.value = ``
          if (file) void importScreenshot(file)
        }}
      />
      {!isReady ? (
        <SkeletonRows rowHeight={52} />
      ) : rows.length === 0 ? (
        <EmptyState icon={DesignSystemIcon} title={COPY.empty} size="list" />
      ) : (
        <div className={`${SETTINGS_LIST_CLASS} divide-y divide-glass-stroke`}>
          {rows.map((row) => (
            <ListRow
              key={row.id}
              interactive
              onClick={() =>
                void navigate({
                  to: `/t/$teamSlug/design-systems/$designSystemId`,
                  params: { teamSlug, designSystemId: row.id },
                })
              }
              className="gap-3 px-3 py-2"
              data-testid={TEST_IDS.row}
            >
              <DesignSystemIcon className="size-4 shrink-0 text-foreground/70" />
              <div className="min-w-0 flex-1">
                <div className="flex min-w-0 items-baseline gap-1.5">
                  <span className="min-w-0 truncate text-sm font-medium">{row.title}</span>
                  {row.pill && <Pill size="sm">{row.pill}</Pill>}
                </div>
                {row.caption && <div className="truncate text-xs text-muted-foreground">{row.caption}</div>}
              </div>
              <span className="shrink-0 text-xs text-muted-foreground tabular-nums">{row.meta}</span>
            </ListRow>
          ))}
        </div>
      )}
      <DesignSystemImportDialog
        kind={importing}
        teamId={teamId}
        onClose={() => setImporting(null)}
        onImported={(id) => {
          setImporting(null)
          openEditor(id, `details`)
        }}
      />
    </DesignSystemFrame>
  )
}

/** THE IMPORT SHEET for the paste kinds and an app. */
function DesignSystemImportDialog({
  kind,
  teamId,
  onClose,
  onImported,
}: {
  kind: PasteKind | null
  teamId: string
  onClose: () => void
  onImported: (designSystemId: string) => void
}) {
  const [content, setContent] = useState(``)
  const [name, setName] = useState(``)
  const [appId, setAppId] = useState(``)
  const [busy, setBusy] = useState(false)
  const { apps } = useApps(kind === `app` ? teamId : undefined)
  const canSubmit = kind === `app` ? Boolean(appId) : content.trim().length > 0
  const submit = async () => {
    if (!kind || !canSubmit || busy) return
    setBusy(true)
    try {
      const result = await trpc.designSystems.import.mutate(
        {
          teamId,
          kind,
          ...(name.trim() ? { name: name.trim() } : {}),
          ...(kind === `app` ? { appId } : { content }),
        },
        SKIP_ERROR_TOAST
      )
      await designSystemCollection.utils.awaitTxId(result.txId, 3000).catch(() => undefined)
      toast(result.warnings > 0 ? COPY.importedToast.replace(`{n}`, String(result.warnings)) : COPY.importedToastClean)
      setContent(``)
      setName(``)
      setAppId(``)
      onImported(result.designSystem.id)
    } catch (error) {
      failedAction(`import`, `the design system`, error)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Dialog open={kind !== null} onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent className="sm:max-w-lg" data-testid={TEST_IDS.importSheet}>
        <DialogHeader>
          <DialogTitle>{kind ? (COPY.importTitles as Record<string, string>)[kind] : ``}</DialogTitle>
        </DialogHeader>
        <DialogBody className="space-y-3">
          {kind === `app` ? (
            <Select value={appId} onValueChange={setAppId}>
              <SelectTrigger aria-label={COPY.importApp} className="w-full">
                <SelectValue placeholder={COPY.importApp} />
              </SelectTrigger>
              <SelectContent>
                {(apps as { id: string; name: string }[]).map((app) => (
                  <SelectItem key={app.id} value={app.id}>
                    {app.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          ) : (
            <Textarea
              value={content}
              onChange={(event) => setContent(event.target.value)}
              placeholder={COPY.importPaste}
              rows={10}
              className="font-mono text-xs"
              data-testid="design-system-import-content"
            />
          )}
          <Input value={name} onChange={(event) => setName(event.target.value)} placeholder={COPY.importName} aria-label={COPY.importName} />
        </DialogBody>
        <DialogFooter>
          <Button onClick={() => void submit()} disabled={!canSubmit} pending={busy} data-testid="design-system-import-submit">
            {COPY.importSubmit}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** THE `…` of the specimen page and the editor (`detailMenu`), with its
 *  publish, default and delete actions. */
export function DesignSystemMenu({
  system,
  teamId,
  isDefault,
  editor,
  onDeleted,
}: {
  system: DesignSystemRow
  teamId: string
  isDefault: boolean
  editor: boolean
  onDeleted: () => void
}) {
  const [deleteOpen, setDeleteOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const MoreIcon = conceptIcon(`ui-more`)
  const items = detailMenu({ hasDraft: system.draft !== null, isDefault, editor })
  const run = async (id: string) => {
    if (id === `publish`) await publishDesignSystem(system)
    else if (id === `setDefault` || id === `clearDefault`) {
      try {
        const { txId } = await trpc.designSystems.setDefault.mutate(
          { teamId, scope: `team`, designSystemId: id === `setDefault` ? system.id : null },
          SKIP_ERROR_TOAST
        )
        await designSystemDefaultCollection.utils.awaitTxId(txId, 3000).catch(() => undefined)
      } catch (error) {
        failedAction(`change`, `the team default`, error)
      }
    } else if (id === `delete`) setDeleteOpen(true)
  }
  const confirmDelete = async () => {
    setBusy(true)
    try {
      const { txId } = await trpc.designSystems.delete.mutate({ id: system.id }, SKIP_ERROR_TOAST)
      await designSystemCollection.utils.awaitTxId(txId, 3000).catch(() => undefined)
      setDeleteOpen(false)
      onDeleted()
    } catch (error) {
      failedAction(`delete`, `the design system`, error)
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <HeaderAction aria-label={`Menu for ${system.name}`} data-testid="design-system-menu">
            <MoreIcon />
          </HeaderAction>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          {items.map((id, index) => {
            if (id === `separator`) return <DropdownMenuSeparator key={`sep-${index}`} />
            const Icon = ITEM_ICONS[id]
            return (
              <DropdownMenuItem key={id} variant={id === `delete` ? `destructive` : undefined} onSelect={() => void run(id)}>
                {Icon && <Icon />}
                {(COPY.menu as Record<string, string>)[id]}
              </DropdownMenuItem>
            )
          })}
        </DropdownMenuContent>
      </DropdownMenu>
      <Prompt
        open={deleteOpen}
        onOpenChange={(open) => !busy && setDeleteOpen(open)}
        busy={busy}
        title={COPY.deleteTitle.replace(`{name}`, system.name)}
        body={COPY.deleteBody}
        actions={[
          { label: `Cancel`, role: `cancel` },
          { label: COPY.deleteConfirm, role: `destructive`, busy, onSelect: confirmDelete, testId: `design-system-delete-confirm` },
        ]}
      />
    </>
  )
}

/** PUBLISH the draft → toast `copy.publishedToast`. */
export async function publishDesignSystem(system: DesignSystemRow): Promise<boolean> {
  try {
    const result = await trpc.designSystems.publish.mutate({ id: system.id, expectedRevision: system.revision }, SKIP_ERROR_TOAST)
    await designSystemCollection.utils.awaitTxId(result.txId, 3000).catch(() => undefined)
    toast(COPY.publishedToast.replace(`{n}`, String(result.version.number)))
    return true
  } catch (error) {
    failedAction(`publish`, `the design system`, error)
    return false
  }
}
