// #EXP-2969, tests only: the TypeScript reference behind the wasm module's
// shape (unit tests have no wasm artifact). The app itself never reads a
// message with files through it; scripts/enet-wasm-sealed-files.ts holds the
// real module to the same fixture.

import { cleanFileName, fileDisplay, openFile, openFileCard, openMessage, sealedFileBytes, shownFiles, type SealedFile } from "@exp/domain-contract/sealed-file"
import type { SealedFilesWasm, WasmKey } from "@/lib/enet/sealed-files-wasm"

const keysOf = (keys: WasmKey[]) => new Map(keys.map(({ epoch, secret }) => [epoch, secret]))
const json = (files: SealedFile[] | null) => (files ? JSON.stringify(files) : null)

export const openers: { freed: boolean; finished: boolean }[] = []

class FileOpener {
  private chunks: Uint8Array[] = []
  private readonly state = { freed: false, finished: false }
  constructor(
    private readonly fileId: string,
    private readonly key: string,
    private readonly size: number,
    private readonly storedBytes: number
  ) {
    openers.push(this.state)
  }
  update(stored: Uint8Array) {
    this.chunks.push(stored)
  }
  finish() {
    const stored = new Uint8Array(Buffer.concat(this.chunks))
    const opened = openFile({ fileId: this.fileId, key: this.key, size: this.size }, stored)
    if (opened.status !== `opened` || stored.length !== this.storedBytes) throw Object.assign(new Error(`refused`), { code: opened.status })
    this.state.finished = true
    return [new Uint8Array(opened.bytes)]
  }
  free() {
    this.state.freed = true
  }
}

export const sealedFilesStandIn: SealedFilesWasm = {
  openMessage: (body, row, keys) => {
    const { status, epoch, text, files } = openMessage(body, row, keysOf(keys))
    return { status, epoch, text, filesJson: json(files) }
  },
  openFileCard: (cardJson, rootId, keys) => {
    const { status, epoch, card, files, answerFiles } = openFileCard(JSON.parse(cardJson), { rootId }, keysOf(keys))
    return { status, epoch, cardJson: JSON.stringify(card), filesJson: json(files), answerFiles }
  },
  shownFiles: (filesJson, attachmentIds) =>
    shownFiles(JSON.parse(filesJson), attachmentIds ?? null).map(({ file, gone }) => ({ attachmentId: file.attachmentId, gone })),
  fileDisplay,
  cleanFileName,
  sealedFileBytes,
  FileOpener,
}
