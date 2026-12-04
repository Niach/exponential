// #EXP-2366: the host protocol, the server half of
// apps/desktop/crates/cloud-host/src/protocol.rs. A host dials OUT over
// WebSocket (`/api/cloud-hosts/ws`, the daemon's documented `serverUrl`) and sends signed envelopes
// `{payload, ts, sig}`: `sig` = ed25519 over `payload + "\n" + ts` with the
// host key whose public half is `cloud_hosts.public_key` (64 hex). The first
// frame is `hello`; every frame after it is checked against the same key,
// within `CLOCK_SKEW_MS` of the server's clock and never older than the
// frame before it.
//
// The server's commands (`HostCommand`, the host's `ServerToHost`; each
// carries a `cmdId` its `result` echoes) are signed too: `{payload, ts, seq,
// sig}`, `sig` = ed25519 with the SERVER key (`CLOUD_HOST_SIGNING_KEY`, its
// public half pinned in the host's config as `serverPublicKey`) over
// `payload\nts\nseq\nnonce`, `nonce` = the one the connection's hello
// carried, `seq` rising per connection: the host refuses an unsigned frame,
// one outside the clock skew, and a replay (a seq it saw, another
// connection's frame).
import { createPrivateKey, createPublicKey, sign, verify, type KeyObject } from "node:crypto"
import { z } from "zod"
import type { CloudTier } from "@exp/domain-contract/cloud-device"

export const PROTOCOL_VERSION = 2
/** How far a frame's `ts` may be from the server's clock. */
export const CLOCK_SKEW_MS = 5 * 60_000
/** The path the host daemon's `serverUrl` names. */
export const CLOUD_HOST_PATH = `/api/cloud-hosts/ws`

export type VmState = `creating` | `running` | `suspended` | `resetting` | `failed`
const vmState = z.enum([`creating`, `running`, `suspended`, `resetting`, `failed`])

const envelope = z.object({ payload: z.string(), ts: z.number().int().nonnegative(), sig: z.string().regex(/^[0-9a-f]{128}$/i) })
export type Envelope = z.infer<typeof envelope>

const hello = z.object({
  type: z.literal(`hello`),
  hostId: z.string().min(1).max(64),
  protocol: z.number().int(),
  version: z.string().max(32),
  publicKey: z.string().regex(/^[0-9a-f]{64}$/i),
  /** Fresh per connection: the server's frames are signed over it. */
  nonce: z.string().regex(/^[0-9a-f]{64}$/i),
  capacity: z.object({ vcpu: z.number().int(), ramMb: z.number().int(), diskGb: z.number().int() }),
  vms: z.array(z.object({ vmId: z.string(), state: vmState })),
})
const backupReport = z.object({
  snapshotId: z.string(),
  atMs: z.number(),
  dataAdded: z.number(),
  totalBytes: z.number(),
  keep: z.number(),
})
const result = z.object({
  type: z.literal(`result`),
  cmdId: z.string(),
  ok: z.boolean(),
  error: z.string().nullable(),
  state: vmState.nullable(),
  backup: backupReport.optional(),
})
const meterReport = z.object({
  vmId: z.string(),
  state: vmState,
  runningSeconds: z.number().nonnegative(),
  egressBytes: z.number().nonnegative(),
  cpuUsec: z.number().nullable().optional(),
  throttled: z.boolean(),
})
const meters = z.object({ type: z.literal(`meters`), reports: z.array(meterReport) })
/** #EXP-2367: what the host's abuse controls did (miner watchdog, egress cap). */
const auditEvent = z.object({
  vmId: z.string(),
  atMs: z.number(),
  kind: z.string().max(32),
  action: z.string().max(32),
  detail: z.string().max(500),
})
const audit = z.object({ type: z.literal(`audit`), events: z.array(auditEvent) })

const hostFrame = z.discriminatedUnion(`type`, [hello, result, meters, audit])
export type HostFrame = z.infer<typeof hostFrame>
export type HelloFrame = z.infer<typeof hello>
export type ResultFrame = z.infer<typeof result>
export type MeterReport = z.infer<typeof meterReport>
export type AuditEvent = z.infer<typeof auditEvent>
export type BackupReport = z.infer<typeof backupReport>

/** What the server sends (the host's `ServerToHost`, minus `cmdId`). */
export type HostCommandBody =
  | { type: `create`; vmId: string; tier: CloudTier; imageVersion: string; deviceName: string; installToken: string; diskKey: string }
  | { type: `suspend`; vmId: string }
  | { type: `resume`; vmId: string; imageVersion: string; diskKey: string }
  | { type: `reset`; vmId: string; imageVersion: string; installToken: string; diskKey: string }
  | { type: `delete`; vmId: string }
  | { type: `newPeriod`; vmId: string }
  | { type: `sessionBusy`; vmId: string; busy: boolean }
  | { type: `backup`; vmId: string; diskKey: string }
  | { type: `restoreBackup`; vmId: string; tier: CloudTier; imageVersion: string; deviceName: string; diskKey: string }
export type HostCommand = HostCommandBody & { cmdId: string }

// DER SubjectPublicKeyInfo prefix of a raw 32-byte ed25519 key.
const ED25519_SPKI = Buffer.from(`302a300506032b6570032100`, `hex`)

/** Whether `sig` is the host key's signature over the envelope. */
export function verifyEnvelope(publicKeyHex: string, env: Envelope): boolean {
  try {
    const raw = Buffer.from(publicKeyHex, `hex`)
    if (raw.length !== 32) return false
    const key = createPublicKey({ key: Buffer.concat([ED25519_SPKI, raw]), format: `der`, type: `spki` })
    return verify(null, Buffer.from(`${env.payload}\n${env.ts}`, `utf8`), key, Buffer.from(env.sig, `hex`))
  } catch {
    return false
  }
}

// DER PKCS#8 prefix of a raw 32-byte ed25519 seed.
const ED25519_PKCS8 = Buffer.from(`302e020100300506032b657004220420`, `hex`)

/** The server's command key (`CLOUD_HOST_SIGNING_KEY`: the 32-byte ed25519
 *  seed, 64 hex). */
export type ServerSigner = { key: KeyObject; publicKeyHex: string }

export function serverSigner(seedHex: string): ServerSigner {
  if (!/^[0-9a-f]{64}$/i.test(seedHex)) throw new Error(`CLOUD_HOST_SIGNING_KEY must be 64 hex (a 32-byte ed25519 seed)`)
  const key = createPrivateKey({ key: Buffer.concat([ED25519_PKCS8, Buffer.from(seedHex, `hex`)]), format: `der`, type: `pkcs8` })
  const publicKeyHex = createPublicKey(key).export({ format: `der`, type: `spki` }).subarray(-32).toString(`hex`)
  return { key, publicKeyHex }
}

/** The signer from the environment (null = unset: no host can be commanded). */
export function envServerSigner(env: NodeJS.ProcessEnv = process.env): ServerSigner | null {
  const seed = env.CLOUD_HOST_SIGNING_KEY?.trim()
  return seed ? serverSigner(seed) : null
}

export type ServerEnvelope = { payload: string; ts: number; seq: number; sig: string }

const signedText = (payload: string, ts: number, seq: number, nonce: string) => `${payload}\n${ts}\n${seq}\n${nonce}`

/** A command frame for one connection (its hello's `nonce`, its next `seq`). */
export function sealCommand(signer: ServerSigner, command: HostCommand, nonce: string, seq: number, ts: number): string {
  const payload = JSON.stringify(command)
  const sig = sign(null, Buffer.from(signedText(payload, ts, seq, nonce), `utf8`), signer.key).toString(`hex`)
  return JSON.stringify({ payload, ts, seq, sig } satisfies ServerEnvelope)
}

/** The host's check (mirrors crates/cloud-host `CommandGate`; tests). */
export function verifyCommand(publicKeyHex: string, env: ServerEnvelope, nonce: string): boolean {
  try {
    const key = createPublicKey({ key: Buffer.concat([ED25519_SPKI, Buffer.from(publicKeyHex, `hex`)]), format: `der`, type: `spki` })
    return verify(null, Buffer.from(signedText(env.payload, env.ts, env.seq, nonce), `utf8`), key, Buffer.from(env.sig, `hex`))
  } catch {
    return false
  }
}

export type Opened = { ok: true; frame: HostFrame; env: Envelope } | { ok: false; reason: string }

/** Parse a text frame: the envelope, then (unverified) its payload. The
 *  caller verifies the signature against the key it trusts. */
export function openEnvelope(text: string): Opened {
  let json: unknown
  try {
    json = JSON.parse(text)
  } catch {
    return { ok: false, reason: `not json` }
  }
  const env = envelope.safeParse(json)
  if (!env.success) return { ok: false, reason: `not an envelope` }
  let payload: unknown
  try {
    payload = JSON.parse(env.data.payload)
  } catch {
    return { ok: false, reason: `payload is not json` }
  }
  const frame = hostFrame.safeParse(payload)
  if (!frame.success) return { ok: false, reason: `unknown frame` }
  return { ok: true, frame: frame.data, env: env.data }
}

/** A frame's clock check: within the skew, and never older than the last. */
export function freshTs(ts: number, now: number, lastTs: number | null): boolean {
  if (Math.abs(now - ts) > CLOCK_SKEW_MS) return false
  return lastTs === null || ts >= lastTs
}
