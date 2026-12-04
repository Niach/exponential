// #EXP-2369 (cloud-device.json THE DEVICE PAGE + THE CREATE CARD): the cloud
// device's pieces on web — the create/progress card that leads the
// device-setup block, the device page's tier + state badges, its Usage rows,
// the gear menu (Reset and Delete confirm) and the "Active hours used up"
// Alert. Every piece reads ONE view through THE seam (`CloudDeviceSource`):
// live it has no data until the cloud_devices shape lands (#EXP-2363), so
// nothing shows; the `?dev=cloud-device` specimen feeds it the fixture's
// `specimen` views. Mirrors: desktop crates/ui, iOS + Android CloudDevice UI.
import { createContext, useContext, useState, type ReactNode } from "react"
import {
  Alert,
  AlertDescription,
  AlertTitle,
  Button,
  cn,
  conceptIcon,
  GlassRow,
  GlassSectionHeader,
  HeaderAction,
  Menu,
  MenuPanel,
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
  CLOUD_DEVICE,
  CLOUD_DEVICE_COPY as COPY,
  CLOUD_SPECIMEN,
  CLOUD_TIERS,
  createCard,
  createProgress,
  limitAlert,
  menuItems,
  stateBadge,
  tierRows,
  usageRows,
  type CloudDeviceView,
  type CloudTier,
  type CloudTone,
  type ProgressStep,
} from "@exp/domain-contract/cloud-device"
import { failedAction } from "@/lib/action-error"
import { SIDEBAR_TREE_COPY } from "@exp/domain-contract/sidebar-tree"
import { DEVICE_TAG_CLASS } from "@/components/devices/device-sandbox"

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

// ── THE seam ────────────────────────────────────────────────────────────

/** What a person can do to their cloud device (+ the Alert's two). */
export type CloudSeamAction = `create` | `suspend` | `restart` | `reset` | `delete` | `upgrade` | `ownAccount`

export interface CloudDeviceSource {
  /** The person's own cloud device (null = none: the card offers create). */
  mine: CloudDeviceView | null
  /** A cloud device's view by its devices row (null = no data). */
  view: (deviceId: string) => CloudDeviceView | null
  /** False = the create card stays hidden (live until #EXP-2363). */
  enabled: boolean
  act: (action: CloudSeamAction, tier?: CloudTier) => Promise<void>
}

/** Live until the cloud_devices shape + router (#EXP-2363): no data, and an
 *  action has nothing to call. */
export const LIVE_CLOUD_SOURCE: CloudDeviceSource = {
  mine: null,
  view: () => null,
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

const VERB: Record<CloudSeamAction, string> = {
  create: `create`,
  suspend: `suspend`,
  restart: `restart`,
  reset: `reset`,
  delete: `delete`,
  upgrade: `upgrade`,
  ownAccount: `switch`,
}

/** Runs an action through the seam; a failure is THE failed-action toast. */
async function runAction(source: CloudDeviceSource, action: CloudSeamAction, tier?: CloudTier) {
  try {
    await source.act(action, tier)
  } catch (error) {
    failedAction(VERB[action], `the cloud device`, error, { retry: () => void runAction(source, action, tier) })
  }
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

/** The header's tier badge ("S") + state badge ("Running"). */
export function CloudDeviceBadges({ view }: { view: CloudDeviceView }) {
  const state = stateBadge(view.state, view.queued)
  return (
    <>
      <span data-testid="cloud-device-tier" className={cn(DEVICE_TAG_CLASS, TAG, `font-medium text-foreground`)}>
        {CLOUD_TIERS[view.tier].label}
      </span>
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

/** "Active hours used up · resets {date}" with its actions (null = none). */
export function CloudLimitAlert({ view }: { view: CloudDeviceView }) {
  const source = useCloudDeviceSource()
  const alert = limitAlert(view)
  if (!alert) return null
  return (
    <Alert data-testid="cloud-device-limit" className="border-yellow-400/60">
      <WarningIcon className="text-yellow-400" />
      <AlertTitle>{alert.title}</AlertTitle>
      <AlertDescription>
        <div className="flex flex-wrap gap-2 pt-1">
          {alert.actions.map((action, i) => (
            <Button
              key={action.key}
              size="sm"
              variant={i === 0 ? `default` : `outline`}
              onClick={() => void runAction(source, action.key as CloudSeamAction)}
            >
              {action.label}
            </Button>
          ))}
        </div>
      </AlertDescription>
    </Alert>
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
  const copy =
    confirm === `reset`
      ? { title: COPY.resetTitle, body: COPY.resetBody, confirm: COPY.resetConfirm }
      : { title: COPY.deleteTitle, body: COPY.deleteBody, confirm: COPY.deleteConfirm }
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
      <Prompt
        open={confirm !== null}
        onOpenChange={(open) => !open && setConfirm(null)}
        title={copy.title}
        body={copy.body}
        data-testid="cloud-device-confirm"
        actions={[
          { label: `Cancel`, role: `cancel` },
          {
            label: copy.confirm,
            role: `destructive`,
            onSelect: () => {
              const action = confirm
              setConfirm(null)
              if (action) void runAction(source, action)
            },
          },
        ]}
      />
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

/** The device-setup block's FIRST card: create (tier rows + Create cloud
 *  device) or the progress of a create/reset; nothing once it runs. */
export function CloudDeviceCard({ view }: { view: CloudDeviceView | null }) {
  const source = useCloudDeviceSource()
  const [tier, setTier] = useState<CloudTier | null>(null)
  const [busy, setBusy] = useState(false)
  const card = createCard(view?.state ?? null, view?.step ?? null)
  if (card === `none`) return null
  const title = (
    <div className="flex items-center gap-2 text-sm font-medium">
      <CloudIcon className="size-4 shrink-0" />
      {COPY.title}
    </div>
  )
  if (card === `progress` && view) {
    const progress = createProgress(view)
    return (
      <GlassRow className="flex-col items-stretch gap-3" data-testid="cloud-device-progress">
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
      </GlassRow>
    )
  }
  const rows = tierRows(tier)
  const picked = rows.find((row) => row.selected)!.key
  return (
    <GlassRow className="flex-col items-stretch gap-3" data-testid="cloud-device-create">
      {title}
      <div role="radiogroup" aria-label={COPY.title} className="flex flex-col gap-2">
        {rows.map((row) => (
          <button
            key={row.key}
            type="button"
            role="radio"
            aria-checked={row.selected}
            data-tier={row.key}
            onClick={() => setTier(row.key)}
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
              await runAction(source, `create`, picked)
            } finally {
              setBusy(false)
            }
          }}
        >
          {COPY.create}
        </Button>
      </div>
    </GlassRow>
  )
}

/** The device-setup block's slot: the card while the seam is enabled. */
export function CloudDeviceSetupCard() {
  const source = useCloudDeviceSource()
  if (!source.enabled) return null
  return <CloudDeviceCard view={source.mine} />
}

// ── the specimen ────────────────────────────────────────────────────────

const SPECIMEN_SOURCE: CloudDeviceSource = {
  mine: null,
  view: (id) => CLOUD_SPECIMEN[id as keyof typeof CLOUD_SPECIMEN] ?? null,
  enabled: true,
  act: async () => {
    throw new Error(COPY.title)
  },
}

/** The device page's top for a view: the heading, the Alert, Usage. */
function SpecimenPage({ view, menuOpen }: { view: CloudDeviceView; menuOpen?: boolean }) {
  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div className="flex min-w-0 items-center gap-3">
        <CloudIcon aria-hidden className="size-6 shrink-0 text-muted-foreground" />
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1">
          <h1 className="min-w-0 truncate text-2xl font-bold">{COPY.title}</h1>
          <CloudDeviceBadges view={view} />
          <span className="shrink-0 text-xs text-muted-foreground">v0.14.22</span>
        </div>
        <HeaderAction aria-label={SIDEBAR_TREE_COPY.deviceSettings}>
          <SettingsIcon />
        </HeaderAction>
      </div>
      {menuOpen && (
        <div className="flex justify-end">
          <MenuPanel className="w-[14rem]" entries={cloudMenuEntries(view, () => {}, () => {})} />
        </div>
      )}
      <CloudLimitAlert view={view} />
      <CloudDeviceUsage view={view} />
    </div>
  )
}

/** DEV-ONLY `?dev=cloud-device` (the view catalog's `cloud-device`): the
 *  fixture's `specimen` views through the seam — the create, progress and
 *  queued cards, the device page with its menu, the limit. */
export function CloudDeviceSpecimen() {
  const s = CLOUD_SPECIMEN
  const caption = (text: string) => <p className="px-1 pb-1 text-xs text-muted-foreground">{text}</p>
  return (
    <CloudDeviceSourceProvider source={SPECIMEN_SOURCE}>
      <div data-testid="cloud-device-specimen" className="mx-auto grid max-w-5xl grid-cols-1 gap-6 md:grid-cols-2">
        <div className="flex min-w-0 flex-col gap-2">
          {caption(CLOUD_DEVICE.cardCases[0]!.name)}
          <CloudDeviceCard view={s.create} />
          {caption(CLOUD_DEVICE.progressCases.find((c) => c.step === s.progress?.step && !c.queued)?.name ?? ``)}
          <CloudDeviceCard view={s.progress} />
          {caption(CLOUD_DEVICE.progressCases.find((c) => c.queued)?.name ?? ``)}
          <CloudDeviceCard view={s.queued} />
        </div>
        <div className="flex min-w-0 flex-col gap-6">
          {s.page && <SpecimenPage view={s.page} menuOpen />}
          {s.limit && <SpecimenPage view={s.limit} />}
        </div>
      </div>
    </CloudDeviceSourceProvider>
  )
}
