import type { ReactNode } from "react"

import { getDeviceIcon } from "../device-icons"
import {
  Picker,
  type PickerItem,
  type PickerSurfaceProps,
} from "./picker"
import type { PickerTriggerVariant } from "./picker-trigger"

// EXP-1029 contract — the device picker: the machines a run may start on,
// each by its device glyph (contract `deviceIcon`) + name, offline ones
// rendered disabled with the reason as the description. The composer and
// an action trigger's runner row pick one.

export interface DevicePickerDevice {
  id: string
  name: string
  /** Contract `deviceIcon`; absent = the KIND default (`ui-server` for a
   *  server, `ui-device` otherwise) — a row is never iconless. */
  icon?: string | null
  /** Contract `deviceKind`, read only for that default. */
  kind?: string | null
  /** A muted reason under the name (`Offline`, `No agent signed in`). */
  description?: ReactNode
  /** A trailing note on the row's line (#EXP-2231: THE sandbox badge of a
   *  shared device). */
  hint?: ReactNode
  disabled?: boolean
  /** The heading of its run of rows (a team's name). */
  section?: string
  /** The picked device's other row (it is listed under two teams). */
  checked?: boolean
}

export interface DevicePickerProps extends PickerSurfaceProps {
  devices: readonly DevicePickerDevice[]
  value: string | null
  onChange: (deviceId: string) => void
  /** A bespoke trigger; omitted = the primitive's own in `triggerVariant`
   *  (the composer's `inline` word, which collapses to plain text with one
   *  machine). */
  trigger?: ReactNode
  triggerVariant?: PickerTriggerVariant
  /** The sheet's title on a phone. */
  mobileTitle?: string
  search?: boolean
  disabled?: boolean
  emptyText?: string
  className?: string
  /** A FIRST row that clears the pick (#VAPP-239: a server's "Runs on"
   *  Exponential), marked while `value` is null (the Picker's none row). */
  noneLabel?: string
  onNone?: () => void
  /** The trigger's text while nothing is picked. */
  triggerLabel?: string
}

export function devicePickerItems(devices: readonly DevicePickerDevice[]): PickerItem[] {
  return devices.map((device) => ({
    value: device.id,
    label: device.name,
    icon: getDeviceIcon(device),
    description: device.description,
    hint: device.hint,
    disabled: device.disabled,
    section: device.section,
    checked: device.checked,
  }))
}

export function DevicePicker({
  devices,
  emptyText = `No devices`,
  mobileTitle = `Device`,
  ...props
}: DevicePickerProps) {
  return (
    <Picker
      mode="single"
      items={devicePickerItems(devices)}
      emptyText={emptyText}
      mobileTitle={mobileTitle}
      {...props}
    />
  )
}
