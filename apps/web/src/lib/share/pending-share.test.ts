// @vitest-environment node
// EXP-1635: the pending share: a pure replay of what share-targets.json fixes
// for the web, the reader against what `public/sw.js` really writes (the
// worker runs here in a vm), and the manifest's POST wired to the worker.
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { runInNewContext } from "node:vm"
import { beforeEach, describe, expect, it, vi } from "vitest"
import manifest from "../../../public/manifest.json"
import { TEMPORARY_PICK } from "@exp/domain-contract/composer-agent-row"
import {
  SHARE_CACHE_NAME,
  clearPendingShare,
  holdPendingShare,
  loadPendingShare,
  parseShareLoss,
  shareChatSeed,
  shareImages,
  shareIsEmpty,
  shareIssuePrefill,
  shareIssueSeed,
  shareLossThing,
  type PendingShare,
} from "@/lib/share/pending-share"

const share = (over: Partial<PendingShare> = {}): PendingShare => ({
  title: ``,
  text: ``,
  url: ``,
  files: [],
  ...over,
})
const png = (name = `a.png`) => new File([`pixels`], name, { type: `image/png` })
const pdf = () => new File([`doc`], `a.pdf`, { type: `application/pdf` })

/** The Cache API, keyed by pathname, as the browser's. */
function fakeCaches() {
  const stores = new Map<string, Map<string, Response>>()
  const key = (request: string | Request) =>
    new URL(typeof request === `string` ? request : request.url, `https://app.test/`).pathname
  return {
    stores,
    open: async (name: string) => {
      const store = stores.get(name) ?? new Map<string, Response>()
      stores.set(name, store)
      return {
        put: async (request: string | Request, response: Response) => void store.set(key(request), response),
        match: async (request: string | Request) => store.get(key(request))?.clone(),
        addAll: async () => {},
      }
    },
    delete: async (name: string) => stores.delete(name),
    keys: async () => [...stores.keys()],
    match: async () => undefined,
  }
}

/** Loads the real worker; returns what it registered. */
function loadWorker(storage: ReturnType<typeof fakeCaches>) {
  const handlers = new Map<string, (event: unknown) => void>()
  const self = {
    addEventListener: (name: string, handler: (event: unknown) => void) => handlers.set(name, handler),
    location: new URL(`https://app.test/sw.js`),
    skipWaiting: () => {},
    clients: { claim: () => {} },
  }
  const source = readFileSync(resolve(import.meta.dirname, `../../../public/sw.js`), `utf8`)
  runInNewContext(source, { self, caches: storage, URL, Response, fetch: vi.fn(), Promise, console })
  return handlers
}

const dispatchFetch = (handlers: Map<string, (event: unknown) => void>, request: Request) => {
  let responded: Promise<Response> | undefined
  handlers.get(`fetch`)!({
    request,
    respondWith: (response: Promise<Response>) => {
      responded = response
    },
  })
  return responded
}

const postShare = (fields: Record<string, string>, files: File[] = []) => {
  const form = new FormData()
  for (const [name, value] of Object.entries(fields)) form.set(name, value)
  for (const file of files) form.append(`files`, file)
  return new Request(new URL(manifest.share_target.action, `https://app.test`), {
    method: manifest.share_target.method,
    body: form,
  })
}

describe(`shareChatSeed`, () => {
  it(`carries the fixture's text, the files and the pick; nothing else`, () => {
    const files = [png()]
    expect(shareChatSeed(share({ title: `IMG_1.png`, text: ` look `, files }), TEMPORARY_PICK)).toEqual({
      issueIds: [],
      text: `look`,
      files,
      pick: TEMPORARY_PICK,
    })
  })

  it(`a link's page title leads a text share`, () => {
    expect(shareChatSeed(share({ title: `Crash report`, url: `https://x.test/a` }), `a1`).text).toBe(
      `Crash report\n\nhttps://x.test/a`
    )
  })

  it(`a file's title is a filename, images or not`, () => {
    expect(shareChatSeed(share({ title: `a.pdf`, files: [pdf()] }), `a1`).text).toBeUndefined()
  })
})

describe(`shareIssuePrefill (the natives' mapping)`, () => {
  it(`title = the first line, description = the rest`, () => {
    expect(shareIssuePrefill(share({ text: `Crash\nstack trace`, url: `https://x.test` }))).toEqual({
      title: `Crash`,
      description: `stack trace\n\nhttps://x.test`,
    })
  })

  it(`a single line leaves no description`, () => {
    expect(shareIssuePrefill(share({ text: `Crash` }))).toEqual({ title: `Crash`, description: `` })
  })

  it(`the subject titles a share with no text`, () => {
    expect(shareIssuePrefill(share({ title: `Crash report` }))).toEqual({ title: `Crash report`, description: `` })
  })

  it(`never a filename`, () => {
    expect(shareIssuePrefill(share({ title: `IMG_1.png`, files: [png()] }))).toEqual({ title: ``, description: `` })
  })

  it(`caps the title at 120`, () => {
    expect(shareIssuePrefill(share({ text: `x`.repeat(200) })).title).toHaveLength(120)
  })
})

// #EXP-2696: a share's New issue = THE New composer's Issue tab.
describe(`shareIssueSeed`, () => {
  it(`the Issue tab, the prefill's title and description, the files, the share mark`, () => {
    const file = png()
    expect(shareIssueSeed(share({ text: `Crash\nstack trace`, files: [file] }))).toEqual({
      issueIds: [],
      tab: `issue`,
      title: `Crash`,
      text: `stack trace`,
      files: [file],
      share: true,
    })
  })

  it(`no text: no title or description keys`, () => {
    expect(shareIssueSeed(share({ files: [png()] }))).toMatchObject({ tab: `issue`, share: true })
    expect(shareIssueSeed(share({ files: [png()] }))).not.toHaveProperty(`title`)
    expect(shareIssueSeed(share({ files: [png()] }))).not.toHaveProperty(`text`)
  })
})

describe(`shareIsEmpty + shareImages`, () => {
  it(`blank fields and no files = nothing shared`, () => {
    expect(shareIsEmpty(share({ text: `  ` }))).toBe(true)
    expect(shareIsEmpty(share({ files: [pdf()] }))).toBe(false)
  })

  it(`only images preview`, () => {
    const image = png()
    expect(shareImages(share({ files: [image, pdf()] }))).toEqual([image])
  })
})

describe(`the worker's share_target (public/sw.js)`, () => {
  let storage: ReturnType<typeof fakeCaches>

  beforeEach(async () => {
    storage = fakeCaches()
    vi.stubGlobal(`caches`, storage)
    await clearPendingShare()
  })

  it(`the manifest posts multipart title, text, url and files to the worker's path`, () => {
    expect(manifest.share_target).toMatchObject({
      action: `/api/share-target`,
      method: `POST`,
      enctype: `multipart/form-data`,
      params: { title: `title`, text: `text`, url: `url` },
    })
    expect(manifest.share_target.params.files[0]).toEqual({ name: `files`, accept: [`image/*`, `*/*`] })
  })

  it(`stashes the POST, 303s to /share, and the page reads back fields and files`, async () => {
    const handlers = loadWorker(storage)
    const response = await dispatchFetch(
      handlers,
      postShare({ title: `T`, text: `body`, url: `https://x.test` }, [png(), pdf()])
    )
    expect(response?.status).toBe(303)
    expect(response?.headers.get(`location`)).toBe(`https://app.test/share`)

    const pending = await loadPendingShare()
    expect(pending).toMatchObject({ title: `T`, text: `body`, url: `https://x.test` })
    expect(pending?.files.map(({ name, type }) => ({ name, type }))).toEqual([
      { name: `a.png`, type: `image/png` },
      { name: `a.pdf`, type: `application/pdf` },
    ])
    expect(await pending?.files[0]?.text()).toBe(`pixels`)
  })

  // #EXP-3045: a file that cannot be kept is named, the rest arrives.
  it(`no room for one file, an empty one: the others arrive, both are named`, async () => {
    const open = storage.open
    storage.open = async (name) => {
      const cache = await open(name)
      return {
        ...cache,
        put: async (request, response) => {
          if ((await response.clone().text()) === `big`) throw new Error(`QuotaExceededError`)
          return cache.put(request, response)
        },
      }
    }
    const handlers = loadWorker(storage)
    const files = [png(), new File([`big`], `big.mov`), new File([], `empty.txt`), pdf()]
    const response = await dispatchFetch(handlers, postShare({ text: `body` }, files))
    expect(response?.headers.get(`location`)).toBe(`https://app.test/share`)
    const pending = await loadPendingShare()
    expect(pending?.files.map((file) => file.name)).toEqual([`a.png`, `a.pdf`])
    expect(await pending?.files[1]?.text()).toBe(`doc`)
    expect(pending?.lost).toEqual({ names: [`big.mov`, `empty.txt`] })
  })

  it(`no cache at all: the text rides the redirect with the number of files`, async () => {
    storage.open = async () => Promise.reject(new Error(`no storage`))
    const handlers = loadWorker(storage)
    const response = await dispatchFetch(handlers, postShare({ text: `body` }, [png(), pdf()]))
    expect(response?.headers.get(`location`)).toBe(`https://app.test/share?text=body&lost=2`)
  })

  it(`what was lost, in words`, () => {
    expect(shareLossThing({ names: [`a.png`] })).toBe(`a.png`)
    expect(shareLossThing({ names: [`a.png`, `b.png`] })).toBe(`2 files`)
    expect([`1`, `3`, `files`].map((value) => shareLossThing(parseShareLoss(value)!))).toEqual([`the file`, `3 files`, `the files`])
    expect(parseShareLoss(undefined)).toBeUndefined()
  })

  it(`a new share replaces the pending one`, async () => {
    const handlers = loadWorker(storage)
    await dispatchFetch(handlers, postShare({ text: `first` }, [png(), png(`b.png`)]))
    await dispatchFetch(handlers, postShare({ text: `second` }))
    expect(await loadPendingShare()).toEqual({ title: ``, text: `second`, url: ``, files: [] })
  })

  it(`an unreadable POST still lands on /share with nothing pending`, async () => {
    const handlers = loadWorker(storage)
    const bad = new Request(`https://app.test/api/share-target`, { method: `POST`, body: `not a form` })
    const response = await dispatchFetch(handlers, bad)
    expect(response?.status).toBe(303)
    expect(response?.headers.get(`location`)).toBe(`https://app.test/share?lost=files`)
    expect(await loadPendingShare()).toBeNull()
  })

  it(`activating a new worker keeps the pending share, drops old caches`, async () => {
    const handlers = loadWorker(storage)
    await dispatchFetch(handlers, postShare({ text: `kept` }))
    await storage.open(`exponential-v1`)
    let done: Promise<unknown> = Promise.resolve()
    handlers.get(`activate`)!({
      waitUntil: (work: Promise<unknown>) => {
        done = work
      },
    })
    await done
    expect(storage.stores.has(SHARE_CACHE_NAME)).toBe(true)
    expect(storage.stores.has(`exponential-v1`)).toBe(false)
  })

  it(`every other request keeps today's handling`, () => {
    const handlers = loadWorker(storage)
    expect(dispatchFetch(handlers, new Request(`https://app.test/api/trpc/x`, { method: `POST`, body: `{}` }))).toBeUndefined()
    expect(dispatchFetch(handlers, new Request(`https://other.test/api/share-target`, { method: `POST`, body: `x` }))).toBeUndefined()
  })
})

describe(`pending share lifecycle`, () => {
  beforeEach(async () => {
    vi.stubGlobal(`caches`, fakeCaches())
    await clearPendingShare()
  })

  it(`stays pending across reads until cleared`, async () => {
    holdPendingShare(share({ text: `x` }))
    expect(await loadPendingShare()).toMatchObject({ text: `x` })
    expect(await loadPendingShare()).toMatchObject({ text: `x` })
    await clearPendingShare()
    expect(await loadPendingShare()).toBeNull()
  })

  it(`a browser with no Cache API has nothing pending`, async () => {
    vi.stubGlobal(`caches`, undefined)
    expect(await loadPendingShare()).toBeNull()
  })
})
