import { createTRPCProxyClient, httpBatchLink, TRPCClientError } from "@trpc/client"
import type { TRPCLink } from "@trpc/client"
import { observable } from "@trpc/server/observable"
import { toast } from "@exp/ui"
import { isStaleTreeRefusal } from "@exp/domain-contract/sealed-content"
import {
  reportTransportFailure,
  reportTransportSuccess,
} from "@/lib/connectivity"
import { isTransportError, transportErrorMessage } from "@/lib/trpc-error"
import type { AppRouter } from "@/routes/api/trpc/$"

// Short human nouns per router, used to build "Couldn't update the issue"-style
// messages. Routers not listed fall back to a generic message.
const ROUTER_NOUNS: Record<string, string> = {
  issues: `the issue`,
  comments: `the comment`,
  boards: `the board`,
  labels: `the label`,
  statuses: `the status`,
  issueLabels: `the issue's labels`,
  teams: `the team`,
  teamMembers: `the member`,
  teamInvites: `the invite`,
  notifications: `notifications`,
  subscriptions: `the subscription`,
  imports: `the import`,
}

const METHOD_VERBS: Record<string, string> = {
  create: `create`,
  update: `update`,
  delete: `delete`,
  move: `move`,
  remove: `update`,
  add: `update`,
  revoke: `revoke`,
}

function mutationErrorTitle(path: string): string {
  const [routerName = ``, method = ``] = path.split(`.`)
  const noun = ROUTER_NOUNS[routerName]
  const verb = METHOD_VERBS[method]
  if (noun && verb) return `Couldn't ${verb} ${noun}`
  return `Something went wrong`
}

// Surface the server's TRPCError message when it reads like a sentence (the
// authz layer writes human messages such as "Not a member of this team").
// Zod validation errors serialize as a JSON array — skip those.
function serverErrorDetail(error: unknown): string | undefined {
  // EXP-533: a request that never reached the server says why
  // (transport-errors.json), not Chrome's "Failed to fetch".
  if (isTransportError(error)) return transportErrorMessage()
  if (!(error instanceof TRPCClientError)) return undefined
  const message = error.message?.trim()
  if (!message || message.length > 120) return undefined
  if (message.startsWith(`[`) || message.startsWith(`{`)) return undefined
  return message
}

// Central error surfacing for ALL tRPC mutations. Electric-synced writes feel
// instant, so success needs no global feedback — but a silently failed
// mutation looks like data loss. Every mutate() call funnels through this
// link, so individual call sites don't need their own try/catch + toast.
// Opt out per call with `mutate(input, { context: { skipErrorToast: true } })`
// when a site handles the failure itself (e.g. the invite-limit upgrade flow).
const mutationErrorToastLink: TRPCLink<AppRouter> = () => {
  return ({ next, op }) =>
    observable((observer) =>
      next(op).subscribe({
        next: (value) => observer.next(value),
        error: (error) => {
          // #FEED-248: a stale tree on a send's first try is re-sealed and
          // re-sent by `sendSessionMessage`, never toasted.
          const resealed = op.context?.resealOnStaleTree === true && isStaleTreeRefusal(error.message)
          if (op.type === `mutation` && op.context?.skipErrorToast !== true && !resealed) {
            toast.error(mutationErrorTitle(op.path), {
              description: serverErrorDetail(error),
            })
          }
          observer.error(error)
        },
        complete: () => observer.complete(),
      })
    )
}

// EXP-533: the tRPC half of the connectivity signal. Every COMPLETED round
// trip proves the server is reachable (a 403 or a 409 just as well as a 200);
// only a transport failure counts against it. Outermost so it observes the
// batch's final outcome, whatever the links below it did with it.
const connectivityLink: TRPCLink<AppRouter> = () => {
  return ({ next, op }) =>
    observable((observer) =>
      next(op).subscribe({
        next: (value) => {
          reportTransportSuccess()
          observer.next(value)
        },
        error: (error) => {
          if (isTransportError(error)) reportTransportFailure(error)
          else reportTransportSuccess()
          observer.error(error)
        },
        complete: () => observer.complete(),
      })
    )
}

export const trpc = createTRPCProxyClient<AppRouter>({
  links: [
    connectivityLink,
    mutationErrorToastLink,
    httpBatchLink({
      url: `/api/trpc`,
      async headers() {
        return {
          cookie: typeof document !== `undefined` ? document.cookie : ``,
        }
      },
    }),
  ],
})
