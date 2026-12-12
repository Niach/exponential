import { ANNOTATION_SPECIMEN, type AnnotationMark, type AnnotationTool } from "@exp/domain-contract/annotation"
import { Annotator } from "./annotator"
import { cn } from "./cn"
import { useSpecimenAttachmentSrc } from "./specimen-samples"

// #EXP-2740: THE annotate mode's specimen (annotation.json `specimen`), wide
// and phone, for the `annotate` view's DEV-ONLY capture. The picture = the
// committed plan sample (specimen-samples.ts), never fetched.

export function AnnotateSpecimen({ size = `wide` }: { size?: `wide` | `phone` }) {
  const wide = size === `wide`
  const src = useSpecimenAttachmentSrc()(ANNOTATION_SPECIMEN.attachment)
  return (
    <div
      data-testid="annotate-specimen"
      className={cn(`relative overflow-hidden`, wide ? `rounded-3xl border border-glass-stroke-card` : `-mx-4 -mt-4`)}
      style={wide ? { width: 1280, height: 720, maxWidth: `100%` } : { width: `calc(100% + 2rem)`, height: `100dvh` }}
    >
      <Annotator
        src={src}
        label={ANNOTATION_SPECIMEN.label}
        target={{ marks: ANNOTATION_SPECIMEN.marks as AnnotationMark[], onDone: () => {} }}
        onClose={() => {}}
        initialTool={ANNOTATION_SPECIMEN.tool as AnnotationTool}
        initialColor={ANNOTATION_SPECIMEN.color}
        initialEditing={wide ? null : ANNOTATION_SPECIMEN.editing}
      />
    </div>
  )
}
