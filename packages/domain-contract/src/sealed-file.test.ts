// The fixture is the contract. Its vectors were written by a second
// implementation (Python `cryptography`), not by this reference.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/sealed-file.json" with { type: "json" }
import contract from "../contract.json" with { type: "json" }
import contentFixture from "../fixtures/sealed-content.json" with { type: "json" }
import { b64urlDecode, generateTreeKey, openBody, pushOpen } from "./sealed-content"
import {
  cleanFileName,
  clearFileCard,
  fileDisplay,
  isFileEnvelope,
  looksLikeSealedFile,
  openFile,
  openFileCard,
  openMessage,
  parseFileEnvelope,
  sealedFileBytes,
  sealFile,
  sealFileCard,
  sealFileWith,
  sealMessage,
  senderMayForget,
  sessionSender,
  shownFiles,
  type SealedFile,
} from "./sealed-file"

const hex = (text: string) => new Uint8Array(Buffer.from(text, `hex`))
const sha256 = (bytes: Uint8Array) => new Bun.CryptoHasher(`sha256`).update(bytes).digest(`hex`)
const keys = new Map(Object.entries(contentFixture.keys).map(([epoch, secret]) => [Number(epoch), hex(secret)]))
const content = (size: number) => Uint8Array.from({ length: size }, (_, i) => (i * 31 + (i >> 8) + 7) & 255)
const fileCase = (name: string) => fixture.fileCases.find((c) => c.name === name)!
const sealedOf = (name: string) => {
  const c = fileCase(name)
  return sealFileWith(b64urlDecode(c.key)!, b64urlDecode(c.fileId)!, content(c.size))
}

describe(`the file format`, () => {
  for (const c of fixture.fileCases) {
    test(c.name, () => {
      const sealed = sealedOf(c.name)
      expect(sealed.length).toBe(c.sealedBytes)
      expect(sha256(sealed)).toBe(c.sealedSha256)
      if (c.sealed) expect(Buffer.from(sealed).toString(`hex`)).toBe(c.sealed)
      const opened = openFile(c, sealed)
      expect(opened.status).toBe(`opened`)
      expect(sha256(opened.bytes!)).toBe(sha256(content(c.size)))
    })
  }

  for (const c of fixture.lengthCases) {
    test(`${c.size} bytes become ${c.sealed}`, () => expect(sealedFileBytes(c.size)).toBe(c.sealed))
  }

  type Refused = (typeof fixture.refusedCases)[number] & {
    stored?: string
    replace?: string
    swap?: number[]
    repeat?: number[]
    truncate?: number
    append?: string
    flip?: number
    key?: string
    size?: number
  }
  for (const c of fixture.refusedCases as Refused[]) {
    test(`refused: ${c.name}`, () => {
      const { headerBytes, blockBytes, tagBytes } = fixture.format
      let bytes = c.replace !== undefined ? hex(c.replace) : sealedOf(c.stored ?? c.file)
      const original = bytes.slice()
      const at = (block: number) => headerBytes + block * (blockBytes + tagBytes)
      const block = (n: number) => original.slice(at(n), at(n + 1))
      if (c.swap) {
        bytes.set(block(c.swap[1]!), at(c.swap[0]!))
        bytes.set(block(c.swap[0]!), at(c.swap[1]!))
      }
      if (c.repeat) bytes.set(block(c.repeat[0]!), at(c.repeat[1]!))
      if (c.truncate !== undefined) bytes = bytes.slice(0, c.truncate)
      if (c.append) bytes = new Uint8Array([...bytes, ...hex(c.append)])
      if (c.flip !== undefined) bytes[c.flip]! ^= 3
      const entry = fileCase(c.file)
      const opened = openFile({ fileId: entry.fileId, key: c.key ?? entry.key, size: c.size ?? entry.size }, bytes)
      expect(opened).toEqual({ status: c.status as never, bytes: null })
    })
  }

  test(`every sealing has its own key and id`, () => {
    const plain = content(100)
    const [a, b] = [sealFile(plain), sealFile(plain)]
    expect(a.key).not.toBe(b.key)
    expect(a.fileId).not.toBe(b.fileId)
    expect(openFile(a, a.sealed)).toEqual({ status: `opened`, bytes: plain })
    expect(openFile(a, b.sealed).status).toBe(`wrongFile`)
  })
})

type Files = SealedFile[] | null
const person = (rootId: string) => ({ rootId, authorKind: `user`, authorId: `u`, authorSessionId: null })

describe(`a message with files`, () => {
  for (const c of fixture.messageCases) {
    test(c.name, () => {
      const { status, text, files } = openMessage(c.body, c.row, keys)
      expect({ status, text, files } as unknown).toEqual({ status: c.status, text: c.text, files: c.files })
      // An app from before v2 never shows it as text.
      if (c.body.startsWith(`exp-sealed:v2`)) expect(openBody(c.body, keys)).toEqual({ status: `unsupported`, epoch: null, text: null })
    })
  }
  const sent = fixture.messageCases[0]!.files as Files
  for (const c of fixture.forgetCases) {
    test(`the sender may forget: ${c.name}`, () => {
      expect(senderMayForget(sent!, openMessage(c.returned, c.row, keys), c.attachmentIds)).toBe(c.forget)
    })
  }
  for (const c of fixture.cardForgetCases) {
    test(`the sender of a card may forget: ${c.name}`, () => {
      expect(senderMayForget(sent!, openFileCard(c.returned, { rootId: c.rootId }, keys), c.attachmentIds)).toBe(c.forget)
    })
  }
  for (const c of fixture.writtenCases) {
    test(`the writer: ${c.name}`, () => {
      const given = String.fromCharCode(...c.units)
      const tree = generateTreeKey()
      const own = new Map([[1, tree.secret]])
      const rootId = crypto.randomUUID()
      const file = { ...sent![0]!, name: given, type: given, localPath: `/home/someone/a.png` }
      const plaintext = (value: string, info: string) =>
        new TextDecoder().decode(pushOpen(tree.secret, b64urlDecode(value.split(`:`).pop()!)!, new TextEncoder().encode(info)))
      const body = sealMessage(tree.publicKey, 1, { rootId, sender: `u`, text: given, files: [file] })
      const card = sealFileCard(tree.publicKey, 1, rootId, { kind: `question`, text: given, options: [{ [given]: given }] }, [file])
      const { localPath: _own, ...kept } = file
      const files = [{ ...kept, name: c.written, type: c.written }]
      expect(openMessage(body, person(rootId), own)).toEqual({ status: `opened`, epoch: 1, text: c.written, files })
      expect(openFileCard(card, { rootId }, own)).toMatchObject({ card: { text: c.written, options: [{ [c.written]: c.written }] }, files })
      for (const json of [plaintext(body, fixture.message.info), plaintext(card.sealed as string, fixture.message.cardInfo)]) {
        // An escaped backslash before `ud83d` is text; a lone one is a half.
        expect(json.replaceAll(`\\\\`, ``)).not.toMatch(/\\ud[89a-f]/i)
        expect(json).not.toContain(`localPath`)
      }
    })
  }
  test(`seals and opens`, () => {
    const tree = generateTreeKey()
    const own = new Map([[3, tree.secret]])
    const { sealed: _bytes, ...object } = sealFile(content(5))
    const files: SealedFile[] = [{ attachmentId: crypto.randomUUID(), ...object, name: `a.txt`, type: `text/plain` }]
    const rootId = crypto.randomUUID()
    const body = sealMessage(tree.publicKey, 3, { rootId, sender: `u`, text: ``, files })
    expect(openMessage(body, person(rootId), own)).toEqual({ status: `opened`, epoch: 3, text: ``, files })
    const sessionId = crypto.randomUUID()
    const agents = sealMessage(tree.publicKey, 3, { rootId, sender: sessionSender(sessionId), text: `done`, files })
    expect(openMessage(agents, { rootId, authorKind: `agent`, authorId: null, authorSessionId: sessionId }, own).status).toBe(`opened`)
    expect(() => sealMessage(tree.publicKey, 3, { rootId, sender: `u`, text: ``, files: [] })).toThrow()
    expect(() => sealMessage(tree.publicKey, 3, { rootId, sender: `u`, text: ``, files: [...files, ...files] })).toThrow()
    const card = sealFileCard(tree.publicKey, 3, rootId, { kind: `question`, text: `?` }, files)
    expect(openFileCard(card, { rootId }, own)).toEqual({ status: `opened`, epoch: 3, card: { kind: `question`, text: `?` }, files, answerFiles: [] })
  })
  test(`the writer refuses a picture or an answer's file that is not among the files`, () => {
    const tree = generateTreeKey()
    const own = new Map([[1, tree.secret]])
    const { sealed: _bytes, ...object } = sealFile(content(5))
    const attachmentId = crypto.randomUUID()
    const files: SealedFile[] = [{ attachmentId, ...object, name: `a.png`, type: `image/png` }]
    const rootId = crypto.randomUUID()
    const seal = (pictures: unknown[], answerFiles?: string[]) =>
      sealFileCard(tree.publicKey, 1, rootId, { kind: `question`, pictures }, files, answerFiles)
    for (const bad of [{ label: `web-a` }, { label: `web-a`, attachmentId: crypto.randomUUID() }, null]) expect(() => seal([bad])).toThrow()
    expect(() => seal([], [crypto.randomUUID()])).toThrow()
    const card = seal([{ label: `web-a`, attachmentId }], [attachmentId])
    expect(Object.keys(card).sort()).toEqual([`kind`, `sealed`])
    expect(openFileCard(card, { rootId }, own)).toMatchObject({ card: { pictures: [{ label: `web-a`, attachmentId }] }, answerFiles: [attachmentId] })
  })
})

describe(`a card with files`, () => {
  for (const c of fixture.cardCases) {
    test(c.name, () => {
      const { status, card, files, answerFiles } = openFileCard(c.card, { rootId: c.rootId }, keys)
      expect({ status, card, files, answerFiles } as unknown).toEqual({ status: c.status, card: c.opened, files: c.files, answerFiles: c.answerFiles })
    })
  }
  for (const c of fixture.clearCases) test(`in the clear: ${c.name}`, () => expect(clearFileCard(c.card)).toEqual(c.clear))
})

test(`the file cap is the contract's`, () => expect(fixture.message.maxFiles).toBe(contract.sessionsSend.maxAttachments))

describe(`showing`, () => {
  for (const c of fixture.shownCases) {
    test(c.name, () => {
      const files = c.files.map((attachmentId) => ({ attachmentId }) as SealedFile)
      expect(shownFiles(files, c.attachmentIds).map((s) => ({ attachmentId: s.file.attachmentId, gone: s.gone }))).toEqual(c.shown)
    })
  }
  for (const c of fixture.typeCases) {
    test(`type "${c.type}"`, () => expect(fileDisplay(c.type)).toEqual({ display: c.display, type: c.shownAs } as never))
  }
  for (const c of fixture.nameCases) {
    test(`name ${JSON.stringify(c.name).slice(0, 60)}`, () => {
      expect(cleanFileName(c.name)).toBe(c.clean)
      expect(cleanFileName(c.clean)).toBe(c.clean)
    })
  }
})

describe(`what the server can check`, () => {
  test(`a sealed file looks like one at every length; a cut, longer or other one does not`, () => {
    for (const size of [0, 1, 15, 65535, 65536, 65537, 131072, 131073]) {
      const { sealed } = sealFile(new Uint8Array(size))
      expect(looksLikeSealedFile(sealed)).toBe(true)
      // From inside a larger buffer, as a server reads it.
      const shifted = new Uint8Array(sealed.length + 3)
      shifted.set(sealed, 3)
      expect(looksLikeSealedFile(shifted.subarray(3))).toBe(true)
    }
    const { sealed } = sealFile(new Uint8Array(65537))
    const changed = (at: number) => sealed.map((byte, i) => (i === at ? byte ^ 1 : byte))
    for (const at of [0, 4, 8]) expect(looksLikeSealedFile(changed(at))).toBe(false)
    // One byte less leaves a last block of a check value alone.
    expect(looksLikeSealedFile(sealed.subarray(0, sealed.length - 1))).toBe(false)
    for (const length of [0, 4, 25, 40]) expect(looksLikeSealedFile(sealed.subarray(0, length))).toBe(false)
  })

  test(`an envelope with files, of a body or a card, and its epoch`, () => {
    const tree = generateTreeKey()
    const { sealed: _, ...object } = sealFile(new Uint8Array(1))
    const files = [{ ...object, attachmentId: crypto.randomUUID(), name: `a`, type: `` }]
    const body = sealMessage(tree.publicKey, 7, { rootId: `r`, sender: `s`, text: ``, files })
    const card = sealFileCard(tree.publicKey, 7, `r`, { kind: `question` }, files) as { sealed: string }
    for (const value of [body, card.sealed]) {
      expect(isFileEnvelope(value)).toBe(true)
      expect(parseFileEnvelope(value)).toMatchObject({ kind: `sealed`, epoch: 7 })
    }
    for (const value of [`look`, `exp-sealed:v1:1:AAAA`, `v1:1:AAAA`, `exp-sealed:v20:1:AAAA`]) expect(isFileEnvelope(value)).toBe(false)
    for (const value of [`exp-sealed:v2`, `v2:1:AAAA`, `v2:0:${`A`.repeat(80)}`]) expect(parseFileEnvelope(value).kind).toBe(`malformed`)
  })
})
