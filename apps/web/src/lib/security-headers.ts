// The response-hardening header set the Bun server stamps on every response
// (`server-bun.ts`, gated by SECURITY_HEADERS_ENABLED — baked to 'true' in the
// published image, which is cloud, staging AND the self-host distribution).
// Pure so every deploy shape is a test; `server-bun.ts` itself imports nitro
// internals and cannot load under vitest.

export interface SecurityHeadersEnv {
  /** `CLOUD_INSTANCE` — the opt-in cloud marker (`'true'`). */
  CLOUD_INSTANCE?: string
  /** `BETTER_AUTH_URL` — the app's public base URL. */
  BETTER_AUTH_URL?: string
}

/** True when the configured public base is plain `http://` (the no-domain LAN
 * self-host). Unset or unparsable = https posture. */
function isPlainHttpBase(base: string | undefined): boolean {
  if (!base) return false
  try {
    return new URL(base).protocol === `http:`
  } catch {
    return false
  }
}

// Conservative CSP that allows TanStack Start's inline hydration script,
// Google OAuth redirects and Electric long-poll requests against the same
// origin. Tightening to nonce-based scripts requires a Start-internal change
// and is left as follow-up. The dogfood feedback widget is cloud-only and
// same-origin ('self' covers it); self-hosted instances redirect to the cloud
// feedback board instead of embedding, so no external script-src entry is
// needed.
export function buildSecurityHeaders(
  env: SecurityHeadersEnv
): Record<string, string> {
  const cloud = env.CLOUD_INSTANCE === `true`
  // A plain-http LAN self-host runs the steer relay on `ws://<host>/steer`
  // (INSTALL.md); `wss:` alone would block the live-steer socket there.
  const connectSrc = isPlainHttpBase(env.BETTER_AUTH_URL)
    ? `connect-src 'self' https: wss: ws:`
    : `connect-src 'self' https: wss:`
  return {
    "Content-Security-Policy": [
      `default-src 'self'`,
      // 'wasm-unsafe-eval': the eNet node (EXP-1457) is WebAssembly; it
      // allows compiling wasm, not JS eval.
      `script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'`,
      `style-src 'self' 'unsafe-inline' https://fonts.googleapis.com`,
      // Avatars come from wherever the IdP hosts them (Google, GitHub, any
      // self-hosted OIDC provider) and MCP client icons from their OAuth
      // client registration (`oauth_clients.icon`, any host), so any https image stays
      // allowed here. Content pictures are narrowed in code instead
      // (#EXP-1945, image-actions.json `imageSource`): another website's
      // Markdown / card / result picture is never fetched, it is a link.
      `img-src 'self' data: blob: https:`,
      // blob: a chat's encrypted video or audio, opened in this browser.
      `media-src 'self' blob:`,
      `font-src 'self' data: https://fonts.gstatic.com`,
      connectSrc,
      `frame-src 'self' https://accounts.google.com`,
      `frame-ancestors 'none'`,
      `base-uri 'self'`,
      `form-action 'self' https://accounts.google.com`,
    ].join(`; `),
    "Referrer-Policy": `strict-origin-when-cross-origin`,
    "X-Content-Type-Options": `nosniff`,
    "X-Frame-Options": `SAMEORIGIN`,
    // `includeSubDomains` is cloud-only: on a self-host sharing an apex with
    // other services it would pin EVERY sibling subdomain to https for two
    // years, and HSTS cannot be revoked from the server side.
    "Strict-Transport-Security": cloud
      ? `max-age=63072000; includeSubDomains`
      : `max-age=63072000`,
  }
}

/** #EXP-1766: the self-hosted fonts (public/fonts) are fetched cross-origin by
 *  the MCP Apps views, which run on the host's sandbox origin (often opaque,
 *  `null`), and a font load is always a CORS request. Only the font files get
 *  the wildcard: public OFL binaries, never credentialed. */
export function fontAssetHeaders(pathname: string): Record<string, string> | null {
  if (!/^\/fonts\/[^/]+\.woff2$/.test(pathname)) return null
  return { "Access-Control-Allow-Origin": `*` }
}
