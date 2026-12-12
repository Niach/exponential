import { gunzipSync } from "node:zlib"
import { ELECTRIC_PROTOCOL_QUERY_PARAMS } from "@electric-sql/client"
import { afterEach, describe, expect, it, vi } from "vitest"
import {
  isSafeSubsetSql,
  prepareElectricUrl,
  prepareSubsetParams,
  proxyElectricRequest,
} from "@/lib/electric-proxy"

// REV-29: the proxy forwards a repo-owned param allowlist, never the
// dependency's ELECTRIC_PROTOCOL_QUERY_PARAMS — that array grew the
// `subset__*` params, a client-supplied SQL predicate Electric evaluates over
// ALL columns regardless of the server-pinned `columns` allowlist. Forwarding
// it would let any member binary-search the columns the shape allowlists
// deliberately hide (invite tokens, subscriber emails, action bodies).
describe(`prepareElectricUrl param forwarding`, () => {
  it(`forwards exactly the opaque protocol/cursor params`, () => {
    const forwarded = {
      live: `true`,
      live_sse: `true`,
      experimental_live_sse: `true`,
      handle: `123-456`,
      offset: `0_0`,
      cursor: `789`,
      expired_handle: `120-455`,
      log: `changes_only`,
      "cache-buster": `abc`,
    }
    const query = new URLSearchParams(forwarded).toString()
    const originUrl = prepareElectricUrl(
      `http://localhost:3000/api/shapes/issues?${query}`
    )

    for (const [key, value] of Object.entries(forwarded)) {
      expect(originUrl.searchParams.get(key)).toBe(value)
    }
  })

  it(`drops subset__* and every other client-supplied param`, () => {
    const originUrl = prepareElectricUrl(
      `http://localhost:3000/api/shapes/team-invites` +
        `?offset=-1` +
        `&subset__where=${encodeURIComponent(`token LIKE 'a%'`)}` +
        `&subset__params=${encodeURIComponent(`{"1":"a"}`)}` +
        `&subset__limit=1` +
        `&subset__offset=0` +
        `&subset__order_by=token` +
        `&subset__where_expr=x` +
        `&subset__order_by_expr=y` +
        `&where=${encodeURIComponent(`1=1`)}` +
        `&columns=token` +
        `&table=team_invites` +
        `&params=1` +
        `&replica=full` +
        `&source_id=evil&secret=evil&api_secret=evil`
    )

    expect([...originUrl.searchParams.keys()].sort()).toEqual([`offset`])
  })

  it(`covers every param the dependency knows except the SQL-carrying subset__* family`, () => {
    // Drift guard: a bun update that teaches @electric-sql/client a NEW
    // protocol param must fail here so forwarding it is a deliberate decision,
    // never a silent side effect of the dependency's own array growing.
    const query = new URLSearchParams(
      ELECTRIC_PROTOCOL_QUERY_PARAMS.map((param) => [param, `x`])
    ).toString()
    const originUrl = prepareElectricUrl(
      `http://localhost:3000/api/shapes/issues?${query}`
    )

    const dropped = ELECTRIC_PROTOCOL_QUERY_PARAMS.filter(
      (param) => !originUrl.searchParams.has(param)
    )
    expect(dropped.sort()).toEqual(
      ELECTRIC_PROTOCOL_QUERY_PARAMS.filter((param) =>
        param.startsWith(`subset__`)
      ).sort()
    )
  })
})

describe(`proxyElectricRequest`, () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it(`overrides upstream caching headers so shape responses are never cached`, async () => {
    // Electric snapshot responses ship long-lived public cache-control with
    // no auth-aware vary — cached authed snapshots poisoned macOS URLCache.
    // The proxy must force never-cache on every response.
    vi.stubGlobal(
      `fetch`,
      vi.fn().mockResolvedValue(
        new Response(`[]`, {
          status: 200,
          headers: {
            "cache-control": `public, max-age=604800, stale-while-revalidate=2629746`,
            "electric-handle": `123-456`,
          },
        })
      )
    )

    const response = await proxyElectricRequest(
      new URL(`http://localhost:30000/v1/shape?table=issues`)
    )

    expect(response.status).toBe(200)
    expect(response.headers.get(`cache-control`)).toBe(`private, no-store`)
    // vary must cover every credential the shape route accepts, including
    // x-api-key (accepted alongside authorization and the session cookie).
    expect(response.headers.get(`vary`)).toBe(
      `authorization, cookie, x-api-key, accept-encoding`
    )
    // Electric protocol headers must still pass through untouched.
    expect(response.headers.get(`electric-handle`)).toBe(`123-456`)
  })
})

// EXP-304: shape bodies are fully buffered here anyway, so compressing them for
// clients that ask costs one pass over memory we already hold — and Electric's
// JSON compresses ~10x, which is what a mobile client's cold snapshot pays for.
describe(`proxyElectricRequest gzip`, () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  function stubBody(body: string, headers: Record<string, string> = {}) {
    vi.stubGlobal(
      `fetch`,
      vi.fn().mockResolvedValue(new Response(body, { status: 200, headers }))
    )
  }

  // Comfortably past GZIP_MIN_BYTES and highly compressible, like real shape JSON.
  const bigBody = JSON.stringify(
    Array.from({ length: 200 }, (_, index) => ({
      headers: { operation: `insert` },
      key: `"public"."issues"/"${index}"`,
      value: { id: `${index}`, title: `a repetitive issue title` },
    }))
  )

  it(`gzips the body when the client advertises gzip`, async () => {
    stubBody(bigBody)

    const response = await proxyElectricRequest(
      new URL(`http://localhost:30000/v1/shape?table=issues`),
      undefined,
      `gzip, deflate, br`
    )

    expect(response.headers.get(`content-encoding`)).toBe(`gzip`)
    const compressedLength = Number(response.headers.get(`content-length`))
    expect(compressedLength).toBeGreaterThan(0)
    expect(compressedLength).toBeLessThan(bigBody.length)
    // The wire bytes must gunzip back to exactly what Electric sent. (A locally
    // constructed Response does NOT auto-decode the way a fetched one does —
    // decoding is the client's job, which is the whole point of the header.)
    const wire = new Uint8Array(await response.arrayBuffer())
    expect(wire.byteLength).toBe(compressedLength)
    expect(gunzipSync(wire).toString(`utf8`)).toBe(bigBody)
  })

  it(`leaves the body alone when the client does not ask for gzip`, async () => {
    stubBody(bigBody)

    const response = await proxyElectricRequest(
      new URL(`http://localhost:30000/v1/shape?table=issues`),
      undefined,
      `identity`
    )

    expect(response.headers.get(`content-encoding`)).toBeNull()
    await expect(response.text()).resolves.toBe(bigBody)
  })

  // #ERR-52: a shape's transform (ci-jobs' cap) runs on a 200 body before
  // gzip; an error body passes untouched.
  it(`runs a shape's body transform on 200s only, before gzip`, async () => {
    const shout = (body: ArrayBuffer) => new TextEncoder().encode(new TextDecoder().decode(body).toUpperCase()).buffer as ArrayBuffer
    stubBody(bigBody)
    const ok = await proxyElectricRequest(new URL(`http://localhost:30000/v1/shape?table=ci_jobs`), undefined, `gzip`, shout)
    expect(gunzipSync(new Uint8Array(await ok.arrayBuffer())).toString(`utf8`)).toBe(bigBody.toUpperCase())
    vi.stubGlobal(`fetch`, vi.fn().mockResolvedValue(new Response(`must-refetch`, { status: 409 })))
    const conflict = await proxyElectricRequest(new URL(`http://localhost:30000/v1/shape?table=ci_jobs`), undefined, `identity`, shout)
    await expect(conflict.text()).resolves.toBe(`must-refetch`)
  })

  it(`does not compress tiny live long-poll responses`, async () => {
    // An idle live poll is ~40 bytes of up-to-date control message; gzip would
    // make it bigger and burn CPU on every one of 15 shapes per client.
    const tiny = `[{"headers":{"control":"up-to-date"}}]`
    stubBody(tiny)

    const response = await proxyElectricRequest(
      new URL(`http://localhost:30000/v1/shape?table=issues&offset=0_0`),
      undefined,
      `gzip`
    )

    expect(response.headers.get(`content-encoding`)).toBeNull()
    await expect(response.text()).resolves.toBe(tiny)
  })

  it(`never double-encodes an already-encoded upstream body`, async () => {
    stubBody(bigBody, { "content-encoding": `gzip` })

    const response = await proxyElectricRequest(
      new URL(`http://localhost:30000/v1/shape?table=issues`),
      undefined,
      `gzip`
    )

    expect(response.headers.get(`content-encoding`)).toBeNull()
    await expect(response.text()).resolves.toBe(bigBody)
  })
})

// REV2-5: snapshot-class proxying — every non-live request, i.e. the initial
// `offset=-1` snapshot AND its non-live continuation chunks (REV-27) — is
// bounded by a semaphore. Their bodies are buffered wholly in memory, so a
// thundering herd (every member of a team cold-starting 18 shapes, each large
// shape followed chunk by chunk) must degrade to FIFO queueing, not unbounded
// Bun heap. These tests drive the gate through deferred fetch resolutions.
// Each test drains every in-flight request before finishing so the
// module-level slot count stays clean across tests.

type Deferred = {
  resolve: (response: Response) => void
  reject: (error: Error) => void
}

function deferredFetch(): {
  mock: ReturnType<typeof vi.fn>
  calls: Deferred[]
} {
  const calls: Deferred[] = []
  const mock = vi.fn(
    () =>
      new Promise<Response>((resolve, reject) => {
        calls.push({ resolve, reject })
      })
  )
  return { mock, calls }
}

function snapshotUrl(index: number): URL {
  return new URL(`http://electric.local/v1/shape?table=t${index}&offset=-1`)
}

// A snapshot continuation chunk: the client follows `electric-offset` with a
// plain non-live GET (see @electric-sql/client getNextChunkUrl) — same
// fully-buffered cost as offset=-1, so it must gate identically (REV-27).
function chunkUrl(index: number): URL {
  return new URL(
    `http://electric.local/v1/shape?table=t${index}&offset=123_${index}&handle=h1`
  )
}

function livePollUrl(): URL {
  return new URL(
    `http://electric.local/v1/shape?table=t&offset=123_0&live=true`
  )
}

// Lets queued acquisitions / releases run their microtasks.
async function settle() {
  for (let i = 0; i < 10; i++) await Promise.resolve()
}

describe(`snapshot proxy concurrency gate`, () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it(`caps concurrent snapshot fetches and promotes queued requests FIFO`, async () => {
    const { mock, calls } = deferredFetch()
    vi.stubGlobal(`fetch`, mock)

    const pending = Array.from({ length: 34 }, (_, i) =>
      proxyElectricRequest(snapshotUrl(i))
    )
    await settle()

    // Only 32 snapshots may buffer concurrently; the other 2 queue. The bound
    // is one client's full shape count (18 since EXP-481) plus chunk-prefetch
    // pipelines and headroom (EXP-264) — a single cold start must never queue
    // behind itself.
    expect(mock).toHaveBeenCalledTimes(32)

    calls[0].resolve(new Response(`snapshot-0`))
    await settle()
    expect(mock).toHaveBeenCalledTimes(33)

    calls[1].resolve(new Response(`snapshot-1`))
    await settle()
    expect(mock).toHaveBeenCalledTimes(34)

    for (const call of calls.slice(2)) call.resolve(new Response(`ok`))
    const responses = await Promise.all(pending)
    for (const response of responses) expect(response.status).toBe(200)
  })

  it(`non-live continuation chunks gate exactly like initial snapshots (REV-27)`, async () => {
    const { mock, calls } = deferredFetch()
    vi.stubGlobal(`fetch`, mock)

    // Saturate the gate with initial snapshots, then follow with continuation
    // chunks — the shape of a large-shape cold start. Chunk bodies are as big
    // as offset=-1 bodies (Electric's chunk threshold), so they must queue,
    // not buffer ungated.
    const holders = Array.from({ length: 32 }, (_, i) =>
      proxyElectricRequest(snapshotUrl(i))
    )
    const chunks = Array.from({ length: 2 }, (_, i) =>
      proxyElectricRequest(chunkUrl(i))
    )
    await settle()
    expect(mock).toHaveBeenCalledTimes(32)

    calls[0].resolve(new Response(`ok`))
    await settle()
    // The freed slot went to the first queued chunk, FIFO.
    expect(mock).toHaveBeenCalledTimes(33)
    expect(String(mock.mock.calls[32][0])).toContain(`offset=123_0`)

    for (const call of calls.slice(1)) call.resolve(new Response(`ok`))
    await settle()
    expect(mock).toHaveBeenCalledTimes(34)
    calls[33].resolve(new Response(`ok`))

    const responses = await Promise.all([...holders, ...chunks])
    for (const response of responses) expect(response.status).toBe(200)
  })

  it(`live long-polls bypass the gate even while snapshots saturate it`, async () => {
    const { mock, calls } = deferredFetch()
    vi.stubGlobal(`fetch`, mock)

    const snapshots = Array.from({ length: 33 }, (_, i) =>
      proxyElectricRequest(snapshotUrl(i))
    )
    await settle()
    expect(mock).toHaveBeenCalledTimes(32)

    // A live poll must not queue behind the saturated snapshot gate — its
    // body is tiny and gating it would starve every synced client.
    const livePoll = proxyElectricRequest(livePollUrl())
    await settle()
    expect(mock).toHaveBeenCalledTimes(33)

    for (const call of calls) call.resolve(new Response(`ok`))
    await settle()
    // The 33rd snapshot got its slot after a release.
    expect(mock).toHaveBeenCalledTimes(34)
    calls[33].resolve(new Response(`ok`))

    const responses = await Promise.all([...snapshots, livePoll])
    for (const response of responses) expect(response.status).toBe(200)
  })

  it(`a snapshot aborted while queued answers 499 without ever fetching`, async () => {
    const { mock, calls } = deferredFetch()
    vi.stubGlobal(`fetch`, mock)

    const holders = Array.from({ length: 32 }, (_, i) =>
      proxyElectricRequest(snapshotUrl(i))
    )
    await settle()
    expect(mock).toHaveBeenCalledTimes(32)

    const controller = new AbortController()
    const queued = proxyElectricRequest(snapshotUrl(99), controller.signal)
    await settle()
    controller.abort()

    const response = await queued
    expect(response.status).toBe(499)
    expect(mock).toHaveBeenCalledTimes(32)

    // Draining the holders must not over-release the slot the aborted
    // request never held.
    for (const call of calls) call.resolve(new Response(`ok`))
    await Promise.all(holders)
  })

  it(`releases the slot when the upstream fetch fails`, async () => {
    const { mock, calls } = deferredFetch()
    vi.stubGlobal(`fetch`, mock)

    const holders = Array.from({ length: 32 }, (_, i) =>
      proxyElectricRequest(snapshotUrl(i))
    )
    const queued = proxyElectricRequest(snapshotUrl(99))
    await settle()
    expect(mock).toHaveBeenCalledTimes(32)

    calls[0].reject(new Error(`upstream down`))
    await settle()
    // The failed snapshot's slot went to the queued request.
    expect(mock).toHaveBeenCalledTimes(33)

    for (const call of calls.slice(1)) call.resolve(new Response(`ok`))
    const [failed, ...rest] = await Promise.all([
      holders[0],
      ...holders.slice(1),
      queued,
    ])
    expect(failed.status).toBe(502)
    for (const response of rest) expect(response.status).toBe(200)
  })
})

// #EXP-1380: an on-demand shape's subset params pass only over its own
// allowlisted columns, values bound.
describe(`prepareSubsetParams`, () => {
  const columns = [`id`, `conversation_id`, `root_id`, `author_kind`, `created_at`]
  it(`passes TanStack DB's compiled predicates over allowlisted columns`, () => {
    for (const sql of [
      `"root_id" = $1`,
      `"conversation_id" = ANY($1)`,
      `("conversation_id" = ANY($1)) AND ("author_kind" = $2)`,
      `true = true`,
      `"answered_at" IS NOT NULL`.replace(`answered_at`, `created_at`),
      `NOT ("root_id" = $1) OR "created_at" >= $2`,
      `"created_at" DESC NULLS LAST,"id" ASC`,
    ])
      expect(isSafeSubsetSql(sql, columns)).toBe(true)
  })
  it(`refuses hidden columns, literals, functions, casts and comments`, () => {
    for (const sql of [
      `"owner_id" = $1`,
      `"root_id" = 'x'`,
      `lower("root_id") = $1`,
      `"root_id" = $1::text`,
      `"root_id" = $1 -- x`,
      `"root_id" = $1; DROP TABLE messages`,
      `owner_id = $1`,
      `"root_id" = 1`,
    ])
      expect(isSafeSubsetSql(sql, columns)).toBe(false)
  })
  it(`forwards the validated params and drops the *_expr forms`, () => {
    const query = new URLSearchParams({
      subset__where: `"root_id" = $1`,
      subset__params: `{"1":"abc"}`,
      subset__order_by: `"created_at" DESC`,
      subset__limit: `100`,
      subset__where_expr: `x`,
      offset: `-1`,
    })
    expect(prepareSubsetParams(`http://x/api/shapes/messages?${query}`, columns)).toEqual({
      subset__where: `"root_id" = $1`,
      subset__params: `{"1":"abc"}`,
      subset__order_by: `"created_at" DESC`,
      subset__limit: `100`,
    })
    expect(prepareSubsetParams(`http://x/api/shapes/messages?offset=-1`, columns)).toEqual({})
  })
  it(`refuses a bad predicate, limit or params`, () => {
    const bad = (params: Record<string, string>) =>
      prepareSubsetParams(`http://x/api/shapes/messages?${new URLSearchParams(params)}`, columns)
    expect(bad({ subset__where: `"owner_id" = $1` })).toBeNull()
    expect(bad({ subset__limit: `-1` })).toBeNull()
    expect(bad({ subset__params: `[1]` })).toBeNull()
    expect(bad({ subset__params: `nope` })).toBeNull()
  })
})
