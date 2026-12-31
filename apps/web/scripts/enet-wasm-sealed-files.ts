// EXP-2969: the browser build of eNet (public/enet/, from
// scripts/build-enet-wasm.sh) against fixtures/sealed-file.json and the
// TypeScript reference, and the wasm memory a 50 MB file takes. Part of
// enet-wasm-smoke.ts; alone: bun scripts/enet-wasm-sealed-files.ts

import { deepStrictEqual as same, ok } from "node:assert"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { b64urlDecode } from "../../../packages/domain-contract/src/sealed-content"
import { openFile, openMessage, sealFileWith } from "../../../packages/domain-contract/src/sealed-file"
import contentFixture from "../../../packages/domain-contract/fixtures/sealed-content.json"
import fixture from "../../../packages/domain-contract/fixtures/sealed-file.json"

const hex = (text: string) => new Uint8Array(Buffer.from(text, `hex`))
const content = (size: number) => Uint8Array.from({ length: size }, (_, i) => (i * 31 + (i >> 8) + 7) & 255)
const joined = (parts: Uint8Array[]) => new Uint8Array(Buffer.concat(parts))
const keys = Object.entries(contentFixture.keys).map(([epoch, secret]) => ({ epoch: Number(epoch), secret: hex(secret) }))
const list = (json: string | null) => (json === null ? null : JSON.parse(json))

/** Sections without cases: constants the browser build does not export (the
 *  Rust replay compares them), or read below. */
const CONSTANTS = [`$comment`, `format`, `maxFileBytes`, `message`, `fileName`, `copy`, `displayTypes`, `downloadType`]

/** Replays lists of cases; a list, a case or a field of a case that nobody
 *  reads fails. */
class Replay {
  private counts = new Map<string, number>()

  each<K extends keyof typeof fixture & `${string}Cases`>(list: K, check: (c: (typeof fixture)[K][number], name: string) => void) {
    const cases = fixture[list] as Array<(typeof fixture)[K][number] & object>
    ok(cases.length > 0, `${list} is empty`)
    cases.forEach((c, i) => {
      const read = new Set<string | symbol>([`name`])
      const name = `${list}: ${`name` in c ? c.name : i}`
      check(new Proxy(c, { get: (target, field) => (read.add(field), Reflect.get(target, field)) }), name)
      same(Object.keys(c).filter((field) => !read.has(field)), [], `unread fields of ${name}`)
      this.counts.set(list, i + 1)
    })
  }

  /** The number of cases, once every section is accounted for. */
  allRead(): number {
    for (const [section, value] of Object.entries(fixture)) {
      if (CONSTANTS.includes(section)) continue
      ok(Array.isArray(value) && this.counts.get(section) === value.length, `${section} is not replayed`)
    }
    return [...this.counts.values()].reduce((a, b) => a + b, 0)
  }
}

type RefusedCase = {
  file: string
  stored?: string
  replace?: string
  swap?: number[]
  repeat?: number[]
  truncate?: number
  append?: string
  flip?: number
  key?: string
  size?: number
  status: string
}

/** The `code` a call throws. */
function codeOf(call: () => unknown): string {
  try {
    call()
  } catch (e) {
    ok(e instanceof Error)
    return (e as Error & { code: string }).code
  }
  throw new Error(`nothing was refused`)
}

export async function checkSealedFiles(wasm: any, memory?: WebAssembly.Memory) {
  const open = (entry: { fileId: string; key: string; size: number }, stored: Uint8Array, chunk = 50_000): Uint8Array => {
    const opener = new wasm.FileOpener(entry.fileId, entry.key, entry.size, stored.length)
    for (let at = 0; at < stored.length; at += chunk) opener.update(stored.subarray(at, at + chunk))
    return joined(opener.finish())
  }
  const seal = (plain: Uint8Array, chunk = 50_000) => {
    const sealer = new wasm.FileSealer()
    for (let at = 0; at < plain.length; at += chunk) sealer.update(plain.subarray(at, at + chunk))
    const { parts, ...entry } = sealer.finish()
    same(codeOf(() => sealer.finish()), `finished`)
    return { entry, sealed: joined(parts) }
  }

  const replay = new Replay()
  replay.each(`lengthCases`, (c) => same(wasm.sealedFileBytes(c.size), c.sealed))
  const listed = new Map<string, { fileId: string; key: string; size: number; stored: Uint8Array }>()
  replay.each(`fileCases`, (c, name) => {
    const { fileId, key, size } = c
    const stored = sealFileWith(b64urlDecode(key)!, b64urlDecode(fileId)!, content(size))
    same(stored.length, c.sealedBytes, name)
    same(new Bun.CryptoHasher(`sha256`).update(stored).digest(`hex`), c.sealedSha256, name)
    if (c.sealed !== undefined) same(stored, hex(c.sealed), name)
    same(open({ fileId, key, size }, stored), content(size), name)
    listed.set(c.name, { fileId, key, size, stored })
    const { entry, sealed } = seal(content(size))
    same(openFile(entry, sealed), { status: `opened`, bytes: content(size) }, name)
    same(codeOf(() => open(entry, stored)), `wrongFile`, name)
  })
  replay.each(`refusedCases`, (given, name) => {
    const c = given as RefusedCase
    const { headerBytes, blockBytes, tagBytes } = fixture.format
    const entry = listed.get(c.file)!
    const original = c.stored === undefined ? entry.stored : listed.get(c.stored)!.stored
    let bytes = c.replace === undefined ? original.slice() : hex(c.replace)
    const at = (block: number) => headerBytes + block * (blockBytes + tagBytes)
    const block = (n: number) => original.slice(at(n), at(n + 1))
    if (c.swap) {
      bytes.set(block(c.swap[1]!), at(c.swap[0]!))
      bytes.set(block(c.swap[0]!), at(c.swap[1]!))
    }
    if (c.repeat) bytes.set(block(c.repeat[0]!), at(c.repeat[1]!))
    if (c.truncate !== undefined) bytes = bytes.slice(0, c.truncate)
    if (c.append !== undefined) bytes = joined([bytes, hex(c.append)])
    if (c.flip !== undefined) bytes[c.flip]! ^= 3
    const changed = { fileId: entry.fileId, key: c.key ?? entry.key, size: c.size ?? entry.size }
    for (const chunk of [50_000, Infinity]) same(codeOf(() => open(changed, bytes, chunk)), c.status, name)
  })
  same(codeOf(() => new wasm.FileOpener(`a`, `b`, 1, 42)), `malformed`)

  replay.each(`messageCases`, (c, name) => {
    const { status, text, filesJson } = wasm.openMessage(c.body, c.row, keys)
    same({ status, text, files: list(filesJson) }, { status: c.status, text: c.text, files: c.files }, name)
  })
  replay.each(`cardCases`, (c, name) => {
    const { status, cardJson, filesJson, answerFiles } = wasm.openFileCard(JSON.stringify(c.card), c.rootId, keys)
    same(
      { status, card: JSON.parse(cardJson), files: list(filesJson), answerFiles },
      { status: c.status, card: c.opened, files: c.files, answerFiles: c.answerFiles },
      name
    )
  })
  replay.each(`clearCases`, (c, name) => same(JSON.parse(wasm.clearFileCard(JSON.stringify(c.card))), c.clear, name))
  replay.each(`typeCases`, (c) => same(wasm.fileDisplay(c.type), { display: c.display, type: c.shownAs }, c.type))
  replay.each(`nameCases`, (c, name) => same(wasm.cleanFileName(c.name), c.clean, name))

  const first = fixture.messageCases[0]!
  const sent = JSON.stringify(first.files)
  replay.each(`forgetCases`, (c, name) => {
    const back = wasm.openMessage(c.returned, c.row, keys)
    same(wasm.senderMayForget(sent, back.status, back.filesJson, c.attachmentIds ?? undefined), c.forget, name)
  })
  replay.each(`cardForgetCases`, (c, name) => {
    const back = wasm.openFileCard(JSON.stringify(c.returned), c.rootId, keys)
    same(wasm.senderMayForget(sent, back.status, back.filesJson, c.attachmentIds ?? undefined), c.forget, name)
  })

  // The writer, read by the reference; half a pair becomes U+FFFD on every way in.
  const tree = wasm.generateTreeKey()
  const { rootId } = first.row
  const sender = wasm.sessionSender(`s`)
  const row = { rootId, authorKind: `agent`, authorId: null, authorSessionId: `s` }
  replay.each(`writtenCases`, (c, name) => {
    const given = String.fromCharCode(...c.units)
    const files = [{ ...first.files![0]!, name: given, type: given }]
    const written = [{ ...files[0]!, name: c.written, type: c.written }]
    const body = wasm.sealMessage(tree.publicKey, 2, rootId, sender, given, JSON.stringify(files))
    same(openMessage(body, row, new Map([[2, tree.secret]])), { status: `opened`, epoch: 2, text: c.written, files: written }, name)
    const card = JSON.stringify({ kind: `question`, [given]: given })
    const sealed = wasm.sealFileCard(tree.publicKey, 2, rootId, card, JSON.stringify(files), [])
    const opened = wasm.openFileCard(sealed, rootId, [{ epoch: 2, secret: tree.secret }])
    same(JSON.parse(opened.cardJson), { kind: `question`, [c.written]: c.written }, name)
  })
  same(codeOf(() => wasm.sealMessage(tree.publicKey, 2, rootId, sender, ``, `[]`)), `files`)
  same(codeOf(() => wasm.sealMessage(`AAAA`, 2, rootId, sender, ``, sent)), `treeKey`)
  same(codeOf(() => wasm.sealMessage(tree.publicKey, 0, rootId, sender, ``, sent)), `epoch`)
  same(codeOf(() => wasm.sealFileCard(tree.publicKey, 2, rootId, `[]`, sent, [])), `card`)
  same(codeOf(() => wasm.sealFileCard(tree.publicKey, 2, rootId, `{"kind":"plan"}`, sent, [rootId])), `answerFile`)
  // The deepest card opens again; one level more is refused.
  const deep = (levels: number) => `{"deep":${`[`.repeat(levels - 1)}${`]`.repeat(levels - 1)},"kind":"question"}`
  const deepest = wasm.openFileCard(wasm.sealFileCard(tree.publicKey, 2, rootId, deep(126), sent, []), rootId, [
    { epoch: 2, secret: tree.secret },
  ])
  same([deepest.status, JSON.parse(deepest.cardJson)], [`opened`, JSON.parse(deep(126))])
  same(codeOf(() => wasm.sealFileCard(tree.publicKey, 2, rootId, deep(127), sent, [])), `card`)
  replay.each(`shownCases`, (c, name) => {
    // Each file with an id and a key of its own, as in a real list.
    const own = (i: number, bytes: number) => Buffer.alloc(bytes, i + 1).toString(`base64url`)
    const files = c.files.map((attachmentId, i) => ({ attachmentId, fileId: own(i, 16), key: own(i, 32), size: 1, name: `a`, type: `b` }))
    same(wasm.shownFiles(JSON.stringify(files), c.attachmentIds ?? undefined), c.shown, name)
  })
  console.log(`ok wasm replays sealed-file.json: ${replay.allRead()} cases`)

  // The largest file, as ONE chunk: the wasm memory holds blocks, not the file.
  const largest = content(fixture.maxFileBytes)
  const before = memory?.buffer.byteLength ?? 0
  const start = performance.now()
  const { entry, sealed } = seal(largest, Infinity)
  const between = performance.now()
  const opened = open(entry, sealed, Infinity)
  const end = performance.now()
  ok(Buffer.compare(opened, largest) === 0)
  same(codeOf(() => seal(new Uint8Array(fixture.maxFileBytes + 1), Infinity)), `tooLarge`)
  const grown = (memory?.buffer.byteLength ?? 0) - before
  ok(grown < 1024 * 1024, `the wasm memory grew by ${grown} bytes`)
  console.log(`ok 50 MB: sealed in ${Math.round(between - start)} ms, opened in ${Math.round(end - between)} ms, wasm memory +${grown} bytes`)
}

if (import.meta.main) {
  const dir = join(import.meta.dir, `../public/enet`)
  const wasm = await import(join(dir, `exponential_net_wasm.js`))
  const { memory } = wasm.initSync({ module: readFileSync(join(dir, `exponential_net_wasm_bg.wasm`)) })
  await checkSealedFiles(wasm, memory)
}
