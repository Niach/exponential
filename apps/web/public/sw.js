const CACHE_NAME = `exponential-v4`
// #EXP-2245: the app SHELL for a cold load with the server unreachable (the
// synced rows come from the browser's own store, lib/sync-store). Two caches
// that outlive a CACHE_NAME bump:
// * pages: the last answer of each app page's navigation, by path. Still
//   network-first: a reachable server always answers; the copy only stands
//   in when the request fails. A page never opened on this browser falls
//   back to Home's copy. The HTML is the same signed-out shell for everyone
//   (the app renders in the browser); a sign-out drops it all the same.
// * assets: the build's hashed files (`/assets/…`, immutable by name),
//   cache-first, and the other static files the app loads (fonts, wasm),
//   network-first with the copy as the fallback.
// Both are bounded (oldest entries go first).
const PAGES_CACHE_NAME = `exponential-pages`
const ASSETS_CACHE_NAME = `exponential-assets`
const PAGES_MAX = 40
const ASSETS_MAX = 600
const OFFLINE_HOME = `/home`

async function putBounded(cacheName, key, response, max) {
  const cache = await caches.open(cacheName)
  await cache.put(key, response)
  const keys = await cache.keys()
  // `keys()` is in insertion order: the oldest go first.
  for (const stale of keys.slice(0, Math.max(0, keys.length - max))) await cache.delete(stale)
}

/** The pages of the signed-in app (a navigation outside it is not kept). */
const isAppPage = (pathname) =>
  pathname === OFFLINE_HOME || [`/t/`, `/chats`, `/needs-you`, `/drafts`, `/inbox`, `/ci`, `/devices`, `/settings`, `/assistant`, `/teams`].some((prefix) => pathname.startsWith(prefix))

async function navigate(request, url) {
  // One copy per path: the query never changes the shell.
  const key = new Request(new URL(url.pathname, url.origin).href)
  try {
    const response = await fetch(request)
    if (response.ok && response.type === `basic` && isAppPage(url.pathname) && (response.headers.get(`content-type`) ?? ``).includes(`text/html`)) {
      await putBounded(PAGES_CACHE_NAME, key, response.clone(), PAGES_MAX).catch(() => {})
    }
    return response
  } catch {
    const pages = await caches.open(PAGES_CACHE_NAME)
    const cached = await pages.match(key)
    if (cached) return cached
    // Never opened here: Home, if this browser has it.
    if (isAppPage(url.pathname) && (await pages.match(new Request(new URL(OFFLINE_HOME, url.origin).href)))) {
      return Response.redirect(new URL(OFFLINE_HOME, url.origin).href, 302)
    }
    return Response.error()
  }
}

async function hashedAsset(request) {
  const cached = await caches.match(request, { cacheName: ASSETS_CACHE_NAME })
  if (cached) return cached
  const response = await fetch(request)
  if (response.ok && response.type === `basic`) await putBounded(ASSETS_CACHE_NAME, request, response.clone(), ASSETS_MAX).catch(() => {})
  return response
}

async function staticFile(request) {
  try {
    const response = await fetch(request)
    if (response.ok && response.type === `basic`) await putBounded(ASSETS_CACHE_NAME, request, response.clone(), ASSETS_MAX).catch(() => {})
    return response
  } catch {
    return (await caches.match(request)) ?? Response.error()
  }
}
const STATIC_ASSETS = [`/icon-192.png`, `/icon-512.png`, `/apple-touch-icon.png`, `/favicon.svg`, `/logo-dark.svg`, `/logo-light.svg`]

// EXP-1635: the manifest's `share_target` POST. The one pending share (fields
// + files) waits in its OWN cache, `lib/share/pending-share.ts` is the reader,
// until `/share` hands it on. Its cache outlives a CACHE_NAME bump: a share
// must survive a worker update. A browser with no worker reaches the server's
// fallback (`routes/api/share-target.ts`) instead.
const SHARE_CACHE_NAME = `exponential-share`
const SHARE_TARGET_PATH = `/api/share-target`
const SHARE_PAGE_PATH = `/share`
const SHARE_META_KEY = `/__share/meta`
const shareFileKey = (index) => `/__share/file/${index}`

const shareField = (form, name) => {
  const value = form.get(name)
  return typeof value === `string` ? value : ``
}

// #EXP-3045: a file that could not be kept is named on `/share`; with no
// cache at all the text rides the search params (lib/share/share-target-fallback.ts)
// and `lost` says how many files did not make it.
const SHARE_FIELD_MAX = 2000
function shareRedirect(params) {
  const url = new URL(SHARE_PAGE_PATH, self.location.origin)
  for (const [name, value] of Object.entries(params)) if (value) url.searchParams.set(name, value.slice(0, SHARE_FIELD_MAX))
  return Response.redirect(url.href, 303)
}

async function stashShare(request) {
  let fields = {}
  // Unread, the share may hold files: `lost` without a number.
  let shared = null
  try {
    const form = await request.formData()
    fields = { title: shareField(form, `title`), text: shareField(form, `text`), url: shareField(form, `url`) }
    shared = form.getAll(`files`).filter((file) => typeof file !== `string` && (file.size > 0 || file.name))
    // Single pending share: a new one replaces whatever was waiting.
    await caches.delete(SHARE_CACHE_NAME)
    const cache = await caches.open(SHARE_CACHE_NAME)
    const files = []
    const missing = []
    for (const file of shared) {
      try {
        if (file.size === 0) throw new Error(`empty file`)
        await cache.put(shareFileKey(files.length), new Response(file))
        files.push(file)
      } catch {
        missing.push(file.name)
      }
    }
    await cache.put(
      SHARE_META_KEY,
      Response.json({
        ...fields,
        files: files.map(({ name, type, lastModified }) => ({ name, type, lastModified })),
        missing,
      })
    )
  } catch (error) {
    console.warn(`share target`, error)
    // A half-written share is none.
    await caches.delete(SHARE_CACHE_NAME).catch(() => false)
    return shareRedirect({ ...fields, lost: shared === null ? `files` : shared.length > 0 ? String(shared.length) : `` })
  }
  return shareRedirect({})
}

self.addEventListener(`install`, (event) => {
  event.waitUntil(caches.open(CACHE_NAME).then((cache) => cache.addAll(STATIC_ASSETS)))
  // #EXP-2245: Home's shell from the start (the page that installed this
  // worker was loaded before it could keep anything). Best-effort.
  event.waitUntil(
    fetch(OFFLINE_HOME)
      .then((response) =>
        response.ok && (response.headers.get(`content-type`) ?? ``).includes(`text/html`)
          ? putBounded(PAGES_CACHE_NAME, new Request(new URL(OFFLINE_HOME, self.location.origin).href), response, PAGES_MAX)
          : undefined
      )
      .catch(() => {})
  )
  self.skipWaiting()
})

self.addEventListener(`activate`, (event) => {
  event.waitUntil(
    caches.keys().then((keys) => Promise.all(keys.filter((k) => ![CACHE_NAME, SHARE_CACHE_NAME, PAGES_CACHE_NAME, ASSETS_CACHE_NAME].includes(k)).map((k) => caches.delete(k))))
  )
  self.clients.claim()
})

self.addEventListener(`fetch`, (event) => {
  const { request } = event
  const url = new URL(request.url)

  // Only handle same-origin requests
  if (url.origin !== self.location.origin) return

  if (request.method === `POST` && url.pathname === SHARE_TARGET_PATH) {
    event.respondWith(stashShare(request))
    return
  }

  // Skip API routes entirely — and server-function RPCs with them (EXP-632):
  // they are POST-shaped data calls whose responses must never be replayed
  // from a cache, and a cached HTML shell answered for one would break the
  // page far more quietly than a failed request.
  if (url.pathname.startsWith(`/api/`) || url.pathname.startsWith(`/_serverFn/`)) return

  // Cache-first for explicitly listed static assets only (icons, logos)
  if (STATIC_ASSETS.some((asset) => url.pathname === asset)) {
    event.respondWith(caches.match(request).then((cached) => cached || fetch(request).then((response) => {
      if (response.ok) {
        const clone = response.clone()
        caches.open(CACHE_NAME).then((cache) => cache.put(request, clone))
      }
      return response
    })))
    return
  }

  if (request.method !== `GET`) return

  // #EXP-2245: the shell (see the top).
  if (request.mode === `navigate`) {
    event.respondWith(navigate(request, url))
    return
  }
  if (url.pathname.startsWith(`/assets/`)) {
    event.respondWith(hashedAsset(request))
    return
  }
  event.respondWith(staticFile(request))
})

// #EXP-2245: a sign-out drops the kept pages (lib/sync-store).
self.addEventListener(`message`, (event) => {
  if (event.data?.t === `signed-out`) event.waitUntil(caches.delete(PAGES_CACHE_NAME))
})
