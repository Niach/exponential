package com.exponential.app.ui.components

import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.padding
import com.exponential.app.data.api.IssueImagesApi
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.domain.ComposerAttachments
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.INLINE_IMAGE_CONTENT_TYPES
import com.exponential.app.domain.PendingAttachment
import com.exponential.app.domain.PlanCard
import com.exponential.app.domain.SteerFile
import com.exponential.app.domain.canonicalContentType
import com.exponential.app.ui.agent.ComposerAttachMenu
import com.exponential.app.ui.agent.ComposerAttachPicker
import com.exponential.app.ui.agent.ComposerPick
import com.exponential.app.ui.agent.rememberComposerAttachPicker
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.markdown.LocalMarkdownImageClick
import com.exponential.app.ui.session.SteerFileRows
import com.exponential.app.ui.theme.DesignTokens
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import kotlinx.coroutines.CancellationException

// #EXP-2324 (decision-card.json ATTACH, plan-card.json ANSWER ATTACHMENTS):
// an answer's pictures and files ×Android. Every answer text field of a
// waiting card (a question's free text, a plan question's `Other…` row,
// Review's notes) carries THE composer's paperclip (its Camera | Photos |
// File menu); a file drag over the card paints the composer's drop look and
// stages like a pick. ONE strip per card (part of the card's draft, shared
// by the band card and the plan page): composer-attachments `stage` (caps,
// toasts, `[Image #N]` at the caret of the field it was picked into), its X
// = `drop` over EVERY field. The decision uploads the strip (the steer
// composer's session route) and sends the ids as `attachmentIds`.

/** The strip's kinds, in strip order. */
internal fun DecisionDraft.stripKinds(): List<ComposerAttachments.Kind> =
    attachments.map { if (it.isImage) ComposerAttachments.Kind.Image else ComposerAttachments.Kind.File }

/** Stages ONE read pick onto the card's strip: the composer's caps and
 *  toasts; an image's marker lands at the caret of [target] (null = none). */
internal fun DecisionDraft.stage(pick: ComposerPick, target: String?, toast: (String) -> Unit) {
    when (pick) {
        is ComposerPick.Refused -> toast(pick.message)
        is ComposerPick.Read -> {
            val contentType = canonicalContentType(pick.mime)
            val isImage = contentType in INLINE_IMAGE_CONTENT_TYPES
            val kind = ComposerAttachments.classify(isImage, pick.bytes.size.toLong())
            val field = target?.let { fields[it] } ?: TextFieldValue("")
            val staged = ComposerAttachments.stage(stripKinds(), listOf(kind), field.text, field.selection.end, PlanCard.AnswerAttachmentCaps.STAGE)
            PlanCard.AnswerAttachmentCaps.toasts(staged).forEach(toast)
            if (staged.taken.firstOrNull() != true) return
            attachments += PendingAttachment(pick.uri, pick.bytes, pick.filename, contentType, isImage = isImage)
            if (target != null && staged.text != field.text) {
                fields[target] = TextFieldValue(staged.text, TextRange(staged.caret))
            }
        }
    }
}

/** The strip's X: [DecisionCard.dropAttachment] over every field. */
internal fun DecisionDraft.removeAttachment(index: Int) {
    if (index !in attachments.indices) return
    val placed = fields.mapValues { (_, v) -> ComposerAttachments.Placed(v.text, v.selection.end) }
    val dropped = DecisionCard.dropAttachment(stripKinds(), index, placed)
    dropped.fields.forEach { (key, field) ->
        val before = fields[key]
        if (before == null || before.text != field.text) fields[key] = TextFieldValue(field.text, TextRange(field.caret))
    }
    annotated.remove(attachments[index].key)
    attachments.removeAt(index)
}

/**
 * The card's attach host: THE composer's picker (camera results outlive a
 * fold, so it lives with the card) and the drop target. [pickInto] = the
 * field a paperclip opened the menu from; a drop goes to [dropField] (the
 * current step's field).
 */
@Stable
internal class DecisionAttach(
    val picker: ComposerAttachPicker,
    val drop: ComposerDrop?,
    private val draft: DecisionDraft,
) {
    /** The paperclip whose menu is open (its field key). */
    fun open(field: String) {
        draft.target = field
        picker.open = true
    }

    fun menuAt(field: String): Boolean = picker.open && draft.target == field
}

@Composable
internal fun rememberDecisionAttach(draft: DecisionDraft, enabled: Boolean, dropField: () -> String?): DecisionAttach {
    val toaster = LocalOverlayToaster.current
    val picker = rememberComposerAttachPicker { pick -> draft.stage(pick, draft.target) { toaster?.error(it) } }
    val drop = rememberComposerDrop(
        if (enabled) {
            { uris ->
                draft.target = dropField()
                picker.drop(uris)
            }
        } else {
            null
        },
    )
    return remember(picker, drop, draft) { DecisionAttach(picker, drop, draft) }
}

/** THE composer's strip, between the card's body and its footer; drawn only
 *  while it holds something. */
@Composable
internal fun DecisionAttachmentStrip(draft: DecisionDraft, enabled: Boolean) {
    if (draft.attachments.isEmpty()) return
    // #EXP-2740: a drawing wears the badge; a press reopens it (a plain picture: the viewer).
    val open = LocalDecisionViewer.current
    val toaster = LocalOverlayToaster.current
    PendingAttachmentStrip(
        items = draft.attachments.toList(),
        enabled = enabled,
        onRemove = { draft.removeAttachment(it) },
        modifier = Modifier.testTag(DecisionCard.TestIds.ATTACHMENTS),
        badged = { draft.annotated.containsKey(draft.attachments.getOrNull(it)?.key) },
        onOpen = open?.let { show -> { index -> draft.stripViewer(index, { null }) { toaster?.error(it) }?.let(show) } },
    )
}

/** A closed card's `answerAttachments`, read-only: THE strip's tiles
 *  (web `AnsweredAttachments`), no X: the images as thumbnails (a press
 *  opens the lightbox, a long press the image menu), then the files as a
 *  message's file tiles (a press opens the file). */
@Composable
internal fun AnswerAttachmentsView(
    attachments: List<PlanCard.AnswerAttachment>,
    modifier: Modifier = Modifier,
    /** #EXP-2740: the answer's drawings: their pictures lead, badged, their notes beside. */
    annotations: List<com.exponential.app.domain.Annotation.Item> = emptyList(),
) {
    if (attachments.isEmpty()) return
    val drawn = attachments.filter { a -> a.image && annotations.any { it.attachmentId == a.id } }
    if (drawn.isNotEmpty()) {
        androidx.compose.foundation.layout.Column(
            modifier.testTag(com.exponential.app.domain.Annotation.TestIds.CLOSED),
            verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(6.dp),
        ) {
            drawn.forEach { image -> AnnotatedAnswerRow(image, annotations.first { it.attachmentId == image.id }) }
            AnswerAttachmentsView(attachments - drawn.toSet())
        }
        return
    }
    val images = attachments.filter { it.image }
    val files = attachments.filter { !it.image }
    val context = LocalContext.current
    val onImage = LocalMarkdownImageClick.current
    SteerFileRows(
        files = files.map { SteerFile(it.id, it.name) },
        modifier = modifier.testTag(DecisionCard.TestIds.ATTACHMENTS),
        leading = {
            images.forEach { image ->
                val src = "/api/attachments/${image.id}"
                var loaded by remember(image.id) { mutableStateOf(false) }
                val bytes = remember(image.id) { attachmentImageBytes(context, image.id) }
                ImageActionsBox(
                    bytes = if (loaded) bytes else null,
                    modifier = Modifier.size(AttachmentTileSize).clip(AttachmentTileShape),
                    name = image.name,
                    onClick = onImage?.let { press -> { press(src) } },
                ) {
                    AsyncImage(
                        model = src,
                        contentDescription = image.name,
                        contentScale = ContentScale.Crop,
                        onState = { loaded = it is AsyncImagePainter.State.Success },
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
        },
    )
}

@EntryPoint
@InstallIn(SingletonComponent::class)
internal interface DecisionUploadEntryPoint {
    fun authRepository(): AuthRepository
    fun issueImagesApi(): IssueImagesApi
}

/**
 * Uploads the strip against [sessionId] (the steer composer's session
 * route), stamping each landed id on the draft so a retry uploads only the
 * rest; the decision's `attachmentIds` (images first), or the failure
 * message ([thing] = "plan" | "question").
 */
internal suspend fun DecisionDraft.uploadAttachments(
    context: Context,
    sessionId: String,
    thing: String,
    /** #EXP-2782: the card's screen's server (null = the default). */
    screenAccount: String? = null,
): Result<List<String>?> {
    if (attachments.isEmpty()) return Result.success(null)
    val fallback = "Couldn't answer the $thing"
    return try {
        val entry = EntryPointAccessors.fromApplication(context.applicationContext, DecisionUploadEntryPoint::class.java)
        val accountId = screenAccount ?: entry.authRepository().defaultAccountId.value ?: return Result.failure(IllegalStateException(fallback))
        val api = entry.issueImagesApi()
        for (item in attachments.toList()) {
            if (item.uploadedId != null) continue
            val uploaded = api.uploadSessionImage(accountId, sessionId, item.bytes, item.filename, item.contentType)
            val at = attachments.indexOfFirst { it.key == item.key }
            if (at >= 0) attachments[at] = item.copy(uploadedId = uploaded.id, uploadedName = uploaded.filename)
        }
        val kinds = attachments.mapNotNull { a ->
            a.uploadedId?.let { (if (a.isImage) ComposerAttachments.Kind.Image else ComposerAttachments.Kind.File) to it }
        }
        Result.success(DecisionCard.attachmentIds(kinds))
    } catch (cancel: CancellationException) {
        throw cancel
    } catch (t: Throwable) {
        Result.failure(IllegalStateException(trpcErrorMessage(t, fallback)))
    }
}

/** #EXP-2740 CLOSED CARD: an annotated answer picture (THE answer thumbnail,
 *  its badge) beside its notes (`n` in its swatch colour + the text, 2xs). */
@Composable
private fun AnnotatedAnswerRow(image: PlanCard.AnswerAttachment, drawing: com.exponential.app.domain.Annotation.Item) {
    val context = LocalContext.current
    val onImage = LocalMarkdownImageClick.current
    val src = "/api/attachments/${image.id}"
    var loaded by remember(image.id) { mutableStateOf(false) }
    val bytes = remember(image.id) { attachmentImageBytes(context, image.id) }
    androidx.compose.foundation.layout.Row(horizontalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(8.dp)) {
        Box {
            ImageActionsBox(
                bytes = if (loaded) bytes else null,
                modifier = Modifier.size(AttachmentTileSize).clip(AttachmentTileShape),
                name = image.name,
                onClick = onImage?.let { press -> { press(src) } },
            ) {
                AsyncImage(
                    model = LocalSpecimenPicture.current?.invoke(src) ?: src,
                    contentDescription = image.name,
                    contentScale = ContentScale.Crop,
                    onState = { loaded = it is AsyncImagePainter.State.Success },
                    modifier = Modifier.fillMaxSize(),
                )
            }
            AnnotatedBadge(Modifier.align(Alignment.BottomStart))
        }
        AnnotationNotes(drawing.marks, Modifier.weight(1f, fill = false))
    }
}

/** The ANNOTATED badge: a `layout.badge` px dark chip with the annotate glyph, bottom-left of a thumbnail. */
@Composable
internal fun AnnotatedBadge(modifier: Modifier = Modifier) {
    Box(
        modifier
            .padding(4.dp)
            .size(com.exponential.app.domain.Annotation.Layout.BADGE.dp)
            .clip(RoundedCornerShape(6.dp))
            .background(androidx.compose.ui.graphics.Color.Black.copy(alpha = 0.7f))
            .testTag(com.exponential.app.domain.Annotation.TestIds.BADGE),
        contentAlignment = Alignment.Center,
    ) {
        Icon(ExpIcons.annotate, contentDescription = null, tint = androidx.compose.ui.graphics.Color.White, modifier = Modifier.size(12.dp))
    }
}

/** A drawing's notes: `n` in its swatch colour + the text (2xs). */
@Composable
internal fun AnnotationNotes(marks: List<com.exponential.app.domain.Annotation.Mark>, modifier: Modifier = Modifier) {
    val notes = marks.filterIsInstance<com.exponential.app.domain.Annotation.Mark.Note>()
    if (notes.isEmpty()) return
    androidx.compose.foundation.layout.Column(modifier, verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(4.dp)) {
        notes.forEach { note ->
            androidx.compose.foundation.layout.Row(horizontalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(6.dp)) {
                androidx.compose.material3.Text(
                    note.n.toString(),
                    style = androidx.compose.material3.MaterialTheme.typography.labelSmall.copy(
                        fontSize = 11.sp,
                        fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
                    ),
                    color = androidx.compose.ui.graphics.Color(com.exponential.app.domain.Annotation.swatch(note.color).argb),
                )
                androidx.compose.material3.Text(
                    note.text,
                    style = androidx.compose.material3.MaterialTheme.typography.labelSmall.copy(fontSize = 11.sp),
                    color = androidx.compose.material3.MaterialTheme.colorScheme.onSurface,
                )
            }
        }
    }
}
