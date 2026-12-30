import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from "react"
import {
  ANNOTATION_COPY,
  ANNOTATION_ICONS,
  ANNOTATION_LAYOUT,
  ANNOTATION_LIMITS,
  ANNOTATION_SWATCHES,
  ANNOTATION_TEST_IDS,
  ANNOTATION_TOOLS,
  arrowHead,
  finalMarks,
  flattenSize,
  geometry,
  isDegenerate,
  labelRect,
  nextNote,
  noteAt,
  quantize,
  removeNote,
  simplifyPoints,
  swatch,
  type AnnotationGeometry,
  type AnnotationMark,
  type AnnotationTool,
  type Point,
} from "@exp/domain-contract/annotation"
import { Button } from "./button"
import { cn } from "./cn"
import { conceptIcon } from "./icons.generated"
import { Prompt } from "./prompt"
import { toast } from "./toast"

// #EXP-2740 (annotation.json): THE viewer's annotate mode on the web. The
// marks are drawn by ONE canvas routine (`drawAnnotation`) in the flattened
// picture's pixel space: the stage's overlay scales it to the picture on
// screen, Add to answer runs it on the full-size PNG, so what you see is
// what the agent gets.

/** What Add to answer hands the host. */
export interface AnnotateResult {
  file: File
  marks: AnnotationMark[]
  /** The source picture's pixels. */
  width: number
  height: number
}

/** A viewer's annotate target (absent = no Annotate button). */
export interface AnnotateTarget {
  /** The drawing to continue (a staged one reopened), else none. */
  marks?: readonly AnnotationMark[] | null
  /** Open straight in annotate mode (a staged drawing pressed). */
  start?: boolean
  /** The PNG's file name stem (the picture's label). */
  name?: string
  onDone: (result: AnnotateResult) => void
}

const TOOL_ICONS: Record<AnnotationTool, ReturnType<typeof conceptIcon>> = {
  pen: conceptIcon(ANNOTATION_ICONS.pen as never),
  arrow: conceptIcon(ANNOTATION_ICONS.arrow as never),
  box: conceptIcon(ANNOTATION_ICONS.box as never),
  note: conceptIcon(ANNOTATION_ICONS.note as never),
}
const UndoIcon = conceptIcon(ANNOTATION_ICONS.undo as never)
const RedoIcon = conceptIcon(ANNOTATION_ICONS.redo as never)
export const AnnotateIcon = conceptIcon(ANNOTATION_ICONS.annotate as never)

const LABEL_FONT = (px: number) => `600 ${px}px Inter, ui-sans-serif, system-ui, sans-serif`

/** A note's label text fitted to `max` px (`…` when cut) and its width. */
function fitLabel(ctx: CanvasRenderingContext2D, text: string, max: number): { text: string; width: number } {
  const flat = text.trim().replace(/\s+/g, ` `)
  if (ctx.measureText(flat).width <= max) return { text: flat, width: ctx.measureText(flat).width }
  let cut = flat
  while (cut.length > 1 && ctx.measureText(`${cut}…`).width > max) cut = cut.slice(0, -1)
  const out = `${cut.trimEnd()}…`
  return { text: out, width: ctx.measureText(out).width }
}

/** THE drawing of `marks` on a `width` × `height` picture (its pixels). */
export function drawAnnotation(ctx: CanvasRenderingContext2D, marks: readonly AnnotationMark[], width: number, height: number) {
  const g: AnnotationGeometry = geometry(width, height)
  const px = (p: Point): Point => [p[0] * width, p[1] * height]
  ctx.lineCap = `round`
  ctx.lineJoin = `round`
  ctx.lineWidth = g.stroke
  for (const mark of marks) {
    if (mark.kind === `note`) continue
    ctx.strokeStyle = swatch(mark.color).hex
    ctx.beginPath()
    if (mark.kind === `pen`) {
      const points = mark.points.map(px)
      points.forEach(([x, y], i) => (i === 0 ? ctx.moveTo(x, y) : ctx.lineTo(x, y)))
      if (points.length === 1) ctx.lineTo(points[0]![0] + 0.01, points[0]![1])
    } else if (mark.kind === `arrow`) {
      const from = px(mark.from)
      const to = px(mark.to)
      const [a, b] = arrowHead(from, to, g.head)
      ctx.moveTo(from[0], from[1])
      ctx.lineTo(to[0], to[1])
      ctx.moveTo(a[0], a[1])
      ctx.lineTo(to[0], to[1])
      ctx.lineTo(b[0], b[1])
    } else {
      const [x0, y0] = px(mark.from)
      const [x1, y1] = px(mark.to)
      ctx.rect(Math.min(x0, x1), Math.min(y0, y1), Math.abs(x1 - x0), Math.abs(y1 - y0))
    }
    ctx.stroke()
  }
  ctx.font = LABEL_FONT(g.font)
  ctx.textBaseline = `middle`
  for (const mark of marks) {
    if (mark.kind !== `note`) continue
    const s = swatch(mark.color)
    const [x, y] = px(mark.at)
    if (mark.text.trim()) {
      const label = fitLabel(ctx, mark.text, ANNOTATION_LIMITS.maxLabelFraction * width)
      const rect = labelRect([x, y], [label.width, g.font], [width, height], g)
      ctx.fillStyle = s.hex
      ctx.beginPath()
      ctx.roundRect(rect.x, rect.y, rect.width, rect.height, g.labelRadius)
      ctx.fill()
      ctx.fillStyle = s.on
      ctx.textAlign = `left`
      ctx.fillText(label.text, rect.x + g.labelPad, rect.y + rect.height / 2)
    }
    ctx.beginPath()
    ctx.arc(x, y, g.pin / 2, 0, Math.PI * 2)
    ctx.fillStyle = s.hex
    ctx.fill()
    ctx.lineWidth = ANNOTATION_GEOMETRY_RING
    ctx.strokeStyle = `#ffffff`
    ctx.stroke()
    ctx.fillStyle = s.on
    ctx.textAlign = `center`
    ctx.fillText(String(mark.n), x, y + 0.5)
  }
}
const ANNOTATION_GEOMETRY_RING = 2

/** Add to answer: the source at its flattened size with the marks on top, as a PNG. */
export async function flattenAnnotation(
  image: CanvasImageSource,
  source: { width: number; height: number },
  marks: readonly AnnotationMark[],
  name: string
): Promise<File> {
  const [width, height] = flattenSize(source.width, source.height)
  const canvas = document.createElement(`canvas`)
  canvas.width = width
  canvas.height = height
  const ctx = canvas.getContext(`2d`)
  if (!ctx) throw new Error(`no 2d context`)
  ctx.drawImage(image, 0, 0, width, height)
  drawAnnotation(ctx, marks, width, height)
  const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, `image/png`))
  if (!blob) throw new Error(`encode failed`)
  return new File([blob], `${name || `annotated`}.png`, { type: `image/png` })
}

/** The full-size picture (the thumbnail width parameter dropped). */
function fullSize(src: string): string {
  if (src.startsWith(`data:`) || src.startsWith(`blob:`)) return src
  try {
    const url = new URL(src, window.location.href)
    url.searchParams.delete(`w`)
    return url.origin === window.location.origin ? `${url.pathname}${url.search}` : url.toString()
  } catch {
    return src
  }
}

function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image()
    img.crossOrigin = `use-credentials`
    img.onload = () => resolve(img)
    img.onerror = () => reject(new Error(`load failed`))
    img.src = src
  })
}

interface History {
  marks: AnnotationMark[]
  undo: AnnotationMark[][]
  redo: AnnotationMark[][]
}

type Drag =
  | { kind: `draw`; mark: AnnotationMark; points?: Point[] }
  | { kind: `pan`; x: number; y: number; ox: number; oy: number }
  | null

/**
 * THE annotate mode: the picture over the whole viewer with its marks, the
 * floating toolbar, the notes (wide: a list beside; narrow: the note row
 * over the toolbar), Cancel and Add to answer in the header.
 */
export function Annotator({
  src,
  label,
  target,
  onClose,
  initialTool = `pen`,
  initialColor,
  initialEditing = null,
  className,
}: {
  src: string
  label: string
  target: AnnotateTarget
  /** Leaves annotate mode (Cancel, or after Add to answer). */
  onClose: (done: boolean) => void
  initialTool?: AnnotationTool
  initialColor?: string
  initialEditing?: number | null
  className?: string
}) {
  const [history, setHistory] = useState<History>(() => ({ marks: [...(target.marks ?? [])], undo: [], redo: [] }))
  const [tool, setTool] = useState<AnnotationTool>(initialTool)
  const [color, setColor] = useState(initialColor ?? ANNOTATION_SWATCHES[0]!.name)
  const [editing, setEditing] = useState<number | null>(initialEditing)
  const [draft, setDraft] = useState<AnnotationMark | null>(null)
  const [natural, setNatural] = useState<{ width: number; height: number } | null>(null)
  const [view, setView] = useState({ scale: 1, x: 0, y: 0 })
  const [confirm, setConfirm] = useState(false)
  const [busy, setBusy] = useState(false)
  const [wide, setWide] = useState(true)
  const root = useRef<HTMLDivElement | null>(null)
  const img = useRef<HTMLImageElement | null>(null)
  const overlay = useRef<HTMLCanvasElement | null>(null)
  const drag = useRef<Drag>(null)
  const space = useRef(false)
  const touches = useRef(new Map<number, { x: number; y: number }>())
  const pinch = useRef<{ distance: number; scale: number; cx: number; cy: number; x: number; y: number } | null>(null)
  const marks = history.marks
  const size = natural ? flattenSize(natural.width, natural.height) : null

  const commit = useCallback((next: AnnotationMark[]) => {
    setHistory((h) => ({ marks: next, undo: [...h.undo, h.marks], redo: [] }))
  }, [])
  /** A note's text edit: not an undo step. */
  const setNoteText = (n: number, text: string) =>
    setHistory((h) => ({ ...h, marks: h.marks.map((m) => (m.kind === `note` && m.n === n ? { ...m, text } : m)) }))
  const undo = () =>
    setHistory((h) => (h.undo.length === 0 ? h : { marks: h.undo[h.undo.length - 1]!, undo: h.undo.slice(0, -1), redo: [...h.redo, h.marks] }))
  const redo = () =>
    setHistory((h) => (h.redo.length === 0 ? h : { marks: h.redo[h.redo.length - 1]!, undo: [...h.undo, h.marks], redo: h.redo.slice(0, -1) }))
  const deleteNote = (n: number) => {
    commit(removeNote(marks, n))
    setEditing(null)
  }

  // Wide = the notes list beside the picture.
  useLayoutEffect(() => {
    const node = root.current
    if (!node) return
    const measure = () => setWide(node.getBoundingClientRect().width >= ANNOTATION_LAYOUT.notesMinWidth)
    measure()
    if (typeof ResizeObserver === `undefined`) return
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    return () => observer.disconnect()
  }, [])

  // The overlay: THE drawing, scaled from the flattened size to the picture on screen.
  const paint = useCallback(() => {
    const canvas = overlay.current
    const picture = img.current
    if (!canvas || !picture || !size) return
    const shown = { width: picture.clientWidth, height: picture.clientHeight }
    if (shown.width === 0) return
    const dpr = window.devicePixelRatio || 1
    canvas.width = Math.round(shown.width * dpr * view.scale)
    canvas.height = Math.round(shown.height * dpr * view.scale)
    const ctx = canvas.getContext(`2d`)
    if (!ctx) return
    ctx.setTransform(canvas.width / size[0], 0, 0, canvas.height / size[1], 0, 0)
    ctx.clearRect(0, 0, size[0], size[1])
    drawAnnotation(ctx, draft ? [...marks, draft] : marks, size[0], size[1])
  }, [marks, draft, size, view.scale])
  useEffect(() => {
    paint()
    const picture = img.current
    if (!picture || typeof ResizeObserver === `undefined`) return
    const observer = new ResizeObserver(paint)
    observer.observe(picture)
    return () => observer.disconnect()
  }, [paint])

  /** The picture's normalised point under a pointer. */
  const pointAt = (clientX: number, clientY: number): Point | null => {
    const rect = img.current?.getBoundingClientRect()
    if (!rect || rect.width === 0) return null
    return [(clientX - rect.left) / rect.width, (clientY - rect.top) / rect.height]
  }

  const begin = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.pointerType === `touch`) {
      touches.current.set(event.pointerId, { x: event.clientX, y: event.clientY })
      if (touches.current.size === 2) {
        // Two fingers: pinch and pan; any stroke in flight is dropped.
        drag.current = null
        setDraft(null)
        const [a, b] = [...touches.current.values()] as [{ x: number; y: number }, { x: number; y: number }]
        pinch.current = { distance: Math.hypot(a.x - b.x, a.y - b.y), scale: view.scale, cx: (a.x + b.x) / 2, cy: (a.y + b.y) / 2, x: view.x, y: view.y }
        return
      }
      if (touches.current.size > 2) return
    }
    if (event.button === 1 || (event.button === 0 && space.current)) {
      drag.current = { kind: `pan`, x: event.clientX, y: event.clientY, ox: view.x, oy: view.y }
      event.currentTarget.setPointerCapture?.(event.pointerId)
      return
    }
    if (event.button !== 0 || !size) return
    const p = pointAt(event.clientX, event.clientY)
    if (!p || p[0] < 0 || p[0] > 1 || p[1] < 0 || p[1] > 1) return
    event.preventDefault()
    if (tool === `note`) {
      const hit = noteAt(marks, p, size, geometry(size[0], size[1]).pin / 2 + 4)
      if (hit !== null) {
        setEditing(hit)
        return
      }
      const n = nextNote(marks)
      commit([...marks, { kind: `note`, color, n, at: [quantize(p[0]), quantize(p[1])], text: `` }])
      setEditing(n)
      return
    }
    const at: Point = [quantize(p[0]), quantize(p[1])]
    const mark: AnnotationMark = tool === `pen` ? { kind: `pen`, color, points: [at] } : { kind: tool, color, from: at, to: at }
    drag.current = { kind: `draw`, mark, points: tool === `pen` ? [p] : undefined }
    setDraft(mark)
    event.currentTarget.setPointerCapture?.(event.pointerId)
  }

  const move = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.pointerType === `touch` && touches.current.has(event.pointerId)) {
      touches.current.set(event.pointerId, { x: event.clientX, y: event.clientY })
      const start = pinch.current
      if (start && touches.current.size === 2) {
        const [a, b] = [...touches.current.values()] as [{ x: number; y: number }, { x: number; y: number }]
        const scale = Math.min(4, Math.max(1, (start.scale * Math.hypot(a.x - b.x, a.y - b.y)) / Math.max(1, start.distance)))
        setView({ scale, x: start.x + (a.x + b.x) / 2 - start.cx, y: start.y + (a.y + b.y) / 2 - start.cy })
        return
      }
    }
    const current = drag.current
    if (!current) return
    if (current.kind === `pan`) {
      setView((v) => ({ ...v, x: current.ox + event.clientX - current.x, y: current.oy + event.clientY - current.y }))
      return
    }
    const p = pointAt(event.clientX, event.clientY)
    if (!p) return
    const at: Point = [quantize(p[0]), quantize(p[1])]
    if (current.mark.kind === `pen`) {
      current.points!.push(p)
      const next: AnnotationMark = { ...current.mark, points: current.points!.map((q): Point => [quantize(q[0]), quantize(q[1])]) }
      current.mark = next
      setDraft(next)
    } else if (current.mark.kind === `arrow` || current.mark.kind === `box`) {
      const next: AnnotationMark = { ...current.mark, to: at }
      current.mark = next
      setDraft(next)
    }
  }

  const end = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.pointerType === `touch`) {
      touches.current.delete(event.pointerId)
      if (touches.current.size < 2) pinch.current = null
    }
    const current = drag.current
    drag.current = null
    if (!current || current.kind !== `draw`) return
    setDraft(null)
    const mark = current.mark.kind === `pen` ? { ...current.mark, points: simplifyPoints(current.mark.points) } : current.mark
    if (!isDegenerate(mark)) commit([...marks, mark])
  }

  // Mod-wheel zooms (a native listener: React's wheel is passive).
  const stage = useRef<HTMLDivElement | null>(null)
  // The picture fitted into the stage (above the toolbar), never upscaled.
  const [stageBox, setStageBox] = useState<{ width: number; height: number } | null>(null)
  useLayoutEffect(() => {
    const node = stage.current
    if (!node) return
    const measure = () => setStageBox({ width: node.clientWidth, height: node.clientHeight })
    measure()
    if (typeof ResizeObserver === `undefined`) return
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    return () => observer.disconnect()
  }, [])
  useEffect(() => {
    const node = stage.current
    if (!node) return
    const onWheel = (event: WheelEvent) => {
      if (!(event.ctrlKey || event.metaKey)) return
      event.preventDefault()
      setView((v) => {
        const scale = Math.min(4, Math.max(1, v.scale * Math.exp(-event.deltaY / 300)))
        return scale === 1 ? { scale: 1, x: 0, y: 0 } : { ...v, scale }
      })
    }
    node.addEventListener(`wheel`, onWheel, { passive: false })
    return () => node.removeEventListener(`wheel`, onWheel)
  }, [])

  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      const field = event.target instanceof HTMLElement && /^(INPUT|TEXTAREA)$/.test(event.target.tagName)
      if (event.code === `Space` && !field) space.current = true
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === `z` && !field) {
        event.preventDefault()
        if (event.shiftKey) redo()
        else undo()
      }
    }
    const up = (event: KeyboardEvent) => {
      if (event.code === `Space`) space.current = false
    }
    window.addEventListener(`keydown`, down)
    window.addEventListener(`keyup`, up)
    return () => {
      window.removeEventListener(`keydown`, down)
      window.removeEventListener(`keyup`, up)
    }
  }, [])

  const cancel = () => (marks.length > 0 && !sameMarks(marks, target.marks ?? []) ? setConfirm(true) : onClose(false))

  const done = async () => {
    const out = finalMarks(marks)
    if (out.length === 0 || !natural) {
      onClose(false)
      return
    }
    setBusy(true)
    try {
      const picture = await loadImage(fullSize(src))
      const file = await flattenAnnotation(picture, natural, out, target.name ?? `annotated`)
      target.onDone({ file, marks: out, width: natural.width, height: natural.height })
      onClose(true)
    } catch {
      toast.error(ANNOTATION_COPY.flattenFailed)
    } finally {
      setBusy(false)
    }
  }

  const notes = marks.filter((m): m is Extract<AnnotationMark, { kind: `note` }> => m.kind === `note`)
  const editingNote = notes.find((note) => note.n === editing) ?? null
  const T = ANNOTATION_LAYOUT.toolbar
  const reserve = T.button + 2 * T.padding + T.bottom
  const fit = (() => {
    if (!natural || !stageBox) return null
    const room = { width: Math.max(1, stageBox.width - 48), height: Math.max(1, stageBox.height - reserve - 24) }
    const scale = Math.min(1, room.width / natural.width, room.height / natural.height)
    return { width: Math.round(natural.width * scale), height: Math.round(natural.height * scale) }
  })()

  return (
    <div
      ref={root}
      data-testid="annotator"
      className={cn(`dark flex h-full min-h-0 w-full flex-col bg-black/95 text-foreground`, className)}
      onKeyDown={(event) => {
        if (event.key === `Escape`) {
          event.preventDefault()
          event.stopPropagation()
          if (event.target instanceof HTMLInputElement) event.target.blur()
          else cancel()
        }
      }}
    >
      <div className="flex h-14 shrink-0 items-center gap-2 px-4">
        <span className="min-w-0 flex-1 truncate text-sm text-muted-foreground">{label}</span>
        <Button variant="ghost" size="sm" data-testid={ANNOTATION_TEST_IDS.cancel} onClick={cancel}>
          {ANNOTATION_COPY.cancel}
        </Button>
        <Button size="sm" data-testid={ANNOTATION_TEST_IDS.done} disabled={busy || finalMarks(marks).length === 0} onClick={() => void done()}>
          {ANNOTATION_COPY.addToAnswer}
        </Button>
      </div>
      <div className="flex min-h-0 flex-1">
        <div
          className="relative flex min-h-0 min-w-0 flex-1 touch-none items-center justify-center overflow-hidden select-none"
          onPointerDown={begin}
          onPointerMove={move}
          onPointerUp={end}
          onPointerCancel={end}
          ref={stage}
          style={{ cursor: tool === `note` ? `copy` : `crosshair`, paddingBottom: reserve }}
        >
          <div
            className="relative"
            style={{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.scale})`, transformOrigin: `center` }}
          >
            <img
              ref={img}
              src={src}
              alt={label}
              draggable={false}
              className="block max-w-none rounded-md object-contain"
              style={fit ? { width: fit.width, height: fit.height } : { maxWidth: 1, maxHeight: 1 }}
              onLoad={(event) => setNatural({ width: event.currentTarget.naturalWidth, height: event.currentTarget.naturalHeight })}
            />
            <canvas ref={overlay} aria-hidden className="pointer-events-none absolute inset-0 h-full w-full" />
          </div>
          {!wide && editingNote && (
            <div className="absolute inset-x-3 flex items-center gap-2.5 rounded-2xl border border-glass-stroke bg-glass-card-opaque px-3 py-2" style={{ bottom: T.button + 2 * T.padding + T.bottom + 12 }} onPointerDown={(event) => event.stopPropagation()}>
              <NoteInput note={editingNote} autoFocus onText={setNoteText} onDelete={deleteNote} />
            </div>
          )}
          <Toolbar
            tool={tool}
            color={color}
            canUndo={history.undo.length > 0}
            canRedo={history.redo.length > 0}
            onTool={setTool}
            onColor={setColor}
            onUndo={undo}
            onRedo={redo}
          />
        </div>
        {wide && (
          <aside data-testid={ANNOTATION_TEST_IDS.notes} className="flex shrink-0 flex-col gap-2 overflow-y-auto py-2 pr-4" style={{ width: ANNOTATION_LAYOUT.notesWidth }}>
            <div className="text-xs font-semibold text-muted-foreground">{ANNOTATION_COPY.notes}</div>
            {notes.map((note) => (
              <div key={note.n} className="flex items-center gap-2.5 rounded-lg bg-muted/60 px-2.5 py-2">
                <NoteInput note={note} autoFocus={note.n === editing} onText={setNoteText} onDelete={deleteNote} />
              </div>
            ))}
          </aside>
        )}
      </div>
      <Prompt
        open={confirm}
        onOpenChange={setConfirm}
        title={ANNOTATION_COPY.discardTitle}
        actions={[
          { label: ANNOTATION_COPY.keep, role: `cancel` },
          { label: ANNOTATION_COPY.discard, role: `destructive`, onSelect: () => onClose(false) },
        ]}
      />
    </div>
  )
}

function sameMarks(a: readonly AnnotationMark[], b: readonly AnnotationMark[]): boolean {
  return JSON.stringify(a) === JSON.stringify(b)
}

/** A note's pin in its swatch (the notes list, the note row, a closed card). */
export function NotePin({ n, color, size = 20 }: { n: number; color: string; size?: number }) {
  const s = swatch(color)
  return (
    <span
      aria-hidden
      className="inline-flex shrink-0 items-center justify-center rounded-full text-caption font-semibold"
      style={{ width: size, height: size, background: s.hex, color: s.on, boxShadow: `0 0 0 1.5px #fff` }}
    >
      {n}
    </span>
  )
}

function NoteInput({
  note,
  autoFocus,
  onText,
  onDelete,
}: {
  note: Extract<AnnotationMark, { kind: `note` }>
  autoFocus?: boolean
  onText: (n: number, text: string) => void
  onDelete: (n: number) => void
}) {
  return (
    <>
      <NotePin n={note.n} color={note.color} />
      <input
        data-testid={ANNOTATION_TEST_IDS.note}
        className="min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-muted-foreground"
        placeholder={ANNOTATION_COPY.notePlaceholder}
        value={note.text}
        maxLength={ANNOTATION_LIMITS.maxNoteChars}
        autoFocus={autoFocus}
        onChange={(event) => onText(note.n, event.target.value)}
        onKeyDown={(event) => {
          if (event.key === `Enter`) event.currentTarget.blur()
        }}
      />
      <button type="button" className="shrink-0 text-xs text-muted-foreground hover:text-foreground" onClick={() => onDelete(note.n)}>
        {ANNOTATION_COPY.deleteNote}
      </button>
    </>
  )
}

function Toolbar({
  tool,
  color,
  canUndo,
  canRedo,
  onTool,
  onColor,
  onUndo,
  onRedo,
}: {
  tool: AnnotationTool
  color: string
  canUndo: boolean
  canRedo: boolean
  onTool: (tool: AnnotationTool) => void
  onColor: (color: string) => void
  onUndo: () => void
  onRedo: () => void
}) {
  const T = ANNOTATION_LAYOUT.toolbar
  const divider = <span aria-hidden className="mx-1 h-5 w-px bg-border" />
  const icon = (key: string, label: string, testId: string, active: boolean, disabled: boolean, onClick: () => void, Icon: ReturnType<typeof conceptIcon>) => (
    <button
      key={key}
      type="button"
      aria-label={label}
      title={label}
      aria-pressed={active || undefined}
      data-testid={testId}
      disabled={disabled}
      onClick={onClick}
      className={cn(
        `inline-flex items-center justify-center rounded-lg text-foreground/80 outline-none hover:bg-muted focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:opacity-40`,
        active && `bg-accent text-foreground`
      )}
      style={{ width: T.button, height: T.button }}
    >
      <Icon className="size-[18px]" />
    </button>
  )
  return (
    <div
      data-testid={ANNOTATION_TEST_IDS.toolbar}
      className="absolute left-1/2 flex -translate-x-1/2 items-center border border-glass-stroke bg-glass-card-opaque"
      style={{ bottom: T.bottom, padding: T.padding, gap: T.gap, borderRadius: T.radius }}
      onPointerDown={(event) => event.stopPropagation()}
    >
      {ANNOTATION_TOOLS.map((t) => icon(t, ANNOTATION_COPY.tools[t], ANNOTATION_TEST_IDS.tool, tool === t, false, () => onTool(t), TOOL_ICONS[t]))}
      {divider}
      {ANNOTATION_SWATCHES.map((s) => (
        <button
          key={s.name}
          type="button"
          aria-label={s.name}
          aria-pressed={color === s.name || undefined}
          data-testid={ANNOTATION_TEST_IDS.swatch}
          onClick={() => onColor(s.name)}
          className="inline-flex items-center justify-center rounded-lg outline-none hover:bg-muted"
          style={{ width: T.button, height: T.button }}
        >
          <span
            className="rounded-full"
            style={{
              width: T.swatch,
              height: T.swatch,
              background: s.hex,
              boxShadow: color === s.name ? `0 0 0 ${T.swatchRing}px var(--background), 0 0 0 ${2 * T.swatchRing}px var(--foreground)` : undefined,
            }}
          />
        </button>
      ))}
      {divider}
      {icon(`undo`, ANNOTATION_COPY.undo, ANNOTATION_TEST_IDS.undo, false, !canUndo, onUndo, UndoIcon)}
      {icon(`redo`, ANNOTATION_COPY.redo, ANNOTATION_TEST_IDS.redo, false, !canRedo, onRedo, RedoIcon)}
    </div>
  )
}

/** A closed card's annotated picture: its notes beside the thumbnail. */
export function AnnotationNotes({ marks }: { marks: readonly AnnotationMark[] }) {
  const notes = marks.filter((m): m is Extract<AnnotationMark, { kind: `note` }> => m.kind === `note`)
  if (notes.length === 0) return null
  return (
    <div className="flex min-w-0 flex-col gap-1 text-caption leading-snug">
      {notes.map((note) => (
        <div key={note.n} className="flex min-w-0 items-baseline gap-1.5">
          <span className="font-semibold" style={{ color: swatch(note.color).hex }}>
            {note.n}
          </span>
          <span className="min-w-0 break-words">{note.text}</span>
        </div>
      ))}
    </div>
  )
}

/** #EXP-2740: who may annotate a picture shown inside a card (the band's
 *  decision card, the plan page): absent = no Annotate anywhere below. */
export interface AnnotateHost {
  targetFor: (src: string) => AnnotateTarget | null
}
const AnnotateHostContext = createContext<AnnotateHost | null>(null)

export function AnnotateHostProvider({ value, children }: { value: AnnotateHost | null; children: ReactNode }) {
  return <AnnotateHostContext.Provider value={value}>{children}</AnnotateHostContext.Provider>
}

/** The annotate target of a picture rendered under a card (null = none). */
export function useAnnotateTarget(src: string | null | undefined): AnnotateTarget | null {
  const host = useContext(AnnotateHostContext)
  return host && src ? host.targetFor(src) : null
}

/** The attachment a `/api/attachments/<id>` picture names (null = another source). */
export function annotationSourceId(src: string): string | null {
  const match = /\/api\/attachments\/([0-9a-fA-F-]{36})(?:[/?#]|$)/.exec(src)
  return match ? match[1]!.toLowerCase() : null
}
