import { useEffect, useMemo, useState } from "react"
import { eq, useLiveQuery } from "@tanstack/react-db"
import type { SurfaceActionEvent } from "@exponential_app/eui-react"
import {
  DEVICE_MODELS_CAP,
  DEVICE_MODELS_TEST_IDS,
  deviceModelsView,
  type DeviceModelPeer,
  type DeviceModelRemoteAction,
  type DeviceModels,
  type DeviceModelsContext,
} from "@exp/domain-contract/device-models"
import { Prompt } from "@exp/ui"
import { CiSurface } from "@/components/ci/ci-surface"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import {
  deviceModelsEventAction,
  deviceModelsTree,
  ownModelPeers,
  withPrivateModels,
  type PeerSourceRow,
  type PrivateModelsAnswer,
} from "@/lib/device-models-view"
import { deviceCollection } from "@/lib/collections"
import { listedDevices } from "@/lib/steer-devices"
import { useNow } from "@/hooks/use-now"
import { promptActions, WEB_PROMPTS } from "@/lib/prompts"
import { trpc } from "@/lib/trpc-client"

// #EXP-2248 (fixtures/device-models.json): THE Models section of a device's
// settings, after the CI runner section. The web is never the device
// itself (ctx.local false): every action queues a `devices.modelCommand`,
// the device runs it and re-reports through the synced row. Remove asks
// `copy.removeConfirm` first; a refused command = the error toast.

export function DeviceModelsSectionView({
  models,
  ctx,
  onCommand,
}: {
  models: DeviceModels | null
  ctx: DeviceModelsContext
  onCommand: (action: DeviceModelRemoteAction, modelId: string, fromDeviceId?: string) => void
}) {
  const view = useMemo(() => deviceModelsView(models, ctx), [models, ctx])
  const tree = useMemo(() => (view ? deviceModelsTree(view) : null), [view])
  const [confirm, setConfirm] = useState<{ modelId: string; name: string } | null>(null)
  if (!view || !tree) return null
  const onAction = (event: SurfaceActionEvent) => {
    const picked = deviceModelsEventAction(event)
    if (!picked) return
    if (picked.action === `remove`) {
      const item = models?.items.find((entry) => entry.id === picked.modelId)
      setConfirm({ modelId: picked.modelId, name: item?.name ?? picked.modelId })
      return
    }
    onCommand(picked.action, picked.modelId, picked.fromDeviceId)
  }
  const removeCopy = WEB_PROMPTS.removeModel(confirm?.name ?? ``)
  return (
    <div data-testid={DEVICE_MODELS_TEST_IDS.section} className="w-full min-w-0">
      <CiSurface surfaceId="device-models" tree={tree} onAction={onAction} />
      <Prompt
        open={confirm !== null}
        onOpenChange={(next) => {
          if (!next) setConfirm(null)
        }}
        title={removeCopy.title}
        body={removeCopy.body}
        actions={promptActions(removeCopy, {
          remove: {
            onSelect: () => {
              if (confirm) onCommand(`remove`, confirm.modelId)
              setConfirm(null)
            },
          },
        })}
      />
    </div>
  )
}

/** How often an open owner view re-reads its private models (they never
 *  sync: a pull's progress arrives through the device's next report). */
const PRIVATE_MODELS_REFRESH_MS = 15_000

/** #EXP-2302 (device-models.json STORAGE + PEERS): for a device the viewer
 *  OWNS, its report with the private `ui` items put back (from
 *  `devices.privateModels`) and ctx.peers = the viewer's other own devices.
 *  A teammate's device: the synced report as is, no peers, no fetch. */
export function useOwnerModels({
  active,
  device,
  viewerId,
}: {
  active: boolean
  device: { deviceId: string; userId: string; models: DeviceModels | null } | null
  viewerId: string | null | undefined
}): { models: DeviceModels | null; peers: DeviceModelPeer[] } {
  const owned = !!device && !!viewerId && device.userId === viewerId
  const { data: ownData } = useLiveQuery(
    (query) =>
      active && owned && viewerId ? query.from({ d: deviceCollection }).where(({ d }) => eq(d.userId, viewerId)) : undefined
  )
  // The owner's machines as every device list shows them (no member spaces).
  const ownRows = useMemo(() => listedDevices((ownData ?? []) as PeerSourceRow[]), [ownData])
  // Re-read whenever one of the owner's synced reports moves, and on a timer.
  const signature = useMemo(
    () => ((ownRows ?? []) as PeerSourceRow[]).map((row) => `${row.deviceId}:${JSON.stringify(row.models ?? null)}`).join(`|`),
    [ownRows]
  )
  const [answer, setAnswer] = useState<PrivateModelsAnswer | null>(null)
  const [tick, setTick] = useState(0)
  useEffect(() => {
    if (!active || !owned) return
    const timer = setInterval(() => setTick((n) => n + 1), PRIVATE_MODELS_REFRESH_MS)
    return () => clearInterval(timer)
  }, [active, owned])
  useEffect(() => {
    if (!active || !owned) {
      setAnswer(null)
      return
    }
    let live = true
    trpc.devices.privateModels
      .query(undefined, SKIP_ERROR_TOAST)
      .then((next) => {
        if (live) setAnswer(next as PrivateModelsAnswer)
      })
      .catch(() => {})
    return () => {
      live = false
    }
  }, [active, owned, signature, tick])
  const now = useNow(30_000)
  return useMemo(() => {
    if (!device || !owned || !viewerId) return { models: device?.models ?? null, peers: [] }
    const items = answer?.devices.find((d) => d.deviceId === device.deviceId)?.items
    return {
      models: withPrivateModels(device.models, items),
      peers: ownModelPeers((ownRows ?? []) as PeerSourceRow[], device, viewerId, answer, now),
    }
  }, [device, owned, viewerId, answer, ownRows, now])
}

/** The live section inside Device settings (the dialog is the owner's).
 *  `models` = the report with the private items put back for an owner
 *  (`useOwnerModels`); `peers` = the owner's other devices (none for a
 *  teammate's device). */
export function DeviceModelsSection({
  device,
  owner,
  online,
  peers,
}: {
  device: { deviceId: string; label: string; caps: string[] | null; models: DeviceModels | null }
  owner: boolean
  online: boolean
  peers?: DeviceModelPeer[]
}) {
  const capable = (device.caps ?? []).includes(DEVICE_MODELS_CAP)
  const ctx = useMemo<DeviceModelsContext>(
    () => ({ local: false, owner, online, capable, device: device.label || device.deviceId, ...(owner && peers ? { peers } : {}) }),
    [owner, online, capable, device.label, device.deviceId, peers]
  )
  const command = (action: DeviceModelRemoteAction, modelId: string, fromDeviceId?: string) => {
    trpc.devices.modelCommand
      .mutate({ deviceId: device.deviceId, action, modelId, ...(fromDeviceId ? { fromDeviceId } : {}) }, SKIP_ERROR_TOAST)
      .catch((error: unknown) => {
        failedAction(action, `the model`, error, { retry: () => command(action, modelId, fromDeviceId) })
      })
  }
  return <DeviceModelsSectionView models={device.models} ctx={ctx} onCommand={command} />
}
