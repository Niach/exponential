// #EXP-2369 (cloud-device.json THE DEVICE PAGE + THE CREATE CARD): the cloud
// device's pieces on web — the create/progress card that leads the
// device-setup block, the device page's tier + state badges, its Usage rows,
// the gear menu (Reset and Delete confirm) and the "Active hours used up"
// Alert. Every piece reads ONE view through THE seam (`CloudDeviceSource`):
// live = the synced cloud_devices row (`useLiveCloudDeviceSource`, mounted by
// the authenticated layout) + `cloud.*`; the `?dev=cloud-device` specimen
// feeds it the fixture's `specimen` views. Mirrors: desktop crates/ui, iOS +
// Android CloudDevice UI.
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react"
import { eq, inArray, useLiveQuery } from "@tanstack/react-db"
import { useNavigate, useParams } from "@tanstack/react-router"
import {
  Alert,
  AlertDescription,
  AlertTitle,
  Button,
  cn,
  conceptIcon,
  GlassSectionHeader,
  HeaderAction,
  Menu,
  Meter,
  Progress,
  Prompt,
  SETTINGS_LIST_CLASS,
  Trace,
  TraceIcon,
  TraceLine,
  TraceTitle,
  TraceDescription,
  type MenuEntry,
} from "@exp/ui"
import {
  CLOUD_DEVICE_COPY as COPY,
  CLOUD_TIERS,
  createCard,
  createProgress,
  firstPrompt as firstPromptDue,
  starterRemote,
  limitAlert,
  menuItems,
  sessionAlert,
  devicePresence,
  periodEnd,
  stateBadge,
  tierRows,
  usageRows,
  type CloudDeviceView,
  type CloudState,
  type CloudTier,
  type CloudTone,
  type ProgressStep,
} from "@exp/domain-contract/cloud-device"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { cloudDeviceCollection, deviceCollection, repositoryCollection, sessionCollection, teamCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"
import { SIDEBAR_TREE_COPY } from "@exp/domain-contract/sidebar-tree"
import { DEVICE_TAG_CLASS } from "@/components/devices/device-sandbox"
import { WEEKLY_USAGE } from "@exp/domain-contract/weekly-usage"
import { SessionAccountSwitchButton } from "@/components/session-account-switch"

type SwitchSession = Parameters<typeof SessionAccountSwitchButton>[0][`session`]

const CloudIcon = conceptIcon(`ui-cloud`)
const CheckIcon = conceptIcon(`ui-check`)
const SettingsIcon = conceptIcon(`nav-settings`)
const DoneIcon = conceptIcon(`trace-task-done`)
const RunningIcon = conceptIcon(`ui-loading`)
const PendingIcon = conceptIcon(`trace-task-pending`)
const FailedIcon = conceptIcon(`trace-failed`)
const SuspendIcon = conceptIcon(`run-pause`)
const RestartIcon = conceptIcon(`ui-refresh`)
const ResetIcon = conceptIcon(`ui-undo`)
const DeleteIcon = conceptIcon(`ui-delete`)
const WarningIcon = conceptIcon(`ui-warning`)
const RepositoryIcon = conceptIcon(`ui-repository`)

// ── THE seam ────────────────────────────────────────────────────────────

/** What a person can do to their cloud device (the Alert's two are links). */
export type CloudSeamAction = `create` | `suspend` | `restart` | `reset` | `delete`

/** #EXP-2372: the person's starter repository on their cloud device (the
 *  first-prompt card's row and the composer it opens). */
export type CloudStarter = { repositoryId: string; teamId: string; remote: string; machineId: string }

export interface CloudDeviceSource {
  /** The person's own cloud device (null = none: the card offers create). */
  mine: CloudDeviceView | null
  /** A cloud device's view by its devices row id (null = not a cloud
   *  device: THE source of truth is the cloud_devices row's `device_row_id`). */
  view: (deviceRowId: string) => CloudDeviceView | null
  /** The same view by the device's LOGICAL id (`devices.device_id`, what
   *  sessions and the sidebar name): a session's Alert, a list's presence. */
  machine: (deviceId: string) => CloudDeviceView | null
  /** False = the create card stays hidden (no plan and no device). */
  enabled: boolean
  /** The plan's tier: set, the create card's tier rows are that tier, not
   *  a pick (a create runs on the plan's tier). */
  plan?: CloudTier | null
  /** #EXP-2372: set while the card offers the first prompt (`firstPrompt`). */
  starter?: CloudStarter | null
  /** `teamId` (create) = the starter team: the team the card is shown in. */
  act: (action: CloudSeamAction, tier?: CloudTier, teamId?: string | null) => Promise<void>
}

/** No data and nothing to call (outside the authenticated layout). */
export const LIVE_CLOUD_SOURCE: CloudDeviceSource = {
  mine: null,
  view: () => null,
  machine: () => null,
  enabled: false,
  act: async () => {
    throw new Error(COPY.title)
  },
}

const CloudSourceContext = createContext<CloudDeviceSource>(LIVE_CLOUD_SOURCE)

export function CloudDeviceSourceProvider({ source, children }: { source: CloudDeviceSource; children: ReactNode }) {
  return <CloudSourceContext.Provider value={source}>{children}</CloudSourceContext.Provider>
}

export const useCloudDeviceSource = () => useContext(CloudSourceContext)

// ── live: the cloud_devices row + cloud.* ──────────────────────────────

type CloudRow = typeof cloudDeviceCollection extends { get: (key: string) => infer R | undefined } ? R : never
type CloudStatus = { entitlement: { tier: string } | null }

const iso = (value: unknown): string => (value instanceof Date ? value.toISOString() : String(value))

/** A synced cloud_devices row → THE view (`busySessions` = the device's
 *  sessions that are not ended and busy or in the background, the
 *  scheduler's count). */
export function cloudViewFromRow(
  row: Pick<CloudRow, `tier` | `state` | `queued` | `step` | `activeSeconds` | `diskBytes` | `periodStart`>,
  busySessions: number
): CloudDeviceView {
  return {
    tier: (row.tier === `m` ? `m` : `s`) as CloudTier,
    state: row.state as CloudState,
    queued: row.queued,
    step: row.step ?? null,
    activeSeconds: row.activeSeconds,
    diskBytes: Number(row.diskBytes),
    busySessions,
    periodEnd: periodEnd(iso(row.periodStart)),
  }
}

/** The caller's plan (`cloud.status`, server-only), read once per load and
 *  again after an action. */
function useCloudStatus(userId: string): [CloudStatus | null, () => void] {
  const [status, setStatus] = useState<CloudStatus | null>(null)
  const load = useCallback(() => {
    if (!userId) return
    trpc.cloud.status
      .query(undefined, SKIP_ERROR_TOAST)
      .then((next) => setStatus(next as CloudStatus))
      .catch(() => undefined)
  }, [userId])
  useEffect(load, [load])
  return [status, load]
}

/** THE live seam: the synced rows, the plan, the `cloud.*` actions. */
export function useLiveCloudDeviceSource(userId: string): CloudDeviceSource {
  const { data: rows } = useLiveQuery((query) => query.from({ c: cloudDeviceCollection }))
  const rowIds = useMemo(() => rows.map((r) => r.deviceRowId).filter((id): id is string => !!id), [rows])
  const { data: deviceData } = useLiveQuery((query) =>
    rowIds.length > 0 ? query.from({ d: deviceCollection }).where(({ d }) => inArray(d.id, rowIds)) : undefined
  )
  const deviceRows = useMemo(() => deviceData ?? [], [deviceData])
  const machineIds = useMemo(() => deviceRows.map((d) => d.deviceId), [deviceRows])
  const { data: sessionData } = useLiveQuery((query) =>
    machineIds.length > 0
      ? query.from({ s: sessionCollection }).where(({ s }) => inArray(s.deviceId, machineIds))
      : undefined
  )
  const sessions = useMemo(() => sessionData ?? [], [sessionData])
  const ownStarterId = rows.find((r) => r.userId === userId && r.state !== `deleted`)?.starterRepositoryId ?? null
  const { data: starterRepos } = useLiveQuery((query) =>
    ownStarterId ? query.from({ r: repositoryCollection }).where(({ r }) => eq(r.id, ownStarterId)) : undefined
  )
  const starterRepo = starterRepos?.[0] ?? null
  const [status, reload] = useCloudStatus(userId)
  return useMemo(() => {
    const busy = new Map<string, number>()
    const started = new Map<string, number>()
    for (const s of sessions) started.set(s.deviceId, (started.get(s.deviceId) ?? 0) + 1)
    for (const s of sessions) {
      if (s.status === `ended` || !(s.busy || s.background)) continue
      busy.set(s.deviceId, (busy.get(s.deviceId) ?? 0) + 1)
    }
    const machineOf = new Map(deviceRows.map((d) => [d.id, d.deviceId]))
    const viewOf = (row: CloudRow) =>
      cloudViewFromRow(row, busy.get(machineOf.get(row.deviceRowId ?? ``) ?? ``) ?? 0)
    const live = rows.filter((r) => r.state !== `deleted`)
    const own = live.find((r) => r.userId === userId) ?? null
    const plan = status?.entitlement ? ((status.entitlement.tier === `m` ? `m` : `s`) as CloudTier) : null
    const ownMachine = own ? (machineOf.get(own.deviceRowId ?? ``) ?? null) : null
    const starter: CloudStarter | null =
      own && ownMachine && starterRepo && firstPromptDue({
        starterRepositoryId: own.starterRepositoryId ?? null,
        sessions: started.get(ownMachine) ?? 0,
      })
        ? {
            repositoryId: starterRepo.id,
            teamId: starterRepo.teamId,
            // A hosted repository's full name is `<team slug>/<name>`.
            remote: starterRemote(starterRepo.fullName.split(`/`)[0] ?? ``),
            machineId: ownMachine,
          }
        : null
    const call = async (action: CloudSeamAction, teamId?: string | null) => {
      if (action === `create`) {
        const { txId } = await trpc.cloud.create.mutate(teamId ? { teamId } : undefined, SKIP_ERROR_TOAST)
        await cloudDeviceCollection.utils.awaitTxId(txId).catch(() => undefined)
        return
      }
      if (!own) throw new Error(COPY.title)
      const { txId } = await trpc.cloud[action].mutate({ id: own.id }, SKIP_ERROR_TOAST)
      await cloudDeviceCollection.utils.awaitTxId(txId).catch(() => undefined)
    }
    return {
      mine: own ? viewOf(own) : null,
      view: (deviceRowId) => {
        const row = live.find((r) => r.deviceRowId === deviceRowId)
        return row ? viewOf(row) : null
      },
      machine: (deviceId) => {
        const row = live.find((r) => r.deviceRowId && machineOf.get(r.deviceRowId) === deviceId)
        return row ? viewOf(row) : null
      },
      enabled: plan !== null || own !== null,
      plan: (own?.tier as CloudTier | undefined) ?? plan,
      starter,
      act: async (action, _tier, teamId) => {
        try {
          await call(action, teamId)
        } finally {
          reload()
        }
      },
    }
  }, [rows, deviceRows, sessions, starterRepo, status, userId, reload])
}

/** The authenticated layout's provider of THE live seam. */
export function LiveCloudDeviceProvider({ userId, children }: { userId: string; children: ReactNode }) {
  const source = useLiveCloudDeviceSource(userId)
  return <CloudDeviceSourceProvider source={source}>{children}</CloudDeviceSourceProvider>
}

const VERB: Record<CloudSeamAction, string> = {
  create: `create`,
  suspend: `suspend`,
  restart: `restart`,
  reset: `reset`,
  delete: `delete`,
}

/** Runs an action through the seam; a failure is THE failed-action toast. */
async function runAction(source: CloudDeviceSource, action: CloudSeamAction, tier?: CloudTier, teamId?: string | null) {
  try {
    await source.act(action, tier, teamId)
  } catch (error) {
    failedAction(VERB[action], `the cloud device`, error, { retry: () => void runAction(source, action, tier, teamId) })
  }
}

// ── #EXP-2372: the card's host (the team, the wizard's first prompt) ─────

export type CloudCardHost = {
  /** The team the card is shown in: the create's starter team (unset =
   *  the current route's team). */
  teamId?: string | null
  /** The setup wizard stamps onboarding complete before the composer opens. */
  beforeFirstPrompt?: () => Promise<void>
}

const CloudCardHostContext = createContext<CloudCardHost | null>(null)

export function CloudCardHostProvider({ host, children }: { host: CloudCardHost; children: ReactNode }) {
  return <CloudCardHostContext.Provider value={host}>{children}</CloudCardHostContext.Provider>
}

/** The card's host: the provider's, else the team of the current route. */
function useCloudCardHost(): CloudCardHost {
  const provided = useContext(CloudCardHostContext)
  const params = useParams({ strict: false }) as { teamSlug?: string }
  const slug = provided?.teamId === undefined ? params.teamSlug : undefined
  const { data: teams } = useLiveQuery((query) =>
    slug ? query.from({ t: teamCollection }).where(({ t }) => eq(t.slug, slug)) : undefined
  )
  return { ...provided, teamId: provided?.teamId !== undefined ? provided.teamId : (teams?.[0]?.id ?? null) }
}

// ── badges ──────────────────────────────────────────────────────────────

// The state's tone is its DOT (the natives' and desktop's badge): the tag
// stays neutral, the label muted.
const TONE_DOT: Record<CloudTone, string> = {
  neutral: `bg-muted-foreground`,
  info: `bg-sky-400`,
  success: `bg-emerald-500`,
  warning: `bg-yellow-400`,
  danger: `bg-destructive`,
}
const TAG = `border-border/60 text-muted-foreground`

/** The header's tier badge ("S") + state badge ("Running"), or the
 *  signed-out line. */
export function CloudDeviceBadges({ view, signedOut = null }: { view: CloudDeviceView; signedOut?: string | null }) {
  const state = signedOut ? null : stateBadge(view.state, view.queued)
  return (
    <>
      <span data-testid="cloud-device-tier" className={cn(DEVICE_TAG_CLASS, TAG, `font-medium text-foreground`)}>
        {CLOUD_TIERS[view.tier].label}
      </span>
      {signedOut && <span data-testid="device-signed-out" className="shrink-0 text-xs text-yellow-400">{signedOut}</span>}
      {state && (
        <span data-testid="cloud-device-state" data-tone={state.tone} className={cn(DEVICE_TAG_CLASS, TAG)}>
          <span aria-hidden className={cn(`size-1.5 shrink-0 rounded-full`, TONE_DOT[state.tone])} />
          {state.label}
        </span>
      )}
    </>
  )
}

// ── Usage ───────────────────────────────────────────────────────────────

const METER_TONE = { neutral: `normal`, warning: `warning`, danger: `danger` } as const

/** The Usage section: Active hours, Disk, Sessions as Meter rows. */
export function CloudDeviceUsage({ view }: { view: CloudDeviceView }) {
  const rows = usageRows(view)
  return (
    <section data-testid="cloud-device-usage">
      <GlassSectionHeader label={COPY.usage} />
      <div className={`${SETTINGS_LIST_CLASS} pt-1`}>
        {rows.map((row) => (
          <div
            key={row.key}
            data-row={row.key}
            className="flex flex-col gap-1.5 px-3 py-2.5 md:flex-row md:items-center md:gap-4"
          >
            <div className="flex min-w-0 flex-1 items-center gap-3">
              <span className="min-w-0 flex-1 truncate text-sm">{row.label}</span>
              <span className="shrink-0 text-xs tabular-nums text-muted-foreground">{row.value}</span>
            </div>
            <Meter
              aria-label={row.label}
              value={Math.round(row.fraction * 100)}
              tone={METER_TONE[row.tone as keyof typeof METER_TONE] ?? `normal`}
              className="h-1 md:w-32 md:shrink-0"
            />
          </div>
        ))}
      </div>
    </section>
  )
}

// ── the limit Alert ─────────────────────────────────────────────────────

/** "Active hours used up · resets {date}" with its actions (null = none):
 *  as the weekly bar (#EXP-2370), `upgrade` opens the pricing page and
 *  `ownAccount` the device's existing add-account flow (`onOwnAccount`: the
 *  person signs their own subscription into the cloud device). */
export function CloudLimitAlert({
  view,
  onOwnAccount,
  session,
}: {
  view: CloudDeviceView
  onOwnAccount?: () => void
  /** At a session (`sessionAlert`): THE weekly Alert's Dock look, and
   *  `ownAccount` = THE session account switch. */
  session?: SwitchSession | null
}) {
  const alert = limitAlert(view)
  if (!alert) return null
  const dock = session !== undefined
  return (
    <Alert data-testid="cloud-device-limit" className={cn(`border-yellow-400/60`, dock && `bg-glass-card-opaque`)}>
      <WarningIcon className="text-yellow-400" />
      <AlertTitle>{alert.title}</AlertTitle>
      <AlertDescription>
        <div className={cn(`flex flex-wrap items-center gap-2`, dock ? `mt-1` : `pt-1`)}>
          {alert.actions.map((action, i) =>
            action.key === `upgrade` ? (
              <Button key={action.key} size={dock ? `xs` : `sm`} variant={i === 0 ? `default` : `outline`} asChild>
                <a href={WEEKLY_USAGE.upgradeUrl} target="_blank" rel="noreferrer" data-action={action.key}>
                  {action.label}
                </a>
              </Button>
            ) : dock && session ? (
              <SessionAccountSwitchButton
                key={action.key}
                session={session}
                label={action.label}
                variant={i === 0 ? `default` : `outline`}
              />
            ) : (
              <Button
                key={action.key}
                size={dock ? `xs` : `sm`}
                variant={i === 0 ? `default` : `outline`}
                data-action={action.key}
                onClick={onOwnAccount}
              >
                {action.label}
              </Button>
            )
          )}
        </div>
      </AlertDescription>
    </Alert>
  )
}

/** A session's Dock-band Alert (`sessionAlert`): the cloud device's limit
 *  wins over the weekly one; `sendDisabled` = an Alert shows. `weekly` =
 *  the weekly Alert node (null = none). */
export function useSessionLimitAlert(
  session: (SwitchSession & { deviceId?: string | null }) | null,
  weekly: ReactNode | null
): { node: ReactNode | null; sendDisabled: boolean } {
  const source = useCloudDeviceSource()
  const view = session?.deviceId ? source.machine(session.deviceId) : null
  const verdict = sessionAlert({ cloud: view, weeklyAlert: weekly !== null })
  const node =
    verdict.alert === `cloud` && view ? (
      <CloudLimitAlert view={view} session={session} />
    ) : verdict.alert === `weekly` ? (
      weekly
    ) : null
  return { node, sendDisabled: verdict.sendDisabled }
}

/** A device row's presence (`devicePresence`): a cloud device that is not
 *  running draws its state badge, never online or offline. */
export function useDevicePresence() {
  const source = useCloudDeviceSource()
  return useCallback(
    (deviceId: string, online: boolean, signedOut = false) => {
      // #EXP-2873: signed out it is offline, and nothing wakes it.
      const view = signedOut ? null : source.machine(deviceId)
      return devicePresence({ online, cloud: view ? { state: view.state, queued: view.queued } : null })
    },
    [source]
  )
}

/** #EXP-2473 (`devicePresence(...).pickable`): a device picker's devices with
 *  a cloud device that is not running counted as online while a send wakes
 *  it (`online` = pickable), its badge label as `wakeLabel` (the row's line,
 *  never Offline). Other devices pass through unchanged. */
export function useWakeableDevices<T extends { deviceId: string; online?: boolean; signedOut?: boolean }>(
  devices: readonly T[] | null | undefined
): Array<T & { wakeLabel?: string }> | null {
  const presenceOf = useDevicePresence()
  return useMemo(() => {
    if (!devices) return null
    return devices.map((device) => {
      const presence = presenceOf(device.deviceId, device.online !== false, device.signedOut)
      return presence.badge ? { ...device, online: presence.pickable, wakeLabel: presence.badge.label } : device
    })
  }, [devices, presenceOf])
}

/** The state badge where a list draws its online dot (tone dot + label). */
export function CloudPresenceBadge({ badge, className }: { badge: { label: string; tone: CloudTone }; className?: string }) {
  return (
    <span
      data-testid="cloud-device-presence"
      data-tone={badge.tone}
      className={cn(`inline-flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground`, className)}
    >
      <span aria-hidden className={cn(`size-1.5 shrink-0 rounded-full`, TONE_DOT[badge.tone])} />
      {badge.label}
    </span>
  )
}

// ── the gear menu ───────────────────────────────────────────────────────

const MENU_ICON = { suspend: SuspendIcon, restart: RestartIcon, reset: ResetIcon, delete: DeleteIcon } as const

/** `menuItems(state)` as Menu rows, then the device settings (last). */
export function cloudMenuEntries(
  view: CloudDeviceView,
  pick: (key: keyof typeof MENU_ICON) => void,
  openSettings?: () => void
): MenuEntry[] {
  const entries: MenuEntry[] = menuItems(view.state).map((item) => ({
    kind: `item` as const,
    id: item.key,
    label: item.label,
    icon: MENU_ICON[item.key as keyof typeof MENU_ICON],
    destructive: item.destructive,
    disabled: !item.enabled,
    "data-testid": `cloud-device-menu-${item.key}`,
    onSelect: () => pick(item.key as keyof typeof MENU_ICON),
  }))
  if (openSettings) {
    entries.push(
      { kind: `separator` },
      { kind: `item`, id: `settings`, label: SIDEBAR_TREE_COPY.deviceSettings, icon: SettingsIcon, onSelect: openSettings }
    )
  }
  return entries
}

type Confirm = `reset` | `delete` | null

/** The device page's gear: the menu, Reset and Delete behind THE Prompt. */
export function CloudDeviceMenu({ view, onSettings }: { view: CloudDeviceView; onSettings: () => void }) {
  const source = useCloudDeviceSource()
  const [confirm, setConfirm] = useState<Confirm>(null)
  const pick = (key: keyof typeof MENU_ICON) => {
    // Deferred past the menu close so the dialog's focus trap wins.
    if (key === `reset` || key === `delete`) setTimeout(() => setConfirm(key), 0)
    else void runAction(source, key)
  }
  return (
    <>
      <Menu
        align="end"
        aria-label={SIDEBAR_TREE_COPY.deviceSettings}
        contentClassName="w-[14rem]"
        entries={cloudMenuEntries(view, pick, onSettings)}
        trigger={
          <HeaderAction aria-label={SIDEBAR_TREE_COPY.deviceSettings} data-testid="device-page-settings">
            <SettingsIcon />
          </HeaderAction>
        }
      />
      <CloudConfirmPrompt confirm={confirm} onClose={() => setConfirm(null)} />
    </>
  )
}

/** Reset and Delete always ask first. */
function CloudConfirmPrompt({ confirm, onClose }: { confirm: Confirm; onClose: () => void }) {
  const source = useCloudDeviceSource()
  const copy =
    confirm === `reset`
      ? { title: COPY.resetTitle, body: COPY.resetBody, confirm: COPY.resetConfirm }
      : { title: COPY.deleteTitle, body: COPY.deleteBody, confirm: COPY.deleteConfirm }
  return (
    <Prompt
      open={confirm !== null}
      onOpenChange={(open) => !open && onClose()}
      title={copy.title}
      body={copy.body}
      data-testid="cloud-device-confirm"
      actions={[
        { label: `Cancel`, role: `cancel` },
        {
          label: copy.confirm,
          role: `destructive`,
          onSelect: () => {
            onClose()
            if (confirm) void runAction(source, confirm)
          },
        },
      ]}
    />
  )
}

/** #EXP-2873 (devices-list.json `signedOut`): the signed-out notice's way to
 *  Reset, behind the same question as the gear's. */
export function CloudResetButton({ view }: { view: CloudDeviceView }) {
  const [asking, setAsking] = useState(false)
  const enabled = menuItems(view.state).some((item) => item.key === `reset` && item.enabled)
  return (
    <>
      <Button size="sm" variant="outline" disabled={!enabled} data-testid="cloud-device-signed-out-reset" onClick={() => setAsking(true)}>
        {COPY.resetConfirm}
      </Button>
      <CloudConfirmPrompt confirm={asking ? `reset` : null} onClose={() => setAsking(false)} />
    </>
  )
}

// ── the create / progress card ──────────────────────────────────────────

const STEP_ICON: Record<ProgressStep[`status`], typeof DoneIcon> = {
  done: DoneIcon,
  running: RunningIcon,
  pending: PendingIcon,
  error: FailedIcon,
}
const STEP_TONE: Record<ProgressStep[`status`], string> = {
  done: `text-emerald-400`,
  running: `text-foreground [&_svg]:animate-spin`,
  pending: `text-muted-foreground`,
  error: `text-destructive`,
}

/** The device-setup block's FIRST section (#EXP-2502: a plain section of
 *  its host's card, never a card of its own; the tier rows are radio
 *  controls, so they keep their outline): create (tier rows + Create cloud
 *  device), the progress of a create/reset, then (#EXP-2372) the first
 *  prompt on the starter repository; nothing once a session ran. */
export function CloudDeviceCard({
  view,
  starter = null,
  teamId = null,
  onFirstPrompt,
}: {
  view: CloudDeviceView | null
  starter?: { remote: string } | null
  teamId?: string | null
  onFirstPrompt?: () => Promise<void> | void
}) {
  const source = useCloudDeviceSource()
  const [tier, setTier] = useState<CloudTier | null>(null)
  const [busy, setBusy] = useState(false)
  const card = createCard(view?.state ?? null, view?.step ?? null, starter !== null)
  if (card === `none`) return null
  const title = (
    <div className="flex items-center gap-2 text-sm font-medium">
      <CloudIcon className="size-4 shrink-0" />
      {COPY.title}
    </div>
  )
  if (card === `firstPrompt` && starter) {
    return (
      <section className="flex flex-col gap-3" data-testid="cloud-device-first-prompt">
        {title}
        {/* #EXP-2502: the starter repository is a plain row of the card (no box
            of its own). */}
        <div className="flex items-center gap-3 py-1">
          <RepositoryIcon className="size-4 shrink-0 text-foreground/70" />
          <span className="min-w-0 flex-1 truncate text-sm" data-testid="cloud-device-starter">
            {starter.remote}
          </span>
        </div>
        <div>
          <Button
            size="sm"
            pending={busy}
            data-testid="cloud-device-first-prompt-button"
            onClick={async () => {
              setBusy(true)
              try {
                await onFirstPrompt?.()
              } finally {
                setBusy(false)
              }
            }}
          >
            {COPY.firstPrompt}
          </Button>
        </div>
      </section>
    )
  }
  if (card === `progress` && view) {
    const progress = createProgress(view)
    return (
      <section className="flex flex-col gap-3" data-testid="cloud-device-progress">
        {title}
        <Progress value={progress.value * 100} aria-label={COPY.title} className="h-1" />
        <Trace>
          {progress.steps.map((step) => (
            <TraceLine
              key={step.key}
              data-step={step.key}
              data-status={step.status}
              status={step.status === `done` ? null : step.status}
              className={step.status === `done` ? `text-foreground` : undefined}
            >
              <TraceIcon className={STEP_TONE[step.status]}>
                {(() => {
                  const Icon = STEP_ICON[step.status]
                  return <Icon />
                })()}
              </TraceIcon>
              <TraceTitle>{step.label}</TraceTitle>
              {step.detail && <TraceDescription>{step.detail}</TraceDescription>}
            </TraceLine>
          ))}
        </Trace>
      </section>
    )
  }
  // Live the plan decides the tier (a create runs on it): its row ticked.
  const plan = source.plan ?? null
  const rows = tierRows(plan ?? tier)
  const picked = rows.find((row) => row.selected)!.key
  return (
    <section className="flex flex-col gap-3" data-testid="cloud-device-create">
      {title}
      <div role="radiogroup" aria-label={COPY.title} className="flex flex-col gap-2">
        {rows.map((row) => (
          <button
            key={row.key}
            type="button"
            role="radio"
            aria-checked={row.selected}
            data-tier={row.key}
            disabled={plan !== null && !row.selected}
            onClick={() => plan === null && setTier(row.key)}
            className={cn(
              `flex items-center gap-3 rounded-md border px-3 py-2 text-left outline-none transition-colors duration-fast focus-visible:ring-[3px] focus-visible:ring-ring/50`,
              row.selected ? `border-foreground/60 bg-glass-active/40` : `border-glass-stroke hover:bg-glass-active/30`
            )}
          >
            <span className="w-4 text-sm font-semibold">{row.label}</span>
            <span className="min-w-0 flex-1 truncate text-sm text-muted-foreground">{row.spec}</span>
            {row.selected && <CheckIcon className="size-4 shrink-0" />}
          </button>
        ))}
      </div>
      <div>
        <Button
          size="sm"
          pending={busy}
          data-testid="cloud-device-create-button"
          onClick={async () => {
            setBusy(true)
            try {
              await runAction(source, `create`, picked, teamId)
            } finally {
              setBusy(false)
            }
          }}
        >
          {COPY.create}
        </Button>
      </div>
    </section>
  )
}

/** The device-setup block's slot: the card while the seam is enabled. The
 *  first prompt opens THE composer (Home) on the starter repository with
 *  the cloud device picked. */
export function CloudDeviceSetupCard() {
  const source = useCloudDeviceSource()
  // No plan and no device: nothing (and no router read).
  if (!source.enabled) return null
  return <EnabledCloudDeviceCard source={source} />
}

function EnabledCloudDeviceCard({ source }: { source: CloudDeviceSource }) {
  const host = useCloudCardHost()
  const navigate = useNavigate()
  const starter = source.starter ?? null
  return (
    <CloudDeviceCard
      view={source.mine}
      starter={starter}
      teamId={host.teamId ?? null}
      onFirstPrompt={async () => {
        if (!starter) return
        await host.beforeFirstPrompt?.()
        void navigate({
          to: `/home`,
          search: { team: starter.teamId, repo: starter.repositoryId, device: starter.machineId },
        })
      }}
    />
  )
}
