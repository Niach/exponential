import { useMemo, useState } from "react"
import type { SurfaceActionEvent } from "@exponential_app/eui-react"
import {
  DEVICE_MODELS_CAP,
  DEVICE_MODELS_TEST_IDS,
  deviceModelsView,
  type DeviceModelRemoteAction,
  type DeviceModels,
  type DeviceModelsContext,
} from "@exp/domain-contract/device-models"
import { Prompt } from "@exp/ui"
import { CiSurface } from "@/components/ci/ci-surface"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { deviceModelsEventAction, deviceModelsTree } from "@/lib/device-models-view"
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
  onCommand: (action: DeviceModelRemoteAction, modelId: string) => void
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
    onCommand(picked.action, picked.modelId)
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

/** The live section inside Device settings (the dialog is the owner's). */
export function DeviceModelsSection({
  device,
  owner,
  online,
}: {
  device: { deviceId: string; label: string; caps: string[] | null; models: DeviceModels | null }
  owner: boolean
  online: boolean
}) {
  const capable = (device.caps ?? []).includes(DEVICE_MODELS_CAP)
  const ctx = useMemo<DeviceModelsContext>(
    () => ({ local: false, owner, online, capable, device: device.label || device.deviceId }),
    [owner, online, capable, device.label, device.deviceId]
  )
  const command = (action: DeviceModelRemoteAction, modelId: string) => {
    trpc.devices.modelCommand.mutate({ deviceId: device.deviceId, action, modelId }, SKIP_ERROR_TOAST).catch((error: unknown) => {
      failedAction(action, `the model`, error, { retry: () => command(action, modelId) })
    })
  }
  return <DeviceModelsSectionView models={device.models} ctx={ctx} onCommand={command} />
}
