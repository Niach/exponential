import { useMemo, useState } from "react"
import {
  deviceRows,
  primaryLabel,
  TEAM_SETUP_COPY,
  type SetupDevice,
  type SetupEntry,
  type SetupDeviceRow,
} from "@exp/domain-contract/team-setup"
import { DEVICE_SANDBOX_COPY, sandboxDoctorState, type SandboxBadge as SandboxBadgeKind } from "@exp/domain-contract/device-sandbox"
import {
  getDeviceIcon,
  GlassGroup,
  SkeletonRows,
  Switch,
  useIsMobile,
} from "@exp/ui"
import type { NestedNode } from "@exponential_app/eui"
import { CiSurface } from "@/components/ci/ci-surface"
import { AgentLoginDialogHost } from "@/components/agent-login-dialog"
import {
  DeviceSetup,
  DeviceStatusLine,
  OwnDevicesList,
  useOwnDevices,
} from "@/components/device-setup"
import { sandboxBadgeNode, shareNeedsSandboxConfirm } from "@/components/devices/device-sandbox"
import { CloudCardHostProvider, type CloudCardHost } from "@/components/devices/cloud-device"
import { invalidateSessionCache } from "@/lib/auth/client"
import { PlanStepSeam } from "@/components/onboarding/plan-step"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { fillPromptTemplate } from "@/lib/prompts"
import { deviceIsOnline, type SteerDevice } from "@/lib/steer-devices"
import { trpc } from "@/lib/trpc-client"
import { StepBody, StepCard, StepNav } from "@/components/onboarding/step-card"

const COPY = TEAM_SETUP_COPY.devices

// #EXP-2502 (one card level): the sandbox notice is an inline row of the
// step card (the info glyph, the title over the muted body), never a framed
// box of its own (desktop `team_setup.rs` draws the same tree).
const SANDBOX_ALERT: NestedNode = {
  id: `team-setup-sandbox-alert`,
  component: `Box`,
  style: { display: `flex`, flexDirection: `row`, alignItems: `flex-start`, gap: `$spacing.sm` },
  children: [
    { id: `team-setup-sandbox-icon`, component: `Icon`, props: { name: `ui-info`, size: `sm`, tone: `info` } },
    {
      id: `team-setup-sandbox-body`,
      component: `Box`,
      style: { display: `flex`, flexDirection: `column`, gap: `$spacing.xxs`, flexGrow: 1, minWidth: 0 },
      children: [
        { id: `team-setup-sandbox-title`, component: `Text`, props: { text: COPY.sandboxTitle, variant: `label` } },
        { id: `team-setup-sandbox-message`, component: `Text`, props: { text: COPY.sandboxBody, variant: `muted` } },
      ],
    },
  ],
}

/** #EXP-2349 (team-setup.json DEVICES): the row's sandbox badge = the
 *  catalog Badge, `outline`, no colour of its own: the shield when
 *  sandboxed, the `ui-warning` concept for full access / unavailable; one
 *  line, never truncating: under the device name on phones, after it (the
 *  name truncating first) on wide layouts. */
export function setupBadgeNode(deviceId: string, badge: SandboxBadgeKind): NestedNode {
  return sandboxBadgeNode(`team-setup-badge-${deviceId}`, DEVICE_SANDBOX_COPY.badge[badge], badge === `sandboxed` ? `shield-check` : `ui-warning`)
}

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
  const devices = useOwnDevices()
  const phone = useIsMobile()
  const [ticked, setTicked] = useState<string[] | null>(null)
  const [saving, setSaving] = useState(false)
  const origin = typeof window === `undefined` ? `https://app.exponential.at` : window.location.origin
  // #EXP-2372: the cloud device's starter team is this team; its first
  // prompt leaves the wizard, so it stamps onboarding complete first (as
  // the done step's open does).
  const cloudHost = useMemo<CloudCardHost>(
    () => ({
      teamId,
      beforeFirstPrompt: async () => {
        await trpc.onboarding.complete.mutate().catch(() => {})
        invalidateSessionCache()
      },
    }),
    [teamId]
  )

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
      <StepCard title={COPY.title} testId="onboarding-devices-step">
        <StepBody>
          {devices === null ? (
            <SkeletonRows rowHeight={56} dot={false} />
          ) : (
            <>
              <CloudCardHostProvider host={cloudHost}>
                <PlanStepSeam />
                <DeviceSetup origin={origin} />
              </CloudCardHostProvider>
              <OwnDevicesList devices={devices} />
            </>
          )}
        </StepBody>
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
      title={fillPromptTemplate(COPY.shareTitle, { team: teamName })}
      testId="onboarding-devices-step"
    >
      <StepBody>
        {rows.length === 0 ? (
          <p className="text-sm text-muted-foreground">{COPY.none}</p>
        ) : (
          // #EXP-2502: the step card's rows, hairline-divided (no group frame).
          <GlassGroup bare>
            {rows.map((row) => {
              const device = byId.get(row.deviceId)
              if (!device) return null
              const KindIcon = getDeviceIcon(device)
              const id = `team-setup-device-${row.deviceId}`
              return (
                <div key={row.deviceId} className="flex items-center gap-3 px-4 py-2.5">
                  <KindIcon className="size-4 shrink-0 text-foreground/70" />
                  <label htmlFor={id} className="min-w-0 flex-1 cursor-pointer">
                    {/* The badge never truncates. Phones: on its own line under the
                        full name (never truncated), every row alike. Wide: after the name, which truncates first. */}
                    <div className={phone ? `flex min-w-0 flex-col items-start gap-1` : `flex min-w-0 items-center gap-2`}>
                      <div className={`min-w-0 text-sm font-medium ${phone ? `break-words` : `truncate`}`}>{device.deviceLabel || device.deviceId}</div>
                      {row.badge && (
                        // A surface is an inline-size container (no intrinsic width of
                        // its own): lifted here so the wrapper hugs the Badge (`!`: the
                        // surface's own unlayered sheet outranks the utilities layer).
                        <div
                          className="w-max shrink-0 [&_.xui-container]:w-max! [&_.xui-container]:[container-type:normal]!"
                          data-testid="team-setup-device-badge"
                          data-badge={row.badge}
                        >
                          <CiSurface surfaceId={`team-setup-badge-${row.deviceId}`} tree={setupBadgeNode(row.deviceId, row.badge)} />
                        </div>
                      )}
                    </div>
                    <DeviceStatusLine online={deviceIsOnline(device)} lastSeenAt={device.lastSeenAt} deviceId={device.deviceId} signedOut={device.signedOut} />
                  </label>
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
          <div data-testid="team-setup-sandbox">
            <CiSurface surfaceId="team-setup-sandbox" tree={SANDBOX_ALERT} />
          </div>
        )}
      </StepBody>
      <StepNav
        onBack={onBack}
        onSkip={onSkip}
        busy={saving}
        primary={{ label: primaryLabel(`devices`, newlyShared.length), onClick: () => void handleShare() }}
      />
    </StepCard>
  )
}
