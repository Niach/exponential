// @vitest-environment node
import { describe, expect, it } from "vitest"
import { authLogLine, scrubbedError } from "./auth-log"

const TOKEN = `FakeSessionToken9f3kQz71XyWv`

function failedQuery() {
  const cause = Object.assign(new Error(`duplicate key value violates unique constraint "auth_sessions_token_unique"`), {
    code: `23505`,
    detail: `Key (token)=(${TOKEN}) already exists.`,
  })
  return Object.assign(new Error(`Failed query: select "id" from "auth_sessions" where "token" = $1\nparams: ${TOKEN},2026-12-17`, { cause }), {
    name: `DrizzleQueryError`,
    query: `select "id" from "auth_sessions" where "token" = $1`,
    params: [TOKEN, `2026-12-17`],
  })
}

describe(`the auth log`, () => {
  it(`keeps the kind, the code and the query, never a parameter`, () => {
    const line = authLogLine(`error`, `INTERNAL_SERVER_ERROR`, [failedQuery(), { query: `q`, params: [TOKEN], cause: failedQuery() }])
    expect(line).not.toContain(TOKEN)
    expect(line).toContain(`DrizzleQueryError`)
    expect(line).toContain(`select \\"id\\" from \\"auth_sessions\\"`)
    expect(line).toContain(`23505`)
  })

  it(`a scrubbed error prints nothing of them either, with its causes`, async () => {
    const { inspect } = await import(`node:util`)
    const err = scrubbedError(failedQuery())!
    expect(inspect(err, { depth: 9 })).not.toContain(TOKEN)
    expect(String(err.stack)).not.toContain(TOKEN)
    expect(err.name).toBe(`DrizzleQueryError`)
    expect((err.cause as { code?: string }).code).toBe(`23505`)
  })
})

describe(`what stays for diagnosis`, () => {
  it(`a refused connection keeps where and how, an AggregateError its first error`, () => {
    const refused = Object.assign(new Error(`connect ECONNREFUSED 127.0.0.1:5432`), { code: `ECONNREFUSED`, errno: -111, syscall: `connect`, address: `127.0.0.1`, port: 5432 })
    const err = scrubbedError(new AggregateError([refused], ``))! as Error & { first?: Record<string, unknown> }
    expect(err.message).toBe(`Error: connect ECONNREFUSED 127.0.0.1:5432`)
    expect(err.first).toMatchObject({ code: `ECONNREFUSED`, errno: -111, syscall: `connect`, address: `127.0.0.1`, port: 5432 })
  })

  it(`a value in pg's message is cut`, () => {
    expect(scrubbedError(new Error(`invalid input syntax for type uuid: "${TOKEN}"`))!.message).toBe(`invalid input syntax for type uuid: "…"`)
  })
})

describe(`an error that fails to scrub`, () => {
  it(`a non-string message or stack gives "[scrub failed]", never the value`, () => {
    const err = new Error(`x`)
    Object.defineProperty(err, `message`, { value: { toString: () => TOKEN } })
    Object.defineProperty(err, `stack`, { value: [TOKEN] })
    const copy = scrubbedError(err)!
    expect(copy.message).toBe(`[scrub failed]`)
    expect(copy.stack).toBeUndefined()
    expect(authLogLine(`error`, `failed`, [err])).not.toContain(TOKEN)
  })

  it(`a throwing getter gives "[scrub failed]"`, () => {
    const err = new Error(`x`)
    Object.defineProperty(err, `code`, { get: () => { throw new Error(TOKEN) } })
    expect(scrubbedError(err)!.message).toBe(`[scrub failed]`)
    const data = {}
    Object.defineProperty(data, `boom`, { enumerable: true, get: () => { throw new Error(TOKEN) } })
    expect(authLogLine(`error`, `failed`, [data])).toContain(`[scrub failed]`)
  })
})
