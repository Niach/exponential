import type { ChatFile } from "@exp/domain-contract/session-tree"

// #EXP-2969 (sealed-file.json SHOWING): the pictures and files of an
// encrypted chat are stored encrypted, so `/api/attachments/<id>` is not
// what an element loads: the app opens them and hands out a `blob:` address.
// The app sets ONE source; every attachment element here asks it. A src the
// source does not know loads as it always did. Apart from
// attachment-source.tsx: whoever only sets the source loads no view.

/** What the source knows about an encrypted attachment. */
export type AttachmentInfo = Pick<ChatFile, `name` | `display` | `width` | `height`>

export interface AttachmentSource {
  subscribe: (listener: () => void) => () => void
  /** Null = an ordinary attachment (or nothing known about it); the same
   *  object as long as the file is the same. */
  info: (src: string) => AttachmentInfo | null
  /** Opens it for one view: the address stays until every view released it. */
  open: (src: string) => { url: Promise<string>; release: () => void }
  /** The opened bytes behind a src or an address `open` gave; else null. */
  blob: (src: string) => Promise<Blob> | null
  /** Opens it and saves it under its name. */
  download: (src: string) => Promise<void>
  /** Looks for the message that carries it: true = `info` knows it now.
   *  Null = nothing to look for. */
  lookup: (src: string) => Promise<boolean> | null
  /** An open or a download that failed, for the person who pressed. */
  failed: (error: unknown) => void
}

let source: AttachmentSource | null = null

export function setAttachmentSource(next: AttachmentSource | null): void {
  source = next
}

export function attachmentSource(): AttachmentSource | null {
  return source
}
