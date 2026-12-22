import "@dotenvx/dotenvx/config"
import {
  CopyObjectCommand,
  CreateBucketCommand,
  DeleteObjectCommand,
  GetObjectCommand,
  HeadBucketCommand,
  HeadObjectCommand,
  ListObjectsV2Command,
  NoSuchKey,
  PutObjectCommand,
  S3Client,
  S3ServiceException,
  type GetObjectCommandOutput,
  type S3ClientConfig,
} from "@aws-sdk/client-s3"
import { getSignedUrl } from "@aws-sdk/s3-request-presigner"
import { Agent as HttpAgent } from "node:http"
import { Agent as HttpsAgent } from "node:https"
import { StorageThrottledError } from "@/lib/storage/errors"
import { outcomeOf, recordCall, recordPresign } from "@/lib/storage/call-stats"

const storageBucket = process.env.S3_BUCKET || `exponential-attachments`
const storageEndpoint = process.env.S3_ENDPOINT || `http://localhost:3900`
const storageRegion = process.env.S3_REGION || `garage`

let bucketReadyPromise: Promise<void> | null = null

/** #PERF-33: every limit on a storage request, in one place. The SDK's own
 *  defaults (`@aws-sdk/client-s3` 3.1045, `@smithy/node-http-handler` 4.7,
 *  `@smithy/util-retry` 4.4): NO connection timeout, NO request timeout
 *  (`requestTimeout` 0, and a set one only logs a warning unless
 *  `throwOnRequestTimeout`), the `standard` retry mode with 3 attempts
 *  (100 ms base backoff, 20 s cap). A request to a stalled store therefore
 *  waited as long as the store did (PERF-33: ~54 s per PUT).
 *  - every request: a 5 s connect timeout and an explicit 3 attempts. No
 *    whole-request clock: an attachment (up to 72 MB) or a pack may take
 *    longer than any short bound while the store is healthy.
 *  - `short` requests (CI log chunks, at most 256 KB): each attempt is cut
 *    at 5 s, so a call ends within ~3 × 5 s plus the retry backoff. */
export const STORAGE_REQUEST_LIMITS = {
  connectionTimeoutMs: 5_000,
  maxAttempts: 3,
  shortRequestTimeoutMs: 5_000,
} as const

export type StorageRequestLimits = { connectionTimeoutMs: number; maxAttempts: number; shortRequestTimeoutMs: number }

/** The S3 client options every storage client is built with. */
export function storageClientConfig(
  endpoint = storageEndpoint,
  opts: { presign?: boolean; limits?: StorageRequestLimits } = {}
): S3ClientConfig {
  const limits = opts.limits ?? STORAGE_REQUEST_LIMITS
  return {
    endpoint,
    // #EXP-1617: a presigned PUT must not carry the SDK's default
    // `x-amz-checksum-crc32` of an EMPTY body: Garage verifies it against
    // the pack the device uploads and answers 400 InvalidDigest (every
    // `git push exp://` failed on self-host and local stacks).
    ...(opts.presign ? { requestChecksumCalculation: `WHEN_REQUIRED` as const } : {}),
    region: storageRegion,
    forcePathStyle: true,
    maxAttempts: limits.maxAttempts,
    // A per-request `requestTimeout` (the `short` calls) throws instead of
    // only warning; no request sets one by default.
    // #PERF-33: a fresh connection per request, no keep-alive. Every night
    // (00-04Z) prod's storage calls ran out their 5 s attempts (~15 s calls)
    // while the same bucket answered mint in 0.2-0.7 s in the same minutes:
    // an idle pooled socket that the path drops without a FIN hangs the next
    // request on it until the timeout. A new TLS handshake costs ~100 ms.
    requestHandler: {
      connectionTimeout: limits.connectionTimeoutMs,
      throwOnRequestTimeout: true,
      httpAgent: new HttpAgent({ keepAlive: false }),
      httpsAgent: new HttpsAgent({ keepAlive: false }),
    },
    credentials:
      process.env.S3_ACCESS_KEY && process.env.S3_SECRET_KEY
        ? {
            accessKeyId: process.env.S3_ACCESS_KEY,
            secretAccessKey: process.env.S3_SECRET_KEY,
          }
        : undefined,
  }
}

function createStorageClient(endpoint = storageEndpoint, opts: { presign?: boolean } = {}) {
  return new S3Client(storageClientConfig(endpoint, opts))
}

/** The extra `send` arguments of a request: `short` = cut each attempt at
 *  `shortRequestTimeoutMs`. */
export function storageSendArgs(short: boolean | undefined, limits: StorageRequestLimits = STORAGE_REQUEST_LIMITS): [] | [{ requestTimeout: number }] {
  return short ? [{ requestTimeout: limits.shortRequestTimeoutMs }] : []
}

const storageClient = createStorageClient()
// #PERF-33: every call counted for the storage watch (one send = all its
// SDK attempts; the `initialize` step runs once per send).
storageClient.middlewareStack?.add(
  (next, context) => async (args) => {
    const started = performance.now()
    const length = (args.input as { ContentLength?: unknown } | undefined)?.ContentLength
    const bytes = typeof length === `number` ? length : 0
    try {
      const out = await next(args)
      recordCall(context.commandName ?? `unknown`, performance.now() - started, `ok`, bytes)
      return out
    } catch (error) {
      recordCall(context.commandName ?? `unknown`, performance.now() - started, outcomeOf(error), bytes)
      throw error
    }
  },
  { step: `initialize`, name: `expStorageCallStats` }
)

// #EXP-1616: presigned URLs are handed to DEVICES (eCode's packs move
// device ↔ bucket without this process), so they are signed for the address
// a device reaches the bucket at: `S3_PUBLIC_ENDPOINT` when the server talks
// to the store over an internal name (self-host compose: `http://garage:3900`),
// else the same endpoint. The host is part of the signature.
const publicEndpoint = process.env.S3_PUBLIC_ENDPOINT || storageEndpoint
let presignClient: S3Client | null = null

/** The default lifetime of a presigned URL (a pack upload of a big repo). */
export const PRESIGN_TTL_SECONDS = 15 * 60

/** #EXP-1616: a URL a device PUTs exactly `contentLength` bytes to. */
export async function presignPut(key: string, contentLength: number, ttlSeconds = PRESIGN_TTL_SECONDS): Promise<string> {
  await ensureBucketReady()
  presignClient ??= createStorageClient(publicEndpoint, { presign: true })
  recordPresign(`put`)
  return getSignedUrl(
    presignClient,
    new PutObjectCommand({ Bucket: storageBucket, Key: key, ContentLength: contentLength, ContentType: `application/octet-stream` }),
    { expiresIn: ttlSeconds, signableHeaders: new Set([`content-length`, `content-type`]) }
  )
}

/** #EXP-1616: a URL a device GETs one stored object from. */
export async function presignGet(key: string, ttlSeconds = PRESIGN_TTL_SECONDS): Promise<string> {
  presignClient ??= createStorageClient(publicEndpoint, { presign: true })
  recordPresign(`get`)
  return getSignedUrl(presignClient, new GetObjectCommand({ Bucket: storageBucket, Key: key }), { expiresIn: ttlSeconds })
}

// FEED-75: the store's "slow down" answers. S3 proper says `SlowDown` (503);
// Ceph RGW (Hetzner) the same; other fronts spell it 429 or `Throttling`.
const THROTTLE_ERROR_NAMES = new Set([
  `SlowDown`,
  `Throttling`,
  `ThrottlingException`,
  `RequestLimitExceeded`,
  `TooManyRequests`,
  `TooManyRequestsException`,
  `ServiceUnavailable`,
])

function isThrottlingError(error: unknown): error is S3ServiceException {
  if (!(error instanceof S3ServiceException)) return false
  const status = error.$metadata.httpStatusCode
  return status === 503 || status === 429 || THROTTLE_ERROR_NAMES.has(error.name)
}

// The SDK already retries a throttled call three times within about a
// second, which stays inside the same throttle window (the FEED-75 uploads
// show `attempts: 3, totalRetryDelay: ~1000`). These waits come on top of
// that: ~1, 2, 4 and 8 s with jitter, ~15 s in all, long enough for a
// per-second budget to refill while the uploader's curl is still waiting.
export const STORAGE_THROTTLE_RETRY_DELAYS_MS = [1_000, 2_000, 4_000, 8_000]

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms))

/** One storage call with the throttling retries above; past them the
 *  caller gets a `StorageThrottledError` (503 + Retry-After on the routes). */
async function sendWithThrottleRetry<T>(
  send: () => Promise<T>,
  delays: readonly number[] = STORAGE_THROTTLE_RETRY_DELAYS_MS
): Promise<T> {
  for (let attempt = 0; ; attempt += 1) {
    try {
      return await send()
    } catch (error) {
      if (!isThrottlingError(error)) throw error
      const base = delays[attempt]
      if (base === undefined) throw new StorageThrottledError({ cause: error })
      await sleep(base + Math.floor(Math.random() * base * 0.5))
    }
  }
}

async function createBucketIfMissing() {
  try {
    await storageClient.send(new HeadBucketCommand({ Bucket: storageBucket }))
  } catch (error) {
    if (error instanceof S3ServiceException) {
      const httpStatusCode = error.$metadata.httpStatusCode ?? 0

      // Scoped credentials (R2/Hetzner/AWS policies without HeadBucket or
      // ListBucket) commonly 403 the probe even though the bucket exists.
      // Treat it as ready and let the actual operation surface real errors.
      if (httpStatusCode === 403) {
        return
      }

      if ([404, 301, 400].includes(httpStatusCode)) {
        await storageClient.send(
          new CreateBucketCommand({ Bucket: storageBucket })
        )
        return
      }
    }

    throw error
  }
}

async function ensureBucketReady() {
  // A rejected probe (endpoint briefly unreachable at first touch) must not
  // poison every later storage call for the life of the process — evict the
  // cached rejection so the next call retries.
  bucketReadyPromise ??= createBucketIfMissing().catch((error) => {
    bucketReadyPromise = null
    throw error
  })
  await bucketReadyPromise
}

export async function uploadObject(options: {
  body: Uint8Array
  contentLength: number
  contentType: string
  key: string
  /** #PERF-33: a small object: each attempt is cut short (STORAGE_REQUEST_LIMITS). */
  short?: boolean
}) {
  await ensureBucketReady()
  await sendWithThrottleRetry(() =>
    storageClient.send(
      new PutObjectCommand({
        Bucket: storageBucket,
        Key: options.key,
        Body: options.body,
        ContentLength: options.contentLength,
        ContentType: options.contentType,
      }),
      ...storageSendArgs(options.short)
    )
  )
}

export async function getObject(
  key: string,
  options?: { range?: string; short?: boolean }
): Promise<GetObjectCommandOutput | null> {
  await ensureBucketReady()

  try {
    return await sendWithThrottleRetry(() =>
      storageClient.send(
        new GetObjectCommand({
          Bucket: storageBucket,
          Key: key,
          // Byte-range passthrough (EXP-297): the caller forwards an already
          // validated single-range `Range` header so media players and
          // resumable downloads work against the attachment route.
          Range: options?.range,
        }),
        ...storageSendArgs(options?.short)
      )
    )
  } catch (error) {
    if (
      error instanceof NoSuchKey ||
      (error instanceof S3ServiceException &&
        error.$metadata.httpStatusCode === 404)
    ) {
      return null
    }

    throw error
  }
}

export interface StoredObjectHead {
  sizeBytes: number
  /** The object's stored Content-Type, or null when S3 recorded none. */
  contentType: string | null
}

/**
 * HEAD one stored object (EXP-955): the size and type S3 holds for it, or
 * null when no such key exists. This is how a signed-URL upload's row learns
 * its real size — the bytes never passed through this process.
 */
export async function headObject(
  key: string
): Promise<StoredObjectHead | null> {
  await ensureBucketReady()

  try {
    const head = await sendWithThrottleRetry(() =>
      storageClient.send(
        new HeadObjectCommand({ Bucket: storageBucket, Key: key })
      )
    )
    return {
      sizeBytes:
        typeof head.ContentLength === `number` ? head.ContentLength : 0,
      contentType: head.ContentType ?? null,
    }
  } catch (error) {
    if (
      error instanceof S3ServiceException &&
      (error.name === `NotFound` || error.$metadata.httpStatusCode === 404)
    ) {
      return null
    }

    throw error
  }
}

/** #EXP-1682: a server-side copy of one stored object (a forwarded
 *  attachment gets its own blob, so each row's reclaim stays independent). */
export async function copyObject(sourceKey: string, targetKey: string) {
  await ensureBucketReady()
  await sendWithThrottleRetry(() =>
    storageClient.send(
      new CopyObjectCommand({
        Bucket: storageBucket,
        CopySource: `${storageBucket}/${sourceKey.split(`/`).map(encodeURIComponent).join(`/`)}`,
        Key: targetKey,
      })
    )
  )
}

export async function deleteObject(key: string) {
  await ensureBucketReady()
  await sendWithThrottleRetry(() =>
    storageClient.send(
      new DeleteObjectCommand({
        Bucket: storageBucket,
        Key: key,
      })
    )
  )
}

/** #EXP-1617: one level of "directories" under `prefix` (keys grouped by
 *  `/`), e.g. the team ids under `ci-logs/`. Capped at `max`. */
export async function listPrefixes(prefix: string, max = 1000): Promise<string[]> {
  await ensureBucketReady()
  const out: string[] = []
  let token: string | undefined
  do {
    const page = await sendWithThrottleRetry(() =>
      storageClient.send(
        new ListObjectsV2Command({ Bucket: storageBucket, Prefix: prefix, Delimiter: `/`, ContinuationToken: token })
      )
    )
    for (const entry of page.CommonPrefixes ?? []) if (entry.Prefix) out.push(entry.Prefix)
    token = page.IsTruncated ? page.NextContinuationToken : undefined
  } while (token && out.length < max)
  return out.slice(0, max)
}

/** #EXP-1617: every key under `prefix` (one page per call, up to 1000). */
export async function listKeys(prefix: string): Promise<string[]> {
  await ensureBucketReady()
  const page = await sendWithThrottleRetry(() =>
    storageClient.send(new ListObjectsV2Command({ Bucket: storageBucket, Prefix: prefix }))
  )
  return (page.Contents ?? []).flatMap((entry) => (entry.Key ? [entry.Key] : []))
}

export async function toResponseBody(
  body: GetObjectCommandOutput[`Body`]
): Promise<ReadableStream | ArrayBuffer | null> {
  if (!body) {
    return null
  }

  if (
    `transformToWebStream` in body &&
    typeof body.transformToWebStream === `function`
  ) {
    return body.transformToWebStream()
  }

  if (
    `transformToByteArray` in body &&
    typeof body.transformToByteArray === `function`
  ) {
    const bytes = await body.transformToByteArray()
    return new Uint8Array(bytes).buffer
  }

  if (`arrayBuffer` in body && typeof body.arrayBuffer === `function`) {
    return await body.arrayBuffer()
  }

  return null
}
