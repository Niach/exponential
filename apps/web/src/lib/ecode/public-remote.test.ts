// @vitest-environment node
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { remoteReach } from "./public-remote"

// #EXP-2863: an import without a credential is of a public repository: one
// whose ref advertisement answers a request that carries none.

const ADVERTISED = { "content-type": `application/x-git-upload-pack-advertisement` }
const URL_ = `https://203.0.113.7/acme/app`

function answers(byUrl: Record<string, () => Response | Promise<Response>>) {
  const fetched = vi.fn(async (url: string, _init: RequestInit) => (byUrl[url] ?? (() => new Response(null, { status: 404 })))())
  vi.stubGlobal(`fetch`, fetched)
  return fetched
}
const refs = (base: string) => `${base}/info/refs?service=git-upload-pack`

beforeEach(() => void vi.stubEnv(`CLOUD_INSTANCE`, ``))
afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  vi.unstubAllEnvs()
})

describe(`#EXP-2863: remoteReach`, () => {
  it(`public: the advertisement answers, and the request carries no credential`, async () => {
    const fetched = answers({ [refs(URL_)]: () => new Response(`001e# service=git-upload-pack`, { headers: ADVERTISED }) })
    expect(await remoteReach(`${URL_}/`)).toBe(`public`)
    expect(fetched).toHaveBeenCalledTimes(1)
    const init = fetched.mock.calls[0]![1]
    expect(Object.keys(init.headers as object).sort()).toEqual([`accept`, `git-protocol`, `user-agent`])
    expect(init.redirect).toBe(`manual`)
  })

  it(`follows a renamed repository's redirect, to https only`, async () => {
    const moved = `https://203.0.113.7/acme/new.git`
    const to = (location: string) => () => new Response(null, { status: 301, headers: { location } })
    answers({ [refs(URL_)]: to(refs(moved)), [refs(moved)]: () => new Response(``, { headers: ADVERTISED }) })
    expect(await remoteReach(URL_)).toBe(`public`)
    answers({ [refs(URL_)]: to(refs(moved).replace(`https:`, `http:`)) })
    expect(await remoteReach(URL_)).toBe(`closed`)
    const loop = answers({ [refs(URL_)]: to(refs(URL_)) })
    expect(await remoteReach(URL_)).toBe(`closed`)
    expect(loop.mock.calls.length).toBeLessThan(10)
  })

  it(`closed: a login, no such repository, or a page that is no advertisement`, async () => {
    for (const res of [
      () => new Response(null, { status: 401 }),
      () => new Response(null, { status: 403 }),
      () => new Response(null, { status: 404 }),
      () => new Response(`<html>`, { headers: { "content-type": `text/html` } }),
    ]) {
      answers({ [refs(URL_)]: res })
      expect(await remoteReach(URL_)).toBe(`closed`)
    }
  })

  it(`unreachable: no connection, a server error or a rate limit`, async () => {
    for (const res of [
      () => Promise.reject(new TypeError(`fetch failed`)),
      () => new Response(null, { status: 503 }),
      () => new Response(null, { status: 429 }),
    ]) {
      answers({ [refs(URL_)]: res })
      expect(await remoteReach(URL_)).toBe(`unreachable`)
    }
  })

  it(`one budget for the whole question, whatever hangs`, async () => {
    const budget = new AbortController()
    vi.spyOn(AbortSignal, `timeout`).mockReturnValue(budget.signal)
    answers({ [refs(URL_)]: () => new Promise<Response>(() => {}) })
    const asked = remoteReach(URL_)
    budget.abort()
    expect(await asked).toBe(`unreachable`)
  })

  it(`on the cloud every address asked is a public one, a redirect's too`, async () => {
    vi.stubEnv(`CLOUD_INSTANCE`, `true`)
    const inside = `https://10.0.0.5/acme/app`
    const fetched = answers({ [refs(inside)]: () => new Response(``, { headers: ADVERTISED }) })
    expect(await remoteReach(inside)).toBe(`unreachable`)
    expect(fetched).not.toHaveBeenCalled()
    const open = `https://1.1.1.1/acme/app`
    const bounced = answers({
      [refs(open)]: () => new Response(null, { status: 302, headers: { location: refs(inside) } }),
      [refs(inside)]: () => new Response(``, { headers: ADVERTISED }),
    })
    expect(await remoteReach(open)).toBe(`unreachable`)
    expect(bounced).toHaveBeenCalledTimes(1)
  })
})
