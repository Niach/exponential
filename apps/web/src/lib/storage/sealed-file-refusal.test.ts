import { readFileSync } from "node:fs"
import { join } from "node:path"
import { expect, it } from "vitest"
import { SEALED_FILE_NOT_READABLE } from "./issue-attachments"

// #EXP-2969: the desktop app and the CLI tell this refusal of `attachments
// get` from any other by how it starts, and then open the file themselves.
it(`the refusal of an encrypted file starts as the desktop app and the CLI expect it`, () => {
  const gateway = readFileSync(join(import.meta.dirname, `../../../../desktop/crates/coding/src/mcp_gateway.rs`), `utf8`)
  const expected = /^const ENCRYPTED: &str = "([^"\\]+)";$/m.exec(gateway)?.[1]
  expect(expected).toBeTruthy()
  expect(SEALED_FILE_NOT_READABLE.startsWith(expected!)).toBe(true)
})
