package com.exponential.app.ui.work

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.os.Build
import android.text.TextPaint
import androidx.compose.foundation.Canvas as ComposeCanvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import at.exponential.ui.compose.CoreZoomMath
import at.exponential.ui.primitives.ZoomControls
import at.exponential.ui.primitives.ZoomView
import at.exponential.ui.primitives.ZoomableImageState
import at.exponential.ui.primitives.ZoomableImageView
import at.exponential.ui.primitives.rememberZoomableImageState
import com.exponential.app.domain.Annotation
import com.exponential.app.ui.components.GlassAlert
import com.exponential.app.ui.components.GlassAlertAction
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.InlineSpinner
import com.exponential.app.ui.components.LocalOverlayToaster
import com.exponential.app.ui.components.OverlayToastHost
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.imageBytesForSrc
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.AppMode
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.LocalReduceMotion
import com.exponential.app.ui.theme.Motion
import com.exponential.app.ui.theme.Stage
import com.exponential.app.ui.theme.TextEmphasis
import at.exponential.ui.primitives.ZoomMotion
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import kotlin.math.max
import kotlin.math.min

// #EXP-2740 (fixtures/annotation.json) THE annotate mode ×Android (web
// packages/ui annotator.tsx): the picture over the whole viewer with its
// marks, the floating toolbar (four tools, four swatches, undo/redo), the
// notes (wide: a list beside the picture; phones: ONE note row over the
// toolbar, the keyboard up), Cancel and Add to answer in the header. One
// finger draws with the tool, two fingers pinch and pan. Add to answer
// FLATTENS (android.graphics.Canvas, `flattenSize` / `geometry` /
// `arrowHead` / `labelRect`) to a PNG the host stages into the card's strip.

/** What Add to answer hands the host: the flattened PNG, the SOURCE size and the final marks. */
class AnnotateResult(val png: ByteArray, val name: String, val width: Int, val height: Int, val marks: List<Annotation.Mark>)

/**
 * A picture the viewer may annotate (it belongs to a waiting card this
 * viewer can answer). [marks] = a staged drawing's marks to edit (null =
 * a fresh drawing); [start] = open straight in annotate mode (a staged
 * drawing pressed in the strip).
 */
class AnnotateTarget(
    val marks: List<Annotation.Mark>?,
    val name: String,
    val start: Boolean = false,
    val onDone: (AnnotateResult) -> Unit,
)

/** THE drawing of [marks] on a [width] × [height] picture (its pixels), web `drawAnnotation`. */
object AnnotationPainter {
    private val semibold: Typeface =
        if (Build.VERSION.SDK_INT >= 28) Typeface.create(Typeface.DEFAULT, 600, false) else Typeface.DEFAULT_BOLD

    private fun textPaint(size: Float, color: Int) = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = semibold
        textSize = size
        this.color = color
    }

    /** A note's label fitted to [max] px (`…` when cut). */
    private fun fitLabel(paint: TextPaint, text: String, max: Float): String {
        val flat = text.trim().replace(Regex("""\s+"""), " ")
        if (paint.measureText(flat) <= max) return flat
        var cut = flat
        while (cut.length > 1 && paint.measureText("$cut…") > max) cut = cut.dropLast(1)
        return "${cut.trimEnd()}…"
    }

    fun draw(canvas: Canvas, marks: List<Annotation.Mark>, width: Float, height: Float) {
        val g = Annotation.geometry(width.toDouble(), height.toDouble())
        fun x(p: Annotation.Point) = (p.x * width).toFloat()
        fun y(p: Annotation.Point) = (p.y * height).toFloat()
        val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
            strokeWidth = g.stroke.toFloat()
        }
        for (mark in marks) {
            if (mark is Annotation.Mark.Note) continue
            stroke.color = Annotation.swatch(mark.color).argb
            when (mark) {
                is Annotation.Mark.Pen -> {
                    val path = Path()
                    mark.points.forEachIndexed { i, p -> if (i == 0) path.moveTo(x(p), y(p)) else path.lineTo(x(p), y(p)) }
                    if (mark.points.size == 1) path.lineTo(x(mark.points[0]) + 0.01f, y(mark.points[0]))
                    canvas.drawPath(path, stroke)
                }
                is Annotation.Mark.Arrow -> {
                    val from = Annotation.Point(x(mark.from).toDouble(), y(mark.from).toDouble())
                    val to = Annotation.Point(x(mark.to).toDouble(), y(mark.to).toDouble())
                    val (a, b) = Annotation.arrowHead(from, to, g.head.toDouble())
                    val path = Path()
                    path.moveTo(from.x.toFloat(), from.y.toFloat())
                    path.lineTo(to.x.toFloat(), to.y.toFloat())
                    path.moveTo(a.x.toFloat(), a.y.toFloat())
                    path.lineTo(to.x.toFloat(), to.y.toFloat())
                    path.lineTo(b.x.toFloat(), b.y.toFloat())
                    canvas.drawPath(path, stroke)
                }
                is Annotation.Mark.Box -> canvas.drawRect(
                    min(x(mark.from), x(mark.to)), min(y(mark.from), y(mark.to)),
                    max(x(mark.from), x(mark.to)), max(y(mark.from), y(mark.to)),
                    stroke,
                )
                is Annotation.Mark.Note -> Unit
            }
        }
        val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
        val ring = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeWidth = Annotation.Geometry.PIN_RING.toFloat()
            color = android.graphics.Color.WHITE
        }
        for (mark in marks) {
            if (mark !is Annotation.Mark.Note) continue
            val s = Annotation.swatch(mark.color)
            val px = x(mark.at)
            val py = y(mark.at)
            val text = textPaint(g.font.toFloat(), s.onArgb)
            val metrics = text.fontMetrics
            // The baseline that centres a line on `cy` (canvas `textBaseline: middle`).
            fun baseline(cy: Float) = cy - (metrics.ascent + metrics.descent) / 2
            if (mark.text.isNotBlank()) {
                val label = fitLabel(text, mark.text, (Annotation.Limits.MAX_LABEL_FRACTION * width).toFloat())
                val rect = Annotation.labelRect(
                    Annotation.Point(px.toDouble(), py.toDouble()),
                    text.measureText(label).toDouble(), g.font.toDouble(),
                    width.toDouble(), height.toDouble(),
                    g.pin.toDouble(), g.labelPad.toDouble(), g.labelGap.toDouble(),
                )
                fill.color = s.argb
                val r = g.labelRadius.toFloat()
                canvas.drawRoundRect(
                    RectF(rect.x.toFloat(), rect.y.toFloat(), (rect.x + rect.width).toFloat(), (rect.y + rect.height).toFloat()),
                    r, r, fill,
                )
                text.textAlign = Paint.Align.LEFT
                canvas.drawText(label, (rect.x + g.labelPad).toFloat(), baseline((rect.y + rect.height / 2).toFloat()), text)
            }
            fill.color = s.argb
            canvas.drawCircle(px, py, g.pin / 2f, fill)
            canvas.drawCircle(px, py, g.pin / 2f, ring)
            text.textAlign = Paint.Align.CENTER
            canvas.drawText(mark.n.toString(), px, baseline(py + 0.5f), text)
        }
    }
}

/** A picture decoded for annotating: [bitmap] at its flattened size, [width] × [height] = the source's pixels. */
class AnnotatePicture(val bitmap: Bitmap, val width: Int, val height: Int)

/** [bytes] decoded at `flattenSize` (sampled down first, then scaled exactly); null = undecodable. */
fun decodeAnnotatePicture(bytes: ByteArray): AnnotatePicture? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    val w = bounds.outWidth
    val h = bounds.outHeight
    if (w <= 0 || h <= 0) return null
    val (fw, fh) = Annotation.flattenSize(w.toDouble(), h.toDouble())
    var sample = 1
    while (w / (sample * 2) >= fw && h / (sample * 2) >= fh) sample *= 2
    val decoded = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample }) ?: return null
    val sized = if (decoded.width == fw && decoded.height == fh) decoded else Bitmap.createScaledBitmap(decoded, fw, fh, true)
    return AnnotatePicture(sized, w, h)
}

/** FLATTEN: the picture at its flattened size with [marks] on top, as a PNG. */
fun flattenAnnotation(picture: AnnotatePicture, marks: List<Annotation.Mark>): ByteArray {
    val out = Bitmap.createBitmap(picture.bitmap.width, picture.bitmap.height, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(out)
    canvas.drawBitmap(picture.bitmap, 0f, 0f, Paint(Paint.FILTER_BITMAP_FLAG))
    AnnotationPainter.draw(canvas, marks, out.width.toFloat(), out.height.toFloat())
    return ByteArrayOutputStream().use { stream ->
        check(out.compress(Bitmap.CompressFormat.PNG, 100, stream)) { "encode failed" }
        out.recycle()
        stream.toByteArray()
    }
}

/** The annotate mode's state: the marks with their history, the tool, the colour, the note being edited. */
@Stable
class AnnotateState(initial: List<Annotation.Mark>) {
    val initial: List<Annotation.Mark> = initial
    var marks by mutableStateOf(initial)
        private set
    private val undoStack = mutableStateListOf<List<Annotation.Mark>>()
    private val redoStack = mutableStateListOf<List<Annotation.Mark>>()
    var tool by mutableStateOf(Annotation.Tool.Pen)
    var color by mutableStateOf(Annotation.SWATCHES[0].name)

    /** The note whose text is being edited (its `n`), null = none. */
    var editing by mutableStateOf<Int?>(null)

    /** A note placed or picked takes the keyboard (a specimen's still: false). */
    var focusNotes: Boolean = true

    /** The mark under the finger (not yet in [marks]). */
    var drawing by mutableStateOf<Annotation.Mark?>(null)

    val canUndo: Boolean get() = undoStack.isNotEmpty()
    val canRedo: Boolean get() = redoStack.isNotEmpty()
    val notes: List<Annotation.Mark.Note> get() = marks.filterIsInstance<Annotation.Mark.Note>()

    fun commit(next: List<Annotation.Mark>) {
        undoStack += marks
        redoStack.clear()
        marks = next
    }

    fun undo() {
        val previous = undoStack.removeLastOrNull() ?: return
        redoStack += marks
        marks = previous
        if (editing != null && notes.none { it.n == editing }) editing = null
    }

    fun redo() {
        val next = redoStack.removeLastOrNull() ?: return
        undoStack += marks
        marks = next
    }

    /** A note's text edit: not a history step. */
    fun setNoteText(n: Int, text: String) {
        marks = marks.map { if (it is Annotation.Mark.Note && it.n == n) it.copy(text = text.take(Annotation.Limits.MAX_NOTE_CHARS)) else it }
    }

    fun deleteNote(n: Int) {
        commit(Annotation.removeNote(marks, n))
        editing = null
    }

    /** A finished mark: dropped when degenerate. */
    fun finish(mark: Annotation.Mark) {
        drawing = null
        if (!Annotation.isDegenerate(mark)) commit(marks + mark)
    }

    /** Cancel asks first when the drawing changed. */
    val changed: Boolean get() = marks != initial
}

private fun quantized(p: Annotation.Point) = Annotation.Point(Annotation.quantize(p.x), Annotation.quantize(p.y))

/**
 * THE annotate mode over [item]'s picture. [onClose] = true after Add to
 * answer ([target]'s `onDone` already called), false on Cancel / discard.
 * [state] lets a specimen seed the marks, tool, colour and edited note.
 */
@Composable
fun Annotator(
    item: PictureViewerItem,
    target: AnnotateTarget,
    onClose: (done: Boolean) -> Unit,
    modifier: Modifier = Modifier,
    state: AnnotateState = remember(item.id) { AnnotateState(target.marks.orEmpty()) },
) {
    val context = LocalContext.current
    val toaster = LocalOverlayToaster.current
    val scope = rememberCoroutineScope()
    val picture by produceState<Result<AnnotatePicture>?>(null, item.src, item.bytes) {
        value = runCatching {
            withContext(Dispatchers.IO) {
                val bytes = item.bytes ?: imageBytesForSrc(context, item.src).load()
                decodeAnnotatePicture(bytes) ?: error("undecodable")
            }
        }.onFailure { if (it is CancellationException) throw it }
    }
    var busy by remember { mutableStateOf(false) }
    var confirm by remember { mutableStateOf(false) }
    val cancel = { if (state.changed && state.marks.isNotEmpty()) confirm = true else onClose(false) }
    val done: () -> Unit = done@{
        val loaded = picture?.getOrNull() ?: return@done
        val marks = Annotation.finalMarks(state.marks)
        if (marks.isEmpty() || busy) return@done
        busy = true
        scope.launch {
            val png = runCatching { withContext(Dispatchers.Default) { flattenAnnotation(loaded, marks) } }
            busy = false
            png.onSuccess {
                target.onDone(AnnotateResult(it, target.name, loaded.width, loaded.height, marks))
                onClose(true)
            }.onFailure { toaster?.error(Annotation.Copy.FLATTEN_FAILED) }
        }
    }
    androidx.activity.compose.BackHandler(onBack = cancel)
    Stage.SystemBars()
    Column(modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.95f)).testTag("annotator")) {
        Row(
            Modifier.fillMaxWidth().statusBarsPadding().height(56.dp).padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                item.label,
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.bodyMedium,
                color = Stage.MutedInk,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            GhostText(Annotation.Copy.CANCEL, Modifier.testTag(Annotation.TestIds.CANCEL), color = Stage.Ink, onClick = cancel)
            GlassPill(
                label = Annotation.Copy.ADD_TO_ANSWER,
                onClick = done,
                size = PillSize.Sm,
                primary = true,
                enabled = !busy && picture?.isSuccess == true && Annotation.finalMarks(state.marks).isNotEmpty(),
                loading = busy,
                // The light look's near-black button needs an edge on the black stage.
                modifier = Modifier
                    .then(if (AppMode.light) Modifier.border(GlassTokens.Hairline, Stage.Ink.copy(alpha = 0.3f), CircleShape) else Modifier)
                    .testTag(Annotation.TestIds.DONE),
            )
        }
        OverlayToastHost()
        BoxWithConstraints(Modifier.fillMaxWidth().weight(1f).navigationBarsPadding()) {
            val wide = maxWidth >= Annotation.Layout.NOTES_MIN_WIDTH.dp
            Row(Modifier.fillMaxSize()) {
                Box(Modifier.weight(1f).fillMaxHeight()) {
                    val t = Annotation.Layout
                    val toolbarHeight = (t.TOOLBAR_BUTTON + 2 * t.TOOLBAR_PADDING + t.TOOLBAR_BOTTOM).dp
                    Box(Modifier.fillMaxSize().padding(bottom = toolbarHeight + 12.dp), contentAlignment = Alignment.Center) {
                        when (val loaded = picture) {
                            null -> InlineSpinner(size = 24.dp, strokeWidth = 2.dp, color = Color.White)
                            else -> loaded.getOrNull()?.let { AnnotateCanvas(item, it, state) } ?: Text(
                                "Couldn't load this picture.",
                                style = MaterialTheme.typography.bodySmall,
                                color = Color.White.copy(alpha = TextEmphasis.Secondary),
                            )
                        }
                    }
                    Column(
                        Modifier.align(Alignment.BottomCenter).fillMaxWidth().imePadding(),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        val editing = state.notes.firstOrNull { it.n == state.editing }
                        if (!wide && editing != null) {
                            Row(
                                Modifier
                                    .padding(horizontal = 12.dp)
                                    .padding(bottom = 12.dp)
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(16.dp))
                                    .background(GlassTokens.OpaqueCardFill)
                                    .border(GlassTokens.Hairline, GlassTokens.StrokeCard, RoundedCornerShape(16.dp))
                                    .padding(horizontal = 12.dp, vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                NoteInput(editing, focus = true, state)
                            }
                        }
                        AnnotateToolbar(state, Modifier.padding(bottom = t.TOOLBAR_BOTTOM.dp))
                    }
                }
                if (wide) {
                    Column(
                        Modifier
                            .width(Annotation.Layout.NOTES_WIDTH.dp)
                            .fillMaxHeight()
                            .verticalScroll(rememberScrollState())
                            .padding(top = 8.dp, bottom = 8.dp, end = 16.dp)
                            .testTag(Annotation.TestIds.NOTES),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            Annotation.Copy.NOTES,
                            style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.SemiBold),
                            color = Stage.MutedInk,
                        )
                        state.notes.forEach { note ->
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(8.dp))
                                    .background(if (AppMode.light) GlassTokens.OpaqueCardFill else DesignTokens.Palette.Muted.copy(alpha = 0.6f))
                                    .padding(horizontal = 10.dp, vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                NoteInput(note, focus = note.n == state.editing, state)
                            }
                        }
                    }
                }
            }
        }
    }
    if (confirm) {
        GlassAlert(
            title = Annotation.Copy.DISCARD_TITLE,
            trailing = listOf(
                GlassAlertAction(Annotation.Copy.KEEP, onClick = { confirm = false }),
                GlassAlertAction(Annotation.Copy.DISCARD, onClick = {
                    confirm = false
                    onClose(false)
                }, destructive = true),
            ),
            onDismiss = { confirm = false },
        )
    }
}

@Composable
private fun GhostText(
    label: String,
    modifier: Modifier = Modifier,
    color: Color = MaterialTheme.colorScheme.onSurface,
    onClick: () -> Unit,
) {
    Box(
        modifier
            .clip(RoundedCornerShape(8.dp))
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 6.dp),
    ) {
        Text(label, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium), color = color)
    }
}

/** A note's pin in its swatch (the notes list, the note row, a closed card). */
@Composable
fun NotePin(n: Int, color: String, size: Int = 20) {
    val s = Annotation.swatch(color)
    Box(
        Modifier
            .size(size.dp)
            .border(1.5.dp, Color.White, CircleShape)
            .clip(CircleShape)
            .background(Color(s.argb)),
        contentAlignment = Alignment.Center,
    ) {
        Text(n.toString(), style = MaterialTheme.typography.labelSmall.copy(fontSize = 11.sp, fontWeight = FontWeight.SemiBold), color = Color(s.onArgb))
    }
}

@Composable
private fun androidx.compose.foundation.layout.RowScope.NoteInput(note: Annotation.Mark.Note, focus: Boolean, state: AnnotateState) {
    val focusRequester = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    NotePin(note.n, note.color)
    Box(Modifier.weight(1f)) {
        if (note.text.isEmpty()) {
            Text(Annotation.Copy.NOTE_PLACEHOLDER, style = MaterialTheme.typography.bodyMedium, color = DesignTokens.Palette.MutedForeground)
        }
        BasicTextField(
            value = note.text,
            onValueChange = { state.setNoteText(note.n, it) },
            singleLine = true,
            textStyle = MaterialTheme.typography.bodyMedium.copy(color = MaterialTheme.colorScheme.onSurface),
            cursorBrush = SolidColor(MaterialTheme.colorScheme.onSurface),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = {
                focusManager.clearFocus()
                state.editing = null
            }),
            modifier = Modifier.fillMaxWidth().focusRequester(focusRequester).testTag(Annotation.TestIds.NOTE),
        )
    }
    GhostText(Annotation.Copy.DELETE_NOTE) { state.deleteNote(note.n) }
    LaunchedEffect(focus, note.n) { if (focus && state.focusNotes) runCatching { focusRequester.requestFocus() } }
}

private val ToolIcons: Map<Annotation.Tool, ImageVector>
    get() = mapOf(
        Annotation.Tool.Pen to ExpIcons.annotatePen,
        Annotation.Tool.Arrow to ExpIcons.annotateArrow,
        Annotation.Tool.Box to ExpIcons.annotateBox,
        Annotation.Tool.Note to ExpIcons.annotateNote,
    )

/** THE floating toolbar: the tools, a divider, the swatches, a divider, undo / redo. */
@Composable
private fun AnnotateToolbar(state: AnnotateState, modifier: Modifier = Modifier) {
    val t = Annotation.Layout
    val shape = RoundedCornerShape(t.TOOLBAR_RADIUS.dp)
    Row(
        modifier
            .clip(shape)
            .background(GlassTokens.OpaqueCardFill)
            .border(GlassTokens.Hairline, GlassTokens.StrokeCard, shape)
            .padding(t.TOOLBAR_PADDING.dp)
            .testTag(Annotation.TestIds.TOOLBAR),
        horizontalArrangement = Arrangement.spacedBy(t.TOOLBAR_GAP.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Annotation.Tool.entries.forEach { tool ->
            ToolButton(ToolIcons.getValue(tool), Annotation.Copy.TOOLS.getValue(tool), Annotation.TestIds.TOOL, active = state.tool == tool, enabled = true) {
                state.tool = tool
            }
        }
        ToolbarDivider()
        Annotation.SWATCHES.forEach { s ->
            val picked = state.color == s.name
            Box(
                Modifier
                    .size(t.TOOLBAR_BUTTON.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .clickable(role = Role.RadioButton) { state.color = s.name }
                    .semantics {
                        contentDescription = s.name
                        selected = picked
                    }
                    .testTag(Annotation.TestIds.SWATCH),
                contentAlignment = Alignment.Center,
            ) {
                val ring = t.TOOLBAR_SWATCH_RING.dp
                Box(
                    Modifier
                        .size((t.TOOLBAR_SWATCH + 4 * t.TOOLBAR_SWATCH_RING).dp)
                        .then(if (picked) Modifier.border(ring, DesignTokens.Palette.Foreground, CircleShape) else Modifier)
                        .padding(ring * 2)
                        .clip(CircleShape)
                        .background(Color(s.argb))
                        .then(if (AppMode.light) Modifier.border(GlassTokens.Hairline, GlassTokens.StrokeStrong, CircleShape) else Modifier),
                )
            }
        }
        ToolbarDivider()
        ToolButton(ExpIcons.uiUndo, Annotation.Copy.UNDO, Annotation.TestIds.UNDO, active = false, enabled = state.canUndo) { state.undo() }
        ToolButton(ExpIcons.uiRedo, Annotation.Copy.REDO, Annotation.TestIds.REDO, active = false, enabled = state.canRedo) { state.redo() }
    }
}

@Composable
private fun ToolbarDivider() {
    Box(Modifier.padding(horizontal = 4.dp).width(1.dp).height(20.dp).background(DesignTokens.Palette.Border))
}

@Composable
private fun ToolButton(icon: ImageVector, label: String, tag: String, active: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val size = Annotation.Layout.TOOLBAR_BUTTON.dp
    Box(
        Modifier
            .size(size)
            .clip(RoundedCornerShape(8.dp))
            .background(if (active) DesignTokens.Palette.Accent else Color.Transparent)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics {
                contentDescription = label
                selected = active
            }
            .alpha(if (enabled) 1f else 0.4f)
            .testTag(tag),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            icon,
            contentDescription = null,
            modifier = Modifier.size(18.dp),
            tint = if (active) DesignTokens.Palette.Foreground else DesignTokens.Palette.Foreground.copy(alpha = 0.8f),
        )
    }
}

/**
 * The picture (THE zoomable view, its pill off) with the marks drawn over
 * it at the flattened scale, and the input: ONE finger draws with the
 * tool, TWO fingers pinch and pan (the core's maths).
 */
@Composable
private fun AnnotateCanvas(item: PictureViewerItem, picture: AnnotatePicture, state: AnnotateState) {
    val zoom = rememberZoomableImageState(CoreZoomMath)
    val bitmap: ImageBitmap = remember(picture) { picture.bitmap.asImageBitmap() }
    val w = picture.bitmap.width.toFloat()
    val h = picture.bitmap.height.toFloat()
    ZoomableImageView(
        naturalSize = Size(w, h),
        state = zoom,
        modifier = Modifier.fillMaxSize(),
        controls = ZoomControls.None,
        contentKey = item.id,
        contentDescription = item.label,
        motion = ZoomMotion(spec = Motion.standard(), reduced = LocalReduceMotion.current),
        overlay = {
            val density = LocalDensity.current.density
            ComposeCanvas(
                Modifier
                    .fillMaxSize()
                    .pointerInput(zoom, picture) { annotateGestures(zoom, state, w, h) },
            ) {
                val v = zoom.view
                val marks = state.drawing?.let { state.marks + it } ?: state.marks
                drawIntoCanvas { c ->
                    val canvas = c.nativeCanvas
                    canvas.save()
                    canvas.translate(v.x * density, v.y * density)
                    canvas.scale(v.scale * density, v.scale * density)
                    AnnotationPainter.draw(canvas, marks, w, h)
                    canvas.restore()
                }
            }
        },
    ) {
        androidx.compose.foundation.Image(
            bitmap = bitmap,
            contentDescription = null,
            contentScale = androidx.compose.ui.layout.ContentScale.FillBounds,
            modifier = Modifier.fillMaxSize(),
        )
    }
}

/** One finger draws, two pinch and pan; a note press places a pin or edits the one it hits. */
private suspend fun androidx.compose.ui.input.pointer.PointerInputScope.annotateGestures(
    zoom: ZoomableImageState,
    state: AnnotateState,
    w: Float,
    h: Float,
) {
    val d = density
    fun normalised(p: Offset): Annotation.Point {
        val v = zoom.view
        return Annotation.Point(((p.x / d - v.x) / (v.scale * w)).toDouble(), ((p.y / d - v.y) / (v.scale * h)).toDouble())
    }
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        zoom.cancel()
        down.consume()
        val tool = state.tool
        val color = state.color
        val start = normalised(down.position)
        val path = mutableListOf(start)
        var pinching = false
        var pinchStart = zoom.view
        var c0 = Offset.Zero
        var span0 = 0f
        var pointers = 0
        if (tool == Annotation.Tool.Pen) state.drawing = Annotation.Mark.Pen(color, listOf(quantized(start)))
        while (true) {
            val event = awaitPointerEvent()
            val pressed = event.changes.filter { it.pressed }
            if (pressed.isEmpty()) break
            event.changes.forEach { it.consume() }
            val frame = zoom.frame ?: continue
            if (pressed.size >= 2) {
                // Two fingers: the drawing under way is dropped; pinch and pan.
                state.drawing = null
                val c = Offset(pressed.map { it.position.x }.average().toFloat(), pressed.map { it.position.y }.average().toFloat())
                val span = pressed.map { (it.position - c).getDistance() }.average().toFloat()
                if (!pinching || pressed.size != pointers) {
                    pinchStart = zoom.view
                    c0 = c
                    span0 = span
                }
                pinching = true
                pointers = pressed.size
                val factor = if (span0 > 0f) span / span0 else 1f
                val shifted = ZoomView(pinchStart.scale, pinchStart.x + (c.x - c0.x) / d, pinchStart.y + (c.y - c0.y) / d)
                zoom.animateTo(zoom.math.pinch(shifted, factor, Offset(c.x / d, c.y / d), frame), animated = false, report = false)
                continue
            }
            if (pinching) continue
            val at = normalised(pressed[0].position)
            when (tool) {
                Annotation.Tool.Pen -> {
                    path += at
                    state.drawing = Annotation.Mark.Pen(color, path.map(::quantized))
                }
                Annotation.Tool.Arrow -> state.drawing = Annotation.Mark.Arrow(color, quantized(start), quantized(at))
                Annotation.Tool.Box -> state.drawing = Annotation.Mark.Box(color, quantized(start), quantized(at))
                Annotation.Tool.Note -> Unit
            }
        }
        if (pinching) {
            zoom.frame?.let { zoom.animateTo(zoom.math.clamp(zoom.view, it)) }
            state.drawing = null
            return@awaitEachGesture
        }
        when (tool) {
            Annotation.Tool.Pen -> {
                val points = Annotation.simplifyPoints(path.map(::quantized)).map(::quantized)
                state.finish(Annotation.Mark.Pen(color, points))
            }
            Annotation.Tool.Arrow, Annotation.Tool.Box -> state.drawing?.let { state.finish(it) } ?: run { state.drawing = null }
            Annotation.Tool.Note -> {
                if (start.x !in 0.0..1.0 || start.y !in 0.0..1.0) return@awaitEachGesture
                val g = Annotation.geometry(w.toDouble(), h.toDouble())
                // The pin's own size in picture pixels (marks live on the flattened size).
                val hit = Annotation.noteAt(state.marks, start, w.toDouble(), h.toDouble(), g.pin.toDouble())
                if (hit != null) {
                    state.editing = hit
                } else {
                    val n = Annotation.nextNote(state.marks)
                    state.commit(state.marks + Annotation.Mark.Note(color, n, quantized(start), ""))
                    state.editing = n
                }
            }
        }
    }
}
