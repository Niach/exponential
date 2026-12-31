// #NEW-144: what every tool handler of `/api/mcp` gets beside the SDK's own
// context: `ctx.client` (the caller's per-request capabilities, parsed ONCE
// by the gate, packages/emcp/fixtures/protocol.json `clientCases`),
// `ctx.principal` (the member and the credential an MRTR requestState is
// sealed to) and `ctx.call` (the wire tool and its raw arguments, what the
// state is bound to).
import { clientContextOf, type ClientContext } from "@exp/emcp/protocol"

export type { ClientContext } from "@exp/emcp/protocol"

/** A legacy client that declared nothing (tests, internal callers). */
export const NO_CLIENT: ClientContext = clientContextOf(null)

export interface Principal {
  userId: string
  /** The credential: `oauth:<signInId>`, `key:<keyId>` or `member`. */
  grant: string
  /** An OAuth token's client and sign-in; absent for the member's own credentials. */
  oauth?: { clientId: string; signInId: string }
  /** When the request came (unix ms). */
  since?: number
  /** The member's own session or key; absent for an OAuth token. */
  credentialId?: string
}

export interface EmcpContext {
  client: ClientContext
  principal: Principal
  /** The wire call this request serves (`method` absent = `tools/call`):
   *  the tool (prompt, resource uri) and its raw arguments. */
  call?: { method?: string; tool: string; args: Record<string, unknown> }
}

/** The SDK's handler context (`mcpReq`: method, inputResponses,
 *  requestState…) with Exponential's. */
export type EmcpToolContext = EmcpContext & {
  mcpReq?: {
    method?: string
    inputResponses?: Record<string, unknown>
    requestState?: <T = unknown>() => T | undefined
  }
}

/** The credential name of a caller: an OAuth token's is its sign-in, so two
 *  connections of one client never share tasks or request states. */
export function grantOf(credential: { clientId: string | null; signInId?: string | null; keyId?: string | null }): string {
  if (credential.signInId) return `oauth:${credential.signInId}`
  if (credential.clientId) throw new Error(`An OAuth caller without a sign-in`)
  if (credential.keyId) return `key:${credential.keyId}`
  return `member`
}

/** Whose request it is, as the tool handlers read it. */
export const principalOf = (caller: { user: { id: string }; grant: string; clientId: string | null; signInId?: string | null; since?: number; credentialId?: string | null }): Principal => ({
  userId: caller.user.id,
  grant: caller.grant,
  ...(caller.since === undefined ? {} : { since: caller.since }),
  ...(caller.credentialId ? { credentialId: caller.credentialId } : {}),
  ...(caller.clientId && caller.signInId ? { oauth: { clientId: caller.clientId, signInId: caller.signInId } } : {}),
})

/** `extra` (the SDK's context, or whatever a test passed) with ours. */
export function withEmcpContext(extra: unknown, ctx: EmcpContext): EmcpToolContext {
  const base = typeof extra === `object` && extra !== null ? extra : {}
  return { ...base, ...ctx }
}
