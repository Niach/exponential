import { createContext, useContext, useRef, type ReactNode } from "react"
import { DECISION_CARD_COPY, DECISION_CARD_TEST_IDS } from "@exp/domain-contract/decision-card"
import { ATTACHMENT_REJECTED_TOAST, dropAttachment, stageAttachments, type ComposerAttachmentKind } from "@exp/domain-contract/composer-attachments"
import { ANSWER_ATTACHMENT_CAPS, PLAN_CARD_COPY } from "@exp/domain-contract/plan-card"
import { AttachmentFileTile, AttachmentThumb } from "./attachment-thumb"
import { Button } from "./button"
import { cn } from "./cn"
import { conceptIcon } from "./icons.generated"
import { toast } from "./toast"
import { ANNOTATION_LAYOUT, ANNOTATION_TEST_IDS, type AnnotationMark, type AnnotationSource } from "@exp/domain-contract/annotation"
import { AnnotateIcon, AnnotationNotes } from "./annotator"

// #EXP-2324 (decision-card.json ATTACH, plan-card.json ANSWER ATTACHMENTS):
// an answer's pictures and files, staged exactly like THE composer's
// (composer-attachments.json): ONE strip per card, `[Image #N]` markers at
// the caret of the field they came from, the X renumbering every field.
// The host classifies a file (its upload caps) and uploads the strip when
// the decision goes out (`files` on the decision).

export interface DecisionAttachment {
  kind: ComposerAttachmentKind
  file: File
  /** The preview object URL, also the strip's key. */
  url: string
  /** #EXP-2740 (annotation.json): a drawing on `source` (this file = its
   *  flattened PNG); pressing the thumbnail reopens it with its marks. */
  annotation?: DecisionAnnotation
}

/** #EXP-2740: a staged drawing: its source picture (`src` = where it loads
 *  from on this client) and its marks in the source's pixels. */
export interface DecisionAnnotation {
  source: AnnotationSource
  src: string
  width: number
  height: number
  marks: AnnotationMark[]
}

export interface DecisionAttachHost {
  /** `image` / `file` under the upload caps, null = refused. */
  classify: (file: File) => ComposerAttachmentKind | null
  /** The preview URL (tests inject one). */
  createUrl?: (file: File) => string
}

const DecisionAttachContext = createContext<DecisionAttachHost | null>(null)

/** The host that lets the band's card and the plan page take attachments
 *  (absent = no attach affordances: specimens, read-only hosts). */
export function DecisionAttachProvider({ value, children }: { value: DecisionAttachHost; children: ReactNode }) {
  return <DecisionAttachContext.Provider value={value}>{children}</DecisionAttachContext.Provider>
}

export function useDecisionAttachHost(): DecisionAttachHost | null {
  return useContext(DecisionAttachContext)
}

/** Stage `files` into `strip`, the markers into `text` at `caret`. Null =
 *  nothing joined (the refusals toasted). */
export function stageDecisionFiles(
  host: DecisionAttachHost,
  strip: readonly DecisionAttachment[],
  files: readonly File[],
  text: string,
  caret: number
): { attachments: DecisionAttachment[]; text: string; caret: number } | null {
  if (files.length === 0) return null
  const kinds = files.map((file) => host.classify(file) ?? (`rejected` as const))
  // #EXP-2900: an answer keeps its own caps (four pictures, four files) inside
  // the composers' shared one; going over says the server's own copy.
  const staged = stageAttachments({ strip: strip.map((entry) => entry.kind), add: kinds, text, caret, kindCaps: ANSWER_ATTACHMENT_CAPS })
  if (staged.rejected > 0) toast.error(ATTACHMENT_REJECTED_TOAST)
  if (staged.overflow + staged.fileOverflow > 0) toast.error(PLAN_CARD_COPY.answerAttachmentsLimit)
  const createUrl = host.createUrl ?? ((file: File) => URL.createObjectURL(file))
  const taking = files.flatMap((file, index) =>
    staged.taken[index] ? [{ kind: kinds[index] as ComposerAttachmentKind, file, url: createUrl(file) }] : []
  )
  if (taking.length === 0) return null
  return { attachments: [...strip, ...taking], text: staged.text, caret: staged.caret }
}

/** The strip without `url`, and every field's text with that image's
 *  markers gone and the higher ones renumbered. */
export function dropDecisionFile(
  strip: readonly DecisionAttachment[],
  url: string,
  texts: Record<string, string>
): { attachments: DecisionAttachment[]; texts: Record<string, string> } | null {
  const at = strip.findIndex((entry) => entry.url === url)
  if (at < 0) return null
  const kinds = strip.map((entry) => entry.kind)
  const next: Record<string, string> = {}
  for (const [key, text] of Object.entries(texts)) {
    next[key] = dropAttachment({ strip: kinds, at, text, caret: text.length }).text
  }
  return { attachments: strip.filter((entry) => entry.url !== url), texts: next }
}

const AttachIcon = conceptIcon(`ui-attach`)

/** The field's trailing paperclip: opens the picker (several at once). */
export function DecisionAttachButton({ onFiles, disabled }: { onFiles: (files: File[]) => void; disabled?: boolean }) {
  const input = useRef<HTMLInputElement>(null)
  return (
    <>
      <Button
        type="button"
        variant="ghost"
        size="icon-xs"
        aria-label={DECISION_CARD_COPY.attach}
        title={DECISION_CARD_COPY.attach}
        data-testid={DECISION_CARD_TEST_IDS.attach}
        disabled={disabled}
        // Keep the field's caret: the marker lands where the person was.
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => input.current?.click()}
      >
        <AttachIcon className="size-3.5 text-muted-foreground" />
      </Button>
      <input
        ref={input}
        type="file"
        multiple
        hidden
        onChange={(event) => {
          const files = Array.from(event.target.files ?? [])
          event.target.value = ``
          if (files.length > 0) onFiles(files)
        }}
      />
    </>
  )
}

/** THE composer strip: image thumbnails and file tiles, each with its X
 *  (absent `onRemove` = read-only). */
export function DecisionAttachmentStrip({
  entries,
  onRemove,
  onOpen,
  disabled,
  className,
}: {
  entries: readonly {
    key: string
    kind: ComposerAttachmentKind
    src: string | null
    name: string
    /** #EXP-2740: an annotated picture wears the badge; a closed card lists its notes beside it. */
    annotated?: boolean
    notes?: readonly AnnotationMark[]
  }[]
  onRemove?: (key: string) => void
  onOpen?: (key: string) => void
  disabled?: boolean
  className?: string
}) {
  if (entries.length === 0) return null
  return (
    <div data-testid={DECISION_CARD_TEST_IDS.attachments} className={cn(`flex flex-wrap items-center gap-2 pt-1.5`, className)}>
      {entries.map((entry) =>
        entry.kind === `image` && entry.src ? (
          <span key={entry.key} className="flex items-start gap-2">
            <span className="relative inline-flex">
              <AttachmentThumb
                src={entry.src}
                alt={entry.name}
                removeLabel={onRemove ? `Remove image` : undefined}
                onRemove={onRemove ? () => onRemove(entry.key) : undefined}
                onOpen={onOpen ? () => onOpen(entry.key) : undefined}
                disabled={disabled}
              />
              {entry.annotated && (
                <span
                  data-testid={ANNOTATION_TEST_IDS.badge}
                  aria-hidden
                  className="pointer-events-none absolute bottom-1 left-1 inline-flex items-center justify-center rounded-md bg-black/70 text-white"
                  style={{ width: ANNOTATION_LAYOUT.badge, height: ANNOTATION_LAYOUT.badge }}
                >
                  <AnnotateIcon className="size-3" />
                </span>
              )}
            </span>
            {entry.notes && entry.notes.length > 0 && <AnnotationNotes marks={entry.notes} />}
          </span>
        ) : (
          <AttachmentFileTile
            key={entry.key}
            name={entry.name}
            removeLabel={onRemove ? `Remove ${entry.name}` : undefined}
            onRemove={onRemove ? () => onRemove(entry.key) : undefined}
            disabled={disabled}
          />
        )
      )}
    </div>
  )
}
