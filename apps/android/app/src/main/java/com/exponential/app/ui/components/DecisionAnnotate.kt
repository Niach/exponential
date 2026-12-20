package com.exponential.app.ui.components

import android.net.Uri
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import com.exponential.app.domain.Annotation
import com.exponential.app.domain.ComposerAttachments
import com.exponential.app.domain.PendingAttachment
import com.exponential.app.domain.PlanCard
import com.exponential.app.domain.PlanPage
import com.exponential.app.ui.markdown.LocalMarkdownImageClick
import com.exponential.app.ui.markdown.attachmentIdFromUrl
import com.exponential.app.ui.work.AnnotateResult
import com.exponential.app.ui.work.AnnotateTarget
import com.exponential.app.ui.work.PictureViewer
import com.exponential.app.ui.work.PictureViewerItem
import com.exponential.app.ui.work.PictureViewerSet
import kotlinx.serialization.json.JsonArray

// #EXP-2740 (annotation.json) ×Android: a drawing on one of a WAITING card's
// pictures joins the card's ONE strip (its draft, shared by the band card and
// the plan page) as its flattened PNG, an ANNOTATED entry (the badge; a press
// reopens it in annotate mode with its marks); the same source again
// replaces that entry in place. The decision uploads the strip as before and
// sends `annotations` with the uploaded ids.

/** A staged drawing: its source picture ([src] = where it loads from here)
 *  and its marks; [width] × [height] = the source's pixels. */
data class DecisionAnnotation(
    val source: Annotation.Source,
    val src: String,
    val width: Int,
    val height: Int,
    val marks: List<Annotation.Mark>,
)

/** Stages [result] (the flattened PNG of [annotation]): replaces the entry of
 *  the same source in place, else stages like a pick (the composer's caps and
 *  toasts) with its `[Image #N]` marker at the END of [field] (null = none). */
internal fun DecisionDraft.stageAnnotated(result: AnnotateResult, annotation: DecisionAnnotation, field: String?, toast: (String) -> Unit) {
    val png = PendingAttachment(
        uri = Uri.parse("annotation:${java.util.UUID.randomUUID()}"),
        bytes = result.png,
        filename = "${result.name}.png",
        contentType = "image/png",
        isImage = true,
    )
    val at = attachments.indexOfFirst { annotated[it.key]?.source?.attachmentId == annotation.source.attachmentId }
    if (at >= 0) {
        annotated.remove(attachments[at].key)
        attachments[at] = png
        annotated[png.key] = annotation
        return
    }
    val text = field?.let { fields[it] }?.text.orEmpty()
    val kind = ComposerAttachments.classify(true, result.png.size.toLong())
    val staged = ComposerAttachments.stage(stripKinds(), listOf(kind), text, text.length, PlanCard.AnswerAttachmentCaps.STAGE)
    PlanCard.AnswerAttachmentCaps.toasts(staged).forEach(toast)
    if (staged.taken.firstOrNull() != true) return
    attachments += png
    annotated[png.key] = annotation
    if (field != null && staged.text != text) fields[field] = TextFieldValue(staged.text, TextRange(staged.caret))
}

/** The strip's drawings as the decision's `annotations` (uploaded entries only), null = none. */
internal fun DecisionDraft.annotationsJson(): JsonArray? {
    val items = attachments.mapNotNull { entry ->
        val drawing = annotated[entry.key] ?: return@mapNotNull null
        val id = entry.uploadedId ?: return@mapNotNull null
        Annotation.Item(id, drawing.source, drawing.width.toDouble(), drawing.height.toDouble(), drawing.marks)
    }
    return items.takeIf { it.isNotEmpty() }?.let(Annotation::itemsJson)
}

/** The annotate target of a card picture at [src] (null = not an attachment). */
internal fun DecisionDraft.annotateTarget(src: String, label: String?, field: () -> String?, toast: (String) -> Unit): AnnotateTarget? {
    val id = attachmentIdFromUrl(src) ?: return null
    val staged = annotated.values.firstOrNull { it.source.attachmentId == id }
    return AnnotateTarget(marks = staged?.marks, name = "annotated-${label ?: id.take(8)}") { result ->
        stageAnnotated(result, DecisionAnnotation(Annotation.Source(id, label), src, result.width, result.height, result.marks), field(), toast)
    }
}

/** Opens THE viewer from inside a card (its strip's thumbnails). */
internal val LocalDecisionViewer = staticCompositionLocalOf<((PictureViewerSet) -> Unit)?> { null }

/** The card's pictures in document order: the page groups' loaded ones, then the pages' inline ones. */
internal fun decisionPictures(model: DecisionModel): List<PlanPage.Picture> {
    val inline = PlanPage.pictures(
        model.pages.flatMap { listOfNotNull(it.text, it.question?.prompt) }.joinToString("\n\n"),
    )
    return (model.pages.flatMap { it.pictures }.filterNot { it.src.startsWith(PlanCard.UPLOAD_SCHEME) } + inline).distinctBy { it.src }
}

/**
 * THE picture host of a card (the band card, the plan page): a press on any
 * of its pictures opens THE viewer over every card picture; while the card
 * waits each attachment picture carries its annotate target. [stepField] =
 * the current step's text field (an annotated entry's marker goes there).
 */
@Composable
internal fun DecisionPictureHost(
    model: DecisionModel,
    draft: DecisionDraft,
    stepField: () -> String?,
    content: @Composable () -> Unit,
) {
    val toaster = LocalOverlayToaster.current
    val specimen = LocalSpecimenPicture.current
    var opened by remember { mutableStateOf<PictureViewerSet?>(null) }
    val live = !model.answered
    // A page group's alt IS its `pictures` label; an inline picture has none.
    val labels = remember(model) { model.pages.flatMap { it.pictures }.associate { it.src to it.alt } }
    val items = decisionPictures(model).map { picture ->
        PictureViewerItem(
            id = attachmentIdFromUrl(picture.src) ?: picture.src,
            src = picture.src,
            label = picture.alt,
            bytes = specimen?.invoke(picture.src) as? ByteArray,
            annotate = if (live) draft.annotateTarget(picture.src, labels[picture.src], stepField) { toaster?.error(it) } else null,
        )
    }
    val openPicture: (String) -> Unit = { src ->
        val at = items.indexOfFirst { it.src == src }
        opened = if (at >= 0) {
            PictureViewerSet(items, at)
        } else {
            // A picture outside the card's own (an answer's): viewed alone.
            PictureViewerSet(listOf(PictureViewerItem(attachmentIdFromUrl(src) ?: src, src, "", bytes = specimen?.invoke(src) as? ByteArray)))
        }
    }
    CompositionLocalProvider(
        LocalMarkdownImageClick provides openPicture,
        LocalDecisionViewer provides { opened = it },
    ) {
        content()
    }
    opened?.let { set -> PictureViewer(items = set.items, start = set.start, onClose = { opened = null }) }
}

/** A strip entry pressed: a drawing reopens in annotate mode with its marks; a plain picture opens the viewer. */
internal fun DecisionDraft.stripViewer(index: Int, stepField: () -> String?, toast: (String) -> Unit): PictureViewerSet? {
    val entry = attachments.getOrNull(index)?.takeIf { it.isImage } ?: return null
    val drawing = annotated[entry.key]
    if (drawing != null) {
        val target = AnnotateTarget(marks = drawing.marks, name = entry.filename.removeSuffix(".png"), start = true) { result ->
            stageAnnotated(result, drawing.copy(width = result.width, height = result.height, marks = result.marks), stepField(), toast)
        }
        return PictureViewerSet(listOf(PictureViewerItem(drawing.source.attachmentId, drawing.src, entry.filename, annotate = target)))
    }
    return PictureViewerSet(listOf(PictureViewerItem(entry.key, entry.uri.toString(), entry.filename, bytes = entry.bytes)))
}
