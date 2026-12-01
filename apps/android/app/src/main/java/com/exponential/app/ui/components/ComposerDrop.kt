package com.exponential.app.ui.components

import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.ContextWrapper
import android.net.Uri
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.mimeTypes
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.platform.LocalContext

/**
 * #EXP-2253 (composer-attachments.json DROP STATE): the ONE drop target of
 * every composer card ([GlassComposer] `onDrop`). A drag from another app
 * (split screen, a freeform window, a desktop-mode file manager) that
 * CARRIES FILES lights the card ([over] = the `ring` hairline over the
 * `accent` fill) while it hovers; leaving or dropping clears it. A drop
 * reads its content URIs under the drag's permissions
 * (`requestDragAndDropPermissions`) and hands them, in drop order, to the
 * host, which stages them like a pick (the same caps + toasts). A drag of
 * plain text is the field's own.
 */
@Stable
class ComposerDrop internal constructor() {
    /** A drag carrying files hovers the card: paint the drop look. */
    var over by mutableStateOf(false)
        internal set

    internal var modifier: Modifier = Modifier

    companion object {
        /** The mime types a TEXT drag carries (the field's own drop). */
        private val TEXT_ONLY = setOf("text/plain", "text/html", "text/vnd.android.intent")

        /**
         * Whether a drag announcing [mimeTypes] carries files: any type but
         * plain text / html / an intent (`text/uri-list` = a content URI with
         * no known type, so a file too). No types = no files.
         */
        fun carriesFiles(mimeTypes: Collection<String>): Boolean = mimeTypes.any { it.lowercase() !in TEXT_ONLY }

        /** The dropped files' URIs, in clip order (text items carry none). */
        fun uris(items: List<Uri?>): List<Uri> = items.filterNotNull()
    }
}

/**
 * The drop target for a composer that stages attachments; `null` (no
 * [onDrop]) = no target at all, the platform's own drop.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun rememberComposerDrop(onDrop: ((List<Uri>) -> Unit)?): ComposerDrop? {
    if (onDrop == null) return null
    val context = LocalContext.current
    val latest by rememberUpdatedState(onDrop)
    return remember(context) {
        val drop = ComposerDrop()
        val target = object : DragAndDropTarget {
            override fun onEntered(event: DragAndDropEvent) {
                drop.over = true
            }

            override fun onExited(event: DragAndDropEvent) {
                drop.over = false
            }

            override fun onEnded(event: DragAndDropEvent) {
                drop.over = false
            }

            override fun onDrop(event: DragAndDropEvent): Boolean {
                drop.over = false
                val drag = event.toAndroidDragEvent()
                val clip: ClipData = drag.clipData ?: return false
                val uris = ComposerDrop.uris((0 until clip.itemCount).map { clip.getItemAt(it).uri })
                if (uris.isEmpty()) return false
                // Another app's content URIs read only under the drag's grant;
                // it lives as long as this activity (the reads run after).
                context.findDropActivity()?.requestDragAndDropPermissions(drag)
                latest(uris)
                return true
            }
        }
        drop.modifier = Modifier.dragAndDropTarget(
            shouldStartDragAndDrop = { event -> ComposerDrop.carriesFiles(event.mimeTypes()) },
            target = target,
        )
        drop
    }
}

/** The drop target's modifier ([rememberComposerDrop]); none = unchanged. */
fun Modifier.composerDropTarget(drop: ComposerDrop?): Modifier = if (drop == null) this else this.then(drop.modifier)

private fun Context.findDropActivity(): Activity? {
    var ctx: Context = this
    while (ctx is ContextWrapper) {
        if (ctx is Activity) return ctx
        ctx = ctx.baseContext
    }
    return null
}
