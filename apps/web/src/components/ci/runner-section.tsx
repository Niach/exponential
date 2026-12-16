import { useEffect, useMemo, useRef, useState } from "react"
import { useLiveQuery } from "@tanstack/react-db"
import type { SurfaceActionEvent, SurfaceState } from "@exponential_app/eui-react"
import {
  RUNNER_SETTINGS_SPECIMEN,
  RUNNER_SETTINGS_TEST_IDS,
  runnerOnboardingRows,
  type RunnerClient,
} from "@exp/domain-contract/ci-run"
import { useIsMobile } from "@exp/ui"
import { CiSurface } from "@/components/ci/ci-surface"
import { failedAction } from "@/lib/action-error"
import {
  RUNNER_LABELS_PATH,
  RUNNER_EVENTS,
  runnerOnboardingTree,
  runnerSectionTree,
  runnerSettingsAfter,
  runnerSettingsOf,
  type RunnerSettings,
} from "@/lib/ci-run-view"
import { deviceCollection } from "@/lib/collections"
import { listedDevices } from "@/lib/steer-devices"
import { useSession } from "@/hooks/use-session"
import type { Device } from "@/db/schema"
import { trpc } from "@/lib/trpc-client"

// #EXP-1617 / #EXP-1804 (fixtures/runner-settings.json): THE CI runner
// section of a device's settings. One `ci.setRunner` per change (the whole
// settings object); every control disabled for a viewer who is not the
// device's owner.

export function RunnerSectionView({
  client,
  caps,
  kind,
  platform,
  settings,
  owner,
  onChange,
}: {
  client: RunnerClient
  caps: readonly string[]
  kind: string | null | undefined
  platform: string | null | undefined
  settings: RunnerSettings
  owner: boolean
  /** A changed settings object (never called for a refused entry alone). */
  onChange: (next: RunnerSettings) => void
}) {
  const [refused, setRefused] = useState(false)
  const surfaceRef = useRef<SurfaceState | null>(null)
  const tree = useMemo(
    () => runnerSectionTree({ client, caps, kind, platform, settings, owner, refused }),
    [client, caps, kind, platform, settings, owner, refused]
  )
  // The ChipInput's `values` is bound: the stored labels win (a refused or
  // normalized entry is rewritten in the field).
  const labelsKey = settings.labels.join(`,`)
  useEffect(() => {
    surfaceRef.current?.setData(RUNNER_LABELS_PATH, [...settings.labels])
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [labelsKey])
  const onAction = (event: SurfaceActionEvent) => {
    const { settings: next, refused: turnedDown } = runnerSettingsAfter(settings, event.name, event.payload)
    if (event.name === `runner-labels`) {
      setRefused(turnedDown)
      surfaceRef.current?.setData(RUNNER_LABELS_PATH, [...(next ?? settings).labels])
    }
    if (next) onChange(next)
  }
  return (
    <div data-testid={RUNNER_SETTINGS_TEST_IDS.section} className="w-full min-w-0">
      <CiSurface
        surfaceId="runner-settings"
        tree={tree}
        data={{ labels: [...settings.labels] }}
        onAction={onAction}
        surfaceRef={surfaceRef}
      />
    </div>
  )
}

/** The live section inside Device settings (the dialog is the owner's). */
export function RunnerSection({
  device,
  owner,
}: {
  device: { id: string; deviceId: string; kind: string | null; platform: string | null; caps: string[] | null; runner: Partial<RunnerSettings> | null }
  owner: boolean
}) {
  const phone = useIsMobile()
  const stored = useMemo(() => runnerSettingsOf(device.runner), [device.runner])
  // The last write wins locally until the synced row catches up.
  const [pending, setPending] = useState<RunnerSettings | null>(null)
  useEffect(() => setPending(null), [stored])
  const settings = pending ?? stored
  const change = async (next: RunnerSettings) => {
    setPending(next)
    try {
      await trpc.ci.setRunner.mutate({ deviceId: device.deviceId, ...next })
    } catch (error) {
      setPending(null)
      failedAction(`save`, `the CI runner`, error)
    }
  }
  return (
    <RunnerSectionView
      client={phone ? `web-mobile` : `web`}
      caps={device.caps ?? []}
      kind={device.kind}
      platform={device.platform}
      settings={settings}
      owner={owner}
      onChange={(next) => void change(next)}
    />
  )
}

/** #EXP-2175 (runner-settings.json `onboarding`): the device-setup block's
 *  runner switch per own desktop or server device; the same `ci.setRunner`
 *  write as the section's switch. Nothing while there is no such device. */
export function RunnerOnboarding() {
  const { data: session } = useSession()
  const userId = session?.user?.id
  const { data: deviceRows } = useLiveQuery((query) => query.from({ d: deviceCollection }))
  const own = useMemo(
    () => (userId ? listedDevices((deviceRows ?? []) as Device[]).filter((device) => device.userId === userId) : []),
    [deviceRows, userId]
  )
  const [pending, setPending] = useState<Map<string, boolean>>(new Map())
  useEffect(() => setPending(new Map()), [deviceRows])
  const rows = useMemo(
    () =>
      runnerOnboardingRows(
        own.map((device) => ({
          id: device.deviceId,
          label: device.label || device.deviceId,
          kind: device.kind,
          platform: device.platform,
          caps: device.caps,
          runner: pending.has(device.deviceId) ? { enabled: pending.get(device.deviceId) } : device.runner,
        }))
      ),
    [own, pending]
  )
  const tree = useMemo(() => runnerOnboardingTree(rows), [rows])
  if (rows.length === 0) return null
  const onAction = (event: SurfaceActionEvent) => {
    const deviceId = event.context.deviceId
    const checked = (event.payload as { checked?: unknown } | undefined)?.checked
    if (event.name !== RUNNER_EVENTS.enabled || typeof deviceId !== `string` || typeof checked !== `boolean`) return
    const device = own.find((row) => row.deviceId === deviceId)
    if (!device) return
    setPending((map) => new Map(map).set(deviceId, checked))
    const next = { ...runnerSettingsOf(device.runner), enabled: checked }
    trpc.ci.setRunner.mutate({ deviceId, ...next }).catch((error: unknown) => {
      setPending((map) => {
        const copy = new Map(map)
        copy.delete(deviceId)
        return copy
      })
      failedAction(`save`, `the CI runner`, error)
    })
  }
  return (
    <div data-testid="runner-onboarding" className="w-full min-w-0">
      <CiSurface surfaceId="runner-onboarding" tree={tree} onAction={onAction} />
    </div>
  )
}

/** DEV-ONLY `?dev=runner-settings`: the section over the fixture's
 *  specimen, no server. */
export function RunnerSettingsSpecimen() {
  const s = RUNNER_SETTINGS_SPECIMEN
  const [settings, setSettings] = useState<RunnerSettings>(() => runnerSettingsOf(s.device.runner))
  return (
    <div className="flex w-full min-w-0 flex-col gap-6">
      <RunnerSectionView
        client={s.client as RunnerClient}
        caps={s.device.caps}
        kind={s.device.kind}
        platform={s.device.platform}
        settings={settings}
        owner={s.owner}
        onChange={setSettings}
      />
      {/* #EXP-2816: a device that can't run CI = the one muted line. */}
      <RunnerSectionView
        client={s.client as RunnerClient}
        caps={s.unsupported.caps}
        kind={s.unsupported.kind}
        platform={s.unsupported.platform}
        settings={runnerSettingsOf(null)}
        owner={s.owner}
        onChange={() => {}}
      />
    </div>
  )
}
