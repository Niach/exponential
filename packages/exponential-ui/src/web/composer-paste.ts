// #EDE-65 R: a paste into the Composer's field in the DOM, shared by the
// React and Solid Composer (fixtures/interactions-round1.json
// `composerPaste`): image files fire `attach` {files: [{name, size, type}]}
// (only the images, clipboard order; FileUpload's file shape) and go to the
// host's `onUpload`; the field inserts nothing. Files without an image do
// nothing; a paste without files is the field's own.

/** The file shape `attach` reports (FileUpload's `upload` shape). */
export interface ComposerFileMeta {
  name: string
  size: number
  type: string
}

/** What a paste does: `take` = the field inserts nothing (prevent the
 *  default); `images` = the files to attach (empty = no `attach`). */
export interface ComposerPaste {
  take: boolean
  images: File[]
  files: ComposerFileMeta[]
}

/** Decide a paste from its clipboard data (the event's `clipboardData`). */
export function composerPaste(data: Pick<DataTransfer, `files`> | null | undefined): ComposerPaste {
  const all = Array.from(data?.files ?? [])
  const images = all.filter((f) => f.type.startsWith(`image/`))
  return { take: all.length > 0, images, files: images.map((f) => ({ name: f.name, size: f.size, type: f.type })) }
}

// #EXP-2253 (fixtures/interactions-round1.json `composerDrop`): files dragged
// onto a Composer with `attachments`. While a drag CARRYING files hovers the
// card its root reports `dragover`; a drop fires `attach` {files} with EVERY
// file (images and others, drop order) and hands them all to `onUpload`.

/** Does a drag carry files (`dataTransfer.types` names `Files`)? Text and
 *  links dragged from a page do not: they stay the field's own. */
export function dragHasFiles(data: Pick<DataTransfer, `types`> | null | undefined): boolean {
  return Array.from(data?.types ?? []).includes(`Files`)
}

/** What a drop attaches: every file, in drop order (empty = the field's own). */
export function composerDrop(data: Pick<DataTransfer, `files`> | null | undefined): { files: File[]; meta: ComposerFileMeta[] } {
  const files = Array.from(data?.files ?? [])
  return { files, meta: files.map((f) => ({ name: f.name, size: f.size, type: f.type })) }
}
