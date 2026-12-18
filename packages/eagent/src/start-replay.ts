// #FEED-386: a retried new-root start returns the root it already made
// (fixtures/start-replay.json). Pure; the server stamps and gathers the
// candidates (lib/sessions/start-replay.ts, lib/sessions/send.ts startRoot).

import startReplay from "../fixtures/start-replay.json" with { type: "json" }
import { fill } from "./copy"

export { startReplay }

const MINUTE = 60 * 1000
const SEALED_PREFIX = `exp-sealed:`

/** The fields of a new root's start the key normalises (unknown = absent). */
export interface StartReplayInput {
  /** Resolved: the team and device the root lands in. */
  teamId: string
  deviceId: string
  cli?: string | null
  account?: string | null
  model?: string | null
  effort?: string | null
  subagentModel?: string | null
  computerUse?: boolean | null
  mcpServerIds?: readonly string[] | null
  skillIds?: readonly string[] | null
  issueIds?: readonly string[] | null
  attachmentIds?: readonly string[] | null
  mentionUserIds?: readonly string[] | null
  refIssueIds?: readonly string[] | null
  scopeTeamIds?: readonly string[] | null
  wakeOn?: readonly string[] | null
  promptId?: string | null
  repositoryId?: string | null
  designSystemPick?: string | null
  name?: string | null
  sealedName?: string | null
  text?: string | null
  /** A sealed start's new-root key material (its presence = sealed). */
  seal?: unknown
  /** The device gateway's HMAC of the plaintext brief (a sealed start). */
  startDigest?: string | null
}

const isSealed = (value: string | null | undefined) => typeof value === `string` && value.startsWith(SEALED_PREFIX)
const set = (ids: readonly string[] | null | undefined) => (ids ? [...new Set(ids)].sort() : [])
const opt = <T>(value: T | null | undefined): T | null => (value === undefined ? null : value)
const blank = (value: string | null | undefined) => {
  const trimmed = value?.trim() ?? ``
  return trimmed === `` ? null : trimmed
}

/** The canonical start (compare for equality; the server stores its sha256),
 *  or null = a sealed start without a `startDigest`: never replayed. */
export function startReplayKey(input: StartReplayInput): string | null {
  const sealed = isSealed(input.text) || isSealed(input.sealedName) || (input.seal !== undefined && input.seal !== null)
  const digest = blank(input.startDigest)
  if (sealed && !digest) return null
  return JSON.stringify([
    `v1`,
    input.teamId,
    input.deviceId,
    opt(input.cli),
    opt(input.account),
    opt(input.model),
    opt(input.effort),
    opt(input.subagentModel),
    input.computerUse ?? null,
    set(input.mcpServerIds),
    set(input.skillIds),
    set(input.issueIds),
    set(input.attachmentIds),
    set(input.mentionUserIds),
    set(input.refIssueIds),
    input.scopeTeamIds == null ? null : set(input.scopeTeamIds),
    set(input.wakeOn),
    opt(input.promptId),
    opt(input.repositoryId),
    opt(input.designSystemPick),
    blank(input.name),
    sealed ? { digest } : { text: blank(input.text) },
  ])
}

export interface StartReplayStart {
  /** The calling session; null = a person's start (never a replay). */
  callerId: string | null
  /** The requesting user (the effective starter). */
  userId: string
  /** `startReplayKey` (the server: its digest); null = never a replay. */
  key: string | null
}

export interface StartReplayCandidate {
  id: string
  /** The session that STARTED it (stamped at creation); null = a person. */
  startedBySessionId: string | null
  userId: string
  key: string | null
  status: string
  /** Unix ms. */
  createdAt: number
}

/** The root `start` replays (its id), else null. */
export function startReplayOf(start: StartReplayStart, candidates: readonly StartReplayCandidate[], now: number): string | null {
  if (!start.callerId || start.key === null) return null
  const window = startReplay.windowMinutes * MINUTE
  let best: StartReplayCandidate | null = null
  for (const row of candidates) {
    if (row.startedBySessionId !== start.callerId || row.id === start.callerId) continue
    if (row.userId !== start.userId || row.key !== start.key || row.status === `ended`) continue
    if (now - row.createdAt >= window) continue
    if (!best || row.createdAt > best.createdAt || (row.createdAt === best.createdAt && row.id > best.id)) best = row
  }
  return best?.id ?? null
}

/** The replay's warning (a sealed start's says its brief stays sealed to
 *  the first try's key). */
export function startReplayWarning(id: string, createdAt: number, now: number, sealed = false): string {
  const line = fill(startReplay.copy.replayed, { id, minutes: Math.max(1, Math.floor((now - createdAt) / MINUTE)) })
  return sealed ? `${line} ${startReplay.copy.sealed}` : line
}
