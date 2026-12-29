import { describe, expect, it } from "vitest"
import { withTokenRefusalLog } from "./token-refusal-log"

const TOKEN = `https://app.example.com/api/auth/oauth2/token`
const CLIENT = `https://chatgpt.com/oauth/abc/client.json`
let clock = 0
// Each case gets a minute of its own (the cap counts per minute).
const nextMinute = () => (clock += 60_000)

const post = (body: Record<string, string>, headers: Record<string, string> = {}, url = TOKEN) =>
  new Request(url, { method: `POST`, body: new URLSearchParams(body), headers: { "user-agent": `test-agent`, ...headers } })

async function run(request: Request, answer: Response) {
  const lines: string[] = []
  const at = nextMinute()
  let seen = ``
  const response = await withTokenRefusalLog(
    request,
    async (r) => {
      seen = await r.text()
      return answer
    },
    (line) => lines.push(line),
    () => at
  )
  return { lines, response, seen }
}

const refusal = () => Response.json({ error: `invalid_client`, error_description: `cannot use none` }, { status: 400 })

describe(`token refusal log`, () => {
  it(`names the reason, the metadata client and its method, and no secret`, async () => {
    const { lines, response, seen } = await run(
      post({ grant_type: `authorization_code`, client_id: CLIENT, code: `SECRET-code`, code_verifier: `SECRET-verifier` }),
      refusal()
    )
    expect(lines).toHaveLength(1)
    expect(JSON.parse(lines[0].slice(lines[0].indexOf(`{`)))).toEqual({
      status: 400,
      error: `invalid_client`,
      reason: `cannot use none`,
      client: CLIENT,
      method: `none`,
      grant: `authorization_code`,
      pkce: true,
      agent: `test-agent`,
    })
    expect(lines[0]).not.toContain(`SECRET`)
    // The handler and the client still get the whole body.
    expect(seen).toContain(`code=SECRET-code`)
    expect(await response.json()).toEqual({ error: `invalid_client`, error_description: `cannot use none` })
  })

  it(`tells the methods apart without their values`, async () => {
    const cases: [Record<string, string>, Record<string, string>, string][] = [
      [{ client_assertion: `SECRET`, client_assertion_type: `x` }, {}, `private_key_jwt`],
      [{ client_secret: `SECRET` }, {}, `client_secret_post`],
      [{}, { authorization: `Basic SECRET` }, `client_secret_basic`],
    ]
    for (const [body, headers, method] of cases) {
      const { lines } = await run(post({ client_id: `SECRET-registered-id`, refresh_token: `SECRET`, ...body }, headers), refusal())
      expect(lines[0]).toContain(`"method":"${method}"`)
      expect(lines[0]).toContain(`"client":"registered"`)
      expect(lines[0]).not.toContain(`SECRET`)
    }
  })

  it(`stays quiet on success and on every other path`, async () => {
    expect((await run(post({ client_id: CLIENT }), Response.json({ access_token: `t` }))).lines).toEqual([])
    const other = await run(post({ client_id: CLIENT }, {}, `https://app.example.com/api/auth/sign-in/email`), refusal())
    expect(other.lines).toEqual([])
  })

  it(`keeps a client's own text on one line and logs a body it cannot read`, async () => {
    const broken = await run(post({ client_id: CLIENT }), Response.json({ error: `a\nb` }, { status: 401 }))
    expect(broken.lines[0]).not.toContain(`\n`)
    const json = new Request(TOKEN, { method: `POST`, body: `{}`, headers: { "content-type": `application/json` } })
    const { lines } = await run(json, new Response(`nope`, { status: 415 }))
    expect(lines[0]).toContain(`"client":"unread"`)
  })

  it(`stops after 30 lines a minute`, async () => {
    const at = nextMinute()
    const lines: string[] = []
    for (let i = 0; i < 40; i++) {
      await withTokenRefusalLog(post({ client_id: CLIENT }), async () => refusal(), (line) => lines.push(line), () => at)
    }
    expect(lines).toHaveLength(30)
  })
})
