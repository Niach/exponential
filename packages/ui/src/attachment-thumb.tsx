import * as React from "react"

import { unavailableText } from "@exp/domain-contract/image-actions"
import { attachmentSource } from "./attachment-slot"
import { AttachmentImage, useAttachmentInfo } from "./attachment-source"
import { cn } from "./cn"
import { imageMenuProps } from "@exponential_app/eui/web"
import { conceptIcon } from "./icons.generated"
import { PictureTile } from "./picture-group"

// EXP-904 — the ONE attachment thumbnail.
//
// The comment, launch and steer composers each drew a 64px thumb with a
// corner remove badge by copy-paste. `kind="video"` is the comment composer's
// arm (EXP-824): a muted, metadata-only `<video>` is the cheapest first-frame
// thumb. A NON-media file stays a chip at the call site, which reuses
// `AttachmentRemoveButton` for the same corner badge.
//
// EXP-962 — two SIZES and two ARMS. `size="tile"` (the default) is the 64px
// center-cropped tile a composer queues; `size="inline"` is the image as
// posted — natural width, capped at 480 tall, contained under the same
// hairline on the section fill — the way a comment or a steer message
// shows what it carried. `onRemove` hangs the corner badge (a pending pick,
// or a posted image its owner may delete); `onOpen` wraps the media in a
// zoom button that opens the lightbox. A thumb may carry both.
const CloseGlyph = conceptIcon(`ui-close`)
// Every page's first chunk has this module; the viewer comes with its press.
const ImagePreviewDialog = React.lazy(() => import("./image-preview-dialog").then((module) => ({ default: module.ImagePreviewDialog })))

export function AttachmentRemoveButton({
  label,
  className,
  ...props
}: Omit<React.ComponentProps<`button`>, `children` | `aria-label`> & {
  label: string
}) {
  return (
    <button
      type="button"
      data-slot="attachment-remove"
      aria-label={label}
      className={cn(
        `absolute -right-1.5 -top-1.5 rounded-full border border-glass-stroke-card bg-popover p-0.5 text-muted-foreground hover:text-foreground`,
        className
      )}
      {...props}
    >
      <CloseGlyph className="size-3" />
    </button>
  )
}

const MEDIA: Record<`tile` | `inline`, string> = {
  tile: `size-16 rounded-md border border-glass-stroke-card object-cover`,
  inline: `block h-auto max-h-[480px] w-auto max-w-full rounded-lg border border-glass-stroke-card bg-glass-section object-contain`,
}

export function AttachmentThumb({
  src,
  alt = ``,
  kind = `image`,
  size = `tile`,
  width,
  height,
  removeLabel,
  onRemove,
  removeClassName,
  openLabel,
  onOpen,
  disabled,
  className,
}: {
  src: string
  alt?: string
  kind?: `image` | `video`
  /** `tile` = the 64px composer thumb; `inline` = the posted image at its
   *  own size, capped at 480 tall. */
  size?: `tile` | `inline`
  /** The probed intrinsic size (attachments carry `width`/`height`): lets
   *  the browser reserve the box before the bytes land. */
  width?: number | null
  height?: number | null
  /** The corner remove badge — rendered only with `onRemove`. */
  removeLabel?: string
  onRemove?: () => void
  /** Extra classes on the badge (a hover-only badge passes its `hidden
   *  group-hover:block` pair). */
  removeClassName?: string
  /** The zoom arm — rendered only with `onOpen`: the media becomes a button
   *  that opens the lightbox. */
  openLabel?: string
  onOpen?: () => void
  disabled?: boolean
  className?: string
}) {
  const [failed, setFailed] = React.useState<string | null>(null)
  // #EXP-2969: an encrypted file whose type is not shown in place = its chip.
  const sealed = useAttachmentInfo(src)
  // A posted picture whose file is gone says so, and opens nothing.
  const unavailable = kind === `image` && size === `inline` && failed === src
  const intrinsic = width && height ? { width, height } : undefined
  const mediaClassName = MEDIA[size]
  const media =
    unavailable ? (
      <PictureTile
        text={unavailableText(alt)}
        className="h-40 w-60 max-w-full rounded-lg border border-glass-stroke-card"
      />
    ) : kind === `video` ? (
      <video
        src={src}
        muted
        playsInline
        preload="metadata"
        aria-label={alt}
        className={cn(mediaClassName, `bg-black`)}
      />
    ) : (
      <AttachmentImage
        src={src}
        alt={alt}
        // #EXP-1945: a posted image answers THE image menu; the composer's
        // pending tile does not (image-actions.json `views.out`).
        {...(size === `inline` ? imageMenuProps(src, alt) : {})}
        loading={size === `inline` ? `lazy` : undefined}
        onError={() => setFailed(src)}
        width={intrinsic?.width}
        height={intrinsic?.height}
        // `aspect-ratio` keeps the reservation correct once `max-h`/`max-w`
        // clamp one side. Rows probed before EXP-580 carry neither and
        // simply reflow on decode.
        style={
          intrinsic
            ? { aspectRatio: `${intrinsic.width} / ${intrinsic.height}` }
            : undefined
        }
        className={mediaClassName}
      />
    )
  if (sealed && sealed.display !== `picture` && kind === `image`) return <AttachmentFileLink href={src} name={sealed.name} />
  return (
    <div
      data-slot="attachment-thumb"
      data-size={size}
      className={cn(`relative`, size === `inline` && `max-w-full`, className)}
    >
      {onOpen && !unavailable ? (
        <button
          type="button"
          data-slot="attachment-open"
          aria-label={openLabel ?? alt}
          onClick={onOpen}
          className="block cursor-zoom-in"
        >
          {media}
        </button>
      ) : (
        media
      )}
      {onRemove && (
        <AttachmentRemoveButton
          label={removeLabel ?? `Remove`}
          disabled={disabled}
          onClick={onRemove}
          className={removeClassName}
        />
      )}
    </div>
  )
}

// Wave D: a NON-image attachment on a steer or start message. `ui-file` is
// the concept every client draws for a file (the natives mirror it).
const FileGlyph = conceptIcon(`ui-file`)

/** The composer strip's tile for a pending FILE: the file glyph + the
 *  filename at the image tile's height, with the same corner remove badge. */
export function AttachmentFileTile({
  name,
  removeLabel,
  onRemove,
  disabled,
  className,
}: {
  name: string
  removeLabel?: string
  onRemove?: () => void
  disabled?: boolean
  className?: string
}) {
  return (
    <div
      data-slot="attachment-file-tile"
      title={name}
      className={cn(
        `relative flex h-16 max-w-48 items-center gap-1.5 rounded-md border border-glass-stroke-card bg-glass-section px-2.5`,
        className
      )}
    >
      <FileGlyph className="size-4 shrink-0 text-muted-foreground" />
      <span className="min-w-0 truncate text-xs">{name}</span>
      {onRemove && (
        <AttachmentRemoveButton
          label={removeLabel ?? `Remove`}
          disabled={disabled}
          onClick={onRemove}
        />
      )}
    </div>
  )
}

const FILE_CHIP = `flex max-w-60 items-center gap-1.5 rounded-md border border-glass-stroke-card bg-glass-section px-2 py-1.5`

/** A posted file as a message shows it: a comment's file chip
 *  (glyph + name), the whole chip opening the attachment in a new tab.
 *  #EXP-2969: an encrypted one never opens a tab: a picture, video or
 *  sound opens THE viewer, anything else is a download. */
export function AttachmentFileLink({
  href,
  name,
  className,
}: {
  href: string
  name: string
  className?: string
}) {
  const sealed = useAttachmentInfo(href)
  const [preview, setPreview] = React.useState(false)
  const [saving, setSaving] = React.useState(false)
  const look = React.useContext(EncryptedChatContext)
  // In an encrypted chat the id alone may be all this page knows of it.
  React.useEffect(() => {
    if (look && !sealed) void attachmentSource()?.lookup(href)?.catch(() => {})
  }, [look, sealed, href])
  if (sealed) {
    const press = () => {
      if (sealed.display !== `download`) return setPreview(true)
      const source = attachmentSource()
      if (!source) return
      setSaving(true)
      void source
        .download(href)
        .catch(source.failed)
        .finally(() => setSaving(false))
    }
    return (
      <>
        <button
          type="button"
          data-slot="attachment-file-link"
          data-display={sealed.display}
          aria-label={sealed.display === `download` ? `Download ${sealed.name}` : `Open ${sealed.name}`}
          aria-busy={saving || undefined}
          disabled={saving}
          onClick={press}
          className={cn(FILE_CHIP, `text-left hover:bg-glass-row disabled:opacity-60`, className)}
        >
          <FileGlyph className="size-4 shrink-0 text-muted-foreground" />
          <span className="min-w-0 truncate text-xs">{sealed.name}</span>
        </button>
        {preview && (
          <React.Suspense fallback={null}>
            <ImagePreviewDialog
              open
              onOpenChange={setPreview}
              src={href}
              alt={sealed.name}
              label={sealed.name}
              kind={sealed.display === `video` || sealed.display === `audio` ? sealed.display : `image`}
            />
          </React.Suspense>
        )}
      </>
    )
  }
  return (
    <a
      data-slot="attachment-file-link"
      href={href}
      target="_blank"
      rel="noreferrer"
      aria-label={`Open ${name}`}
      className={cn(FILE_CHIP, `hover:bg-glass-row`, className)}
    >
      <FileGlyph className="size-4 shrink-0 text-muted-foreground" />
      <span className="min-w-0 truncate text-xs">{name}</span>
    </a>
  )
}

/** The sentence every attachment surface shows for a file that is gone. */
const FILE_GONE = `This file is no longer available.`

const EncryptedChatContext = React.createContext(false)
/** Around the transcript of an encrypted chat. */
export const EncryptedChatProvider = EncryptedChatContext.Provider

/** #EXP-2969: a file its message names and that is no longer stored. */
export function AttachmentGoneFile({ name, className }: { name: string; className?: string }) {
  return (
    <div data-slot="attachment-file-gone" className={cn(FILE_CHIP, `max-w-full`, className)}>
      <FileGlyph className="size-4 shrink-0 text-muted-foreground opacity-60" />
      <span className="flex min-w-0 flex-col">
        <span className="truncate text-xs text-muted-foreground">{name}</span>
        <span className="text-caption text-muted-foreground">{FILE_GONE}</span>
      </span>
    </div>
  )
}
