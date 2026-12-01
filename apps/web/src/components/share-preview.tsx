import { useEffect, useMemo, useState } from "react"
import { SHARE_TARGETS } from "@exp/domain-contract/share-targets"
import { shareImages, type PendingShare } from "@/lib/share/pending-share"

const { copy, testIds } = SHARE_TARGETS
const MAX_PREVIEW_THUMBS = 4

/** The shared images' thumbnails + their count; no line without images. */
export function SharePreview({ share }: { share: PendingShare }) {
  const images = useMemo(() => shareImages(share), [share])
  const [urls, setUrls] = useState<string[]>([])
  useEffect(() => {
    const created = images.slice(0, MAX_PREVIEW_THUMBS).map((file) => URL.createObjectURL(file))
    setUrls(created)
    return () => {
      for (const url of created) URL.revokeObjectURL(url)
    }
  }, [images])
  if (images.length === 0) return null
  return (
    <div data-testid={testIds.preview} className="flex items-center gap-2">
      {urls.map((url) => (
        <img key={url} src={url} alt="" className="size-10 rounded-md object-cover" />
      ))}
      <span className="text-sm text-muted-foreground">
        {images.length === 1
          ? copy.imagesOne
          : copy.imagesMany.replace(`{n}`, String(images.length))}
      </span>
    </div>
  )
}
