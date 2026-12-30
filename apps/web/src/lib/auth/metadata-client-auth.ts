import type { BetterAuthPlugin, GenericEndpointContext } from "better-auth"
import { generateRandomString } from "better-auth/crypto"
import { tryGetCurrentAuthEndpointContext } from "@better-auth/core/context"
import { createCimdClientDiscovery, type cimd } from "@better-auth/cimd"
import { extendOAuthProvider } from "@better-auth/oauth-provider"

// #EXP-1153: a client named by its metadata document may offer MORE than one
// way to sign in at the token endpoint. ChatGPT's document prefers
// `private_key_jwt` (`token_endpoint_auth_method`) and lists `none` beside it
// (`token_endpoint_auth_methods_supported`): ChatGPT itself signs, OpenAI's
// plugin portal sends `none` with PKCE. @better-auth/cimd stores the preferred
// one and refuses every other, so the portal could never connect.
//
// This is that plugin with one step around it: on a token request that signs
// in with `none`, a client whose OWN document lists `none` is read as the
// public client it says it may be. Three limits keep a client that signs as
// safe as before:
// - A request that presents a signature or a secret is judged by it, never let
//   through as `none`; the stored row and every other endpoint are unchanged.
// - A code needs its PKCE verifier and an https callback: on a loopback one
//   any program on the machine could pose as the client.
// - A refresh token needs to have been ISSUED to an unsigned request. The token
//   says so itself (UNSIGNED_REFRESH), and only its hash is stored, so the mark
//   can't be added to a stolen token of a signed sign-in.

type CimdOptions = Parameters<typeof cimd>[0]
type Discovery = ReturnType<typeof createCimdClientDiscovery>

const TOKEN_PATH = `/oauth2/token`
/** Opens a refresh token issued to an unsigned request; the default token is
 *  letters only. */
export const UNSIGNED_REFRESH = `unsigned_`
// More documents than the plugin fetches within its 60 min cache (120 a
// minute), so a flood of client URLs can't push out one it still trusts.
const MAX_REMEMBERED = 10_000
// Past the plugin's own 5 KB cap, which refuses the document.
const MAX_DOCUMENT_CHARS = 16_384

/** The document's own list names `none`. */
export function documentAllowsNone(document: unknown): boolean {
  const listed = (document as { token_endpoint_auth_methods_supported?: unknown } | null)?.token_endpoint_auth_methods_supported
  return Array.isArray(listed) && listed.includes(`none`)
}

/** A token request that presents no proof of the client at all: a code with
 *  its PKCE verifier, or a refresh token that was issued to such a request. */
export function signsInWithNone(ctx: Pick<GenericEndpointContext, `path` | `body` | `headers` | `request`>): boolean {
  if (ctx.path !== TOKEN_PATH) return false
  const body = (ctx.body ?? {}) as Record<string, unknown>
  const headers = ctx.request?.headers ?? ctx.headers
  if (!headers || headers.get(`authorization`)) return false
  if ([`client_assertion`, `client_assertion_type`, `client_secret`].some((name) => body[name] !== undefined)) return false
  const starts = (name: string, prefix: string) => typeof body[name] === `string` && body[name].startsWith(prefix)
  if (body.grant_type === `refresh_token`) return starts(`refresh_token`, UNSIGNED_REFRESH)
  return body.grant_type === `authorization_code` && Boolean(body.code_verifier) && starts(`redirect_uri`, `https://`)
}

/** The provider's `generateRefreshToken`: its default, marked when the request
 *  it answers is unsigned. Outside a request: unmarked. */
export function generateRefreshToken(): string {
  const token = generateRandomString(32, `A-Z`, `a-z`)
  const ctx = tryGetCurrentAuthEndpointContext()
  return ctx && signsInWithNone(ctx as GenericEndpointContext) ? `${UNSIGNED_REFRESH}${token}` : token
}

/** A map that drops its oldest entry past MAX_REMEMBERED. */
function put<V>(map: Map<string, V>, key: string, value: V) {
  map.delete(key)
  map.set(key, value)
  if (map.size > MAX_REMEMBERED) map.delete(map.keys().next().value!)
}

/** The plugin's validation strips the methods list, so it is read off the body
 *  as it streams to the plugin (which keeps its own size cap and validation).
 *  `take` hands out, once, what the LAST fetch's body said: undefined = it
 *  brought no readable document (a 304, an error page). */
export function watchDocuments(fetchDocument: CimdOptions[`fetchClientMetadataResource`]) {
  const seen = new Map<string, boolean>()
  const watched: typeof fetchDocument = async (input, init) => {
    const url = input instanceof Request ? input.url : String(input)
    seen.delete(url)
    const response = await fetchDocument(input, init)
    if (response.status !== 200 || response.redirected || !response.body) return response
    const decoder = new TextDecoder()
    let text: string | null = ``
    const body = response.body.pipeThrough(
      new TransformStream<Uint8Array, Uint8Array>({
        transform(chunk, controller) {
          if (text !== null) text = text.length > MAX_DOCUMENT_CHARS ? null : text + decoder.decode(chunk, { stream: true })
          controller.enqueue(chunk)
        },
        flush() {
          if (text === null) return
          try {
            put(seen, url, documentAllowsNone(JSON.parse(text + decoder.decode())))
          } catch {
            // Not JSON: the plugin refuses the document itself.
          }
        },
      })
    )
    return new Response(body, { status: response.status, headers: response.headers })
  }
  return {
    fetch: watched,
    take(clientId: string) {
      const listed = seen.get(clientId)
      seen.delete(clientId)
      return listed
    },
  }
}

export function metadataClientDiscovery(options: CimdOptions): Discovery {
  // A client missing here is held to its stored method.
  const allowsNone = new Map<string, true>()
  const documents = watchDocuments(options.fetchClientMetadataResource)
  const discovery = createCimdClientDiscovery({ ...options, fetchClientMetadataResource: documents.fetch })
  return {
    ...discovery,
    // The provider's own fetches (a client's keys) are not documents.
    fetchClientMetadataResource: options.fetchClientMetadataResource,
    resolve: async (ctx, clientId, existing) => {
      // Throws on a document the plugin refuses, so what follows only ever
      // reads an accepted one.
      let client: Awaited<ReturnType<Discovery[`resolve`]>>
      let listed: boolean | undefined
      try {
        client = await discovery.resolve(ctx, clientId, existing)
      } finally {
        // Also when refused: anyone can name a URL, so nothing of it is kept.
        listed = documents.take(clientId)
      }
      if (listed === false) allowsNone.delete(clientId)
      else if (listed || allowsNone.has(clientId)) put(allowsNone, clientId, true)
      if (client?.tokenEndpointAuthMethod !== `private_key_jwt` || !allowsNone.has(clientId)) return client
      // A copy for this request alone: the row and its other readers keep the
      // stored method.
      return signsInWithNone(ctx) ? { ...client, tokenEndpointAuthMethod: `none` as const } : client
    },
  }
}

/** `cimd()` with the discovery above. */
export function metadataClients(options: CimdOptions) {
  const discovery = metadataClientDiscovery(options)
  return {
    id: `cimd`,
    init(ctx) {
      extendOAuthProvider(ctx, { clientDiscovery: discovery })
    },
  } satisfies BetterAuthPlugin
}
