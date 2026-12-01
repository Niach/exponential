package at.exponential.ui.compose

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.mimeTypes
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.platform.LocalContext
import at.exponential.ui.model.NodeInfo
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.composerDragOver
import at.exponential.ui.model.composerDrop
import at.exponential.ui.model.composerDropTarget

/** The mime types a TEXT drag carries (the field's own drop). */
private val TEXT_DRAG_TYPES = setOf("text/plain", "text/html", "text/vnd.android.intent")

/**
 * #EXP-2253: whether a drag announcing [mimeTypes] carries files: any type
 * but plain text / html / an intent (`text/uri-list` = a content URI with
 * no known type, a file too). No types = no files.
 */
internal fun dragCarriesFiles(mimeTypes: Collection<String>): Boolean = mimeTypes.any { it.lowercase() !in TEXT_DRAG_TYPES }

/**
 * #EXP-2253 (interactions-round1.json composerDrop): a Composer with
 * `attachments` is a drop target for a drag from another app (split
 * screen, a freeform window): one carrying files paints the root's
 * `dragover` ([composerDragOver]); a drop reads the clip's content URIs
 * under the drag's permissions (`requestDragAndDropPermissions`) and hands
 * them to [composerDrop] (`attach` + the host's `onUpload`). No
 * `attachments` = no target (the platform's own drop).
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun composerDropTarget(node: NodeInfo, model: SurfaceModel, enabled: Boolean): Modifier {
    if (!enabled || node.component != "Composer" || node.part != null || !model.composerDropTarget(node.index)) return Modifier
    val context = LocalContext.current
    val index = node.index
    val target = remember(node.id, model, context) {
        object : DragAndDropTarget {
            override fun onEntered(event: DragAndDropEvent) {
                model.composerDragOver(index, hovering = true)
            }

            override fun onExited(event: DragAndDropEvent) {
                model.composerDragOver(index, hovering = false)
            }

            override fun onEnded(event: DragAndDropEvent) {
                model.composerDragOver(index, hovering = false)
            }

            override fun onDrop(event: DragAndDropEvent): Boolean {
                val drag = event.toAndroidDragEvent()
                val clip = drag.clipData
                if (clip == null) {
                    model.composerDragOver(index, hovering = false)
                    return false
                }
                context.findDropActivity()?.requestDragAndDropPermissions(drag)
                val (files, uris) = clipFiles(context, clip)
                return model.composerDrop(index, files, uris)
            }
        }
    }
    return Modifier.dragAndDropTarget(
        shouldStartDragAndDrop = { event -> dragCarriesFiles(event.mimeTypes()) },
        target = target,
    )
}

private fun Context.findDropActivity(): Activity? {
    var ctx: Context = this
    while (ctx is ContextWrapper) {
        if (ctx is Activity) return ctx
        ctx = ctx.baseContext
    }
    return null
}
