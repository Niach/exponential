// EXP-854 — what an image attachment costs an agent's context.
//
// `exponential_attachments_get` inlines images as base64 `image` content
// (EXP-511: an agent that only gets a download URL never looks at the
// picture). A phone screenshot or a retina capture is 4-12 MP, and base64 of
// its original bytes is tens of thousands of tokens in a window the run also
// needs for its work — one such fetch has emptied a context before the agent
// read the issue. So the inline copy is BOUNDED here: full resolution is what
// the signed `downloadUrl` is for, the inline copy only has to be readable.
//
// The picture is opened in a process of its own (lib/storage/picture-process.ts);
// no object store here, so the whole policy is unit-testable.

import { asRefusal, pictureKind, type PictureRefusal, PictureRefused } from "@/lib/storage/open-picture"
import { openInOwnProcess, PicturesUnavailable } from "@/lib/storage/picture-process"

/** Anything at or under this stays exactly as it is (EXP-704's text twin). */
const MAX_INLINE_IMAGE_BYTES = 300 * 1024
/** Text in a UI screenshot is still legible at this longest edge. */
const MAX_INLINE_IMAGE_EDGE = 1280
/** Tried in order until the encode fits the byte cap; the last one wins. */
const WEBP_QUALITY_LADDER = [80, 65, 50] as const

export interface InlineImage {
  /** The bytes to base64 into the MCP `image` content block. */
  data: Uint8Array
  /** `image/webp` when re-encoded, else the attachment's own content type. */
  mimeType: string
  width?: number
  height?: number
  /** False when the original passed through untouched. */
  downscaled: boolean
}

/** A picture that is not opened here, and what the agent reads instead. */
export interface PictureNotShown {
  notShown: string
}

const NOT_SHOWN: Record<PictureRefusal, string> = {
  "too-large": `This picture is too large to show here. Open it with its link.`,
  busy: `This picture can't be shown right now. Open it with its link, or try again in a moment.`,
  unreadable: `This file can't be shown as a picture. Open it with its link.`,
  nested: `This file can't be shown as a picture. Open it with its link.`,
}

let loggedUnavailable = false

/**
 * Bound one image for inline MCP delivery.
 *
 * Returns the original untouched when it is already small (<= 300 KB) AND
 * small enough to read (longest edge <= 1280 px); otherwise a WebP re-encode
 * that fits inside 1280 px with EXIF orientation applied (both the Claude
 * and the MCP image content types accept `image/webp`). An animated GIF
 * contributes its first frame. Without a usable `sharp` the original goes in
 * as it is (EXP-511).
 *
 * A picture that is not opened here (unreadable, too large, or too many at
 * once, lib/storage/open-picture.ts) is {@link PictureNotShown}: the caller then
 * gives that text and the download link.
 */
export async function inlineImageForContext(
  bytes: Uint8Array,
  contentType: string
): Promise<InlineImage | PictureNotShown> {
  try {
    if (pictureKind(bytes) !== `raster`) throw new PictureRefused(`unreadable`)
    const { same, data, width, height } = await openInOwnProcess(bytes, {
      do: `inline`,
      edge: MAX_INLINE_IMAGE_EDGE,
      maxBytes: MAX_INLINE_IMAGE_BYTES,
      qualities: WEBP_QUALITY_LADDER,
    })
    return same
      ? { data: bytes, mimeType: contentType, width, height, downscaled: false }
      : { data, mimeType: `image/webp`, width, height, downscaled: true }
  } catch (error) {
    if (error instanceof PicturesUnavailable) {
      if (!loggedUnavailable) console.warn(`[mcp] sharp unavailable, inlining images unbounded`, error)
      loggedUnavailable = true
      return { data: bytes, mimeType: contentType, downscaled: false }
    }
    const refusal = asRefusal(error)
    console.warn(`[mcp] ${refusal.message}`)
    return { notShown: NOT_SHOWN[refusal.reason] }
  }
}
