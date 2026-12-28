import { metadataClientHost } from "./mcp-oauth-config"

// #EXP-1153: one log line per refused POST /api/auth/oauth2/token. The
// provider answers a refusal to the client alone and stores nothing, so a
// client that hides the answer (OpenAI's plugin portal: "Internal service
// error") left no trace of why. Never in the line: the code, a token, a
// secret, the client's signature, the PKCE verifier, a registered client's id.

const TOKEN_PATH = `/api/auth/oauth2/token`
const MAX_LINES_PER_MINUTE = 30

type Presented = { client: string; method: string; grant: string; pkce: boolean }

let windowStart = 0
let lines = 0

function underCap(now: number): boolean {
  if (now - windowStart >= 60_000) {
    windowStart = now
    lines = 0
  }
  lines += 1
  return lines <= MAX_LINES_PER_MINUTE
}

const short = (value: unknown, max: number): string => (typeof value === `string` ? value.slice(0, max) : ``)

/** How the client signed in to the token endpoint, by the parameters it sent
 *  (never their values). Null when the body cannot be read. */
export async function presentedTokenClient(request: Request): Promise<Presented | null> {
  try {
    const body = new URLSearchParams(await request.text())
    const clientId = body.get(`client_id`) ?? ``
    const scheme = (request.headers.get(`authorization`) ?? ``).split(` `)[0].toLowerCase()
    const method =
      body.has(`client_assertion`) || body.has(`client_assertion_type`)
        ? `private_key_jwt`
        : scheme
          ? scheme === `basic` ? `client_secret_basic` : `other_authorization`
          : body.has(`client_secret`)
            ? `client_secret_post`
            : `none`
    const grant = body.get(`grant_type`) ?? ``
    return {
      // A metadata client's id is a public address; its query is not needed.
      client: metadataClientHost(clientId) ? clientId.split(/[?#]/)[0].slice(0, 200) : clientId ? `registered` : `missing`,
      method,
      grant: [`authorization_code`, `refresh_token`].includes(grant) ? grant : grant ? `other` : `missing`,
      pkce: body.has(`code_verifier`),
    }
  } catch {
    return null
  }
}

/** Runs the token request and logs it when it is refused. The answer passes
 *  through untouched; any other path costs nothing. */
export async function withTokenRefusalLog(
  request: Request,
  handle: (request: Request) => Promise<Response>,
  log: (line: string) => void = (line) => console.warn(line),
  now: () => number = Date.now
): Promise<Response> {
  if (new URL(request.url).pathname !== TOKEN_PATH) return handle(request)
  const form = (request.headers.get(`content-type`) ?? ``).toLowerCase().startsWith(`application/x-www-form-urlencoded`)
  const presented = form ? presentedTokenClient(request.clone()) : null
  const response = await handle(request)
  if (response.status < 400 || !underCap(now())) return response
  const answer = (await response.clone().json().catch(() => null)) as Record<string, unknown> | null
  // JSON, so a client's own text cannot start a new log line.
  log(
    `[auth] token request refused ${JSON.stringify({
      status: response.status,
      error: short(answer?.error ?? answer?.code, 60),
      reason: short(answer?.error_description ?? answer?.message, 160),
      ...((await presented) ?? { client: `unread` }),
      agent: short(request.headers.get(`user-agent`), 80),
    })}`
  )
  return response
}
