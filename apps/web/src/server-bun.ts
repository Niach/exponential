// Custom Nitro server entry, wired up via `nitro({ entry: ... })` in
// vite.config.ts. Near-verbatim copy of Nitro's stock bun preset
// runtime — the only deviation is `idleTimeout: 255` inside the srvx
// `bun: {}` options block.
//
// Why we own this file:
// Bun.serve defaults idleTimeout to 10s, while Electric SQL long-polls
// regularly block ~20s on the server. On the Traefik → Bun keep-alive
// connection that surfaces as `502 Bad Gateway error=EOF` for every
// shape long-poll and breaks realtime sync. Setting idleTimeout to 255
// (Bun's max) keeps the connection alive for the full long-poll window.
//
// `nitro.entry` is a public NitroConfig field; srvx's `bun` option is
// typed `Omit<Bun.Serve.Options, "fetch">` and is forwarded directly
// into Bun.serve, so this is the framework-supported extension point —
// no patching of generated bundles, no runtime monkey-patching.
//
// A second Bun knob lives OUTSIDE this file (REV2-6): Bun also caps
// simultaneous OUTBOUND fetch() calls at 256 per process
// (BUN_CONFIG_MAX_HTTP_REQUESTS). The Electric shape proxy
// (lib/electric-proxy.ts) holds one outbound fetch open ~20-60s per live
// long-poll and every synced client runs 14 of them, so the default
// saturates at ~18 clients — and once saturated, EVERY other outbound
// fetch (GitHub App tokens, push relay, Creem, steer relay) queues behind
// the long-polls. The var is read by the Bun runtime at process start, so
// it cannot be set here; the web Dockerfile bakes
// ENV BUN_CONFIG_MAX_HTTP_REQUESTS=65336 (Bun's max), and the boot check
// below warns when the compiled server runs without it.

// The `#nitro/*` ids are Nitro's own runtime + virtual modules, resolved by
// Nitro at build time (the stock preset imports them the same way).
// @ts-expect-error — virtual module resolved by Nitro at build time.
import "#nitro/virtual/polyfills"
// #LOGS-2: diagnostics FIRST (a no-op unless GLITCHTIP_INTERNAL_URL +
// SENTRY_DSN_SERVER are set): @sentry/bun instruments Bun.serve, which srvx
// calls below.
import "@/lib/observability/server"
import { captureException } from "@sentry/bun"
import { serve } from "srvx/bun"
import wsAdapter from "crossws/adapters/bun"
import { useNitroApp } from "nitro/app"
// @ts-expect-error — Nitro runtime module resolved at build time.
import { startScheduleRunner } from "#nitro/runtime/task"
// @ts-expect-error — Nitro runtime module resolved at build time.
import { trapUnhandledErrors } from "#nitro/runtime/error/hooks"
// @ts-expect-error — Nitro runtime module resolved at build time.
import { resolveWebsocketHooks } from "#nitro/runtime/app"
// @ts-expect-error — Nitro runtime module resolved at build time.
import { setupCloseHooks } from "#nitro/runtime/shutdown"
import { bootstrapBeforeListen } from "@/lib/bootstrap-cloud"
import { bootstrapSelfHosted } from "@/lib/bootstrap-self-hosted"
import { startFcmTokenSweepScheduler } from "@/lib/fcm-token-sweep"
import { startComposerDraftSweepScheduler } from "@/lib/composer-draft-sweep"
import { startEmailDeliverySweepScheduler } from "@/lib/email-delivery-sweep"
import { startDeviceCodeSweepScheduler } from "@/lib/device-code-sweep"
import { startEndAccessRetry } from "@/lib/auth/end-access-retry"
import { startDeviceCommandSweepScheduler } from "@/lib/device-command-sweep"
import { kickImportWorker } from "@/lib/import/kick"
import { startEmailDigestScheduler } from "@/lib/notification-email-digest"
import { startBoardTrashScheduler } from "@/lib/board-trash"
import { startSessionWatchdog } from "@/lib/sessions/watchdog"
import { startContractStepScheduler } from "@/lib/contract-step-scheduler"
import { startLiveActivityScheduler } from "@/lib/integrations/live-activities"
import { startDiskKeyCheck } from "@/lib/cloud/disk-keys"
import { startEmcpSchedulers } from "@/lib/emcp/schedulers"
import { importLegacyMcpOAuthAtBoot } from "@/lib/auth/legacy-mcp-oauth"
import { startSessionAttachmentSweepScheduler } from "@/lib/session-attachment-sweep"
import { startAttachmentSizeBackfillScheduler } from "@/lib/attachment-size-backfill"
import { startIssueEmbeddingScheduler } from "@/lib/issue-embeddings"
import { startMemoryWatch } from "@/lib/memory-watch"
import { startStorageWatch } from "@/lib/storage/watch"
import { isCloudHostUpgrade, upgradeCloudHost, withCloudHostSockets } from "@/lib/cloud/bun-socket"
import {
  captureLanding,
  captureReturnVisit,
} from "@/lib/conversion/capture"
import { isClientAbort, markRequestStart } from "@/lib/client-abort"
import { MAX_REQUEST_BODY_BYTES } from "@/lib/request-body-limit"
import { buildSecurityHeaders, fontAssetHeaders } from "@/lib/security-headers"
import {
  classifyRequestPath,
  recordRequest,
} from "@/lib/metrics/registry"

// Apply the custom trigger SQL, run the one-shot data migrations and promote
// initial admins. Idempotent; bootstrapCloud() retries internally with backoff
// until the pass applies cleanly (the promise never rejects), so a boot-time DB
// hiccup can't leave the instance running trigger-less (REV-18). serve() below
// awaits a self-hosted instance's first pass: it listens only on migrated data
// (round 9 §14.1). Calling from server-bun.ts keeps the entire bootstrap module
// (and its drizzle/pg deps) out of the client bundle.
const bootstrapped = bootstrapBeforeListen()

// #ERR-1: schema drops run as deferred contract steps (db/contract-steps.ts),
// recorded at boot and applied once the previous container is long gone.
startContractStepScheduler()

// Self-hosted only: start the outbound PR-merge poller (no-op on cloud, which
// uses the GitHub webhook at /api/webhooks/github instead).
bootstrapSelfHosted()

// Push-first email digest: periodic sweep bundling notifications still unread
// ~1h after the push went out into one email per user (no-op without an email
// transport). In-process guard only — see the module for the multi-instance
// story.
startEmailDigestScheduler()

// Board trash: periodic sweep that hard-deletes boards trashed longer than
// the 48h retention window and reclaims their attachment blobs. In-process
// guard only; the row delete is the atomic multi-instance claim.
startBoardTrashScheduler()

// Sessions (NEW-1): the watchdog, every minute — a queued session nobody
// claims, a live one whose device stopped heartbeating, a busy one that
// reports nothing, pending input nobody delivers: flagged on the row, said
// once in the parent's conversation, nudged to the device.
startSessionWatchdog()

// #EXP-1639: Live Activities / Live Updates, every 30 s — each followed
// session's content, sealed to the phone, on a change only.
startLiveActivityScheduler()

// Conversation + Guide uploads (EXP-1291): periodic reclaim of owner-less
// attachments rows no Guide references, past the grace window — unreachable
// bytes that would otherwise count against the team's storage budget.
startSessionAttachmentSweepScheduler()

// Attachment sizes (EXP-955): periodic pass finalizing rows still at
// `size_bytes = 0` (legacy rows, signed uploads that never finalized) against
// their stored object, through the one finalize function.
startAttachmentSizeBackfillScheduler()

// Issue embeddings (#NEW-134): periodic pass embedding the issues whose
// vector is missing or older than the issue, in small batches, inside this
// process or the host's one embedder (ISSUE_EMBEDDER_URL; no third party). A
// no-op without pgvector, the model on disk, or with ISSUE_EMBEDDINGS=off.
startIssueEmbeddingScheduler()

// Memory watch (#EXP-2133): alerts before the host or a container runs out of
// memory. A no-op unless MEMORY_WATCH=on.
startMemoryWatch()
// Storage watch (#PERF-33): the object store's latency and our own call rate,
// one line a minute. Runs with the memory watch.
startStorageWatch()

// FCM tokens: periodic sweep deleting token rows not re-registered within the
// staleness window — the server-side backstop for sign-outs whose best-effort
// unregister never landed and for old client builds that never unregister.
startFcmTokenSweepScheduler()

// Device codes (EXP-403): periodic sweep deleting abandoned CLI-login rows —
// the plugin only deletes rows whose grant resolves, and /device/code is
// unauthenticated, so unpolled leftovers would accumulate unboundedly.
startDeviceCodeSweepScheduler()
startComposerDraftSweepScheduler()
startEmailDeliverySweepScheduler()

// Access that a password reset could not end at once: every minute.
startEndAccessRetry()

// Device commands: hourly sweep deleting rows a device already completed
// (`done`/`failed`) past the retention window — completion results are only
// ever read live, so the rows are unread history that would otherwise grow
// for the life of the instance. `pending` rows are never touched.
startDeviceCommandSweepScheduler()

// better-auth 1.7 (oauth-provider): the 1.6 MCP clients' secrets, sealed with
// the auth secret, once (migration 0267 moved everything else).
void importLegacyMcpOAuthAtBoot()

// eMCP (#EXP-1491): refuses to boot on a malformed VAULT_KEY; daily, the
// vault sweep re-seals legacy, plaintext and retired-key values under the
// current key, and `mcp_calls` rows past 90 days are purged.
startEmcpSchedulers()

// A server that commands cloud hosts: refuses to boot without a VAULT_KEY of
// its own, and says so when a stored disk key does not open.
startDiskKeyCheck()

// EXP-630: tracker imports. Claims `ready` / `previewing` / stale `running`
// jobs atomically (one UPDATE with a fresh claim token), runs them in-process
// and wipes stored credentials on terminal states and after 24 h. Multi-
// replica safe by construction: a replica that lost its claim aborts.
// Started through the kick latch (a dynamic import of the worker). The
// worker reaches @/lib/storage (aws-sdk); ANY edge from this entry graph into
// that subgraph makes rollup emit the SSR chunk with
// `attachRouterServerSsrUtils` unbound (see bun-s3-cleanup.ts) and every
// request of the built server 500s. `scripts/fix-server-trace.ts` binds it
// after the build and fails the build when it cannot (release train
// 2026-09-24).
kickImportWorker()

// REV2-6 warn-only boot check — see the header comment. Bun read
// BUN_CONFIG_MAX_HTTP_REQUESTS before this code ran, so a bad value can only
// be reported, not repaired. 4096 (~290 synced clients) is the "clearly
// intentional" floor: the official image (65336) and any sane manual override
// stay silent. The `!(x >= 4096)` form catches unset/NaN/low in one condition.
const outboundFetchCap = Number(process.env.BUN_CONFIG_MAX_HTTP_REQUESTS)
if (!(outboundFetchCap >= 4096)) {
  console.warn(
    `[server-bun] BUN_CONFIG_MAX_HTTP_REQUESTS=` +
      `${process.env.BUN_CONFIG_MAX_HTTP_REQUESTS ?? `<unset — Bun defaults to 256>`}. ` +
      `Each synced client holds 16 concurrent Electric long-poll fetches through ` +
      `this process; ~16 clients saturate Bun's 256 default and stall ALL other ` +
      `outbound fetches. Export BUN_CONFIG_MAX_HTTP_REQUESTS=65336 in the process ` +
      `environment before starting bun (the official Docker image already does).`
  )
}

const port =
  Number.parseInt(process.env.NITRO_PORT || process.env.PORT || ``) || 3000
const host = process.env.NITRO_HOST || process.env.HOST
const cert = process.env.NITRO_SSL_CERT
const key = process.env.NITRO_SSL_KEY

const nitroApp = useNitroApp()
// #LOGS-2: an error a route handler threw (h3 turns it into a 500) still
// reaches diagnostics. Server functions report theirs in start.tsx.
// A client that hung up mid-request is expected traffic, not a fault.
nitroApp.hooks?.hook(`error`, (error, context) => {
  if (isClientAbort(error, context?.event?.req)) return
  captureException(error)
})
const securityHeadersEnabled = process.env.SECURITY_HEADERS_ENABLED === `true`

// The header set itself (CSP, HSTS, …) and its per-deploy variations live in
// `lib/security-headers.ts`, where they are unit-tested.
const SECURITY_HEADERS = buildSecurityHeaders({
  CLOUD_INSTANCE: process.env.CLOUD_INSTANCE,
  BETTER_AUTH_URL: process.env.BETTER_AUTH_URL,
})

function withSecurityHeaders(response: Response): Response {
  if (!securityHeadersEnabled) return response
  for (const [key, value] of Object.entries(SECURITY_HEADERS)) {
    if (!response.headers.has(key)) {
      response.headers.set(key, value)
    }
  }
  return response
}

// Nothing served by an app instance belongs in a search index — every surface
// is member-only (EXP-180), and the indexable product surface is the marketing
// site. The `noindex` meta from
// __root.tsx only reaches crawlers that parse the HTML head; this header also
// covers attachments, API JSON, and crawlers that never render. Ungated
// (SECURITY_HEADERS_ENABLED can be switched off when a proxy owns that set; no
// deploy may opt out of noindex). Unfurlers ignore robots directives, so OG
// previews still work.
function withNoindexHeader(response: Response): Response {
  if (!response.headers.has(`X-Robots-Tag`)) {
    response.headers.set(`X-Robots-Tag`, `noindex`)
  }
  return response
}

// The embeddable widget artifacts (apps/web/public/widget/, built by
// packages/widget) are loaded by third-party pages. Stable filenames with
// moderate TTLs instead of hashed bundles: a hashed widget.js would 404 for
// cached loaders across deploys. ACAO on scripts is defensive (classic
// script tags don't need CORS; API calls carry their own CORS headers).
function withWidgetAssetHeaders(req: Request, response: Response): Response {
  const pathname = new URL(req.url).pathname
  if (!pathname.startsWith(`/widget/`)) return response
  response.headers.set(`Access-Control-Allow-Origin`, `*`)
  response.headers.set(
    `Cache-Control`,
    pathname.endsWith(`/loader.js`)
      ? `public, max-age=300, stale-while-revalidate=86400`
      : `public, max-age=3600, stale-while-revalidate=86400`
  )
  return response
}

// #EXP-1766: the MCP Apps views load the self-hosted mono face from another
// origin (`fontAssetHeaders`, unit-tested in lib/security-headers.ts).
function withFontAssetHeaders(req: Request, response: Response): Response {
  const headers = fontAssetHeaders(new URL(req.url).pathname)
  if (!headers) return response
  for (const [key, value] of Object.entries(headers)) response.headers.set(key, value)
  return response
}

// The reporter magic-link page: the /support/<token> URL IS the credential,
// so the page must never leak it through the Referer header (the SPA also
// sets a same-named meta tag; this covers direct navigations before hydration
// and wins over the global strict-origin policy). Set unconditionally — the
// header is harmless on the API siblings.
function withSupportPageHeaders(req: Request, response: Response): Response {
  const pathname = new URL(req.url).pathname
  if (pathname !== `/support` && !pathname.startsWith(`/support/`)) {
    return response
  }
  response.headers.set(`Referrer-Policy`, `no-referrer`)
  response.headers.set(`X-Robots-Tag`, `noindex, nofollow`)
  return response
}

// h3 (inside the nitro chunk) can hand back its lazy NodeResponse wrapper —
// it masquerades as a Response via Symbol.hasInstance/prototype games, but
// Bun.serve requires the real native class and otherwise logs "Expected a
// Response object" and serves its default page. The wrapper exposes a
// `_response` getter that materializes the native Response; use it, with a
// copy-construct fallback for any other imposter.
function ensureNativeResponse(res: Response): Response {
  if (res.constructor === Response) return res
  const materialized = (res as unknown as { _response?: Response })._response
  if (materialized?.constructor === Response) return materialized
  return new Response(res.body, res)
}

// The one non-websocket request pipeline (both _fetch variants call it).
// The finally-side timing feeds the admin performance page's per-class
// request rates (EXP-553); shape-live durations include the ~20s long-poll
// window by design.
async function handleRequest(req: Request): Promise<Response> {
  captureLanding(req)
  captureReturnVisit(req)
  const url = new URL(req.url)
  const start = performance.now()
  markRequestStart(req, start)
  try {
    return withNoindexHeader(
      withSecurityHeaders(
        withSupportPageHeaders(
          req,
          withWidgetAssetHeaders(
            req,
            withFontAssetHeaders(
              req,
              ensureNativeResponse(await nitroApp.fetch(req))
            )
          )
        )
      )
    )
  } finally {
    recordRequest(
      classifyRequestPath(url.pathname, url.searchParams),
      performance.now() - start
    )
  }
}

// Replaced per build by Nitro (the stock preset reads the same flag).
const hasWebSocket = Boolean(import.meta._websocket)

let _fetch: (req: Request) => Response | Promise<Response> = handleRequest
const ws = hasWebSocket
  ? wsAdapter({ resolve: resolveWebsocketHooks })
  : undefined

if (hasWebSocket && ws) {
  _fetch = (req: Request) => {
    if (req.headers.get(`upgrade`) === `websocket`) {
      type BunWebSocketServer = Parameters<typeof ws.handleUpgrade>[1]
      const server = (
        req as unknown as { runtime: { bun: { server: BunWebSocketServer } } }
      ).runtime.bun.server
      const upgraded = ws.handleUpgrade(req, server)
      // crossws returns Response | undefined for non-upgrade fall-through;
      // the guard above ensures we only get here on websocket requests.
      return upgraded as Response | Promise<Response>
    }
    return handleRequest(req)
  }
}

// #EXP-2366: the cloud hosts' WebSocket (lib/cloud/bun-socket.ts), before
// anything else; a host authenticates by its signed hello, not a session.
const _appFetch = _fetch
_fetch = (req: Request) => {
  if (isCloudHostUpgrade(req)) {
    const server = (
      req as unknown as { runtime: { bun: { server: Parameters<typeof upgradeCloudHost>[1] } } }
    ).runtime.bun.server
    return upgradeCloudHost(req, server) as Response
  }
  return _appFetch(req)
}

await bootstrapped

const server = serve({
  port,
  hostname: host,
  tls: cert && key ? { cert, key } : undefined,
  fetch: _fetch,
  // srvx's graceful shutdown closes the listener on SIGTERM but leaves the
  // process alive (the schedulers keep the loop busy): the handler below
  // owns the signals instead.
  gracefulShutdown: false,
  bun: {
    idleTimeout: 255,
    maxRequestBodySize: MAX_REQUEST_BODY_BYTES,
    websocket: withCloudHostSockets(hasWebSocket ? ws?.websocket : undefined) as never,
  },
})

setupCloseHooks(server)
trapUnhandledErrors()

// In the image bun is PID 1, which gets no default SIGTERM action: without a
// handler `docker stop` waits out its timeout and SIGKILLs. Stop accepting,
// give in-flight requests a short drain (Electric long-polls would hold a
// full drain for ~20s), then exit; a second signal exits at once. The image
// smoke and `smoke-server.ts --boot` fail a stop slower than 5s.
const SHUTDOWN_DRAIN_MS = 3_000
let shuttingDown = false
for (const signal of [`SIGTERM`, `SIGINT`] as const) {
  process.on(signal, () => {
    if (shuttingDown) process.exit(0)
    shuttingDown = true
    setTimeout(() => process.exit(0), SHUTDOWN_DRAIN_MS).unref()
    void Promise.resolve(server.close()).finally(() => process.exit(0))
  })
}

if (import.meta._tasks) {
  startScheduleRunner({ waitUntil: server.waitUntil })
}

export default {}
