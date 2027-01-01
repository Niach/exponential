// The two services the web server needs beside Postgres, for a runner without
// containers: table sync (the part of Electric's HTTP protocol our shape
// proxies use) and a file store (the part of S3 the server uses). Made-up
// data on localhost only.
//   DATABASE_URL=… RUN_DIR=… bun standin.ts <sync port> <file port>
// `$RUN_DIR/mode` "refuse <n>": the n-th file from then on isn't stored.
import pg from "pg"
import { createHash } from "node:crypto"
import { appendFileSync, mkdirSync, readFileSync, rmSync } from "node:fs"
import { readdir } from "node:fs/promises"
import { dirname } from "node:path"

const dir = process.env.RUN_DIR!
const pool = new pg.Pool({ connectionString: process.env.DATABASE_URL, max: 8, options: `-c TimeZone=UTC` })
pool.on(`error`, () => {})
const sql = async (text: TemplateStringsArray, ...values: unknown[]) =>
  (await pool.query(text.reduce((all, part, i) => `${all}$${i}${part}`), values)).rows
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

// ---- Table sync -------------------------------------------------------------

type Row = Record<string, string | null>
type Op = { n: number; key: string; value: Row; operation: `insert` | `update` | `delete` }
const quote = (name: string) => `"${name.replaceAll(`"`, `""`)}"`

const primaryKeys = new Map<string, Promise<string[]>>()
const primaryKey = (table: string) => {
  let keys = primaryKeys.get(table)
  if (!keys) {
    keys = sql`select a.attname as name from pg_index i, unnest(i.indkey) with ordinality k(num, ord), pg_attribute a
      where i.indrelid = ${table}::regclass and i.indisprimary and a.attrelid = i.indrelid and a.attnum = k.num order by k.ord`.then(
      (rows: { name: string }[]) => rows.map((row) => row.name)
    )
    primaryKeys.set(table, keys!)
  }
  return keys!
}

/** The column types, as the web client parses them (`electric-schema`). */
const schema = async (table: string, columns: string[] | null) => {
  const pk = await primaryKey(table)
  const rows: { name: string; type: string; array: boolean; required: boolean }[] = await sql`
    select a.attname as name, coalesce(e.typname, t.typname) as type, e.oid is not null as array, a.attnotnull as required
    from pg_attribute a join pg_type t on t.oid = a.atttypid left join pg_type e on e.oid = t.typelem and t.typcategory = 'A'
    where a.attrelid = ${table}::regclass and a.attnum > 0 and not a.attisdropped`
  return JSON.stringify(
    Object.fromEntries(
      rows.filter((row) => !columns || columns.includes(row.name)).map((row) => [
        row.name,
        { type: row.type, ...(row.array ? { dims: 1 } : {}), ...(row.required ? { not_null: true } : {}), ...(pk.includes(row.name) ? { pk_index: pk.indexOf(row.name) } : {}) },
      ])
    )
  )
}

class Shape {
  schema = `{}`
  rows = new Map<string, Row>()
  log: Op[] = []
  n = 0
  seen = ``
  private running: Promise<void> | null = null

  constructor(readonly handle: string, readonly table: string, readonly columns: string[] | null, readonly where: string | null) {}

  /** The table as it stands at write position `at`; what changed joins the log. */
  async refresh(at: string): Promise<void> {
    while (this.running) await this.running
    if (this.seen === at) return
    this.running = this.read(at).finally(() => (this.running = null))
    await this.running
  }

  private async read(at: string) {
    const pk = await primaryKey(this.table)
    const columns = this.columns ?? (await sql`select attname as name from pg_attribute where attrelid = ${this.table}::regclass and attnum > 0 and not attisdropped`).map((r: { name: string }) => r.name)
    const { rows: found }: { rows: Row[] } = await pool.query(
      `select ${columns.map((c: string) => `${quote(c)}::text as ${quote(c)}`).join(`, `)} from ${quote(this.table)}${this.where ? ` where ${this.where}` : ``}`
    )
    const next = new Map<string, Row>()
    for (const row of found) {
      next.set(`"public".${quote(this.table)}/${pk.map((c) => `"${row[c] ?? ``}"`).join(`/`)}`, { ...row })
    }
    const keyOf = (row: Row) => Object.fromEntries(pk.map((c) => [c, row[c] ?? null]))
    for (const [key, row] of next) {
      const old = this.rows.get(key)
      if (!old) this.log.push({ n: ++this.n, key, value: row, operation: `insert` })
      else {
        const changed = Object.entries(row).filter(([c, v]) => old[c] !== v)
        if (changed.length) this.log.push({ n: ++this.n, key, value: { ...keyOf(row), ...Object.fromEntries(changed) }, operation: `update` })
      }
    }
    for (const [key, row] of this.rows) if (!next.has(key)) this.log.push({ n: ++this.n, key, value: keyOf(row), operation: `delete` })
    this.rows = next
    this.seen = at
  }
}

const shapes = new Map<string, Shape>()
// Every start has handles of its own, so an app never keeps rows of an earlier database.
const started = `${Date.now()}-${process.pid}`
const hold = Number(process.env.SYNC_HOLD_MS ?? 20_000)
const position = async () => String((await sql`select pg_current_wal_insert_lsn()::text as at`)[0].at)

async function sync(request: Request): Promise<Response> {
  const query = new URL(request.url).searchParams
  const table = query.get(`table`)
  if (!table) return new Response(`{"status":"active"}`, { headers: { "content-type": `application/json` } })
  const note = (text: string) => process.env.SYNC_LOG && appendFileSync(process.env.SYNC_LOG, `${new Date().toISOString().slice(11, 23)} ${table} ${text}\n`)
  note(`in offset=${query.get(`offset`)} live=${query.get(`live`) ?? ``}`)
  const columns = query.get(`columns`)?.split(`,`).map((c) => c.trim().replace(/^"|"$/g, ``)) ?? null
  const handle = createHash(`sha1`).update(JSON.stringify([started, table, columns, query.get(`where`)])).digest(`hex`).slice(0, 16)
  let shape = shapes.get(handle)
  if (!shape) shapes.set(handle, (shape = new Shape(handle, table, columns, query.get(`where`))))
  if (shape.schema === `{}`) shape.schema = await schema(table, columns)

  const answer = (status: number, messages: unknown[]) =>
    new Response(JSON.stringify(messages), {
      status,
      headers: {
        "content-type": `application/json`,
        "electric-handle": handle,
        "electric-offset": `${shape.n}_0`,
        "electric-cursor": String(Date.now()),
        "electric-schema": shape.schema,
        ...(status === 200 ? { "electric-up-to-date": `` } : {}),
      },
    })
  const message = (key: string, value: Row, operation: string) => ({ key, value, headers: { operation, relation: [`public`, table] } })
  const done = { headers: { control: `up-to-date` } }

  await shape.refresh(await position())
  const offset = query.get(`offset`) ?? `-1`
  note(`read offset=${offset} live=${query.get(`live`) ?? ``} rows=${shape.rows.size} n=${shape.n}`)
  if (offset === `now`) return answer(200, [done])
  if (offset === `-1`) return answer(200, [...[...shape.rows].map(([key, row]) => message(key, row, `insert`)), done])
  const from = Number(offset.split(`_`)[0])
  if ((query.get(`handle`) ?? handle) !== handle || from > shape.n) {
    return answer(409, [{ headers: { control: `must-refetch` } }])
  }
  const end = Date.now() + (query.get(`live`) === `true` ? hold : 0)
  for (;;) {
    const ops = shape.log.filter((op) => op.n > from)
    if (ops.length || Date.now() >= end || request.signal.aborted) return answer(200, [...ops.map((op) => message(op.key, op.value, op.operation)), done])
    await sleep(250)
    await shape.refresh(at.now)
  }
}

// One look at the write position for everybody who waits.
const at = { now: await position() }
void (async () => {
  for (;;) {
    await sleep(200)
    at.now = await position().catch(() => at.now)
  }
})()

// ---- File store -------------------------------------------------------------

const root = `${dir}/files`
let since = ``
let stored = 0
const refused = () => {
  const mode = readFileSync(`${dir}/mode`, `utf8`).trim()
  if (mode !== since) [since, stored] = [mode, 0]
  stored += 1
  return mode === `refuse ${stored}`
}
const xml = (body: string, status = 200) =>
  new Response(`<?xml version="1.0" encoding="UTF-8"?>${body}`, { status, headers: { "content-type": `application/xml` } })
const problem = (status: number, code: string) => xml(`<Error><Code>${code}</Code><Message>${code}</Message></Error>`, status)
const escape = (s: string) => s.replaceAll(`&`, `&amp;`).replaceAll(`<`, `&lt;`)

async function files(request: Request): Promise<Response> {
  const url = new URL(request.url)
  const path = decodeURIComponent(url.pathname)
  if (path.includes(`..`)) return problem(400, `InvalidRequest`)
  const key = path.split(`/`).slice(2).join(`/`)
  if (!key) {
    if (request.method !== `GET`) return new Response(null)
    const prefix = url.searchParams.get(`prefix`) ?? ``
    const names = (await readdir(`${root}${path}`, { recursive: true, withFileTypes: true }).catch(() => []))
      .filter((e) => e.isFile() && !e.name.endsWith(`.type`))
      .map((e) => `${e.parentPath}/${e.name}`.slice(`${root}${path}`.length).replace(/^\/+/, ``))
      .filter((name) => name.startsWith(prefix))
    return xml(`<ListBucketResult><IsTruncated>false</IsTruncated>${names.map((n) => `<Contents><Key>${escape(n)}</Key></Contents>`).join(``)}</ListBucketResult>`)
  }
  const target = `${root}${path}`
  const file = Bun.file(target)
  switch (request.method) {
    case `PUT`: {
      mkdirSync(dirname(target), { recursive: true })
      const source = request.headers.get(`x-amz-copy-source`)
      if (source) {
        const from = `${root}/${decodeURIComponent(source).replace(/^\//, ``)}`
        await Bun.write(target, Bun.file(from))
        await Bun.write(`${target}.type`, Bun.file(`${from}.type`))
        return xml(`<CopyObjectResult><ETag>"1"</ETag></CopyObjectResult>`)
      }
      if (request.headers.get(`content-encoding`)?.includes(`aws-chunked`)) return problem(501, `NotImplemented`)
      const body = await request.arrayBuffer()
      if (refused()) return problem(400, `InvalidRequest`)
      await Bun.write(target, body)
      await Bun.write(`${target}.type`, request.headers.get(`content-type`) ?? `application/octet-stream`)
      return new Response(null, { headers: { etag: `"1"` } })
    }
    case `HEAD`:
    case `GET`: {
      if (!(await file.exists())) return request.method === `HEAD` ? new Response(null, { status: 404 }) : problem(404, `NoSuchKey`)
      const headers: Record<string, string> = { "content-type": await Bun.file(`${target}.type`).text(), etag: `"1"`, "accept-ranges": `bytes` }
      const range = /^bytes=(\d*)-(\d*)$/.exec(request.headers.get(`range`) ?? ``)
      if (range && (range[1] || range[2])) {
        const start = range[1] ? Number(range[1]) : Math.max(0, file.size - Number(range[2]))
        const end = Math.min(range[1] && range[2] ? Number(range[2]) : file.size - 1, file.size - 1)
        if (start > end) return problem(416, `InvalidRange`)
        return new Response(await file.slice(start, end + 1).arrayBuffer(), { status: 206, headers: { ...headers, "content-range": `bytes ${start}-${end}/${file.size}` } })
      }
      if (request.method === `HEAD`) return new Response(null, { headers: { ...headers, "content-length": String(file.size) } })
      return new Response(file, { headers })
    }
    case `DELETE`:
      rmSync(target, { force: true })
      rmSync(`${target}.type`, { force: true })
      return new Response(null, { status: 204 })
  }
  return problem(405, `MethodNotAllowed`)
}

const serve = (port: number, answer: (request: Request) => Promise<Response>) =>
  Bun.serve({
    port, hostname: `127.0.0.1`, idleTimeout: 60, maxRequestBodySize: 200 * 1024 * 1024,
    fetch: (request) => answer(request).catch((error: Error) => { console.error(request.method, new URL(request.url).pathname, error.message); return problem(500, `InternalError`) }),
  })
serve(Number(process.argv[2]), sync)
serve(Number(process.argv[3]), files)
console.log(`ready`)
