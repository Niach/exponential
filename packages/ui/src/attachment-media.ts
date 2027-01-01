import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from "react"
import { DEFAULT_MEDIA_SCHEMES } from "@exponential_app/eui"
import { attachmentSource } from "./attachment-slot"

const nothing = () => () => {}

/** The media schemes of a host that shows opened attachments. */
export const ATTACHMENT_MEDIA_SCHEMES: readonly string[] = [...DEFAULT_MEDIA_SCHEMES, `blob`]

const ATTACHMENTS = /\/api\/attachments\/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})/g

/** For a renderer that loads its own media (Markdown, a genUI surface): the
 *  encrypted attachments `content` names, opened while it is mounted. The
 *  answer for a src: its address, null while it opens, undefined = load the
 *  src itself. */
export function useAttachmentMedia(content: string): (src: string) => string | null | undefined {
  const srcs = useMemo(() => (attachmentSource() === null ? [] : [...new Set(Array.from(content.matchAll(ATTACHMENTS), (match) => match[0]))]), [content])
  // The known ones, as one string: a stable snapshot.
  const known = useSyncExternalStore(
    attachmentSource()?.subscribe ?? nothing,
    () => srcs.filter((src) => (attachmentSource()?.info(src)?.display ?? `download`) !== `download`).join(` `),
    () => ``
  )
  const [urls, setUrls] = useState<ReadonlyMap<string, string | undefined>>(() => new Map())
  useEffect(() => {
    const source = attachmentSource()
    if (!known || !source) return
    let live = true
    const holds = known.split(` `).map((src) => {
      const { url, release } = source.open(src)
      const done = (at: string | undefined) => live && setUrls((prev) => new Map(prev).set(src, at))
      url.then(done, () => done(undefined))
      return release
    })
    return () => {
      live = false
      setUrls(new Map())
      for (const release of holds) release()
    }
  }, [known])
  return useCallback(
    (src: string) => {
      const at = Array.from(src.matchAll(ATTACHMENTS), (match) => match[0])[0]
      if (!at || !known.split(` `).includes(at)) return undefined
      return urls.has(at) ? urls.get(at) : null
    },
    [known, urls]
  )
}
