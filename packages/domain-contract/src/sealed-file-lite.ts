import runtime from "../fixtures-runtime/sealed-file.json" with { type: "json" }
import { SEALED_BODY_PREFIX } from "./sealed-content"

// fixtures/sealed-file.json: the part of sealed-file.ts that every page may
// load (no file format, no reader).

const V2 = runtime.message.version

/** The line under a message or card whose files cannot be opened. */
export const FILES_REFUSED: string = runtime.copy.filesRefused

export const isV2 = (value: string) => value === V2 || value.startsWith(`${V2}:`)

/** A body (`messages.body`) or a card's `sealed` that is an envelope with files. */
export function isFileEnvelope(value: string): boolean {
  return isV2(value.startsWith(SEALED_BODY_PREFIX) ? value.slice(SEALED_BODY_PREFIX.length) : value)
}
