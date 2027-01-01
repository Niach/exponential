import { useEffect, useRef, useState, useSyncExternalStore, type ComponentProps } from "react"
import type { ChatFile } from "@exp/domain-contract/session-tree"
import { unavailableText } from "@exp/domain-contract/image-actions"
import { attachmentSource, type AttachmentInfo } from "./attachment-slot"
import { cn } from "./cn"
import { PictureTile } from "./picture-group"
import { Skeleton } from "./skeleton"

// The elements and hooks that show an attachment (attachment-slot.ts).

const nothing = () => () => {}
const none = () => null

export function useAttachmentInfo(src: string): AttachmentInfo | null {
  return useSyncExternalStore(attachmentSource()?.subscribe ?? nothing, () => attachmentSource()?.info(src) ?? null, none)
}

/** What an element loads for `src`. `plain` = the src itself. */
export type AttachmentView = { state: `plain` | `ready`; src: string } | { state: `loading` | `failed`; src: undefined }

const PICTURES: readonly ChatFile[`display`][] = [`picture`]

/** Opens an encrypted attachment while the element is mounted. One of
 *  another kind than `kinds` never reaches the element. */
export function useAttachmentView(src: string, kinds: readonly ChatFile[`display`][] = PICTURES, wanted = true): AttachmentView & { info: AttachmentInfo | null } {
  const info = useAttachmentInfo(src)
  const [opened, setOpened] = useState<{ info: AttachmentInfo; url: string | null } | null>(null)
  const allowed = info !== null && kinds.includes(info.display)
  useEffect(() => {
    const source = attachmentSource()
    if (!info || !allowed || !wanted || !source) return
    let live = true
    const { url, release } = source.open(src)
    url.then(
      (at) => live && setOpened({ info, url: at }),
      () => live && setOpened({ info, url: null })
    )
    return () => {
      live = false
      setOpened(null)
      release()
    }
  }, [src, info, allowed, wanted])
  if (!info) return { state: `plain`, src, info }
  if (!allowed) return { state: `failed`, src: undefined, info }
  if (opened?.info !== info) return { state: `loading`, src: undefined, info }
  return opened.url === null ? { state: `failed`, src: undefined, info } : { state: `ready`, src: opened.url, info }
}

/** An `<img>` of an attachment, a skeleton while an encrypted one opens; one
 *  that cannot be opened = THE unavailable tile. */
export function AttachmentImage({ src, onError, className, style, ...props }: Omit<ComponentProps<`img`>, `src`> & { src: string }) {
  const view = useAttachmentView(src)
  const report = useRef(onError)
  report.current = onError
  const failedOpen = view.state === `failed`
  useEffect(() => {
    if (failedOpen) report.current?.(undefined as never)
  }, [failedOpen])
  if (failedOpen) return <PictureTile text={unavailableText(props.alt ?? ``)} className={cn(`min-h-16 min-w-24`, className)} />
  if (view.state === `loading`) {
    return <Skeleton aria-busy="true" className={cn(`min-h-10 min-w-16`, className)} style={view.info?.width && !style ? { width: view.info.width, aspectRatio: `${view.info.width} / ${view.info.height}` } : style} />
  }
  return (
    <img
      {...props}
      src={view.src}
      className={className}
      style={style}
      onError={(event) => {
        const lost = () => report.current?.(event)
        // The id alone may be all this page knows of an encrypted picture.
        const looked = view.state === `plain` ? attachmentSource()?.lookup(src) : null
        if (looked) void looked.then((found) => found || lost(), lost)
        else lost()
      }}
    />
  )
}
