// #EXP-1703: the offline banner's "Move" (session-card.json `bannerActions`):
// THE device picker (`@exp/ui` DevicePicker) behind a button, the rows and
// refusals of `lib/session-device-move.ts` (session-device-move.json ×4), a
// pick = `sessions.send({ sessionId, deviceId })` (the server's move).
import { useWakeableDevices } from "@/components/devices/cloud-device"
import { useMemo, useState } from "react"
import { Button, conceptIcon, DevicePicker, type DevicePickerDevice } from "@exp/ui"
import { useSession } from "@/hooks/use-session"
import { useSessionOwnDevices } from "@/hooks/use-chat-teams"
import { useSteerDevices } from "@/hooks/use-steer-devices"
import { DeviceSandboxBadge, type SandboxDeviceInput } from "@/components/devices/device-sandbox"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { canSteerSession } from "@/lib/session-account-switch"
import {
  deviceMoveBlockedReason,
  deviceMovePick,
  deviceMoveVisible,
  PICKER_TITLE,
  sessionDeviceMoveRows,
} from "@/lib/session-device-move"
import type { SessionRow } from "@/lib/session-tree"
import { trpc } from "@/lib/trpc-client"
import type { ContextPick } from "@/components/composer-context-row"

const MoveIcon = conceptIcon(`ui-swap`)

/** The server's move; a refusal = `Couldn't move the session`. */
export async function requestDeviceMove(sessionId: string, deviceId: string): Promise<void> {
  try {
    await trpc.sessions.send.mutate({ sessionId, deviceId }, SKIP_ERROR_TOAST)
  } catch (error) {
    failedAction(`move`, `the session`, error)
  }
}

type MoveSession = Pick<
  SessionRow,
  `id` | `teamId` | `cli` | `deviceId` | `userId` | `shared` | `status` | `agentId`
>

const sandboxHint = (device: SandboxDeviceInput | undefined) =>
  device ? <DeviceSandboxBadge device={device} /> : undefined

const wakeLabelOf = (devices: ReadonlyArray<{ deviceId: string; wakeLabel?: string }> | null, id: string) =>
  devices?.find((device) => device.deviceId === id)?.wakeLabel ?? null

/** #EXP-2668: the session's device as the context row's pick: the
 *  same rows as Move (a refused one says why); read-only when it cannot
 *  move (ended, not yours to steer). */
export function useSessionDevicePick(session: MoveSession | null): ContextPick | null {
  const { data: auth } = useSession()
  const viewerId = auth?.user.id ?? null
  const ownDevices = useSessionOwnDevices(session ?? undefined, viewerId)
  const { devices: steer } = useSteerDevices({
    currentUserId: viewerId ?? undefined,
    ...(ownDevices || !session ? {} : { teamId: session.teamId }),
  })
  const devices = useWakeableDevices(steer)
  if (!session) return null
  const rows = sessionDeviceMoveRows(devices ?? [], session, viewerId)
  const blocked = deviceMoveBlockedReason({
    canSteer: canSteerSession(session, viewerId ?? undefined),
    ended: session.status === `ended`,
  })
  const readOnly = Boolean(blocked) || !deviceMoveVisible(session)
  return {
    id: `device`,
    title: PICKER_TITLE,
    placeholder: `No device`,
    value: session.deviceId,
    readOnly,
    options: rows.map((row) => ({
      value: row.id,
      label: row.name,
      icon: row.kind === `server` ? `ui-server` : `ui-device`,
      ...(row.reason ? { description: row.reason, disabled: true } : {}),
    })),
    onChange: (deviceId) => {
      if (deviceMovePick(deviceId, session) === `move`) void requestDeviceMove(session.id, deviceId)
    },
  }
}

export function SessionDeviceMoveButton({ session, label }: { session: MoveSession; label: string }) {
  const { data: auth } = useSession()
  const viewerId = auth?.user.id ?? null
  // #EXP-2079 (agent-settings.json `assistant.chatTeams` `deviceCases`): the
  // viewer's own session in a team they do not sync (the Assistant's
  // conversation) lists their OWN machines, whatever teams they are shared
  // with; every other session keeps the team rule.
  const ownDevices = useSessionOwnDevices(session, viewerId)
  const { devices: steer } = useSteerDevices({
    currentUserId: viewerId ?? undefined,
    ...(ownDevices ? {} : { teamId: session.teamId }),
  })
  // #EXP-2473 (session-device-move.json): a cloud device's `online` = its
  // `devicePresence(...).pickable`; its line = the state badge label.
  const devices = useWakeableDevices(steer)
  const [moving, setMoving] = useState(false)
  const rows = useMemo<DevicePickerDevice[]>(
    () =>
      sessionDeviceMoveRows(devices ?? [], session, viewerId).map((row) => ({
        id: row.id,
        name: row.name,
        icon: row.icon,
        kind: row.kind,
        // #EXP-2231: THE sandbox badge of a shared device.
        hint: sandboxHint(devices?.find((device) => device.deviceId === row.id)),
        ...(row.reason
          ? { description: row.reason, disabled: true }
          : wakeLabelOf(devices, row.id)
            ? { description: wakeLabelOf(devices, row.id)! }
            : {}),
      })),
    [devices, session, viewerId]
  )
  const blocked = deviceMoveBlockedReason({
    canSteer: canSteerSession(session, viewerId ?? undefined),
    ended: session.status === `ended`,
  })
  if (blocked || !deviceMoveVisible(session)) return null

  const moveTo = async (deviceId: string) => {
    if (deviceMovePick(deviceId, session) !== `move`) return
    setMoving(true)
    await requestDeviceMove(session.id, deviceId)
    setMoving(false)
  }

  return (
    <DevicePicker
      devices={rows}
      value={session.deviceId}
      onChange={(deviceId) => void moveTo(deviceId)}
      mobileTitle={PICKER_TITLE}
      align="end"
      trigger={
        <Button
          variant="outline"
          size="xs"
          className="shrink-0"
          disabled={moving}
          pending={moving}
          data-testid="session-device-move"
        >
          <MoveIcon />
          {label}
        </Button>
      }
    />
  )
}
