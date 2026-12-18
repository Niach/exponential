package at.exponential.ui.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import at.exponential.ui.extension.ExtensionContext
import at.exponential.ui.theme.ResolvedTextStyle
import kotlin.math.min

/**
 * The content of a measured leaf, dispatched by (component, part), the
 * SwiftUI painter's table. Each leaf fills the core's frame and paints
 * inside [LeafContext.inner]; geometry-mode natives without a painter are
 * bare boxes.
 */
@Composable
fun LeafContent(context: LeafContext) {
    val cx = context
    val n = cx.node
    // catalog/host.json `paint`: a component whose painter failed paints an empty box.
    if (cx.model.paintFailures.containsKey(n.owner ?: n.id)) return
    when (n.component) {
        "Extension" -> ExtensionLeaf(cx)
        "Text" -> TextPart(cx)
        "Markdown" -> MarkdownLeaf(cx)
        "Button", "Toggle" -> ButtonLeaf(cx)
        "Link" -> LinkLeaf(cx)
        "Icon" -> IconLeaf(cx)
        "Avatar" -> AvatarLeaf(cx)
        "Image" -> ImageLeaf(cx)
        // EXP-1586: the zoomable picture + THE pill.
        "ZoomableImage" -> ZoomableImageLeaf(cx)
        "Video" -> VideoLeaf(cx)
        // EXP-1604: the core's display list for the clock's frame.
        "Motion" -> MotionLeaf(cx)
        // Round 8: a static drawing on the core's CanvasPlayer (shapes, then native text).
        "Canvas" -> CanvasLeaf(cx)
        // #EDE-65: a nested surface drawn in place, sandboxed (fixtures/embed.json).
        "Embed" -> if (n.part == null) EmbedLeaf(cx)
        "AudioPlayer" -> AudioLeaf(cx)
        "Spinner" -> LeafFrame {
            SpinnerView(min(cx.inner.width, cx.inner.height), cx.ink, Modifier.align(Alignment.Center))
        }
        "Ring" -> RingLeaf(cx)
        "CountBadge" -> CountBadgeLeaf(cx)
        "Skeleton" -> SkeletonLeaf(cx)
        "Chart" -> ChartLeaf(cx)
        // #EXP-2204: the CI leaves (CiLeaves.kt).
        "LogLines" -> LogLinesLeaf(cx)
        "JobGraph" -> JobGraphLeaf(cx)
        // #EDE-358: Diff and Graph (DiffGraphLeaves.kt).
        "Diff" -> DiffLeaf(cx)
        "Graph" -> GraphLeaf(cx)
        "TreeGuides" -> TreeGuidesLeaf(cx)
        "Unknown" -> UnknownLeaf(cx)
        "Box" -> if (n.part == "indicator" && n.ownerComponent == "Carousel") CarouselIndicatorLeaf(cx)
        "Input" -> if (n.part == "field") TextFieldLeaf(cx, multiline = false)
        "Textarea" -> if (n.part == "field") TextFieldLeaf(cx, multiline = true)
        "Composer" -> ComposerLeaf(cx)
        // Round 1: the pickers' `trigger` part, the inline fields' `input` / `search`.
        "Select", "DatePicker", "TimePicker", "DateRangePicker" -> when {
            n.isPickerTrigger -> PickerTriggerLeaf(cx)
            n.isInlineField -> InlineFieldLeaf(cx)
        }
        "NumberField", "ChipInput" -> if (n.isInlineField) InlineFieldLeaf(cx)
        // EXP-1259: a SearchList's (or a searchable submenu's) field.
        "SearchList" -> if (n.isInlineField) InlineFieldLeaf(cx)
        "Checkbox" -> if (n.part == "box") CheckboxBox(cx)
        "Radio" -> if (n.part == "dot") RadioDot(cx)
        "Switch" -> if (n.part == "track") SwitchTrack(cx)
        "Slider" -> if (n.part == "track") SliderTrack(cx)
        "Segmented" -> SegmentedLeaf(cx)
        // VAPP-162: the core's QR matrix; the scanner chrome around the host's camera.
        "QrCode" -> QrCodeLeaf(cx)
        "QrScanner" -> QrScannerLeaf(cx)
        // Geometry mode (no theme) and parts without content: bare boxes.
        else -> Unit
    }
}

/** An `Extension` leaf: its registered painter (the surface's registry), else the kind name as a muted note. */
@Composable
private fun ExtensionLeaf(cx: LeafContext) {
    val kind = cx.node.extensionKind ?: ""
    val painter = cx.model.extensions.painter(kind)
    if (painter != null) {
        painter.Paint(
            ExtensionContext(
                node = cx.node,
                props = cx.props,
                style = cx.style,
                textStyle = cx.textStyle,
                ink = cx.ink,
                size = cx.size,
                theme = cx.model.effectiveTheme,
                mode = cx.model.mode,
                model = cx.model,
                children = null,
            ),
        )
    } else {
        Box(Modifier.fillMaxSize()) {
            ShapedText(
                kind,
                style = cx.composeTextStyle(ts = ResolvedTextStyle(12f, 400, 16f, null), color = cx.ink.copy(alpha = cx.ink.alpha * 0.6f)),
            )
        }
    }
}

/**
 * A painter's NON-composable preparation (a chart model, parsed props),
 * remembered by [keys]: its value, or null when it threw. A throw is a
 * painting failure (catalog/host.json `paint`): the component reports
 * `onPaintError` and paints an empty box. Compose cannot catch a throw
 * inside a composable, so every painter keeps its failure-prone work here.
 */
@Composable
internal fun <T : Any> rememberPainted(cx: LeafContext, vararg keys: Any?, build: () -> T): T? {
    val result = remember(*keys) { runCatching(build) }
    val error = result.exceptionOrNull()
    if (error != null) {
        val id = cx.node.owner ?: cx.node.id
        val message = "${cx.node.component}: ${error.message ?: error.toString()}"
        SideEffect { cx.model.paintFailed(id, message) }
    }
    return result.getOrNull()
}
