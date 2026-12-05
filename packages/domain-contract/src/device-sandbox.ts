// The sandbox for shared team devices (fixtures/device-sandbox.json): the
// pure rules, replayed by device-sandbox.test.ts and by desktop, iOS and
// Android.
import fixture from "../fixtures-runtime/device-sandbox.json"

export const DEVICE_SANDBOX = fixture
export const DEVICE_SANDBOX_COPY = fixture.copy
export const SANDBOX_DOCTOR_KEY = fixture.doctorKey
export const SANDBOX_MAX_HOSTS = fixture.maxHosts

export type SandboxBadge = `sandboxed` | `fullAccess` | `unavailable`
export type SandboxStart = `sandboxed` | `full` | `refused`
export type SandboxCaller = `deviceOwner` | `teamOwner` | `member` | `agentKey`

/** Whether a session starting on a device runs in its sandbox. */
export const isSandboxed = (sandbox: boolean, treeIsOwner: boolean): boolean => sandbox && !treeIsOwner

/** `devices.setShared`: the sandbox after a share change. */
export function afterShare(state: { decided: boolean; sandbox: boolean; adds: boolean }): { sandbox: boolean; decided: boolean } {
  if (!state.adds || state.decided) return { sandbox: state.sandbox, decided: state.decided }
  return { sandbox: true, decided: true }
}

/** `devices.setSandbox`: who may move it to `sandbox`. */
export function mayToggleSandbox(caller: SandboxCaller, sandbox: boolean): boolean {
  if (caller === `deviceOwner`) return true
  return caller === `teamOwner` && sandbox
}

/** The sandbox exists on Linux, once the daemon's probe reads ok. */
export const sandboxAvailable = (platform: string | null | undefined, doctor: string | null | undefined): boolean =>
  platform === `linux` && doctor === `ok`

/** The doctor item's state in a device's `doctor` report (null = none). */
export function sandboxDoctorState(doctor: unknown): string | null {
  const items = (doctor as { items?: Array<{ key?: string; state?: string }> } | null)?.items
  return items?.find((item) => item.key === SANDBOX_DOCTOR_KEY)?.state ?? null
}

/** What a start on a device does. */
export function sandboxStart(input: { sandbox: boolean; treeIsOwner: boolean; available: boolean }): SandboxStart {
  if (!isSandboxed(input.sandbox, input.treeIsOwner)) return `full`
  return input.available ? `sandboxed` : `refused`
}

/** A sandboxed session never gets computer use. */
export const sandboxComputerUse = (sandboxed: boolean, asked: boolean): boolean => !sandboxed && asked

/** The badge of a device row, with its tone (null = none). */
export function sandboxBadge(input: {
  shared: boolean
  sandbox: boolean
  available: boolean
}): { badge: SandboxBadge; tone: `neutral` | `warning` } | null {
  if (!input.shared) return null
  if (!input.sandbox) return { badge: `fullAccess`, tone: `warning` }
  return input.available ? { badge: `sandboxed`, tone: `neutral` } : { badge: `unavailable`, tone: `warning` }
}

type Ip = { v: 4; octets: number[] } | { v: 6; segments: number[] }

function parseIp(text: string): Ip | null {
  const v4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(text)
  if (v4) {
    const octets = v4.slice(1).map(Number)
    return octets.every((o) => o <= 255) ? { v: 4, octets } : null
  }
  if (!text.includes(`:`) || !/^[0-9a-f:]+$/i.test(text)) return null
  const [head, tail, extra] = text.split(`::`)
  if (extra !== undefined) return null
  const part = (s: string | undefined) => (s ? s.split(`:`) : [])
  const left = part(head)
  const right = part(tail)
  const fill = tail === undefined ? 0 : 8 - left.length - right.length
  if (fill < 0 || (tail === undefined && left.length !== 8)) return null
  const groups = [...left, ...Array(fill).fill(`0`), ...right]
  if (groups.length !== 8 || groups.some((g) => g.length === 0 || g.length > 4)) return null
  return { v: 6, segments: groups.map((g) => parseInt(g, 16)) }
}

/** An address the owner may never open to the sandbox: loopback,
 *  unspecified, link-local / metadata, the tailnet (100.64.0.0/10),
 *  multicast. */
function forbidden(ip: Ip): boolean {
  if (ip.v === 4) {
    const [a, b] = ip.octets
    return a === 0 || a === 127 || (a === 169 && b === 254) || (a === 100 && b >= 64 && b < 128) || a >= 224
  }
  const s = ip.segments
  const zeroHead = s.slice(0, 7).every((g) => g === 0)
  if (zeroHead && (s[7] === 0 || s[7] === 1)) return true
  if (s.slice(0, 5).every((g) => g === 0) && s[5] === 0xffff) {
    return forbidden({ v: 4, octets: [s[6] >> 8, s[6] & 255, s[7] >> 8, s[7] & 255] })
  }
  return (s[0] & 0xffc0) === 0xfe80 || (s[0] & 0xff00) === 0xff00 || s[0] === 0xfd7a
}

/** One `sandbox_hosts` entry: `host:port` (IPv6 in brackets), normalised,
 *  or null when it is refused. */
export function validHost(entry: string): string | null {
  const text = entry.trim().toLowerCase()
  const match = /^(\[[0-9a-f:]+\]|[a-z0-9.-]+):(\d{1,5})$/.exec(text)
  if (!match) return null
  const port = Number(match[2])
  if (port < 1 || port > 65535) return null
  const host = match[1].startsWith(`[`) ? match[1].slice(1, -1) : match[1]
  const ip = parseIp(host)
  if (match[1].startsWith(`[`) && ip?.v !== 6) return null
  if (ip) return forbidden(ip) ? null : text
  if (host === `localhost` || host.endsWith(`.localhost`) || host.startsWith(`.`) || host.endsWith(`.`) || host.includes(`..`)) return null
  return text
}

/** Whether a connection from inside the sandbox to `ip:port` is one the
 *  owner allowed: an entry's address or a name it resolved to at launch,
 *  never a forbidden address (public addresses pass `net::allowed` on their
 *  own). */
export function hostAllowed(ip: string, port: number, hosts: readonly string[], resolved: Readonly<Record<string, readonly string[]>>): boolean {
  const parsed = parseIp(ip)
  if (!parsed || forbidden(parsed)) return false
  return hosts.some((entry) => {
    const valid = validHost(entry)
    if (!valid) return false
    const at = valid.lastIndexOf(`:`)
    if (Number(valid.slice(at + 1)) !== port) return false
    const host = valid.slice(0, at).replace(/^\[|\]$/g, ``)
    return host === ip || (resolved[host] ?? []).includes(ip)
  })
}
