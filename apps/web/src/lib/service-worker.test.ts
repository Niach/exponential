// @vitest-environment node
// #EXP-2245: the service worker's app shell (public/sw.js). A cold load with
// the server unreachable gets the page's last answer and the build's files
// from the browser's caches; with the server reachable nothing changes
// (pages stay network-first); API calls are never touched; the kept pages
// are bounded and go with a sign-out.
import { readFileSync } from "node:fs"
import { beforeEach, describe, expect, it } from "vitest"

const ORIGIN = `https://app.test`
const source = readFileSync(new URL(`../../public/sw.js`, import.meta.url), `utf8`)

type Handler = (event: Record<string, unknown>) => void

function worker() {
  const stores = new Map<string, Map<string, Response>>()
  const open = async (name: string) => {
    if (!stores.has(name)) stores.set(name, new Map())
    const store = stores.get(name)!
    return {
      put: async (key: Request | string, response: Response) => void store.set(typeof key === `string` ? new URL(key, ORIGIN).href : key.url, response),
      match: async (key: Request | string) => store.get(typeof key === `string` ? new URL(key, ORIGIN).href : key.url)?.clone(),
      keys: async () => [...store.keys()].map((url) => new Request(url)),
      delete: async (key: Request) => store.delete(key.url),
      addAll: async () => undefined,
    }
  }
  const caches = {
    open,
    keys: async () => [...stores.keys()],
    delete: async (name: string) => stores.delete(name),
    match: async (key: Request, options?: { cacheName?: string }) => {
      for (const [name, store] of stores) {
        if (options?.cacheName && options.cacheName !== name) continue
        const hit = store.get(key.url)
        if (hit) return hit.clone()
      }
      return undefined
    },
  }
  const net = { online: true, served: [] as string[], body: (url: URL) => `fresh ${url.pathname}` }
  const fetchFake = async (asked: Request | string) => {
    if (!net.online) throw new TypeError(`Failed to fetch`)
    const request = typeof asked === `string` ? ({ url: new URL(asked, ORIGIN).href, mode: `cors` } as Request) : asked
    const url = new URL(request.url)
    net.served.push(url.pathname)
    const html = request.mode === `navigate` || !/\.\w+$/.test(url.pathname)
    const response = new Response(net.body(url), { status: 200, headers: { "content-type": html ? `text/html; charset=utf-8` : `text/javascript` } })
    // A same-origin answer of a real fetch.
    return Object.defineProperty(response, `type`, { value: `basic` })
  }
  const handlers = new Map<string, Handler>()
  const self = {
    location: { origin: ORIGIN },
    addEventListener: (type: string, handler: Handler) => void handlers.set(type, handler),
    skipWaiting: () => undefined,
    clients: { claim: () => undefined },
  }
  new Function(`self`, `caches`, `fetch`, source)(self, caches, fetchFake)

  /** What the worker answers `path` with; undefined = it left the request alone. */
  const request = async (path: string, init: { mode?: string; method?: string } = {}) => {
    // `mode: navigate` cannot be constructed: a plain object stands in for the request.
    const url = new URL(path, ORIGIN).href
    const asked = { url, method: init.method ?? `GET`, mode: init.mode ?? `cors` } as Request
    let answer: Promise<Response> | undefined
    handlers.get(`fetch`)!({ request: asked, respondWith: (response: Promise<Response>) => void (answer = Promise.resolve(response)) })
    return answer ? await answer : undefined
  }
  const text = async (response: Response | undefined) => (response ? await response.text() : undefined)
  return { request, text, net, stores, handlers }
}

describe(`the service worker's app shell`, () => {
  let sw: ReturnType<typeof worker>
  beforeEach(() => {
    sw = worker()
  })

  it(`ONLINE: an app page is still the server's answer, every time`, async () => {
    expect(await sw.text(await sw.request(`/home`, { mode: `navigate` }))).toBe(`fresh /home`)
    sw.net.body = () => `newer build`
    expect(await sw.text(await sw.request(`/home`, { mode: `navigate` }))).toBe(`newer build`)
  })

  it(`OFFLINE: a page opened before comes from the browser, by path (the query never matters)`, async () => {
    await sw.request(`/t/acme/boards/mobile-app?view=list`, { mode: `navigate` })
    sw.net.online = false
    expect(await sw.text(await sw.request(`/t/acme/boards/mobile-app`, { mode: `navigate` }))).toBe(`fresh /t/acme/boards/mobile-app`)
    expect(await sw.text(await sw.request(`/t/acme/boards/mobile-app?issue=APP-5`, { mode: `navigate` }))).toBe(`fresh /t/acme/boards/mobile-app`)
  })

  it(`OFFLINE: an app page never opened here goes to Home's copy; with no copy at all the load fails as before`, async () => {
    sw.net.online = false
    expect((await sw.request(`/chats`, { mode: `navigate` }))?.type).toBe(`error`)
    sw.net.online = true
    await sw.request(`/home`, { mode: `navigate` })
    sw.net.online = false
    const answer = await sw.request(`/chats`, { mode: `navigate` })
    expect(answer?.status).toBe(302)
    expect(answer?.headers.get(`location`)).toBe(`${ORIGIN}/home`)
  })

  it(`INSTALL keeps Home's shell: the first page load of a browser can already reopen offline`, async () => {
    const done: Promise<unknown>[] = []
    sw.handlers.get(`install`)!({ waitUntil: (work: Promise<unknown>) => void done.push(work) })
    await Promise.all(done)
    sw.net.online = false
    expect(await sw.text(await sw.request(`/home`, { mode: `navigate` }))).toBe(`fresh /home`)
    expect((await sw.request(`/drafts`, { mode: `navigate` }))?.status).toBe(302)
  })

  it(`keeps no page outside the signed-in app (the login, an invite, the public pages)`, async () => {
    for (const path of [`/auth/login`, `/invite/abc`, `/`, `/about`]) await sw.request(path, { mode: `navigate` })
    expect(sw.stores.get(`exponential-pages`)?.size ?? 0).toBe(0)
  })

  it(`never touches the API or server functions`, async () => {
    expect(await sw.request(`/api/shapes/issues?offset=-1`)).toBeUndefined()
    expect(await sw.request(`/api/trpc/teams.getDefault`)).toBeUndefined()
    expect(await sw.request(`/_serverFn/abc`)).toBeUndefined()
    expect(await sw.request(`/home`, { method: `POST` })).toBeUndefined()
  })

  it(`the build's hashed files are served from the browser once fetched, also offline`, async () => {
    expect(await sw.text(await sw.request(`/assets/main-abc123.js`))).toBe(`fresh /assets/main-abc123.js`)
    sw.net.body = () => `must not be asked again`
    expect(await sw.text(await sw.request(`/assets/main-abc123.js`))).toBe(`fresh /assets/main-abc123.js`)
    expect(sw.net.served.filter((path) => path === `/assets/main-abc123.js`)).toHaveLength(1)
    sw.net.online = false
    expect(await sw.text(await sw.request(`/assets/main-abc123.js`))).toBe(`fresh /assets/main-abc123.js`)
  })

  it(`other static files (wasm, fonts) stay network-first with the copy as the offline fallback`, async () => {
    await sw.request(`/chat-store/chat_store_wasm.js`)
    sw.net.body = () => `after a deploy`
    expect(await sw.text(await sw.request(`/chat-store/chat_store_wasm.js`))).toBe(`after a deploy`)
    sw.net.online = false
    expect(await sw.text(await sw.request(`/chat-store/chat_store_wasm.js`))).toBe(`after a deploy`)
    expect((await sw.request(`/fonts/never-fetched.woff2`))?.type).toBe(`error`)
  })

  it(`the kept pages are bounded: the oldest go first`, async () => {
    for (let index = 0; index < 45; index++) await sw.request(`/t/acme/issues/APP-${index}`, { mode: `navigate` })
    const kept = [...sw.stores.get(`exponential-pages`)!.keys()]
    expect(kept).toHaveLength(40)
    expect(kept).not.toContain(`${ORIGIN}/t/acme/issues/APP-0`)
    expect(kept).toContain(`${ORIGIN}/t/acme/issues/APP-44`)
  })

  it(`SIGN-OUT drops the kept pages`, async () => {
    await sw.request(`/home`, { mode: `navigate` })
    let done: Promise<unknown> | undefined
    sw.handlers.get(`message`)!({ data: { t: `signed-out` }, waitUntil: (work: Promise<unknown>) => void (done = work) })
    await done
    expect(sw.stores.has(`exponential-pages`)).toBe(false)
    sw.net.online = false
    expect((await sw.request(`/home`, { mode: `navigate` }))?.type).toBe(`error`)
  })

  it(`a worker update keeps the shell caches (and the pending share)`, async () => {
    await sw.request(`/home`, { mode: `navigate` })
    await sw.request(`/assets/main-abc123.js`)
    sw.stores.set(`exponential-share`, new Map())
    sw.stores.set(`exponential-v3`, new Map())
    let done: Promise<unknown> | undefined
    sw.handlers.get(`activate`)!({ waitUntil: (work: Promise<unknown>) => void (done = work) })
    await done
    expect([...sw.stores.keys()].sort()).toEqual([`exponential-assets`, `exponential-pages`, `exponential-share`])
  })
})
