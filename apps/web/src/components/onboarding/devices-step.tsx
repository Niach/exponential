import { useMemo, useState } from "react"
import {
  deviceRows,
  primaryLabel,
  TEAM_SETUP_COPY,
  type SetupDevice,
  type SetupEntry,
  type SetupDeviceRow,
} from "@exp/domain-contract/team-setup"
import { sandboxDoctorState, type SandboxBadge as SandboxBadgeKind } from "@exp/domain-contract/device-sandbox"
import {
  Alert,
  AlertDescription,
  AlertTitle,
  conceptIcon,
  getDeviceIcon,
  GlassGroup,
  SkeletonRows,
  Switch,
} from "@exp/ui"
import { AgentLoginDialogHost } from "@/components/agent-login-dialog"
import {
  DeviceSetup,
  DeviceStatusLine,
  OwnDevicesList,
  useOwnDevices,
} from "@/components/device-setup"
import { SandboxBadge, shareNeedsSandboxConfirm } from "@/components/devices/device-sandbox"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { fillPromptTemplate } from "@/lib/prompts"
import { deviceIsOnline, type SteerDevice } from "@/lib/steer-devices"
import { trpc } from "@/lib/trpc-client"
import { StepCard, StepNav } from "@/components/onboarding/step-card"

const DevicesIcon = conceptIcon(`nav-devices`)
const InfoIcon = conceptIcon(`ui-info`)
const COPY = TEAM_SETUP_COPY.devices

export type SharedDevice = { label: string; badge: SandboxBadgeKind | null }

/** A synced own device as the step's rules read it: `sandbox_decided_at` is
 *  server-only, so "never decided" = no team shared yet and the sandbox off
 *  (device-sandbox `shareNeedsSandboxConfirm`). */
export function setupDeviceOf(device: SteerDevice): SetupDevice {
  return {
    deviceId: device.deviceId,
    label: device.deviceLabel || device.deviceId,
    kind: device.kind ?? `desktop`,
    platform: device.platform ?? null,
    online: deviceIsOnline(device),
    sharedTeamIds: device.sharedTeamIds ?? [],
    sandbox: Boolean(device.sandbox),
    sandboxDecided: !shareNeedsSandboxConfirm(device, true),
    sandboxReady: sandboxDoctorState(device.doctor) === `ok`,
  }
}

// The DEVICES step (team-setup.json). With own servers (every entry): one
// row per server (`deviceRows`: servers only, online first; checked = shared
// with this team, or newTeam's copy-from source), the sandbox badge for the
// state after the share, the sandbox Alert while one is ticked; the primary
// shares the newly ticked and unshares the unticked (devices.setShared).
// Without (first and join): the EXP-725 device-setup block, the same one the
// Add device dialog renders, plus the person's own machines. Skippable.
export function DevicesStep({
  teamId,
  teamName,
  entry,
  sourceTeamId,
  onBack,
  onSkip,
  onDone,
}: {
  teamId: string
  teamName: string
  entry: SetupEntry
  /** newTeam's copy-from source (pre-ticks its shared servers). */
  sourceTeamId: string | null
  onBack?: () => void
  onSkip: () => void
  onDone: (shared: SharedDevice[]) => void
}) {
  const devices = useOwnDevices(teamId)
  const [ticked, setTicked] = useState<string[] | null>(null)
  const [saving, setSaving] = useState(false)
  const origin = typeof window === `undefined` ? `https://app.exponential.at` : window.location.origin

  const byId = useMemo(() => new Map((devices ?? []).map((d) => [d.deviceId, d])), [devices])
  const rows = useMemo<SetupDeviceRow[]>(
    () =>
      deviceRows({
        teamId,
        sourceTeamId: entry === `newTeam` ? sourceTeamId : null,
        devices: (devices ?? []).map(setupDeviceOf),
        ticked,
      }),
    [devices, teamId, entry, sourceTeamId, ticked]
  )
  const sharedWithTeam = (id: string) => byId.get(id)?.sharedTeamIds?.includes(teamId) ?? false
  const newlyShared = rows.filter((row) => row.checked && !sharedWithTeam(row.deviceId))
  const anyTicked = rows.some((row) => row.checked)

  const setRow = (id: string, shared: boolean) => {
    const next = new Set(ticked ?? rows.filter((row) => row.checked).map((row) => row.deviceId))
    if (shared) next.add(id)
    else next.delete(id)
    setTicked(rows.map((row) => row.deviceId).filter((rowId) => next.has(rowId)))
  }

  const handleShare = async () => {
    setSaving(true)
    const shared: SharedDevice[] = []
    for (const row of rows) {
      if (row.checked === sharedWithTeam(row.deviceId)) continue
      try {
        await trpc.devices.setShared.mutate({ deviceId: row.deviceId, teamId, shared: row.checked }, SKIP_ERROR_TOAST)
        const device = byId.get(row.deviceId)
        if (row.checked && device) shared.push({ label: device.deviceLabel || device.deviceId, badge: row.badge })
      } catch (err) {
        failedAction(`update`, `sharing`, err)
        setSaving(false)
        return
      }
    }
    onDone(shared)
  }

  // first and join without an own server: the device-setup block.
  const setupBlock = devices !== null && rows.length === 0 && entry !== `newTeam`

  if (devices === null || setupBlock) {
    return (
      <StepCard icon={DevicesIcon} title={COPY.title} testId="onboarding-devices-step">
        <div className="space-y-4 p-6 max-md:p-4">
          {devices === null ? (
            <SkeletonRows rowHeight={56} dot={false} />
          ) : (
            <>
              <DeviceSetup origin={origin} />
              <OwnDevicesList devices={devices} />
            </>
          )}
        </div>
        <StepNav
          onBack={onBack}
          onSkip={onSkip}
          primary={{ label: primaryLabel(`devices`, 0), onClick: () => onDone([]) }}
        />
        <AgentLoginDialogHost />
      </StepCard>
    )
  }

  return (
    <StepCard
      icon={DevicesIcon}
      title={fillPromptTemplate(COPY.shareTitle, { team: teamName })}
      testId="onboarding-devices-step"
    >
      <div className="space-y-4 p-6 max-md:p-4">
        {rows.length === 0 ? (
          <p className="text-sm text-muted-foreground">{COPY.none}</p>
        ) : (
          <GlassGroup>
            {rows.map((row) => {
              const device = byId.get(row.deviceId)
              if (!device) return null
              const KindIcon = getDeviceIcon(device)
              const id = `team-setup-device-${row.deviceId}`
              return (
                <div key={row.deviceId} className="flex items-center gap-3 px-4 py-2.5">
                  <KindIcon className="size-4 shrink-0 text-foreground/70" />
                  <label htmlFor={id} className="min-w-0 flex-1 cursor-pointer">
                    <div className="truncate text-sm font-medium">{device.deviceLabel || device.deviceId}</div>
                    <DeviceStatusLine online={deviceIsOnline(device)} lastSeenAt={device.lastSeenAt} />
                  </label>
                  <SandboxBadge
                    badge={row.badge ? { badge: row.badge, tone: row.badge === `sandboxed` ? `neutral` : `warning` } : null}
                  />
                  <Switch
                    id={id}
                    data-testid={id}
                    checked={row.checked}
                    disabled={saving}
                    onCheckedChange={(next) => setRow(row.deviceId, next)}
                  />
                </div>
              )
            })}
          </GlassGroup>
        )}
        {anyTicked && (
          <Alert data-testid="team-setup-sandbox">
            <InfoIcon />
            <AlertTitle>{COPY.sandboxTitle}</AlertTitle>
            <AlertDescription>{COPY.sandboxBody}</AlertDescription>
          </Alert>
        )}
      </div>
      <StepNav
        onBack={onBack}
        onSkip={onSkip}
        busy={saving}
        primary={{ label: primaryLabel(`devices`, newlyShared.length), onClick: () => void handleShare() }}
      />
    </StepCard>
  )
}
