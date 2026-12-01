// @vitest-environment node
import { describe, expect, it } from "vitest"
import { holdQuietLongPolls } from "./quiet-long-poll"

const LIVE = `https://app.test/api/shapes/teams?handle=h1&offset=0_inf&live=true&cursor=10`

const quiet = (cursor: string, over: Record<string, string> = {}) =>
  new Response(JSON.stringify([{ headers: { control: `up-to-date`, global_last_seen_lsn: `5` } }]), {
    status: 200,
    headers: { "electric-has-data": `false`, "electric-offset": `0_inf`, "electric-handle": `h1`, "electric-cursor": cursor, ...over },
  })

const changed = () =>
  new Response(JSON.stringify([{ key: `k`, value: { id: `1` }, headers: { operation: `insert` } }, { headers: { control: `up-to-date` } }]), {
    status: 200,
    headers: { "electric-has-data": `true`, "electric-offset": `7_0`, "electric-handle": `h1`, "electric-cursor": `40` },
  })

/** A server whose answers take 20 s each (the clock moves with them). */
function rig(answers: (Response | Error)[]) {
  let time = 0
  const asked: string[] = []
  const send = async (input: RequestInfo | URL) => {
    asked.push(String(input))
    time += 20_000
    const answer = answers.shift()!
    if (answer instanceof Error) throw answer
    return answer
  }
  return { asked, fetch: holdQuietLongPolls(send, { now: () => time }) }
}

describe(`holdQuietLongPolls`, () => {
  it(`asks again in place while nothing changed, with the cursor handed back, and returns the first answer that says something`, async () => {
    const { fetch, asked } = rig([quiet(`20`), quiet(`30`), changed()])
    const response = await fetch(LIVE)
    expect(response.headers.get(`electric-offset`)).toBe(`7_0`)
    expect(await response.json()).toHaveLength(2)
    expect(asked.map((url) => new URL(url).searchParams.get(`cursor`))).toEqual([`10`, `20`, `30`])
    expect(asked.every((url) => url.includes(`offset=0_inf`) && url.includes(`handle=h1`) && url.includes(`live=true`))).toBe(true)
  })

  it(`hands every other answer straight back, unread`, async () => {
    const cases: Response[] = [
      // The offset moved (the first live answer after a catch-up).
      quiet(`20`, { "electric-offset": `9_0` }),
      // Another handle.
      quiet(`20`, { "electric-handle": `h2` }),
      // Data, whatever the body.
      quiet(`20`, { "electric-has-data": `true` }),
      new Response(`[]`, { status: 409, headers: { "electric-handle": `h3` } }),
      new Response(`nope`, { status: 502 }),
      // Quiet headers over a body that is not the one control message.
      new Response(JSON.stringify([{ headers: { control: `must-refetch` } }]), {
        status: 200,
        headers: { "electric-has-data": `false`, "electric-offset": `0_inf`, "electric-handle": `h1`, "electric-cursor": `20` },
      }),
    ]
    for (const answer of cases) {
      const { fetch, asked } = rig([answer])
      const response = await fetch(LIVE)
      expect(response).toBe(answer)
      expect(response.bodyUsed).toBe(false)
      expect(asked).toHaveLength(1)
    }
  })

  it(`leaves every request that is no long-poll alone`, async () => {
    for (const url of [`https://app.test/api/shapes/teams?offset=-1`, `https://app.test/api/shapes/teams?handle=h1&offset=0_inf&live=true&live_sse=true`]) {
      const { fetch, asked } = rig([quiet(`20`)])
      await fetch(url)
      expect(asked).toEqual([url])
    }
  })

  it(`a quiet answer that came at once goes to the stream (no tight loop here)`, async () => {
    const answer = quiet(`20`)
    const fetch = holdQuietLongPolls(async () => answer, { now: () => 0 })
    expect(await fetch(LIVE)).toBe(answer)
  })

  it(`a failure and an abort end the held request`, async () => {
    const offline = rig([quiet(`20`), new TypeError(`Failed to fetch`)])
    await expect(offline.fetch(LIVE)).rejects.toThrow(`Failed to fetch`)
    const stop = new AbortController()
    const answer = quiet(`20`)
    let calls = 0
    let time = 0
    const fetch = holdQuietLongPolls(
      async () => {
        calls += 1
        time += 20_000
        stop.abort()
        return answer
      },
      { now: () => time }
    )
    expect(await fetch(LIVE, { signal: stop.signal })).toBe(answer)
    expect(calls).toBe(1)
  })
})
