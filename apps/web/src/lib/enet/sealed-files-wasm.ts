// #EXP-2969 (fixtures/sealed-file.json): the shared Rust code that opens
// messages with files, loaded when the first one is met. Until it is here a
// message with files reads like one whose key has not arrived; its load moves
// the key version, so every reader opens again.

import type { ChatFile } from "@exp/domain-contract/session-tree"
import type { MessageStatus, SealedFile } from "@exp/domain-contract/sealed-file"
import { emitKeyChange } from "./current-key-holder"

export type WasmKey = { epoch: number; secret: Uint8Array }
export type WasmRow = { rootId: string; authorKind: string; authorId: string | null; authorSessionId: string | null }

export type WasmFileOpener = {
  update: (stored: Uint8Array) => void
  /** Every block verified: the file in parts. Throws otherwise. */
  finish: () => Uint8Array<ArrayBuffer>[]
  free: () => void
}

/** The part of exponential-net-wasm that reads messages with files. */
export type SealedFilesWasm = {
  openMessage: (body: string, row: WasmRow, keys: WasmKey[]) => { status: MessageStatus; epoch: number | null; text: string | null; filesJson: string | null }
  openFileCard: (
    cardJson: string,
    rootId: string,
    keys: WasmKey[]
  ) => { status: MessageStatus; epoch: number | null; cardJson: string; filesJson: string | null; answerFiles: string[] }
  shownFiles: (filesJson: string, attachmentIds?: string[]) => { attachmentId: string; gone: boolean }[]
  fileDisplay: (type: string) => { display: ChatFile[`display`]; type: string }
  cleanFileName: (name: string) => string
  sealedFileBytes: (size: number) => number
  FileOpener: new (fileId: string, key: string, size: number, storedBytes: number) => WasmFileOpener
}

/** One entry of `filesJson`. */
export type WireFile = SealedFile

const RETRY_MS = 15_000

let wasm: SealedFilesWasm | undefined
let loading = false
let retryAt = 0

/** The module when it is loaded; else undefined, and its load starts. */
export function sealedFilesWasm(): SealedFilesWasm | undefined {
  if (!wasm && !loading && Date.now() >= retryAt) {
    loading = true
    void import(`./enet-loader`)
      .then(({ loadSealedFilesWasm }) => loadSealedFilesWasm())
      .then(setSealedFilesWasm, () => {
        retryAt = Date.now() + RETRY_MS
        // The readers ask again once it may be tried again.
        setTimeout(emitKeyChange, RETRY_MS)
      })
      .finally(() => {
        loading = false
      })
  }
  return wasm
}

/** The loaded module (tests give their own). */
export function setSealedFilesWasm(next: SealedFilesWasm | undefined): void {
  if (wasm === next) return
  wasm = next
  emitKeyChange()
}
