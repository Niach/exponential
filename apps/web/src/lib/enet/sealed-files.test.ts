import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import contentFixture from "@exp/domain-contract/fixtures/sealed-content.json"
import fixture from "@exp/domain-contract/fixtures/sealed-file.json"
import { generateTreeKey, type TreeKeys } from "@exp/domain-contract/sealed-content"
import { sealFile, sealFileCard, sealMessage, sessionSender, type SealedFile } from "@exp/domain-contract/sealed-file"
import { FILES_REFUSED } from "@exp/domain-contract/sealed-file-lite"
import { buildSessionChat, type TreeMessage, type TreeSession } from "@exp/domain-contract/session-tree"
import { echoBody } from "@/lib/sealed-echo"
import { openers, sealedFilesStandIn } from "@/test/sealed-files-stand-in"
import { subscribeKeyChange } from "./current-key-holder"
import { openCardCached, openMessageWith, resolveSealedMirrors, type KeySource } from "./sealed-open"
import { closeSealedFiles, forgetSealedFiles, nameSealedAccount, sealedAttachmentSource, setSealedFileFinder, startSealedFiles } from "./sealed-files"
import { setSealedFilesWasm } from "./sealed-files-wasm"

// #EXP-2969: messages with files, and the files, as this browser opens them.

vi.mock(`./enet-loader`, () => ({ loadSealedFilesWasm: () => new Promise(() => {}) }))

const hex = (text: string) => Uint8Array.from(text.match(/../g)!.map((b) => parseInt(b, 16)))
const source = (keys: TreeKeys, userId = `u1`): KeySource => ({ userId, keysFor: () => keys, request: vi.fn() })
const fixtureKeys = source(new Map(Object.entries(contentFixture.keys).map(([epoch, secret]) => [Number(epoch), hex(secret)])))

const ROOT = `11111111-1111-4111-8111-111111111111`
const ID = (n: number) => `aaaaaaaa-0000-4000-8000-${String(n).padStart(12, `0`)}`
const src = (id: string) => `/api/attachments/${id}`
const tree = generateTreeKey()
const keys = source(new Map([[1, tree.secret]]))
const content = (size: number) => Uint8Array.from({ length: size }, (_, i) => (i * 31 + (i >> 8) + 7) & 255)

/** A file sealed for this test, with what is stored of it. */
function stored(n: number, size = 200_000, more: Partial<SealedFile> = {}) {
  const { sealed, ...entry } = sealFile(content(size))
  return { file: { attachmentId: ID(n), name: `photo.png`, type: `image/png`, ...entry, ...more } as SealedFile, sealed }
}
const row = { authorKind: `user`, authorId: `u1`, authorSessionId: null }
const message = (files: SealedFile[], attachmentIds: string[], text = `Look`) => ({
  body: sealMessage(tree.publicKey, 1, { rootId: ROOT, sender: `u1`, text, files }),
  card: null,
  ...row,
  attachmentIds,
})

const attachments = sealedAttachmentSource(() => {})
let urls: Map<string, Blob>
const objects = new Map<string, Uint8Array>()

beforeEach(async () => {
  await closeSealedFiles()
  startSealedFiles(`u1`)
  setSealedFilesWasm(sealedFilesStandIn)
  setSealedFileFinder(undefined)
  openers.length = 0
  objects.clear()
  urls = new Map()
  let n = 0
  URL.createObjectURL = (blob: Blob) => {
    const url = `blob:http://localhost/${n++}`
    urls.set(url, blob)
    return url
  }
  URL.revokeObjectURL = (url: string) => void urls.delete(url)
  vi.stubGlobal(
    `fetch`,
    vi.fn(async (url: string) => {
      const id = /attachments\/([^?]+)\?sealed=1$/.exec(url)?.[1]
      const bytes = id ? objects.get(id) : undefined
      return bytes ? new Response(new Uint8Array(bytes)) : new Response(null, { status: 404 })
    })
  )
})
afterEach(() => vi.unstubAllGlobals())

const tick = () => new Promise((resolve) => setTimeout(resolve, 1))
const bytesOf = async (blob: Blob) =>
  new Uint8Array(await new Promise<ArrayBuffer>((resolve) => {
    const reader = new FileReader()
    reader.onload = () => resolve(reader.result as ArrayBuffer)
    reader.readAsArrayBuffer(blob)
  }))

describe(`openMessageWith, messages and cards with files`, () => {
  for (const c of fixture.messageCases) {
    it(`messageCases: ${c.name}`, () => {
      const opened = openMessageWith({ body: c.body, card: null, ...c.row, attachmentIds: c.files?.map((file) => file.attachmentId) ?? [] }, c.row.rootId, fixtureKeys)
      const shows = c.status === `opened` || c.status === `plain`
      expect(opened.locked).toBe(shows ? null : c.status === `noKey` ? `noKey` : `unreadable`)
      expect(opened.body).toBe(shows ? c.text : ``)
      expect(opened.files?.map((file) => file.id) ?? []).toEqual(shows ? (c.files ?? []).map((file) => file.attachmentId) : [])
      expect(opened.filesRefused).toBe(shows && c.files === null ? true : undefined)
    })
  }

  for (const c of fixture.cardCases) {
    it(`cardCases: ${c.name}`, () => {
      const attachmentIds = c.files?.map((file) => file.attachmentId) ?? []
      const opened = openMessageWith({ body: ``, card: c.card as Record<string, unknown>, ...row, attachmentIds }, c.rootId, fixtureKeys)
      const shows = c.status === `opened`
      expect(opened.locked).toBe(shows ? null : c.status === `noKey` ? `noKey` : `unreadable`)
      expect(opened.filesRefused).toBe(shows && c.files === null ? true : undefined)
      if (!shows) return expect(opened.card).not.toHaveProperty(`sealed`)
      const { answerAttachments, ...card } = opened.card as Record<string, unknown>
      expect(((answerAttachments ?? []) as { id: string }[]).map((file) => file.id)).toEqual(c.answerFiles)
      expect(card).toEqual(c.opened)
    })
  }

  it(`waits like for a key while the code that opens files loads`, () => {
    setSealedFilesWasm(undefined)
    const { file } = stored(1)
    const given = message([file], [ID(1)])
    expect(openMessageWith(given, ROOT, keys)).toMatchObject({ locked: `noKey`, body: `` })
    setSealedFilesWasm(sealedFilesStandIn)
    expect(openMessageWith(given, ROOT, keys)).toMatchObject({ locked: null, body: `Look` })
  })

  it(`a message of another chat or another sender stays shut`, () => {
    const given = message([stored(1).file], [ID(1)])
    expect(openMessageWith(given, ID(99), keys)).toMatchObject({ locked: `unreadable`, body: `` })
    expect(openMessageWith({ ...given, authorId: `u2` }, ROOT, keys)).toMatchObject({ locked: `unreadable`, body: `` })
    expect(openMessageWith({ ...given, authorKind: `agent`, authorId: null, authorSessionId: `s1` }, ROOT, keys).locked).toBe(`unreadable`)
    expect(attachments.info(src(ID(1)))).toBeNull()
    const agent = { ...given, authorKind: `agent`, authorId: null, authorSessionId: `s1`, body: sealMessage(tree.publicKey, 1, { rootId: ROOT, sender: sessionSender(`s1`), text: `Done`, files: [stored(1).file] }) }
    expect(openMessageWith(agent, ROOT, keys)).toMatchObject({ locked: null, body: `Done` })
  })

  it(`shows exactly the files inside: one the row dropped is gone, one only the row names is not there`, () => {
    const [a, b] = [stored(1, 10), stored(2, 10, { name: `../a/report.pdf`, type: `application/pdf` })]
    const opened = openMessageWith(message([a.file, b.file], [ID(2), ID(9)]), ROOT, keys)
    expect(opened.files).toEqual([
      { id: ID(1), name: `photo.png`, display: `picture`, gone: true },
      { id: ID(2), name: `report.pdf`, display: `download`, gone: false },
    ])
    expect(opened.attachmentIds).toEqual([])
    expect(attachments.info(src(ID(1)))).toBeNull()
    expect(attachments.info(src(ID(2)))).toEqual({ name: `report.pdf`, display: `download` })
    expect(attachments.info(src(ID(9)))).toBeNull()
  })

  it(`a card's picture whose file is gone names no attachment`, () => {
    const { file } = stored(1, 10)
    const card = sealFileCard(tree.publicKey, 1, ROOT, { kind: `question`, question: `This one?`, text: `![a](upload:web-a)`, options: [], pictures: [{ label: `web-a`, attachmentId: ID(1) }] }, [file])
    const there = openMessageWith({ body: ``, card, ...row, attachmentIds: [ID(1)] }, ROOT, keys)
    expect(JSON.stringify(there.card)).toContain(ID(1))
    const gone = openMessageWith({ body: ``, card, ...row, attachmentIds: [] }, ROOT, keys)
    expect(JSON.stringify(gone.card)).not.toContain(ID(1))
  })

  it(`what writes over a card does not take one with files`, () => {
    const card = sealFileCard(tree.publicKey, 1, ROOT, { kind: `question`, question: `?` }, [stored(1, 10).file])
    expect(openCardCached(card, keys.keysFor(ROOT)).status).not.toBe(`opened`)
  })

  it(`an escalated card's copy brings the files the origin's row still has`, () => {
    const { file } = stored(1, 10)
    const other = generateTreeKey()
    const inner = { kind: `question`, question: `Which?`, pictures: [{ label: `a`, attachmentId: ID(1) }] }
    const origin = { id: `o1`, ...openMessageWith({ body: ``, card: sealFileCard(other.publicKey, 1, ID(50), inner, [file]), ...row, attachmentIds: [ID(1)] }, ID(50), source(new Map())) }
    const mirror = { id: `m1`, locked: null, card: { kind: `ask`, messageId: `o1`, sealedCard: sealFileCard(tree.publicKey, 1, ROOT, inner, [file]) } }
    const [out] = resolveSealedMirrors<{ id: string; card: Record<string, unknown> | null; locked?: `noKey` | `unreadable` | null; attachmentIds?: readonly string[] | null }>([origin, mirror], () => ROOT, keys)
    expect(out).toMatchObject({ locked: null, card: inner })
    expect(attachments.info(src(ID(1)))?.display).toBe(`picture`)
  })
})

describe(`the chat's rows`, () => {
  const root = { id: ROOT, teamId: `t`, parentId: null, rootId: ROOT, agentId: null, userId: `u1`, deviceId: null, status: `idle`, busy: false, background: false, needsInput: false, blocked: null, shared: true, title: `Chat`, guide: null, startedAt: null, endedAt: null, createdAt: `2027-01-01T00:00:00Z`, updatedAt: `2027-01-01T00:00:00Z` } as unknown as TreeSession
  const rows = (given: ReturnType<typeof message>) => {
    const opened = openMessageWith({ id: `m1`, sessionId: ROOT, answeredAt: null, consumedAt: `2027-01-01T00:00:02Z`, createdAt: `2027-01-01T00:00:01Z`, ...given } as TreeMessage, ROOT, keys)
    return buildSessionChat({ root, sessions: [root], sessionIssues: [], issues: [], messages: [opened], pullRequests: [], now: `2027-01-01T00:01:00Z` }).rows
  }

  it(`a message of only files is a row`, () => {
    expect(rows(message([stored(1, 10).file], [ID(1)], ``))).toMatchObject([{ type: `message`, body: ``, files: [{ id: ID(1), gone: false }] }])
  })

  it(`refused files leave the text and the line`, () => {
    const body = fixture.messageCases.find((c) => c.files === null && c.status === `opened`)!
    const opened = openMessageWith({ id: `m1`, sessionId: ROOT, answeredAt: null, consumedAt: null, createdAt: `2027-01-01T00:00:01Z`, body: body.body, card: null, ...body.row, attachmentIds: [ID(1)] } as TreeMessage, ROOT, fixtureKeys)
    const [shown] = buildSessionChat({ root, sessions: [root], sessionIssues: [], issues: [], messages: [opened], pullRequests: [], now: `2027-01-01T00:01:00Z` }).rows
    expect(shown).toMatchObject({ type: `message`, body: body.text, filesRefused: true })
    expect(shown).not.toHaveProperty(`files`)
    expect(FILES_REFUSED).toBe(`The files of this message can't be opened.`)
  })

  it(`the transcript's echo that names a file is that message`, () => {
    const opened = openMessageWith(message([stored(1, 10).file], [ID(1)]), ROOT, keys)
    const echo = `Look\n\n![image](${src(ID(1))})`
    expect(echoBody(opened, [{ kind: `user_message`, text: `Look` }, { kind: `user_message`, text: echo }])).toBe(echo)
    expect(echoBody(opened, [])).toBe(echo)
    expect(echoBody({ body: `Look` }, [{ kind: `user_message`, text: echo }])).toBe(`Look`)
  })
})

describe(`the files`, () => {
  const named = (n: number, size?: number, more?: Partial<SealedFile>) => {
    const made = stored(n, size, more)
    objects.set(ID(n), made.sealed)
    openMessageWith(message([made.file], [ID(n)]), ROOT, keys)
    return made
  }

  it(`an attachment of today is not one of them`, () => {
    openMessageWith({ body: `Look`, card: null, ...row, attachmentIds: [ID(1)] }, ROOT, keys)
    expect(attachments.info(src(ID(1)))).toBeNull()
    expect(attachments.blob(src(ID(1)))).toBeNull()
    expect(attachments.lookup(src(ID(1)))).toBeNull()
    expect(fetch).not.toHaveBeenCalled()
  })

  it(`opens once for all its views and goes with the last one`, async () => {
    named(1)
    const [a, b] = [attachments.open(src(ID(1))), attachments.open(src(ID(1)))]
    const url = await a.url
    expect(await b.url).toBe(url)
    expect(fetch).toHaveBeenCalledTimes(1)
    expect(urls.get(url)!.type).toBe(`image/png`)
    expect(await bytesOf(urls.get(url)!)).toEqual(content(200_000))
    // Copy image reads the opened bytes by their address too.
    expect(await attachments.blob(url)).toBe(urls.get(url))
    a.release()
    a.release()
    await tick()
    expect(urls.has(url)).toBe(true)
    b.release()
    await tick()
    expect(urls.size).toBe(0)
    expect(openers).toEqual([{ freed: true, finished: true }])
  })

  it(`a copy that does not carry the row's attachments changes nothing for the message that has the file`, async () => {
    const real = stored(1, 10)
    const wrong = { ...stored(2, 10).file, attachmentId: ID(1), type: `text/html`, name: `x.html` }
    const { attachmentIds: _, ...copy } = message([wrong], [])
    expect(openMessageWith(copy, ROOT, keys).body).toBe(`Look`)
    expect(openMessageWith(message([wrong], [ID(9)]), ROOT, keys).files).toMatchObject([{ gone: true }])
    expect(attachments.info(src(ID(1)))).toBeNull()
    objects.set(ID(1), real.sealed)
    openMessageWith(message([real.file], [ID(1)]), ROOT, keys)
    expect(attachments.info(src(ID(1)))).toMatchObject({ name: `photo.png`, display: `picture` })
    const { url, release } = attachments.open(src(ID(1)))
    expect(await bytesOf(urls.get(await url)!)).toEqual(content(10))
    release()
  })

  const open = async (n: number) => {
    const { url, release } = attachments.open(src(ID(n)))
    try {
      return urls.has(await url)
    } finally {
      release()
    }
  }

  it(`another account's keys name no file, the account's own do`, async () => {
    const { file } = named(1)
    expect(await open(1)).toBe(true)
    // The next person, while the page still has the keys of the one before.
    expect(startSealedFiles(`u2`)).toBe(true)
    const read = openMessageWith(message([file], [ID(1)]), ROOT, keys)
    expect(read.body).toBe(`Look`)
    expect(attachments.info(src(ID(1)))).toBeNull()
    await expect(open(1)).rejects.toThrow()
    openMessageWith(message([file], [ID(1)]), ROOT, source(new Map([[1, tree.secret]]), `u2`))
    expect(await open(1)).toBe(true)
  })

  it(`naming the account reopens nothing after a close or for somebody before`, async () => {
    await closeSealedFiles()
    nameSealedAccount(`u1`)
    named(1)
    expect(attachments.info(src(ID(1)))).toBeNull()
    expect(startSealedFiles(`u2`)).toBe(true)
    nameSealedAccount(`u1`)
    named(1)
    expect(attachments.info(src(ID(1)))).toBeNull()
    openMessageWith(message([stored(2).file], [ID(2)]), ROOT, source(new Map([[1, tree.secret]]), `u2`))
    expect(attachments.info(src(ID(2)))).not.toBeNull()
  })

  it(`a lookup that answers after somebody else signed in names nothing`, async () => {
    const { file } = stored(1)
    let answer = () => {}
    setSealedFileFinder(async () => {
      await new Promise<void>((resolve) => (answer = resolve))
      openMessageWith(message([file], [ID(1)]), ROOT, keys)
    })
    const asked = attachments.lookup(src(ID(1)))
    startSealedFiles(`u2`)
    answer()
    expect(await asked).toBe(false)
    expect(attachments.info(src(ID(1)))).toBeNull()
  })

  it(`a page that stays open over a sign-out opens files again after the next sign-in`, async () => {
    named(1)
    await closeSealedFiles()
    expect(attachments.info(src(ID(1)))).toBeNull()
    const read = vi.fn(() => void named(1))
    const stop = subscribeKeyChange(read)
    expect(startSealedFiles(`u1`)).toBe(false)
    await tick()
    stop()
    expect(read).toHaveBeenCalledTimes(1)
    const { url, release } = attachments.open(src(ID(1)))
    expect(urls.has(await url)).toBe(true)
    release()
  })

  const damaged: [string, (sealed: Uint8Array) => Uint8Array][] = [
    [`a changed block`, (sealed) => sealed.map((byte, i) => (i === 100_000 ? byte ^ 3 : byte))],
    [`a cut file`, (sealed) => sealed.slice(0, 131_187)],
    [`a cut block`, (sealed) => sealed.slice(0, -1)],
    [`swapped blocks`, (sealed) => {
      const block = 65_552
      const out = sealed.slice()
      out.set(sealed.subarray(25 + block, 25 + 2 * block), 25)
      out.set(sealed.subarray(25, 25 + block), 25 + block)
      return out
    }],
    [`another file's bytes`, () => stored(1).sealed],
  ]
  for (const [name, damage] of damaged) {
    it(`${name}: nothing of it is shown or saved`, async () => {
      objects.set(ID(1), damage(named(1).sealed))
      const { url, release } = attachments.open(src(ID(1)))
      await expect(url).rejects.toThrow()
      await expect(attachments.download(src(ID(1)))).rejects.toThrow()
      release()
      expect(urls.size).toBe(0)
      expect(openers.every((opener) => opener.freed && !opener.finished)).toBe(true)
    })
  }

  it(`a file that is no longer stored says so`, async () => {
    named(1)
    objects.clear()
    await expect(attachments.open(src(ID(1))).url).rejects.toThrow(`This file is no longer available.`)
  })

  it(`a type that is not on the list is a download, whatever its name`, async () => {
    named(1, 10, { name: `x.html`, type: `text/html` })
    await expect(attachments.open(src(ID(1))).url).rejects.toThrow()
    const clicked: { href: string; download: string }[] = []
    vi.spyOn(HTMLAnchorElement.prototype, `click`).mockImplementation(function (this: HTMLAnchorElement) {
      clicked.push({ href: this.href, download: this.download })
    })
    await attachments.download(src(ID(1)))
    expect(clicked).toEqual([{ href: [...urls.keys()][0], download: `x.html` }])
    expect([...urls.values()][0]!.type).toBe(`application/octet-stream`)
    await closeSealedFiles()
    expect(urls.size).toBe(0)
  })

  it(`a sign-out while a file opens waits for its end and leaves nothing`, async () => {
    const { sealed } = named(1)
    named(2)
    const shown = attachments.open(src(ID(2)))
    await shown.url
    let signal: AbortSignal | undefined
    vi.mocked(fetch).mockImplementation(async (_url, init) => {
      signal = init!.signal!
      return new Response(
        new ReadableStream({
          start(controller) {
            controller.enqueue(new Uint8Array(sealed.subarray(0, 100_000)))
            signal!.addEventListener(`abort`, () => controller.error(new Error(`aborted`)))
          },
        })
      )
    })
    const half = attachments.open(src(ID(1)))
    const failed = expect(half.url).rejects.toMatchObject({ code: `stopped` })
    await tick()
    expect(openers[1]).toEqual({ freed: false, finished: false })
    await closeSealedFiles()
    await failed
    expect(signal!.aborted).toBe(true)
    expect(openers[1]).toEqual({ freed: true, finished: false })
    expect(urls.size).toBe(0)
    expect(attachments.info(src(ID(1)))).toBeNull()
    // Nothing of the old account opens again before the next sign-in.
    openMessageWith(message([stored(3).file], [ID(3)]), ROOT, keys)
    expect(attachments.info(src(ID(3)))).toBeNull()
    await expect(attachments.open(src(ID(1))).url).rejects.toThrow()
  })

  it(`a file known by its id alone is named by the message that carries it`, async () => {
    const { file, sealed } = stored(1)
    objects.set(ID(1), sealed)
    const find = vi.fn(async () => void openMessageWith(message([file], [ID(1)]), ROOT, keys))
    setSealedFileFinder(find)
    expect(await attachments.lookup(src(ID(1)))).toBe(true)
    expect(await attachments.lookup(src(ID(7)))).toBe(false)
    expect(await attachments.lookup(src(ID(7)))).toBe(false)
    expect(find).toHaveBeenCalledTimes(2)
    const { url, release } = attachments.open(src(ID(1)))
    expect(urls.has(await url)).toBe(true)
    release()
  })
})

describe(`forgetSealedFiles`, () => {
  const NONE: TreeKeys = new Map()
  const held: TreeKeys = new Map([[1, tree.secret]])
  let now: TreeKeys
  const given = new Map<number, ReturnType<typeof message>>()
  const read = () => {
    for (const one of given.values()) openMessageWith(one, ROOT, source(now))
  }
  let stop = () => {}

  /** A message with file `n`, which the page reads on every key change. */
  const show = (n: number) => {
    const made = stored(n)
    objects.set(ID(n), made.sealed)
    given.set(n, message([made.file], [ID(n)]))
    read()
  }
  /** What the caller does: the keys first, then the files. */
  const change = (next: TreeKeys) => {
    now = next
    forgetSealedFiles()
  }
  const shut = async (n: number) => {
    expect(attachments.info(src(ID(n)))).toBeNull()
    expect(attachments.blob(src(ID(n)))).toBeNull()
    await expect(attachments.open(src(ID(n))).url).rejects.toThrow()
    await expect(attachments.download(src(ID(n)))).rejects.toThrow()
  }
  const opens = async (n: number) => {
    const { url, release } = attachments.open(src(ID(n)))
    expect(await bytesOf(urls.get(await url)!)).toEqual(content(200_000))
    release()
  }
  /** The stored bytes arrive only once `arrive` is called, abort or not. */
  const slow = () => {
    let arrive = () => {}
    const waits = new Promise<void>((resolve) => (arrive = resolve))
    vi.mocked(fetch).mockImplementationOnce(async (url) => {
      await waits
      return new Response(new Uint8Array(objects.get(/attachments\/([^?]+)/.exec(String(url))![1]!)!))
    })
    return () => arrive()
  }

  beforeEach(() => {
    now = held
    given.clear()
    stop = subscribeKeyChange(read)
  })
  afterEach(() => stop())

  it(`a file that was named: gone with its key, there with it`, async () => {
    show(1)
    const before = attachments.info(src(ID(1)))
    change(held)
    // Another object: a view that shows the file opens it again.
    expect(attachments.info(src(ID(1)))).toEqual(before)
    expect(attachments.info(src(ID(1)))).not.toBe(before)
    await opens(1)
    change(NONE)
    await shut(1)
    expect(fetch).toHaveBeenCalledTimes(1)
  })

  for (const [name, next] of [[`gone`, NONE], [`still there`, held]] as const) {
    it(`a file that is being opened, its key ${name}: the open hands out nothing`, async () => {
      show(1)
      const arrive = slow()
      const view = attachments.open(src(ID(1)))
      const asked = [view.url, attachments.blob(src(ID(1)))!, attachments.download(src(ID(1)))].map((one) =>
        expect(one).rejects.toMatchObject({ code: `stopped` })
      )
      await tick()
      change(next)
      arrive()
      await Promise.all(asked)
      view.release()
      expect(urls.size).toBe(0)
      if (next === held) await opens(1)
      else await shut(1)
    })

    it(`a file already shown, its key ${name}: its address and bytes go`, async () => {
      show(1)
      const view = attachments.open(src(ID(1)))
      const url = await view.url
      await attachments.download(src(ID(1)))
      expect(urls.size).toBe(2)
      change(next)
      expect(urls.size).toBe(0)
      expect(attachments.blob(url)).toBeNull()
      if (next === held) await opens(1)
      else await shut(1)
      view.release()
      await tick()
      if (next === held) await opens(1)
    })

    it(`a lookup under way, its key ${name}`, async () => {
      const { file, sealed } = stored(1)
      objects.set(ID(1), sealed)
      let answer = () => {}
      const find = vi.fn(async () => {
        await new Promise<void>((resolve) => (answer = resolve))
        openMessageWith(message([file], [ID(1)]), ROOT, source(now))
      })
      setSealedFileFinder(find)
      const asked = attachments.lookup(src(ID(1)))
      change(next)
      answer()
      expect(await asked).toBe(next === held)
      if (next === held) await opens(1)
      else {
        await shut(1)
        // It asks anew: the answer of before says nothing about later.
        const again = attachments.lookup(src(ID(1)))
        now = held
        answer()
        expect(await again).toBe(true)
        expect(find).toHaveBeenCalledTimes(2)
      }
    })
  }

  it(`bytes that were opened right before are not handed out after it`, async () => {
    show(1)
    const view = attachments.open(src(ID(1)))
    await view.url
    const asked = expect(attachments.blob(src(ID(1)))).rejects.toMatchObject({ code: `stopped` })
    change(NONE)
    await asked
    view.release()
  })

  it(`chats that open for a moment after a sign-in and are locked then open nothing until their key is back`, async () => {
    show(1)
    show(2)
    await closeSealedFiles()
    await shut(1)
    startSealedFiles(`u1`)
    await tick()
    await opens(1)
    change(NONE)
    await shut(1)
    await shut(2)
    forgetSealedFiles()
    await shut(1)
    // The account is still signed in: nothing else is needed.
    change(held)
    await opens(1)
    await opens(2)
  })
})
