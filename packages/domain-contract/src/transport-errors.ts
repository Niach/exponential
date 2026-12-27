// #EXP-2937: what a request without an answer says, and the phones' answer
// outbox. fixtures/transport-errors.json is the spec; mirrors: Swift ExpCore
// `TransportErrors`, Kotlin domain `TransportErrors`.
import fixture from "../fixtures-runtime/transport-errors.json" with { type: "json" }

export type TransportKind = `offline` | `timeout` | `unreachable`
export type TransportFailure = `timeout` | `dns` | `refused` | `dropped`

export const TRANSPORT_COPY: Record<TransportKind, string> = fixture.copy

/** `offline` only while the device itself has no network. */
export function transportKind(failure: TransportFailure, online: boolean): TransportKind {
  if (!online) return `offline`
  return failure === `timeout` ? `timeout` : `unreachable`
}

export type AnswerOutcome = `done` | `keep` | `refuse`

/** `status` null = no response; `retry` = an earlier try got no answer. */
export function answerOutcome(result: { status: number | null; code: string | null; retry: boolean }): AnswerOutcome {
  if (result.status === null || fixture.outbox.keepStatuses.includes(result.status)) return `keep`
  if (result.status >= 200 && result.status < 300) return `done`
  return result.retry && result.code === `CONFLICT` ? `done` : `refuse`
}
