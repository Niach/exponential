// #EXP-2919: one computer = one device. Where the background service
// (`exponential daemon install`) and the desktop app run on one computer,
// the SERVICE is the device (kind `server`) and says with this cap that the
// desktop app is there. The app keeps what needs a person at the machine
// (the voice), so wherever a rule asks for a `desktop` such a device counts.

/** The device cap (Rust `runner::computer::DESKTOP_APP_CAP`). */
export const DESKTOP_APP_CAP = `desktop-app`

/** Whether the desktop app runs on this device: it can be the voice device
 *  and host its owner's Assistant. */
export function hasDesktopApp(device: { kind?: string | null; caps?: readonly string[] | null }): boolean {
  return device.kind === `desktop` || (device.kind === `server` && (device.caps ?? []).includes(DESKTOP_APP_CAP))
}

/** `device` with the kind the desktop-only pickers read. */
export function asDesktop<T extends { kind?: string | null; caps?: readonly string[] | null }>(device: T): T {
  return device.kind !== `desktop` && hasDesktopApp(device) ? { ...device, kind: `desktop` } : device
}
