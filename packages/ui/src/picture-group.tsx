import { useRef, useState, type CSSProperties, type TouchEvent } from "react"
import { mosaicTiles, PLAN_PAGE_COPY, PLAN_PAGE_MOSAIC, PLAN_PAGE_TEST_IDS, PLAN_PAGE_WIDE } from "@exp/domain-contract/plan-page"
import { AttachmentImage } from "./attachment-source"
import { cn } from "./cn"
import { imageMenuProps } from "@exponential_app/eui/web"
import { conceptIcon } from "./icons.generated"

const PendingPictureIcon = conceptIcon(`editor-image`)
const PENDING = `upload:`

/** THE pending / failed picture tile: the muted fill, the `editor-image`
 *  glyph over its one line. */
export function PictureTile({ text, className }: { text: string; className?: string }) {
  return (
    <span data-slot="picture-tile" className={cn(`flex flex-col items-center justify-center gap-2 bg-muted px-3 text-center text-xs text-muted-foreground`, className)}>
      <PendingPictureIcon aria-hidden="true" className="size-5 opacity-60" />
      <span>{text}</span>
    </span>
  )
}

/** #EXP-2322 (plan-page.json): a picture whose upload never landed = THE
 *  placeholder tile (glyph + `copy.picturePending: <label>`), never fetched. */
function PendingPicture({ src, failed }: { src: string; failed?: string }) {
  return (
    <PictureTile
      className="absolute inset-0"
      text={failed !== undefined ? `${PLAN_PAGE_COPY.pictureFailed}: ${failed || `unnamed`}` : `${PLAN_PAGE_COPY.picturePending}: ${src.slice(PENDING.length)}`}
    />
  )
}

/** #EXP-2374 (plan-card.json `pages`): a picture whose load FAILS = the
 *  same tile with `copy.pictureFailed: <alt>`, never an empty frame. */
function GroupImage({ src, alt, className, style, menu }: { src: string; alt: string; className: string; style?: CSSProperties; menu?: boolean }) {
  const [failed, setFailed] = useState<string | null>(null)
  if (src.startsWith(PENDING)) return <PendingPicture src={src} />
  if (failed === src) return <PendingPicture src={src} failed={alt} />
  return (
    <AttachmentImage
      src={src}
      alt={alt}
      {...(menu ? imageMenuProps(src) : {})}
      draggable={false}
      onError={() => setFailed(src)}
      className={className}
      style={style}
    />
  )
}

// #EXP-1493: a group of pictures. WIDE = THE Mosaic (eUI `Mosaic`,
// plan-page.json `mosaicTiles` + `mosaic`): two = halves, three or more = the
// first large on the left, two small stacked on the right, "+N" over the
// last; #EXP-2771: tiles CONTAIN (never crop), the group at most
// `wide.pictureMaxHeight` tall. PHONES = THE Carousel (eUI `Carousel`): one slide at a time with the
// "i / n" counter and dots, a swipe steps. A press on a picture = `onOpen(index)`.

export interface GroupPicture {
  src: string
  alt: string
  width?: number | null
  height?: number | null
}

const SWIPE_PX = 40

export function Mosaic({
  pictures,
  onOpen,
  className,
}: {
  pictures: readonly GroupPicture[]
  onOpen?: (index: number) => void
  className?: string
}) {
  const tiles = mosaicTiles(pictures.length)
  const { gap, largeFraction, aspect, radius } = PLAN_PAGE_MOSAIC
  const tile = (at: number) => {
    const entry = tiles[at]
    const picture = entry ? pictures[entry.index] : undefined
    if (!entry || !picture) return null
    return (
      <button
        key={entry.index}
        type="button"
        data-slot="mosaic-tile"
        data-size={entry.size}
        aria-label={picture.alt}
        onClick={() => onOpen?.(entry.index)}
        className="relative min-h-0 min-w-0 overflow-hidden border border-glass-stroke bg-muted outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
        style={{ borderRadius: radius }}
      >
        <GroupImage src={picture.src} alt={picture.alt} className="size-full object-contain" />
        {entry.more > 0 && (
          <span className="absolute inset-0 flex items-center justify-center bg-black/55 text-lg font-semibold text-white">
            +{entry.more}
          </span>
        )}
      </button>
    )
  }
  return (
    <div
      data-testid={PLAN_PAGE_TEST_IDS.mosaic}
      className={cn(`grid w-full`, className)}
      style={{
        gap,
        aspectRatio: `${aspect}`,
        maxWidth: PLAN_PAGE_WIDE.pictureMaxHeight * aspect,
        gridTemplateColumns:
          tiles.length === 2 ? `1fr 1fr` : tiles.length >= 3 ? `${largeFraction}fr ${1 - largeFraction}fr` : `1fr`,
        gridTemplateRows: tiles.length >= 3 ? `1fr 1fr` : `1fr`,
      }}
    >
      {tiles.length >= 3 ? (
        <>
          <div className="row-span-2 grid min-h-0">{tile(0)}</div>
          {tile(1)}
          {tile(2)}
        </>
      ) : (
        tiles.map((_, at) => tile(at))
      )}
    </div>
  )
}

export function PictureCarousel({
  pictures,
  index: controlled,
  onIndex,
  onOpen,
  fit = `cover`,
  className,
  slideClassName,
}: {
  pictures: readonly GroupPicture[]
  /** Controlled slide (absent = its own). */
  index?: number
  onIndex?: (index: number) => void
  onOpen?: (index: number) => void
  fit?: `cover` | `contain`
  className?: string
  slideClassName?: string
}) {
  const [own, setOwn] = useState(0)
  const count = pictures.length
  const at = Math.min(Math.max(0, controlled ?? own), Math.max(0, count - 1))
  const go = (next: number) => {
    const clamped = Math.min(Math.max(0, next), count - 1)
    setOwn(clamped)
    onIndex?.(clamped)
  }
  const from = useRef<{ x: number; y: number } | null>(null)
  const onTouchStart = (event: TouchEvent<HTMLDivElement>) => {
    const touch = event.touches[0]
    from.current = touch ? { x: touch.clientX, y: touch.clientY } : null
  }
  const onTouchEnd = (event: TouchEvent<HTMLDivElement>) => {
    const start = from.current
    from.current = null
    const touch = event.changedTouches[0]
    if (!start || !touch) return
    const dx = touch.clientX - start.x
    if (Math.abs(dx) <= Math.abs(touch.clientY - start.y) || Math.abs(dx) < SWIPE_PX) return
    // A swipe inside the carousel steps the picture, never its host.
    event.stopPropagation()
    go(at + (dx < 0 ? 1 : -1))
  }
  const picture = pictures[at]
  if (!picture) return null
  return (
    <div data-testid={PLAN_PAGE_TEST_IDS.carousel} data-index={at} className={cn(`flex min-w-0 flex-col gap-2`, className)}>
      <div
        data-slot="carousel-slide"
        className={cn(`relative overflow-hidden`, slideClassName)}
        style={{ borderRadius: fit === `cover` ? PLAN_PAGE_MOSAIC.radius : undefined }}
        onTouchStart={onTouchStart}
        onTouchEnd={onTouchEnd}
      >
        <button
          type="button"
          aria-label={picture.alt}
          onClick={() => onOpen?.(at)}
          className={cn(
            `block size-full outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50`,
            fit === `cover` && `border border-glass-stroke bg-muted`
          )}
          style={{
            borderRadius: fit === `cover` ? PLAN_PAGE_MOSAIC.radius : undefined,
            aspectRatio:
              fit === `cover`
                ? picture.width && picture.height
                  ? `${picture.width} / ${picture.height}`
                  : `${PLAN_PAGE_MOSAIC.aspect}`
                : undefined,
          }}
        >
          <GroupImage
            src={picture.src}
            alt={picture.alt}
            menu
            className={cn(`size-full`, fit === `cover` ? `object-cover` : `object-contain`)}
            style={{ borderRadius: fit === `cover` ? PLAN_PAGE_MOSAIC.radius : undefined }}
          />
        </button>
        {count > 1 && (
          <span
            data-slot="carousel-counter"
            className="pointer-events-none absolute top-2 left-2 rounded-full bg-black/65 px-2 py-0.5 text-caption font-medium text-white tabular-nums"
          >
            {at + 1} / {count}
          </span>
        )}
      </div>
      {count > 1 && (
        <div data-slot="carousel-dots" className="flex justify-center gap-1.5">
          {pictures.map((_, i) => (
            <button
              key={i}
              type="button"
              aria-label={`${i + 1} / ${count}`}
              onClick={() => go(i)}
              className={cn(`size-1.5 rounded-full`, i === at ? `bg-foreground` : `bg-muted-foreground/40`)}
            />
          ))}
        </div>
      )}
    </div>
  )
}
