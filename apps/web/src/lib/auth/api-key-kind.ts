// EXP-1140: which KIND of `expu_` key authenticated a request.
//
// The desktop/CLI launcher silently mints a hidden personal key for the
// AGENT it spawns (`users.mintPersonalApiKey({ purpose: 'agent' })`, written
// into the run's MCP config as the agent's Exponential credential). That key
// is the agent's identity, not the person's: a prompt-injected agent holds
// it, so anything a person would never want an agent to reach (the member's
// decrypted MCP credentials, `mcpServers.resolveForLaunch`) refuses it by
// kind. Keys the person mints under Settings → Security stay `personal` and
// keep full access: a CLI daemon on `EXP_TOKEN` and human MCP clients run on
// those.
//
// FEED-76: a person's key may also carry a SCOPE — the team/board selection
// the OAuth consent screen offers, stored in the same `metadata` JSON as
// `scope: {allTeams: false, teamIds, boardIds}`. A scoped key is an MCP-only
// credential: /api/mcp confines it exactly like an OAuth grant
// (lib/emcp/scope.ts) and the general surface (tRPC, shapes, attachments)
// refuses it (lib/auth/resolve-bearer.ts), the way OAuth tokens are refused
// there. A key without a stored scope (every key minted before FEED-76,
// device keys, agent keys, "Everything" picks) stays a full key.
// #EXP-1383: a TEAM agent's key (`mintPersonalApiKey({purpose: 'agent',
// teamId})`) stores the one-team scope and is MCP-only the same way.
// #EXP-2028: a plain chat's session runs on a key BOUND to it
// (`mintPersonalApiKey({purpose: 'agent', sessionId})`, metadata
// `sessionId`): MCP-only too, and /api/mcp treats every request on it as
// speaking for that session, header or not (access.json `actingSession`).
//
// How a request maps to its key: the Better Auth api-key plugin
// (`enableSessionForAPIKeys`) builds a mock session whose `session.id` IS
// the api-key row id (never a `sessions` row id, those never collide: both
// are random ids in separate tables). One indexed lookup on `apikeys`
// answers "was this an agent key?"; a cookie or bearer-session request finds
// no row and reads as not-an-agent. Metadata is the plugin's JSON string.
import { and, eq } from "drizzle-orm"
import { TRPCError } from "@trpc/server"
import { apikeys } from "@/db/auth-schema"
import { logSignInEvent } from "@/lib/auth/sign-in-log"
import type { Context } from "@/lib/trpc"

// #EXP-2161 (member-space.json, THE CREDENTIAL): `space` = a member space's
// own key (`memberSpaces.provision`), `spaceId` = its devices row; an AGENT
// key minted through it carries the same `spaceId`. Both grant nothing while
// the space row is gone (lib/spaces/grant.ts, read per request).
export const API_KEY_KINDS = [`personal`, `agent`, `space`] as const
/** The kinds `users.mintPersonalApiKey` mints (never `space`). */
export const MINTABLE_KEY_KINDS = [`personal`, `agent`] as const
export type ApiKeyKind = (typeof API_KEY_KINDS)[number]

/** A stored key scope: never "everything" (an all-teams pick stores NO
 * scope, so the key stays an ordinary full key). */
export interface ApiKeyScope {
  allTeams: false
  teamIds: string[]
  boardIds: string[]
  /** #EXP-1720: the Assistant's key (minted for the member's personal team):
   *  every team the member belongs to AT REQUEST TIME, MCP-only like any
   *  scoped key; `teamIds` stays empty. */
  assistant?: true
}

export interface ApiKeyMetadata {
  kind: ApiKeyKind
  /** `null` = unscoped (full membership access everywhere). */
  scope: ApiKeyScope | null
  /** #EXP-2028: the session the key is bound to (`null` = unbound). */
  sessionId?: string | null
  /** #EXP-2161: the member space the key belongs to (`null` = none). */
  spaceId?: string | null
}

/** The api-key plugin's `defaultPrefix` (lib/auth/index.ts): every key has it. */
export const API_KEY_PREFIX = `expu_`

/** Pure: is this an API key's token, not a sign-in's? */
export function isApiKeyToken(token: unknown): boolean {
  return typeof token === `string` && token.slice(0, API_KEY_PREFIX.length).toLowerCase() === API_KEY_PREFIX
}

/** Pure: the API key in an `Authorization: Bearer` header, else null. */
function bearerApiKey(headers: Headers): string | null {
  const bearer = headers.get(`authorization`)?.match(/^\s*Bearer\s+(.*)$/i)?.[1]?.trim()
  if (!bearer) return null
  if (isApiKeyToken(bearer)) return bearer
  try {
    const decoded = decodeURIComponent(bearer)
    return isApiKeyToken(decoded) ? decoded : null
  } catch {
    return null
  }
}

/** Pure: THE answer to "which API key does this request carry", for the
 * api-key plugin, the account routes and every guard: `x-api-key`, else the
 * Bearer; an empty header is no key. */
export function presentedApiKey(headers: Headers | null | undefined): string | null {
  if (!headers) return null
  return headers.get(`x-api-key`)?.trim() || bearerApiKey(headers)
}

/** Pure, #EXP-2888 (etalk voice.json SPOKEN MARK): the request is signed with
 * the member's SIGN-IN (a cookie or an app's bearer) and no API key of any
 * kind. An agent holds keys, never this; do not widen it to a key. */
export function isSignInCredential(keyKind: string | null | undefined, headers: Headers | null | undefined): boolean {
  return !keyKind && presentedApiKey(headers) === null
}

/** Pure: does the request carry two different API keys? No route takes that. */
export function presentsTwoApiKeys(headers: Headers | null | undefined): boolean {
  if (!headers) return false
  const bearer = bearerApiKey(headers)
  return bearer !== null && presentedApiKey(headers) !== bearer
}

const UNSCOPED_PERSONAL: ApiKeyMetadata = { kind: `personal`, scope: null }

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

const isStringArray = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every((item) => typeof item === `string`)

/** Parse the plugin's `metadata` text: the key's kind (`personal` when
 * untagged — every key minted before EXP-1140) and its scope (`null` when
 * absent or `allTeams`). A PRESENT but malformed scope fails CLOSED (nothing
 * granted): only this server writes it, so a bad shape is a bug, never a
 * reason to widen a key. */
export function parseApiKeyMetadata(
  metadata: string | null | undefined
): ApiKeyMetadata {
  if (!metadata) return UNSCOPED_PERSONAL
  let parsed: unknown
  try {
    parsed = JSON.parse(metadata)
  } catch {
    // Not JSON — an untagged key.
    return UNSCOPED_PERSONAL
  }
  if (!parsed || typeof parsed !== `object`) return UNSCOPED_PERSONAL
  const record = parsed as { kind?: unknown; scope?: unknown; sessionId?: unknown; spaceId?: unknown }
  const kind: ApiKeyKind = record.kind === `agent` ? `agent` : record.kind === `space` ? `space` : `personal`
  // #EXP-2161: a space's key without its space (or with a malformed one)
  // grants nothing, and so does any other key carrying a malformed one.
  if (kind === `space` || (record.spaceId !== undefined && record.spaceId !== null)) {
    const spaceId = typeof record.spaceId === `string` && UUID_RE.test(record.spaceId) ? record.spaceId.toLowerCase() : null
    if (!spaceId || kind === `personal`) return { kind, scope: { allTeams: false, teamIds: [], boardIds: [] } }
    if (kind === `space`) return { kind, scope: null, spaceId }
    return { ...parseBoundMetadata(kind, record), spaceId }
  }
  return parseBoundMetadata(kind, record)
}

function parseBoundMetadata(kind: ApiKeyKind, record: { scope?: unknown; sessionId?: unknown }): ApiKeyMetadata {
  // #EXP-2028: a session-bound key (only the launcher's agent key is ever
  // minted bound). A present but malformed binding fails CLOSED: the key
  // grants nothing (an empty scope), never the unbound full key.
  if (record.sessionId !== undefined && record.sessionId !== null) {
    if (typeof record.sessionId !== `string` || !UUID_RE.test(record.sessionId)) {
      return { kind, scope: { allTeams: false, teamIds: [], boardIds: [] } }
    }
    return { kind, scope: null, sessionId: record.sessionId.toLowerCase() }
  }
  if (record.scope === undefined || record.scope === null) {
    return { kind, scope: null }
  }
  const scope = record.scope as {
    allTeams?: unknown
    teamIds?: unknown
    boardIds?: unknown
    assistant?: unknown
  }
  if (!scope || typeof scope !== `object`) {
    return { kind, scope: { allTeams: false, teamIds: [], boardIds: [] } }
  }
  if (scope.allTeams === true) return { kind, scope: null }
  if (scope.assistant === true) return { kind, scope: { allTeams: false, teamIds: [], boardIds: [], assistant: true } }
  if (!isStringArray(scope.teamIds) || !isStringArray(scope.boardIds)) {
    return { kind, scope: { allTeams: false, teamIds: [], boardIds: [] } }
  }
  return {
    kind,
    scope: { allTeams: false, teamIds: scope.teamIds, boardIds: scope.boardIds },
  }
}

/** The key's kind alone (`personal` when untagged). */
export function apiKeyKindOf(metadata: string | null | undefined): ApiKeyKind {
  return parseApiKeyMetadata(metadata).kind
}

/** The parsed metadata of the caller's own `expu_` key behind `session`, or
 * `null` when the request rode a real (cookie/bearer) session — one indexed
 * lookup (the PK + `reference_id`). */
export async function apiKeySessionMetadata(
  db: Context[`db`],
  session: NonNullable<Context[`session`]>
): Promise<ApiKeyMetadata | null> {
  const sessionId = session.session?.id
  if (!sessionId) return null
  const [row] = await db
    .select({ metadata: apikeys.metadata })
    .from(apikeys)
    .where(
      and(eq(apikeys.id, sessionId), eq(apikeys.referenceId, session.user.id))
    )
    .limit(1)
  return row === undefined ? null : parseApiKeyMetadata(row.metadata)
}

/** The kind of the caller's own `expu_` key behind `session`, or `null` when
 * the request rode a real (cookie/bearer) session. */
export async function apiKeySessionKind(
  db: Context[`db`],
  session: NonNullable<Context[`session`]>
): Promise<ApiKeyKind | null> {
  return (await apiKeySessionMetadata(db, session))?.kind ?? null
}

/** True when the request that built `session` authenticated with a key the
 * launcher minted for an agent. */
export async function isAgentApiKeySession(
  db: Context[`db`],
  session: NonNullable<Context[`session`]>
): Promise<boolean> {
  return (await apiKeySessionKind(db, session)) === `agent`
}

/** True when the session belongs to ANY `expu_` key (a person's or an
 * agent's), never a browser/native sign-in: its token or its `apikeys` row
 * says so. An MCP tool's context has a session of its own (`ctx.viaMcp`). */
export async function isApiKeySession(
  db: Context[`db`],
  session: NonNullable<Context[`session`]>
): Promise<boolean> {
  if (isApiKeyToken(session.session?.token)) return true
  return (await apiKeySessionKind(db, session)) !== null
}

// Identity changes (the primary email, linked providers, passkeys) need a
// REAL session: the api-key plugin mocks one for every endpoint
// (`enableSessionForAPIKeys`), so without this rule a leaked key, or the
// agent's hidden one, could re-home the whole account. The Better Auth guard
// (lib/auth/sign-in-methods.ts) answers with the same code and message.
export const API_KEY_IDENTITY_CODE = `API_KEY_CANNOT_CHANGE_IDENTITY`
export const API_KEY_IDENTITY_MESSAGE = `Sign-in methods and the account email can only be changed from a signed-in browser or app, not with an API key.`

// The account routes take a signed-in browser or app (#EXP-2864).
export const API_KEY_NOT_ACCEPTED_CODE = `API_KEY_NOT_ACCEPTED`
export const API_KEY_NOT_ACCEPTED_MESSAGE = `This needs a signed-in browser or app. An API key is not accepted here.`

export const TWO_API_KEYS_MESSAGE = `This request carries two different API keys. Send one.`

/** tRPC flavour: refuse an identity-changing mutation reached with a key. */
export async function assertNotApiKeySession(
  db: Context[`db`],
  session: NonNullable<Context[`session`]>
): Promise<void> {
  if (await isApiKeySession(db, session)) {
    throw new TRPCError({
      code: `UNAUTHORIZED`,
      message: API_KEY_IDENTITY_MESSAGE,
    })
  }
}

/** tRPC flavour: for what only a signed-in browser or app may do. FORBIDDEN,
 * so no client reads it as an ended session. */
export async function assertSignedIn(
  db: Context[`db`],
  session: NonNullable<Context[`session`]>,
  where: string
): Promise<void> {
  if (!(await isApiKeySession(db, session))) return
  logSignInEvent({ kind: `key-refused`, where, userId: session.user.id, keyId: session.session.id })
  throw new TRPCError({ code: `FORBIDDEN`, message: API_KEY_NOT_ACCEPTED_MESSAGE })
}

/** tRPC flavour: refuse the agent's own key (a person's key passes). */
export async function assertNotAgentApiKeySession(
  db: Context[`db`],
  session: NonNullable<Context[`session`]>,
  message: string
): Promise<void> {
  if (await isAgentApiKeySession(db, session)) {
    throw new TRPCError({ code: `FORBIDDEN`, message })
  }
}

export const AGENT_KEY_MANAGES_KEYS_MESSAGE = `Agent keys cannot manage API keys`
/** FEED-76: a scoped key reaching anything but /api/mcp. */
export const SCOPED_API_KEY_MESSAGE = `This API key is scoped to selected teams/boards and only works with the MCP endpoint (/api/mcp). Create an unscoped key for the API.`
/** FEED-76: the agent's hidden key must keep the launcher's full access. */
export const AGENT_KEY_SCOPE_MESSAGE = `An agent key cannot be scoped`
export const AGENT_KEY_MANAGES_MCP_MESSAGE = `Agent keys cannot manage MCP servers or their credentials`
/** #EXP-1383: `teamId` confines an AGENT key to one team (never with a
 *  consent `scope`, never on a person's key). */
export const AGENT_KEY_TEAM_MESSAGE = `teamId mints a team agent's key: pass it with purpose 'agent' and no scope`
/** #EXP-2028: `sessionId` binds an AGENT key to one session (never with a
 *  scope or a team). */
export const SESSION_KEY_INPUT_MESSAGE = `sessionId mints a session's agent key: pass it with purpose 'agent', no scope and no teamId`
/** #EXP-2028: only the session's starter, or its device's host, mints its key. */
export const SESSION_KEY_NOT_YOURS_MESSAGE = `That session is not yours: only its starter or its device's host can mint its key`
