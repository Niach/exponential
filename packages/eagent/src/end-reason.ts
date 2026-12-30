// #EXP-2583 (fixtures/end-reasons.json): why a session ended, stamped by the
// server as the row flips. The fixture is the contract.
import fixture from "../fixtures/end-reasons.json" with { type: "json" }

export type SessionEndReason = `done` | `usage` | `login` | `offline` | `watchdog` | `stopped` | `gone` | `handed_over`
export type SessionEndBase = Extract<SessionEndReason, `done` | `stopped` | `watchdog` | `gone`>
export const SESSION_END_REASONS = fixture.values as readonly SessionEndReason[]

export interface EndReasonInput {
  base: SessionEndBase
  /** The row's `blocked.kind` as it ends (null = no wall or flag). */
  blockedKind: string | null
  /** The host device's profile health for the row's account (null = unknown). */
  accountHealth: string | null
}

export function sessionEndReason(input: EndReasonInput): SessionEndReason {
  if (input.blockedKind === `rate_limit`) return `usage`
  if (input.accountHealth === `signed_out` || input.accountHealth === `needs_relogin`) return `login`
  if (input.blockedKind === `device_offline` || input.blockedKind === `unclaimed`) return `offline`
  if (input.blockedKind === `stuck` || input.blockedKind === `restarted` || input.blockedKind === `start_failed`) return `watchdog`
  return input.base
}
