import { describe, expect, it } from "vitest"
import { documentAllowsNone, signsInWithNone, UNSIGNED_REFRESH, watchDocuments } from "./metadata-client-auth"

const ctx = (body: Record<string, unknown>, headers: Record<string, string> = {}, path = `/oauth2/token`) =>
  ({ path, body, headers: new Headers(headers), request: undefined }) as Parameters<typeof signsInWithNone>[0]
const code = { grant_type: `authorization_code`, code: `c`, client_id: `https://a.example/c.json`, code_verifier: `v`, redirect_uri: `https://a.example/cb` }

describe(`metadata client auth`, () => {
  it(`reads none only from the document's own list`, () => {
    expect(documentAllowsNone({ token_endpoint_auth_methods_supported: [`none`, `private_key_jwt`] })).toBe(true)
    for (const listed of [undefined, `none`, [], [`private_key_jwt`], { none: true }]) {
      expect(documentAllowsNone({ token_endpoint_auth_method: `private_key_jwt`, token_endpoint_auth_methods_supported: listed })).toBe(false)
    }
  })

  it(`takes a code with its verifier, or a refresh token, without any other proof`, () => {
    expect(signsInWithNone(ctx(code))).toBe(true)
    expect(signsInWithNone(ctx({ grant_type: `refresh_token`, refresh_token: `${UNSIGNED_REFRESH}r` }))).toBe(true)
    // Issued to a signed request: useless without the signature.
    expect(signsInWithNone(ctx({ grant_type: `refresh_token`, refresh_token: `r` }))).toBe(false)
  })

  it(`refuses anything that presents a proof, lacks PKCE or is not the token endpoint`, () => {
    expect(signsInWithNone(ctx({ ...code, code_verifier: undefined }))).toBe(false)
    expect(signsInWithNone(ctx({ ...code, redirect_uri: `http://127.0.0.1/cb` }))).toBe(false)
    for (const proof of [`client_assertion`, `client_assertion_type`, `client_secret`]) {
      expect(signsInWithNone(ctx({ ...code, [proof]: `` }))).toBe(false)
    }
    expect(signsInWithNone(ctx(code, { authorization: `Basic eDp5` }))).toBe(false)
    expect(signsInWithNone(ctx({ ...code, grant_type: `client_credentials` }))).toBe(false)
    for (const path of [`/oauth2/revoke`, `/oauth2/introspect`, `/oauth2/authorize`]) expect(signsInWithNone(ctx(code, {}, path))).toBe(false)
  })

  it(`reads the list off the raw body, once per body, and leaves the body as it was`, async () => {
    const url = `https://a.example/c.json`
    let next = () => new Response(null, { status: 304 })
    const documents = watchDocuments(async () => next())
    const read = async () => (await documents.fetch(url)).text()

    next = () => Response.json({ client_id: url, token_endpoint_auth_methods_supported: [`none`, `private_key_jwt`] })
    expect(JSON.parse(await read())).toMatchObject({ client_id: url })
    expect(documents.take(url)).toBe(true)
    expect(documents.take(url)).toBe(undefined)

    next = () => new Response(null, { status: 304 })
    await read()
    expect(documents.take(url)).toBe(undefined)

    next = () => Response.json({ client_id: url })
    await read()
    expect(documents.take(url)).toBe(false)

    next = () => new Response(`junk`)
    expect(await read()).toBe(`junk`)
    expect(documents.take(url)).toBe(undefined)

    // A body nobody took (the plugin refused it) is gone with the next fetch.
    next = () => Response.json({ token_endpoint_auth_methods_supported: [`none`] })
    await read()
    next = () => new Response(null, { status: 304 })
    await read()
    expect(documents.take(url)).toBe(undefined)
  })
})
