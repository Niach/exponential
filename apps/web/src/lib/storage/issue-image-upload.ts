import { rememberSessionUpload } from "@/lib/enet/seal-send"
import { transportErrorMessage } from "@/lib/trpc-error"

export interface UploadedIssueAttachment {
  asFile?: boolean
  contentType: string
  filename: string
  height: number | null
  id: string
  sizeBytes: number
  url: string
  width: number | null
}

/** What a failure without a reason of its own says. */
function uploadFallback(file: File, asFile: boolean) {
  return asFile || !file.type.startsWith(`image/`) ? `Failed to upload file` : `Failed to upload image`
}

async function postIssueUpload(
  path: string,
  file: File,
  fallbackMessage: string,
  asFile = false
) {
  const formData = new FormData()
  formData.append(`file`, file)
  if (asFile) formData.append(`asFile`, `1`)

  let response: Response
  try {
    response = await fetch(path, {
      method: `POST`,
      body: formData,
      credentials: `same-origin`,
    })
  } catch (cause) {
    // No answer, or the file itself could not be read (moved, a folder).
    const readable = await file.slice(0, 1).arrayBuffer().then(() => true, () => false)
    throw new Error(readable ? transportErrorMessage() : fallbackMessage, { cause })
  }

  // A proxy's error page is no JSON.
  const result = (await response.json().catch(() => null)) as
    | { error?: string }
    | UploadedIssueAttachment
    | null

  if (!response.ok || !result || !(`url` in result)) {
    const message =
      result && `error` in result && typeof result.error === `string`
        ? result.error
        : fallbackMessage

    throw new Error(message)
  }

  return result
}

/** #EXP-1683: what a sealed send's attachment line needs (the server only
 *  writes lines into a plaintext body). */
function rememberUpload(uploaded: UploadedIssueAttachment) {
  rememberSessionUpload(uploaded.id, { filename: uploaded.filename, contentType: uploaded.contentType })
  return uploaded
}

/**
 * EXP-825: an image or file attached to a START — the Agent page composer — before
 * any session exists. Lands in the team's pending store; the device binds it
 * to the session row it creates (or the orphan sweep reclaims it).
 */
export async function uploadTeamSessionImageFile(teamId: string, file: File) {
  return rememberUpload(await postIssueUpload(`/api/teams/${teamId}/session-files`, file, `Failed to upload file`))
}

export interface AttachmentUploadOptions {
  /** EXP-1247: picked through a FILE/paperclip path — the row lists in Files
   *  even when it is an image, and is never inlined. */
  asFile?: boolean
}

/**
 * The ONE issue upload (EXP-297 `/files`): any type, 10 MB for the five
 * inline image types, 50 MB otherwise. Inline images ride `![](…)`; every
 * other row (and every `asFile` row) renders from the synced attachments
 * collection in the issue's Files section.
 */
export async function uploadIssueAttachment(
  issueId: string,
  file: File,
  { asFile = false }: AttachmentUploadOptions = {}
) {
  return postIssueUpload(
    `/api/issues/${issueId}/files`,
    file,
    uploadFallback(file, asFile),
    asFile
  )
}


/** EXP-878: the upload path of an issue DRAFT — same contract as the issue
 *  route, owner-only. `media-upload.ts` builds the same path for clips. */
export function draftUploadPath(draftId: string) {
  return `/api/issue-drafts/${draftId}/files`
}

/**
 * EXP-878: the ONE draft upload of the New issue page (EXP-1170). Uploads are
 * eager there — the row exists before the issue does (`attachments.draft_id`),
 * so an inline image carries its final `/api/attachments/{id}` URL from the
 * moment it lands, and Files rows are reparented onto the issue by
 * `issues.create({ draftId })`.
 */
export async function uploadDraftAttachment(
  draftId: string,
  file: File,
  { asFile = false }: AttachmentUploadOptions = {}
) {
  return postIssueUpload(
    draftUploadPath(draftId),
    file,
    uploadFallback(file, asFile),
    asFile
  )
}
