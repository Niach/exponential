// @vitest-environment node
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest"
import { createServer, type Server } from "node:http"
import type { AddressInfo } from "node:net"
import { GetObjectCommand, PutObjectCommand, S3Client } from "@aws-sdk/client-s3"

// #PERF-33: the storage request limits, in one place, and what they do
// against a store that accepts the connection and never answers (the
// ~54 s PUTs): a `short` request gives up after its attempts, each cut at
// the short timeout, instead of waiting as long as the store does.

vi.mock(`@dotenvx/dotenvx/config`, () => ({}))
process.env.S3_ACCESS_KEY ??= `test-access-key`
process.env.S3_SECRET_KEY ??= `test-secret-key`
const { STORAGE_REQUEST_LIMITS, storageClientConfig, storageSendArgs } = await import(`./index`)

let server: Server
let endpoint = ``
let requests = 0
beforeAll(async () => {
  server = createServer((req) => {
    requests++
    req.resume() // read the body, never answer
  })
  await new Promise<void>((resolve) => server.listen(0, `127.0.0.1`, resolve))
  endpoint = `http://127.0.0.1:${(server.address() as AddressInfo).port}`
})
afterAll(async () => {
  server.closeAllConnections()
  await new Promise((resolve) => server.close(resolve))
})

describe(`STORAGE_REQUEST_LIMITS`, () => {
  it(`are the agreed values`, () => {
    expect(STORAGE_REQUEST_LIMITS).toEqual({ connectionTimeoutMs: 5_000, maxAttempts: 3, shortRequestTimeoutMs: 5_000 })
  })

  it(`every storage client is built with them`, () => {
    const config = storageClientConfig(`http://store.invalid`)
    expect(config.maxAttempts).toBe(3)
    expect(config.requestHandler).toMatchObject({ connectionTimeout: 5_000, throwOnRequestTimeout: true })
    const handler = config.requestHandler as { httpAgent: { keepAlive: boolean }; httpsAgent: { keepAlive: boolean } }
    expect(handler.httpAgent.keepAlive).toBe(false)
    expect(handler.httpsAgent.keepAlive).toBe(false)
  })

  it(`only a short request carries a request timeout`, () => {
    expect(storageSendArgs(true)).toEqual([{ requestTimeout: 5_000 }])
    expect(storageSendArgs(false)).toEqual([])
    expect(storageSendArgs(undefined)).toEqual([])
  })

  it(`a short PUT to a store that never answers fails after maxAttempts, each attempt cut`, async () => {
    const limits = { connectionTimeoutMs: 1_000, maxAttempts: 2, shortRequestTimeoutMs: 300 }
    const client = new S3Client(storageClientConfig(endpoint, { limits }))
    requests = 0
    const started = performance.now()
    const put = new PutObjectCommand({ Bucket: `b`, Key: `ci-logs/t/j/000000`, Body: new TextEncoder().encode(`chunk`), ContentLength: 5 })
    await expect(client.send(put, ...storageSendArgs(true, limits))).rejects.toMatchObject({ name: `TimeoutError` })
    const elapsed = performance.now() - started
    expect(requests).toBe(2)
    // Two 300 ms attempts plus the SDK's backoff, nowhere near the store's stall.
    expect(elapsed).toBeGreaterThanOrEqual(2 * 300 - 50)
    expect(elapsed).toBeLessThan(5_000)
    client.destroy()
  })

  it(`a short GET is bounded the same way`, async () => {
    const limits = { connectionTimeoutMs: 1_000, maxAttempts: 1, shortRequestTimeoutMs: 200 }
    const client = new S3Client(storageClientConfig(endpoint, { limits }))
    requests = 0
    const started = performance.now()
    await expect(client.send(new GetObjectCommand({ Bucket: `b`, Key: `k` }), ...storageSendArgs(true, limits))).rejects.toMatchObject({ name: `TimeoutError` })
    expect(requests).toBe(1)
    expect(performance.now() - started).toBeLessThan(2_000)
    client.destroy()
  })
})

describe(`storage connections`, () => {
  // #PERF-33: no request rides on an idle pooled socket; a socket the path
  // dropped silently hung the next request until its attempt timed out.
  it(`every request opens its own connection`, async () => {
    let connections = 0
    const store = createServer((req, res) => {
      req.resume()
      req.on(`end`, () => res.writeHead(200, { etag: `"e"` }).end())
    })
    store.on(`connection`, () => connections++)
    await new Promise<void>((resolve) => store.listen(0, `127.0.0.1`, resolve))
    const client = new S3Client(storageClientConfig(`http://127.0.0.1:${(store.address() as AddressInfo).port}`))
    for (let i = 0; i < 3; i++) {
      const put = new PutObjectCommand({ Bucket: `b`, Key: `k${i}`, Body: new TextEncoder().encode(`chunk`), ContentLength: 5 })
      await client.send(put, ...storageSendArgs(true))
    }
    expect(connections).toBe(3)
    client.destroy()
    store.closeAllConnections()
    await new Promise((resolve) => store.close(resolve))
  })
})
