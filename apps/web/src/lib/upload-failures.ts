import { toast } from "@exp/ui"
import { ATTACHMENT_REJECTED_TOAST, FILE_CAP_TOAST, IMAGE_CAP_TOAST } from "@exp/domain-contract/composer-attachments"
import { actionErrorDescription, failedAction } from "@/lib/action-error"
import { classifyPendingFile, type PendingAttachmentKind } from "@/lib/pending-images"

// #EXP-3045: what a person hears about a file that did not go along, the
// same wherever files are picked. Two cases: the upload failed (the file
// stays, Retry uploads it again), or the file cannot come along at all (too
// large, empty, over the cap: named before anything is created).

export interface UploadFailure {
  file: Pick<File, `name`>
  error: unknown
}

/** A ref holding the upload toast that shows now. */
export interface UploadToastSlot {
  current: string | number | null
}

const plural = (files: readonly unknown[]) => `${files.length} files`

/** `Couldn't upload <file>` (several: their number, a line with the reason per file). */
export function uploadFailedToast(
  failures: readonly UploadFailure[],
  options: {
    retry?: () => void
    /** The place of this one toast: the one before it goes. */
    slot?: UploadToastSlot
    /** Nothing but this toast holds the files: it stays until answered. */
    sticky?: boolean
  } = {}
): void {
  if (failures.length === 0) return
  const { retry, slot, sticky } = options
  if (slot) dismissUploadToast(slot)
  const only = failures.length === 1 ? failures[0]! : null
  const reasons = failures
    .map(({ file, error }) => `${file.name}: ${actionErrorDescription(error) ?? `upload failed`}`)
    .join(`\n`)
  const id = failedAction(`upload`, only ? only.file.name : plural(failures), only?.error, {
    ...(only ? {} : { description: reasons }),
    retry,
    duration: sticky ? Infinity : undefined,
  })
  if (slot) slot.current = id
}

export function dismissUploadToast(slot: UploadToastSlot): void {
  if (slot.current !== null) toast.dismiss(slot.current)
  slot.current = null
}

/** Uploads every file, one after the other; a failure never stops the rest. */
export async function uploadEach<T>(
  items: readonly T[],
  upload: (item: T) => Promise<void>
): Promise<{ item: T; error: unknown }[]> {
  const failed: { item: T; error: unknown }[] = []
  for (const item of items) {
    try {
      await upload(item)
    } catch (error) {
      failed.push({ item, error })
    }
  }
  return failed
}

/** `Couldn't attach <file>` and why, for files that stay behind. */
function refusedToast(files: readonly Pick<File, `name`>[], why: string): void {
  if (files.length === 0) return
  failedAction(`attach`, files.length === 1 ? files[0]!.name : plural(files), undefined, {
    description: files.length === 1 ? why : `${files.map((file) => file.name).join(`, `)}: ${why}`,
  })
}

/** The refused picks of one stage (composer-attachments.json `toasts`, its
 *  sentences under the files they are about). */
export function toastRefusedPicks(
  files: readonly File[],
  taken: readonly boolean[],
  classify: (file: File) => PendingAttachmentKind | null = classifyPendingFile
): void {
  const left = files.filter((_, index) => !taken[index])
  refusedToast(left.filter((file) => classify(file) === null), ATTACHMENT_REJECTED_TOAST)
  refusedToast(left.filter((file) => classify(file) === `image`), IMAGE_CAP_TOAST)
  refusedToast(left.filter((file) => classify(file) === `file`), FILE_CAP_TOAST)
}

/** The files an issue's upload takes; the others are named at once. */
export function uploadableFiles(files: readonly File[]): File[] {
  const ok = files.map((file) => classifyPendingFile(file) !== null)
  toastRefusedPicks(files, ok)
  return files.filter((_, index) => ok[index])
}
