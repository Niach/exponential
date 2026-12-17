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
