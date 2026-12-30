import { useEffect, useMemo, useRef, useState } from "react"
import { useWakeableDevices } from "@/components/devices/cloud-device"
import { useNavigate } from "@tanstack/react-router"
import { TRPCClientError } from "@trpc/client"
import { editorDevice } from "@exp/domain-contract/apps"
import {
  DESIGN_SYSTEM_DEFAULT_MODE,
  DESIGN_SYSTEM_EDITOR_PANES,
  DESIGN_SYSTEM_EDITOR_TABS,
  DESIGN_SYSTEM_PAGES,
  DESIGN_SYSTEM_PAGES_COPY as COPY,
  DESIGN_SYSTEM_PAGES_TEST_IDS as TEST_IDS,
  editorTab,
  type DesignSystemEditorTab,
  type DesignSystemMode,
} from "@exp/domain-contract/design-system-pages"
import { DESIGN_SYSTEM_ERRORS, emptyDesignSystemDocument, type DesignSystemDocument, type DesignSystemSource } from "@exp/domain-contract/design-systems"
import {
  Button,
  EmptyState,
  FAB_CLEARANCE_CLASS,
  FAB_LANE_CLASS,
  GlassGroup,
  GlassSectionHeader,
  Input,
  Pill,
  Textarea,
  conceptIcon,
  toast,
  useIsMobile,
} from "@exp/ui"
import { InPlaceSession } from "@/components/chat/session-body"
import { SessionComposer } from "@/components/session-composer"
import { GROUPED_FIELD_ROW } from "@/components/prompt-form"
import { useDesignSystemDocument, useTeamDefaultDesignSystem, type DesignSystemRow } from "@/hooks/use-design-systems"
import { useSteerDevices } from "@/hooks/use-steer-devices"
import { useTeamSessions } from "@/hooks/use-session-tree"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { designSystemCollection, sessionCollection } from "@/lib/collections"
import { sendSessionMessage } from "@/lib/enet/send-sealed"
import { loadEditorDevice, saveEditorDevice } from "@/lib/launch-device"
import { deviceMoveName } from "@/lib/session-device-move"
import { deviceIsOnline } from "@/lib/steer-devices"
import { uploadTeamSessionImageFile } from "@/lib/storage/issue-image-upload"
import { trpc } from "@/lib/trpc-client"
import { cn } from "@/lib/utils"
import { DesignSystemIcon } from "./design-system-frame"
import { DesignSystemMenu, publishDesignSystem } from "./design-systems-list"
import { takePendingScreenshot } from "./pending-screenshot"
import { DesignSystemProvenance, DesignSystemSpecimens, ModeSwitch } from "./specimen"
import { TokenEditor } from "./token-editor"
import { GenuiTabs } from "@/components/genui-tabs"

// #EXP-2329 (fixtures/design-system-pages.json THE EDITOR): the app editor's
// layout for a design system: the viewer's EDITOR CHAT beside the tab pane
// (Preview | Tokens | Details) on wide screens; Chat | Preview | Tokens |
// Details on phones. The preview paints the EDITED document; Save draft
// writes it (`designSystems.update`, optimistic revision); the chat's agent
// edits the draft over MCP and an untouched editor follows it live.

const BackIcon = conceptIcon(`ui-back`)
const deviceKey = (id: string) => `ds:${id}`
const stable = (value: unknown) => JSON.stringify(value)

export function DesignSystemEditor({
  system,
  teamId,
  teamSlug,
  me,
  requestedTab,
}: {
  system: DesignSystemRow
  teamId: string
  teamSlug: string
  me: string | null
  requestedTab: string | null
}) {
  const navigate = useNavigate()
  const isMobile = useIsMobile()
  const [tab, setTab] = useState<DesignSystemEditorTab>(() => editorTab(isMobile, requestedTab))
  const shownTab = editorTab(isMobile, tab)
  const teamDefaultId = useTeamDefaultDesignSystem(teamId)

  // THE SAVED STATE: the draft, else the newest published document.
  const published = useDesignSystemDocument(system, system.draft ? null : system.publishedVersion > 0 ? system.publishedVersion : null)
  const saved = useMemo<DesignSystemDocument | null>(
    () =>
      (system.draft as DesignSystemDocument | null) ??
      (system.publishedVersion > 0 ? published.document : emptyDesignSystemDocument()),
    [system.draft, system.publishedVersion, published.document]
  )
  const [edited, setEdited] = useState<DesignSystemDocument | null>(saved)
  const [name, setName] = useState(system.name)
  const [description, setDescription] = useState(system.description)
  const [unlink, setUnlink] = useState<string[]>([])
  const dirty =
    (edited !== null && saved !== null && stable(edited) !== stable(saved)) ||
    name.trim() !== system.name ||
    description !== system.description
  // An untouched editor follows the synced row (the chat's agent saved).
  const dirtyRef = useRef(dirty)
  dirtyRef.current = dirty
  useEffect(() => {
    if (dirtyRef.current) return
    setEdited(saved)
    setName(system.name)
    setDescription(system.description)
    setUnlink([])
  }, [saved, system.name, system.description])

  const [saving, setSaving] = useState(false)
  const save = async () => {
    if (!edited || saving) return
    setSaving(true)
    try {
      const { txId } = await trpc.designSystems.update.mutate(
        {
          id: system.id,
          expectedRevision: system.revision,
          document: edited as unknown as Record<string, unknown>,
          ...(name.trim() !== system.name ? { name: name.trim() } : {}),
          ...(description !== system.description ? { description } : {}),
          ...(unlink.length > 0 ? { unlink } : {}),
        },
        SKIP_ERROR_TOAST
      )
      await designSystemCollection.utils.awaitTxId(txId, 3000).catch(() => undefined)
      setUnlink([])
      toast(COPY.savedToast)
    } catch (error) {
      const conflict = error instanceof TRPCClientError && (error.data as { code?: string } | undefined)?.code === `CONFLICT`
      failedAction(`save`, `the design system`, error, conflict ? { description: DESIGN_SYSTEM_ERRORS.revisionConflict } : {})
    } finally {
      setSaving(false)
    }
  }
  const [publishing, setPublishing] = useState(false)
  const publish = async () => {
    setPublishing(true)
    await publishDesignSystem(system)
    setPublishing(false)
  }
  const unlinkSource = (source: DesignSystemSource) => {
    if (!edited) return
    setEdited({ ...edited, sources: (edited.sources ?? []).filter((entry) => entry !== source) })
    setUnlink((prev) => [...prev, source.ref])
  }

  // ── THE EDITOR CHAT (apps.json's pattern) ───────────────────────────────
  const [chatId, setChatId] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    trpc.designSystems.editorSession
      .query({ id: system.id }, SKIP_ERROR_TOAST)
      .then((result) => live && result.sessionId && setChatId(result.sessionId))
      .catch(() => undefined)
    return () => {
      live = false
    }
  }, [system.id])
  const { rows: teamSessions } = useTeamSessions(teamId)
  const root = useMemo(() => (chatId ? (teamSessions.find((row) => row.id === chatId) ?? null) : null), [teamSessions, chatId])
  const devices = useSteerDevices({ enabled: true, currentUserId: me ?? undefined, teamId })
  // #EXP-2466: a suspended cloud device is sendable (a send wakes it).
  const wakeable = useWakeableDevices(devices.devices)
  const candidates = useMemo(() => (wakeable ?? []).filter(deviceIsOnline), [wakeable])
  const [picked, setPicked] = useState<string | null>(null)
  const device = editorDevice(root ? { status: root.status, deviceId: root.deviceId } : null, candidates, picked ?? loadEditorDevice(deviceKey(system.id)))
  const deviceId = device.deviceId
  const deviceRows = useMemo(
    () => candidates.map((d) => ({ id: d.deviceId, name: deviceMoveName(d), icon: d.icon ?? null, kind: d.kind ?? null })),
    [candidates]
  )
  const pickDevice = (next: string) => {
    saveEditorDevice(deviceKey(system.id), next)
    setPicked(next)
  }

  // IMPORTS › screenshot: the picked picture goes to the chat once.
  const screenshotSent = useRef(false)
  useEffect(() => {
    if (screenshotSent.current || !deviceId) return
    const file = takePendingScreenshot(system.id)
    if (!file) return
    screenshotSent.current = true
    void (async () => {
      try {
        const uploaded = await uploadTeamSessionImageFile(teamId, file)
        const result = await sendSessionMessage({
          teamId,
          designSystemId: system.id,
          deviceId,
          text: DESIGN_SYSTEM_PAGES.imports.screenshotPrompt,
          attachmentIds: [uploaded.id],
        })
        await sessionCollection.utils.awaitTxId(result.txid, 3000).catch(() => undefined)
        setChatId(result.sessionId)
      } catch (error) {
        failedAction(`send`, `the screenshot`, error)
      }
    })()
  }, [deviceId, system.id, teamId])

  const composer = (opaque: boolean) => (
    <SessionComposer
      teamId={teamId}
      sessionId={root?.id ?? null}
      designSystemId={system.id}
      deviceId={deviceId ?? undefined}
      deviceMenu={{ value: deviceId, devices: deviceRows, onChange: pickDevice }}
      disabled={!root && !deviceId}
      placeholder={!root && !deviceId ? COPY.noDevice : COPY.chatEmpty}
      busy={root?.busy ?? false}
      canStop
      opaque={opaque}
      hideReplies={opaque}
      onSent={setChatId}
      testId="design-system-composer"
      className={opaque ? undefined : `mx-auto max-w-3xl`}
    />
  )
  const chat = root ? (
    <div className="flex h-full min-h-0 flex-col" data-testid="design-system-chat">
      <InPlaceSession key={root.id} row={root} floating={isMobile} composer={composer} />
    </div>
  ) : (
    <div className="flex h-full min-h-0 flex-col" data-testid="design-system-chat">
      <div className="flex min-h-0 flex-1 items-center justify-center px-4">
        <EmptyState icon={DesignSystemIcon} title={COPY.chatEmpty} size="list" />
      </div>
      <div className={`shrink-0 px-4 pt-2 pb-4 ${FAB_LANE_CLASS}`}>{composer(false)}</div>
    </div>
  )

  // ── THE TABS ────────────────────────────────────────────────────────────
  const [mode, setMode] = useState<DesignSystemMode>(DESIGN_SYSTEM_DEFAULT_MODE)
  const preview = edited && (
    <div className="flex flex-col gap-4">
      <div className="flex items-center gap-3">
        <ModeSwitch mode={mode} onChange={setMode} />
      </div>
      <DesignSystemSpecimens document={edited} systemId={system.id} name={name || system.name} version="draft" mode={mode} />
    </div>
  )
  const details = edited && (
    <div className="flex flex-col gap-5" data-testid="design-system-details">
      <section className="flex flex-col gap-2">
        <GlassSectionHeader label={COPY.details.name} />
        <GlassGroup>
          <div className="px-4 py-2.5">
            <Input value={name} onChange={(event) => setName(event.target.value)} aria-label={COPY.details.name} className="border-0 bg-transparent px-0 shadow-none" />
          </div>
          <Textarea
            value={description}
            onChange={(event) => setDescription(event.target.value)}
            aria-label={COPY.details.description}
            placeholder={COPY.details.description}
            rows={2}
            className={`${GROUPED_FIELD_ROW} min-h-0 resize-none`}
          />
        </GlassGroup>
      </section>
      <section className="flex flex-col gap-2">
        <GlassSectionHeader label={COPY.details.guidance} />
        <GlassGroup>
          <Textarea
            value={edited.guidance ?? ``}
            onChange={(event) => setEdited({ ...edited, guidance: event.target.value })}
            aria-label={COPY.details.guidance}
            rows={8}
            className={`${GROUPED_FIELD_ROW} font-mono text-xs`}
            data-testid="design-system-guidance"
          />
        </GlassGroup>
      </section>
      <DesignSystemProvenance document={edited} onUnlink={unlinkSource} />
    </div>
  )
  const body = (id: DesignSystemEditorTab) =>
    id === `chat` ? chat : id === `preview` ? preview : id === `tokens` ? edited && <TokenEditor document={edited} onChange={setEdited} /> : details
  const tabIds = (isMobile ? DESIGN_SYSTEM_EDITOR_TABS.phone : DESIGN_SYSTEM_EDITOR_TABS.wide) as DesignSystemEditorTab[]
  const tabs = (
    <div data-testid={TEST_IDS.tabs}>
      <GenuiTabs
        surfaceId="design-system-editor-tabs"
        value={shownTab}
        onChange={(next) => setTab(next as DesignSystemEditorTab)}
        tabs={tabIds.map((id) => ({ value: id, label: COPY.tabs[id] }))}
      />
    </div>
  )

  const header = (
    <div className="flex shrink-0 items-center gap-2 border-b border-glass-stroke px-3 py-2">
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="Back"
        onClick={() => void navigate({ to: `/t/$teamSlug/design-systems/$designSystemId`, params: { teamSlug, designSystemId: system.id } })}
      >
        <BackIcon />
      </Button>
      <DesignSystemIcon className="size-4 shrink-0 text-foreground/70" />
      <span className="min-w-0 truncate text-sm font-medium">{system.name}</span>
      {system.draft !== null && <Pill size="sm">{COPY.draft}</Pill>}
      <div className="flex-1" />
      {dirty && (
        <Button size="sm" onClick={() => void save()} pending={saving} data-testid={TEST_IDS.save}>
          {COPY.save}
        </Button>
      )}
      {!dirty && system.draft !== null && (
        <Button size="sm" variant="outline" onClick={() => void publish()} pending={publishing} data-testid={TEST_IDS.publish}>
          {COPY.publish}
        </Button>
      )}
      <DesignSystemMenu
        system={system}
        teamId={teamId}
        isDefault={teamDefaultId === system.id}
        editor
        onDeleted={() => void navigate({ to: `/t/$teamSlug/design-systems`, params: { teamSlug }, replace: true })}
      />
    </div>
  )

  if (isMobile) {
    return (
      <div className="flex h-full min-h-0 flex-col" data-testid={TEST_IDS.editor}>
        {header}
        <div className="shrink-0 px-3 py-2">{tabs}</div>
        <div className={cn(`min-h-0 flex-1`, shownTab === `chat` ? `` : `overflow-y-auto px-4 pb-6`)}>{body(shownTab)}</div>
      </div>
    )
  }
  return (
    <div className="flex h-full min-h-0 flex-col" data-testid={TEST_IDS.editor}>
      {header}
      <div
        className="grid min-h-0 flex-1"
        style={{ gridTemplateColumns: `minmax(${DESIGN_SYSTEM_EDITOR_PANES.chatMinWidth}px, ${DESIGN_SYSTEM_EDITOR_PANES.chat}fr) ${DESIGN_SYSTEM_EDITOR_PANES.preview}fr` }}
      >
        <div className="min-h-0 border-r border-glass-stroke">{chat}</div>
        <div className="flex min-h-0 flex-col">
          <div className="shrink-0 px-4 pt-3 pb-2">{tabs}</div>
          {/* #EXP-2429: the preview pane's last rows scroll clear of the Assistant FAB. */}
          <div className={`min-h-0 flex-1 overflow-y-auto px-4 pb-6 ${FAB_CLEARANCE_CLASS}`}>{body(shownTab)}</div>
        </div>
      </div>
    </div>
  )
}
