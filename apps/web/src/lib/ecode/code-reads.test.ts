import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { TRPCError } from "@trpc/server"

// #EXP-2225: the Code tab's reads against GitHub (a stub fetch behind the
// real githubForge), their caches, the member gate, and the raw endpoint's
// headers.

const h = vi.hoisted(() => ({ session: null as null | { user: { id: string } } }))

vi.mock(`@/lib/auth/access`, () => ({ resolveTeamAccess: async () => ({ kind: `member` }) }))
vi.mock(`@/lib/auth/resolve-bearer`, () => ({
  resolveSessionOrSpace: async () => ({ session: h.session, space: null }),
}))

import { setGithubForgeDepsForTests } from "@/lib/ecode/forge-github"
import { resetGithubClientForTests } from "@/lib/integrations/github-client"
import {
  codeBlame,
  codeBlob,
  codeFiles,
  codeLastCommits,
  codeLog,
  codeReadme,
  codeRefs,
  codeResolveSplat,
  codeTree,
  resetCodeReadsForTests,
  setCodeReadsDepsForTests,
} from "@/lib/ecode/code-reads"
import { serveRaw, parseRawPath } from "@/lib/ecode/code-raw"
import { classifyBlob, lfsPointer, normalizeCodePath, rawHeaders, RAW_CSP } from "@/lib/ecode/code-blob"

const REPO_ID = `11111111-1111-4111-8111-111111111111`
const COMMIT = `a`.repeat(40)
const SRC_TREE = `b`.repeat(40)
const ROOT_TREE = `c`.repeat(40)

interface Call {
  url: string
  method: string
  accept: string | null
  body: { query?: string; variables?: Record<string, unknown> } | undefined
}

let calls: Call[] = []
let files: Record<string, string | Uint8Array> = {}
let truncated = false
let branchNames: string[] = []
const TAG_NAMES = [`v1`]

const blobSha = (path: string) => (path.length.toString(16) + `d`.repeat(40)).slice(0, 40)

function treeItems() {
  const items: Array<{ path: string; mode: string; type: string; sha: string; size?: number }> = [
    { path: `src`, mode: `040000`, type: `tree`, sha: SRC_TREE },
  ]
  for (const [path, content] of Object.entries(files)) {
    items.push({ path, mode: `100644`, type: `blob`, sha: blobSha(path), size: typeof content === `string` ? Buffer.byteLength(content) : content.length })
  }
  return items
}

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": `application/json` } })

const commitNode = (i: number) => ({
  oid: i.toString(16).padStart(40, `0`),
  messageHeadline: `change ${i}`,
  authoredDate: `2026-11-0${(i % 9) + 1}T00:00:00Z`,
  author: { name: `Ada`, email: `ada@example.com`, avatarUrl: null, user: { login: `ada` } },
})

let latencyMs = 0

/** GitHub with a round trip of `latencyMs` per call. */
async function stubFetch(url: string, init: RequestInit): Promise<Response> {
  if (latencyMs) await new Promise((resolve) => setTimeout(resolve, latencyMs))
  return answer(url, init)
}

function answer(url: string, init: RequestInit): Promise<Response> {
  const headers = (init.headers ?? {}) as Record<string, string>
  const call: Call = {
    url,
    method: (init.method ?? `GET`).toUpperCase(),
    accept: headers.accept ?? null,
    body: typeof init.body === `string` ? JSON.parse(init.body) : undefined,
  }
  calls.push(call)
  const path = new URL(url).pathname
  if (call.method === `POST` && path === `/graphql`) {
    const query = call.body?.query ?? ``
    if (query.includes(`blame(`)) {
      return Promise.resolve(json({ data: { repository: { object: { blame: { ranges: [{ startingLine: 1, endingLine: 2, commit: commitNode(1) }] } } } } }))
    }
    const vars = call.body?.variables ?? {}
    if (query.includes(`qualifiedName`)) {
      // #EXP-2236: aliased branch / tag lookups (b0, t0, …).
      const repository: Record<string, unknown> = {}
      for (const [alias, value] of Object.entries(vars)) {
        if (!/^[bt]\d+$/.test(alias)) continue
        const full = String(value)
        const branch = full.startsWith(`refs/heads/`)
        const short = full.replace(/^refs\/(heads|tags)\//, ``)
        const real = branch ? branchNames.includes(short) : TAG_NAMES.includes(short)
        repository[alias] = real ? { name: short, target: branch ? { __typename: `Commit`, oid: COMMIT } : { __typename: `Tag`, oid: `e`.repeat(40), target: { oid: COMMIT } } } : null
      }
      return Promise.resolve(json({ data: { repository } }))
    }
    if (query.includes(`refs(`)) {
      // One page per kind, by name, filtered by `q`, with the totals.
      const q = typeof vars.q === `string` ? vars.q.toLowerCase() : null
      const first = Number(vars.first)
      const page = (names: string[]) => names.filter((n) => !q || n.toLowerCase().includes(q)).sort()
      const branches = page(branchNames)
      const tags = page(TAG_NAMES)
      return Promise.resolve(
        json({
          data: {
            repository: {
              defaultBranchRef: { name: `main`, target: { oid: COMMIT } },
              branches: { totalCount: branches.length, nodes: branches.slice(0, first).map((name) => ({ name, target: { oid: COMMIT } })) },
              tags: { totalCount: tags.length, nodes: tags.slice(0, first).map((name) => ({ name, target: { __typename: `Tag`, oid: `e`.repeat(40), target: { oid: COMMIT } } })) },
            },
          },
        })
      )
    }
    if (query.includes(`$first`)) {
      return Promise.resolve(json({ data: { repository: { object: { history: { totalCount: 7, nodes: [commitNode(3)], pageInfo: { hasNextPage: true, endCursor: `cur1` } } } } } }))
    }
    // last commits: answer every alias; another commit = another history
    const shift = call.body?.variables?.oid === COMMIT ? 0 : 50
    const object: Record<string, unknown> = {}
    for (const alias of query.matchAll(/(\w+): history\(/g)) object[alias[1]!] = { nodes: [commitNode((Number(alias[1]!.slice(1)) || 0) + shift)] }
    // the folder's own history carries the count (#EXP-2233)
    if (object.f) object.f = { ...(object.f as object), totalCount: 1284 + shift }
    return Promise.resolve(json({ data: { repository: { object } } }))
  }
  if (path === `/repos/org/repo/commits/main`) return Promise.resolve(new Response(`${COMMIT}\n`, { status: 200 }))
  if (path === `/repos/org/repo/commits/nope`) return Promise.resolve(json({ message: `No commit found` }, 422))
  if (path === `/repos/org/repo/git/trees/${COMMIT}`) {
    if (truncated && new URL(url).searchParams.get(`recursive`)) return Promise.resolve(json({ sha: ROOT_TREE, tree: [], truncated: true }))
    if (truncated) return Promise.resolve(json({ sha: ROOT_TREE, tree: [{ path: `src`, mode: `040000`, type: `tree`, sha: SRC_TREE }], truncated: false }))
    return Promise.resolve(json({ sha: ROOT_TREE, tree: treeItems(), truncated: false }))
  }
  if (path === `/repos/org/repo/git/trees/${SRC_TREE}`) {
    const items = treeItems()
      .filter((i) => i.path.startsWith(`src/`))
      .map((i) => ({ ...i, path: i.path.slice(4) }))
    return Promise.resolve(json({ sha: SRC_TREE, tree: items, truncated: false }))
  }
  const contents = /^\/repos\/org\/repo\/contents\/(.+)$/.exec(path)
  if (contents) {
    const file = decodeURIComponent(contents[1]!)
    const content = files[file]
    if (content === undefined) return Promise.resolve(json({ message: `Not Found` }, 404))
    const bytes = typeof content === `string` ? Buffer.from(content) : Buffer.from(content)
    if (call.accept?.includes(`raw`)) return Promise.resolve(new Response(bytes, { status: 200, headers: { "content-type": `application/vnd.github.raw` } }))
    const big = bytes.length > 1024 * 1024
    return Promise.resolve(
      json({ type: `file`, sha: blobSha(file), size: bytes.length, encoding: big ? `none` : `base64`, content: big ? `` : bytes.toString(`base64`) })
    )
  }
  return Promise.resolve(json({ message: `Not Found` }, 404))
}

const member = vi.fn(async () => {})

beforeEach(() => {
  calls = []
  files = {}
  truncated = false
  branchNames = [`zeta`, `main`]
  latencyMs = 0
  h.session = { user: { id: `u1` } }
  member.mockReset()
  member.mockImplementation(async () => {})
  resetGithubClientForTests()
  resetCodeReadsForTests()
  setGithubForgeDepsForTests({ deps: { fetch: stubFetch, sleep: async () => {} }, token: `ghs_test` })
  setCodeReadsDepsForTests({
    loadRepo: async (id) => ({ id, teamId: `t1`, provider: `github`, fullName: `org/repo`, installationId: 1, githubId: null }),
    assertMember: member,
    token: async () => `ghs_test`,
  })
})
afterEach(() => {
  setGithubForgeDepsForTests(null)
  setCodeReadsDepsForTests(null)
})

const at = (path = ``, ref = `main`) => ({ repositoryId: REPO_ID, ref, path })
const graphqlCalls = () => calls.filter((c) => c.method === `POST` && c.url.endsWith(`/graphql`))

describe(`code reads on GitHub (#EXP-2225)`, () => {
  it(`a 100-entry folder's last commits come in ONE GitHub call, the second load from cache`, async () => {
    for (let i = 0; i < 100; i++) files[`src/file-${String(i).padStart(3, `0`)}.ts`] = `export const x = ${i}\n`

    const first = await codeLastCommits(`u1`, at(`src`))
    expect(first).not.toBeNull()
    expect(Object.keys(first!.entries)).toHaveLength(100)
    expect(Object.values(first!.entries).every((c) => c?.message.startsWith(`change`))).toBe(true)
    expect(first!.folder?.sha).toBeTruthy()
    expect(graphqlCalls()).toHaveLength(1)
    // one aliased history per entry, plus the folder's own
    expect([...graphqlCalls()[0]!.body!.query!.matchAll(/history\(/g)]).toHaveLength(101)
    expect(graphqlCalls()[0]!.body!.variables).toMatchObject({ f: `src`, p0: `src/file-000.ts`, oid: COMMIT })
    // #EXP-2233: the folder's commit count rides the same call
    expect(graphqlCalls()[0]!.body!.query).toMatch(/f: history\(first: 1, path: \$f\) \{ totalCount/)
    expect(first!.count).toBe(1284)

    const before = calls.length
    const second = await codeLastCommits(`u1`, at(`src`))
    expect(second).toEqual(first)
    expect(calls.length).toBe(before)
    expect(member).toHaveBeenCalledTimes(2)
  })

  it(`the same tree on two branches with different histories shows each branch's own last commits (#EXP-2228)`, async () => {
    files[`src/a.ts`] = `a`
    const onMain = await codeLastCommits(`u1`, at(`src`))
    // Another branch at another commit with the very same src tree.
    const other = `f`.repeat(40)
    const realFetch = stubFetch
    setGithubForgeDepsForTests({
      deps: {
        fetch: (url, init) =>
          realFetch(url.replace(`/commits/feature`, `/commits/main`).replace(other, COMMIT), init).then(async (res) =>
            url.endsWith(`/commits/feature`) ? new Response(`${other}\n`, { status: 200 }) : res
          ),
        sleep: async () => {},
      },
      token: `ghs_test`,
    })
    const onFeature = await codeLastCommits(`u1`, at(`src`, `feature`))
    expect(onFeature?.commit).toBe(other)
    expect(graphqlCalls()).toHaveLength(2)
    expect(graphqlCalls()[1]!.body!.variables).toMatchObject({ oid: other })
    expect(onFeature!.entries[`a.ts`]?.sha).not.toBe(onMain!.entries[`a.ts`]?.sha)
    expect(onFeature!.folder?.sha).not.toBe(onMain!.folder?.sha)
    expect([onMain!.count, onFeature!.count]).toEqual([1284, 1334])

    // A second load of either branch at the same commit = zero GitHub calls.
    const before = calls.length
    expect(await codeLastCommits(`u1`, at(`src`, `feature`))).toEqual(onFeature)
    expect(await codeLastCommits(`u1`, at(`src`))).toEqual(onMain)
    expect(calls.length).toBe(before)
  })

  it(`lists a folder (folders first) and resolves the ref once per 30 s`, async () => {
    files[`src/b.ts`] = `b`
    files[`README.md`] = `# Hi`
    files[`a.txt`] = `a`
    const tree = await codeTree(`u1`, at())
    expect(tree?.entries.map((e) => [e.name, e.kind])).toEqual([
      [`src`, `dir`],
      [`README.md`, `file`],
      [`a.txt`, `file`],
    ])
    expect(tree?.commit).toBe(COMMIT)
    await codeTree(`u1`, at(`src`))
    expect(calls.filter((c) => c.url.includes(`/commits/main`))).toHaveLength(1)
    expect(calls.filter((c) => c.url.includes(`/git/trees/`))).toHaveLength(1)
    expect(await codeTree(`u1`, at(`missing`))).toBeNull()
  })

  it(`walks one folder at a time when GitHub truncates the tree`, async () => {
    truncated = true
    files[`src/deep.ts`] = `x`
    const tree = await codeTree(`u1`, at(`src`))
    expect(tree?.sha).toBe(SRC_TREE)
    expect(tree?.entries.map((e) => e.path)).toEqual([`src/deep.ts`])
  })

  it(`an unknown ref is NOT_FOUND`, async () => {
    await expect(codeTree(`u1`, at(``, `nope`))).rejects.toMatchObject({ code: `NOT_FOUND` })
  })

  it(`member-only: a non-member reads nothing and GitHub is never called`, async () => {
    member.mockImplementation(async () => {
      throw new TRPCError({ code: `FORBIDDEN`, message: `Not a member` })
    })
    await expect(codeTree(`u1`, at())).rejects.toMatchObject({ code: `FORBIDDEN` })
    await expect(codeBlob(`u1`, at(`a.txt`))).rejects.toMatchObject({ code: `FORBIDDEN` })
    expect(calls).toHaveLength(0)
  })

  it(`refuses path traversal`, async () => {
    await expect(codeTree(`u1`, at(`src/../..`))).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(normalizeCodePath(`/src/x/`)).toBe(`src/x`)
    expect(normalizeCodePath(`a//b`)).toBeNull()
    expect(normalizeCodePath(`a\\b`)).toBeNull()
  })

  it(`reads text, cached by blob sha, with the raw and download URLs`, async () => {
    files[`src/a.ts`] = `one\ntwo\n`
    const blob = await codeBlob(`u1`, at(`src/a.ts`))
    expect(blob).toMatchObject({ kind: `text`, text: `one\ntwo\n`, lines: 2, commit: COMMIT })
    expect(blob?.rawUrl).toBe(`/api/repos/${REPO_ID}/raw/${COMMIT}/src/a.ts`)
    expect(blob?.downloadUrl).toBe(`/api/repos/${REPO_ID}/raw/${COMMIT}/src/a.ts?download=1`)
    const before = calls.length
    await codeBlob(`u1`, at(`src/a.ts`))
    expect(calls.length).toBe(before)
    expect(await codeBlob(`u1`, at(`src`))).toBeNull()
  })

  it(`above 1 MB the contents come with the raw media type`, async () => {
    const big = new Uint8Array(1024 * 1024 + 10).fill(65)
    files[`big.txt`] = big
    const res = await serveRaw(new Request(`http://x/api/repos/${REPO_ID}/raw/main/big.txt`))
    expect(res.status).toBe(200)
    expect((await res.arrayBuffer()).byteLength).toBe(big.length)
    expect(calls.some((c) => c.url.includes(`/contents/big.txt`) && c.accept?.includes(`raw`))).toBe(true)
    // the view never fetches it: too large for inline
    const view = await codeBlob(`u1`, at(`big.txt`))
    expect(view).toMatchObject({ kind: `too_large` })
  })

  it(`finds the README, Markdown first`, async () => {
    files[`README`] = `plain`
    files[`README.md`] = `# md`
    expect(await codeReadme(`u1`, at())).toMatchObject({ path: `README.md`, kind: `text`, text: `# md` })
  })

  it(`refs, files, blame and history`, async () => {
    files[`src/a.ts`] = `a`
    files[`b.ts`] = `b`
    const refs = await codeRefs(`u1`, { repositoryId: REPO_ID })
    expect(refs.defaultBranch).toBe(`main`)
    expect(refs.refs.map((r) => `${r.kind}:${r.name}`)).toEqual([`branch:main`, `branch:zeta`, `tag:v1`])
    expect(refs.refs.find((r) => r.name === `v1`)?.sha).toBe(COMMIT)
    expect([refs.branchCount, refs.tagCount]).toEqual([2, 1])
    expect((await codeFiles(`u1`, { repositoryId: REPO_ID, ref: `main` })).paths).toEqual([`b.ts`, `src/a.ts`])
    const blame = await codeBlame(`u1`, at(`src/a.ts`))
    expect(blame?.ranges[0]).toMatchObject({ startLine: 1, endLine: 2, commit: { message: `change 1`, authorLogin: `ada` } })
    const log = await codeLog(`u1`, { ...at(`src/a.ts`), limit: 1 })
    expect(log).toMatchObject({ next: `cur1`, commits: [{ message: `change 3` }], count: 7 })
    const blameCalls = graphqlCalls().length
    await codeBlame(`u1`, at(`src/a.ts`))
    await codeLog(`u1`, { ...at(`src/a.ts`), limit: 1 })
    expect(graphqlCalls()).toHaveLength(blameCalls)
  })
})

describe(`a big repo: refs never all at once (#EXP-2236)`, () => {
  // Niach/exponential's shape: 1,823 branches, the slash branch far past
  // the first page.
  beforeEach(() => {
    branchNames = [`main`, `shepherd/phones-121`, ...Array.from({ length: 1821 }, (_, i) => `feature/x-${String(i).padStart(4, `0`)}`)]
  })

  it(`ONE call: the first page with the default branch on top and the real counts`, async () => {
    const refs = await codeRefs(`u1`, { repositoryId: REPO_ID })
    expect(graphqlCalls()).toHaveLength(1)
    expect(refs.refs[0]).toMatchObject({ name: `main`, kind: `branch` })
    expect(refs.refs.filter((r) => r.kind === `branch`)).toHaveLength(101)
    expect(refs.refs.some((r) => r.name === `shepherd/phones-121`)).toBe(false)
    expect([refs.branchCount, refs.tagCount]).toEqual([1823, 1])
    await codeRefs(`u1`, { repositoryId: REPO_ID })
    expect(graphqlCalls()).toHaveLength(1)
  })

  it(`the picker searches the server: a slash branch past the first page`, async () => {
    const found = await codeRefs(`u1`, { repositoryId: REPO_ID, query: `phones-12` })
    expect(found.refs.map((r) => r.name)).toEqual([`shepherd/phones-121`])
    expect(found.branchCount).toBe(1)
    expect(graphqlCalls()[0]?.body?.variables).toMatchObject({ q: `phones-12`, first: 30 })
  })

  it(`a slash branch past the first page resolves (longest real prefix), in ONE call, and its reads hit the cache`, async () => {
    files[`src/pack/a.ts`] = `a`
    const splat = await codeResolveSplat(`u1`, { repositoryId: REPO_ID, splat: `shepherd/phones-121/src/pack` })
    expect(splat).toEqual({ ref: `shepherd/phones-121`, path: `src/pack`, commit: COMMIT })
    expect(graphqlCalls()).toHaveLength(1)
    expect(Object.keys(graphqlCalls()[0]!.body!.variables!).filter((k) => /^b\d+$/.test(k))).toHaveLength(4)
    await codeTree(`u1`, at(`src`, `shepherd/phones-121`))
    expect(calls.filter((c) => c.url.includes(`/commits/`))).toHaveLength(0)
    // Cached per candidate: again = no call.
    await codeResolveSplat(`u1`, { repositoryId: REPO_ID, splat: `shepherd/phones-121/src/pack` })
    expect(graphqlCalls()).toHaveLength(1)
  })

  it(`a cold Code tab on the slash branch at 600 ms per GitHub call (a refs page's measured cost) loads under 2 s (was ~10 s)`, async () => {
    latencyMs = 600
    files[`src/pack/a.ts`] = `a`
    files[`README.md`] = `# hi`
    const started = Date.now()
    // The web page's plan (repo-code.tsx): the refs page beside the splat;
    // the folder, its last commits and the README once the ref is known.
    const [, splat] = await Promise.all([
      codeRefs(`u1`, { repositoryId: REPO_ID }),
      codeResolveSplat(`u1`, { repositoryId: REPO_ID, splat: `shepherd/phones-121` }),
    ])
    const ref = { repositoryId: REPO_ID, ref: splat.ref, path: splat.path }
    await Promise.all([codeTree(`u1`, ref), codeLastCommits(`u1`, ref), codeReadme(`u1`, ref)])
    const took = Date.now() - started
    expect(took).toBeLessThan(2_000)
    // Three round trips: refs ∥ splat, then the tree, then last commits ∥ the README.
    expect(took).toBeGreaterThanOrEqual(3 * 600 - 50)
    // The tree was read ONCE for the three reads.
    expect(calls.filter((c) => c.url.includes(`/git/trees/`))).toHaveLength(1)
  })

  it(`the bare slash branch, a plain branch, a sha and an unknown name`, async () => {
    expect(await codeResolveSplat(`u1`, { repositoryId: REPO_ID, splat: `shepherd/phones-121` })).toEqual({ ref: `shepherd/phones-121`, path: ``, commit: COMMIT })
    expect(await codeResolveSplat(`u1`, { repositoryId: REPO_ID, splat: `main/src/a.ts` })).toEqual({ ref: `main`, path: `src/a.ts`, commit: COMMIT })
    expect(await codeResolveSplat(`u1`, { repositoryId: REPO_ID, splat: `${COMMIT}/src` })).toEqual({ ref: COMMIT, path: `src`, commit: COMMIT })
    expect(await codeResolveSplat(`u1`, { repositoryId: REPO_ID, splat: `nope/x` })).toEqual({ ref: `nope`, path: `x`, commit: null })
  })
})

describe(`the raw endpoint (#EXP-2225)`, () => {
  const raw = (path: string, query = ``) => serveRaw(new Request(`http://x/api/repos/${REPO_ID}/raw/main/${path}${query}`))

  function expectSafe(res: Response) {
    expect(res.headers.get(`x-content-type-options`)).toBe(`nosniff`)
    expect(res.headers.get(`content-security-policy`)).toBe(RAW_CSP)
    expect(RAW_CSP).toMatch(/^sandbox;/)
    expect(RAW_CSP).toContain(`default-src 'none'`)
  }

  it(`an HTML file is plain text, never rendered`, async () => {
    files[`index.html`] = `<html><script>alert(document.cookie)</script></html>`
    const res = await raw(`index.html`)
    expect(res.status).toBe(200)
    expect(res.headers.get(`content-type`)).toBe(`text/plain; charset=utf-8`)
    expectSafe(res)
    expect(await res.text()).toBe(files[`index.html`])
  })

  it(`an SVG is plain text inline and an attachment as a download, never image/svg+xml`, async () => {
    files[`logo.svg`] = `<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"></svg>`
    const view = await raw(`logo.svg`)
    expect(view.headers.get(`content-type`)).toBe(`text/plain; charset=utf-8`)
    expectSafe(view)
    const download = await raw(`logo.svg`, `?download=1`)
    expect(download.headers.get(`content-type`)).toBe(`application/octet-stream`)
    expect(download.headers.get(`content-disposition`)).toMatch(/^attachment; filename="logo.svg"/)
    expectSafe(download)
  })

  it(`a safe raster image is inline by extension; a binary is an attachment`, async () => {
    files[`a.png`] = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0, 1, 2])
    files[`tool.bin`] = new Uint8Array([1, 0, 2])
    const png = await raw(`a.png`)
    expect(png.headers.get(`content-type`)).toBe(`image/png`)
    expectSafe(png)
    const bin = await raw(`tool.bin`)
    expect(bin.headers.get(`content-type`)).toBe(`application/octet-stream`)
    expect(bin.headers.get(`content-disposition`)).toMatch(/^attachment/)
    expectSafe(bin)
  })

  it(`member-only: anonymous = 401 before any lookup; a missing file = 404`, async () => {
    h.session = null
    const anon = await raw(`a.txt`)
    expect(anon.status).toBe(401)
    expect(calls).toHaveLength(0)
    h.session = { user: { id: `u1` } }
    expect((await raw(`missing.txt`)).status).toBe(404)
  })

  it(`a slash in the ref is one encoded segment`, () => {
    expect(parseRawPath(`/api/repos/${REPO_ID}/raw/exp%2Fwork/src/a%20b.ts`)).toEqual({
      repositoryId: REPO_ID,
      ref: `exp/work`,
      path: `src/a b.ts`,
    })
    expect(parseRawPath(`/api/repos/not-a-uuid/raw/main/a`)).toBeNull()
  })
})

describe(`blob classification`, () => {
  const base = { commit: COMMIT, path: `x`, sha: `s`, size: 3, rawUrl: ``, downloadUrl: `` }
  it(`NUL in the first 8 KB = binary; LFS pointers; 20k lines = too large`, () => {
    expect(classifyBlob(base, { bytes: new Uint8Array([65, 0, 66]) }).kind).toBe(`binary`)
    const pointer = `version https://git-lfs.github.com/spec/v1\noid sha256:${`a`.repeat(64)}\nsize 12345\n`
    expect(lfsPointer(new TextEncoder().encode(pointer))).toEqual({ oid: `sha256:${`a`.repeat(64)}`, size: 12345 })
    expect(classifyBlob({ ...base, path: `model.bin` }, { bytes: new TextEncoder().encode(pointer) })).toMatchObject({ kind: `lfs`, lfsSize: 12345 })
    const many = `x\n`.repeat(20_001)
    expect(classifyBlob({ ...base, size: many.length }, { bytes: new TextEncoder().encode(many) })).toMatchObject({ kind: `too_large`, lines: 20_001 })
    expect(classifyBlob({ ...base, path: `logo.svg` }, { bytes: new TextEncoder().encode(`<svg/>`) }).kind).toBe(`text`)
  })

  it(`rawHeaders never inline html or svg`, () => {
    for (const path of [`a.html`, `a.htm`, `a.svg`, `a.xhtml`]) {
      const headers = rawHeaders(path, new TextEncoder().encode(`<b>x</b>`), { download: false, immutable: true })
      expect(headers[`content-type`]).toBe(`text/plain; charset=utf-8`)
      expect(headers[`x-content-type-options`]).toBe(`nosniff`)
    }
    expect(rawHeaders(`a.png`, new Uint8Array([1]), { download: false, immutable: true })[`cache-control`]).toContain(`immutable`)
    expect(rawHeaders(`a.png`, new Uint8Array([1]), { download: false, immutable: false })[`cache-control`]).toBe(`private, max-age=30`)
  })
})
