// #EXP-2863: an import without a credential is of a PUBLIC repository: its
// ref advertisement answers this server, which sends no credential. Asked
// the way git asks (its smart HTTP request, the redirects git follows), each
// address behind the outbound guard (`assertFetchableUrl`: the cloud reaches
// public hosts only, a self-hosted server its own network too).
import { assertFetchableUrl } from "@/lib/emcp/upstream/net"

/** `unreachable` = no answer to judge by (no connection, a timeout, a
 *  server error, a rate limit). */
export type RemoteReach = `public` | `closed` | `unreachable`

/** One budget for the whole question: a person waits for the answer. */
export const REMOTE_TIMEOUT_MS = 15_000
const MAX_REDIRECTS = 5
const ADVERTISEMENT = `application/x-git-upload-pack-advertisement`

async function advertised(from: string, signal: AbortSignal): Promise<RemoteReach> {
  let url = from
  for (let hop = 0; hop <= MAX_REDIRECTS; hop++) {
    await assertFetchableUrl(url)
    const res = await fetch(url, {
      // Some hosts answer git's requests to git only.
      headers: { accept: `*/*`, "user-agent": `git/2.47 (Exponential)`, "git-protocol": `version=2` },
      redirect: `manual`,
      signal,
    })
    await res.body?.cancel().catch(() => {})
    const location = res.status >= 300 && res.status < 400 ? res.headers.get(`location`) : null
    if (location) {
      const next = new URL(location, url)
      if (next.protocol !== `https:`) return `closed`
      url = next.href
      continue
    }
    if (res.status === 200) return (res.headers.get(`content-type`) ?? ``).toLowerCase().startsWith(ADVERTISEMENT) ? `public` : `closed`
    return res.status >= 500 || res.status === 429 || res.status === 408 ? `unreachable` : `closed`
  }
  return `closed`
}

/** Whether anybody can read the https remote `url`, asked at the address
 *  the import fetches. */
export async function remoteReach(url: string): Promise<RemoteReach> {
  const base = url.trim().replace(/\/+$/, ``)
  const signal = AbortSignal.timeout(REMOTE_TIMEOUT_MS)
  // The guard's name lookup knows no signal: the budget covers it too.
  const over = new Promise<RemoteReach>((resolve) => signal.addEventListener(`abort`, () => resolve(`unreachable`), { once: true }))
  return Promise.race([advertised(`${base}/info/refs?service=git-upload-pack`, signal).catch((): RemoteReach => `unreachable`), over])
}
