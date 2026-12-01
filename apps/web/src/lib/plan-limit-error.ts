import { TRPCClientError } from "@trpc/client"

// Single source of truth for how limit errors travel from server to client:
// every limit throw in lib/billing.ts (storage full, the owned-teams cap, app
// records) uses tRPC code `PRECONDITION_FAILED` and a message starting with
// this prefix; older native builds match it. Clients use isPlanLimitError()
// to tell a limit from other precondition failures (e.g. "GitHub App not
// installed"). Nothing is sold since #EXP-2251: never an upgrade nudge.
export const PLAN_LIMIT_MESSAGE_PREFIX = `Your plan allows`

export function isPlanLimitError(err: unknown): boolean {
  return (
    err instanceof TRPCClientError &&
    err.data?.code === `PRECONDITION_FAILED` &&
    typeof err.message === `string` &&
    err.message.startsWith(PLAN_LIMIT_MESSAGE_PREFIX)
  )
}
