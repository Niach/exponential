import { useState } from "react"
import { unavailableText } from "@exp/domain-contract/image-actions"
import { FILES_REFUSED } from "@exp/domain-contract/sealed-file-lite"
import type { ChatFile } from "@exp/domain-contract/session-tree"
import { AttachmentFileLink, AttachmentGoneFile, AttachmentThumb } from "./attachment-thumb"
import { cn } from "./cn"
import { ImagePreviewDialog } from "./image-preview-dialog"
import { PictureTile } from "./picture-group"

// #EXP-2969 (sealed-file.json SHOWING): the files inside an encrypted
// message, under its text: the pictures as posted, every other file as its
// chip; one its row no longer names says so. Files that cannot be opened =
// the one line, the text above it stays.

const srcOf = (id: string) => `/api/attachments/${id}`

/** The line under a message or card whose files cannot be opened. */
export function FilesRefusedLine({ className }: { className?: string }) {
  return (
    <div data-testid="files-refused" className={cn(`text-xs text-muted-foreground`, className)}>
      {FILES_REFUSED}
    </div>
  )
}

export function MessageFiles({ files, refused, className }: { files?: readonly ChatFile[]; refused?: boolean; className?: string }) {
  const [preview, setPreview] = useState<ChatFile | null>(null)
  const pictures = files?.filter((file) => file.display === `picture`) ?? []
  const others = files?.filter((file) => file.display !== `picture`) ?? []
  if (pictures.length === 0 && others.length === 0 && !refused) return null
  return (
    <div data-testid="message-files" className={cn(`flex min-w-0 flex-col gap-2`, className)}>
      {pictures.map((file) =>
        file.gone ? (
          <PictureTile
            key={file.id}
            text={unavailableText(file.name)}
            className="h-40 w-60 max-w-full rounded-lg border border-glass-stroke-card"
          />
        ) : (
          <AttachmentThumb
            key={file.id}
            size="inline"
            src={srcOf(file.id)}
            alt={file.name}
            width={file.width}
            height={file.height}
            openLabel={`Open ${file.name}`}
            onOpen={() => setPreview(file)}
          />
        )
      )}
      {others.length > 0 && (
        <div className="flex flex-wrap gap-2">
          {others.map((file) =>
            file.gone ? (
              <AttachmentGoneFile key={file.id} name={file.name} />
            ) : (
              <AttachmentFileLink key={file.id} href={srcOf(file.id)} name={file.name} />
            )
          )}
        </div>
      )}
      {refused && <FilesRefusedLine />}
      {preview && (
        <ImagePreviewDialog
          open
          onOpenChange={(open) => !open && setPreview(null)}
          src={srcOf(preview.id)}
          alt={preview.name}
          label={preview.name}
          naturalSize={preview.width && preview.height ? { width: preview.width, height: preview.height } : null}
        />
      )}
    </div>
  )
}
