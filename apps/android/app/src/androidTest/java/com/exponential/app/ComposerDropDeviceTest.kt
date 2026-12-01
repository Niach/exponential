package com.exponential.app

import android.content.ClipData
import android.content.ClipDescription
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color as AndroidColor
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.FileProvider
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.domain.PendingAttachment
import com.exponential.app.ui.agent.AgentComposer
import com.exponential.app.ui.agent.ComposerPick
import com.exponential.app.ui.agent.rememberComposerAttachPicker
import com.exponential.app.ui.components.GlassComposer
import com.exponential.app.ui.components.PendingAttachmentStrip
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

/**
 * #EXP-2253 (composer-attachments.json DROP STATE) on a device, no backend:
 * a REAL system drag (View.startDragAndDrop with a FileProvider content URI
 * and the global URI-read flags, the way another app hands one over; the
 * finger driven by injected touches) hovers the Assistant composer card,
 * then a flat chat composer card, and drops there. While it hovers, the
 * card paints the drop look; the drop stages the file through the SAME
 * reader as a pick (`rememberComposerAttachPicker`). With
 * `-e proofShots true` each state lands in the app's `files/composer-drop/`.
 */
class ComposerDropDeviceTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private val context: Context get() = InstrumentationRegistry.getInstrumentation().targetContext
    private val automation get() = InstrumentationRegistry.getInstrumentation().uiAutomation

    private fun shot(name: String) {
        // The rule's frame clock: state changes draw only when it advances.
        compose.waitForIdle()
        if (InstrumentationRegistry.getArguments().getString("proofShots") != "true") return
        Thread.sleep(600)
        val bitmap = automation.takeScreenshot() ?: return
        val dir = File(context.filesDir, "composer-drop").apply { mkdirs() }
        File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun picture(): android.net.Uri {
        val dir = File(context.cacheDir, "composer-camera").apply { mkdirs() }
        val file = File(dir, "screenshot.png")
        val bitmap = Bitmap.createBitmap(320, 200, Bitmap.Config.ARGB_8888)
        Canvas(bitmap).drawColor(AndroidColor.rgb(96, 165, 250))
        file.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
    }

    private fun touch(action: Int, down: Long, x: Float, y: Float) {
        val e = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0).apply { source = InputDevice.SOURCE_TOUCHSCREEN }
        automation.injectInputEvent(e, true)
        e.recycle()
    }

    private fun glide(down: Long, from: Pair<Float, Float>, to: Pair<Float, Float>) {
        val steps = 24
        for (k in 1..steps) {
            val t = k / steps.toFloat()
            touch(MotionEvent.ACTION_MOVE, down, from.first + (to.first - from.first) * t, from.second + (to.second - from.second) * t)
            Thread.sleep(16)
        }
    }

    private fun bounds(tag: String): Rect = compose.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode().boundsInWindow

    @Test
    fun aFileDragLightsEachComposerAndTheDropStagesLikeAPick() {
        val uri = picture()
        val assistant = mutableStateListOf<PendingAttachment>()
        val chat = mutableStateListOf<PendingAttachment>()
        compose.runOnUiThread {
            compose.activity.setContent {
                ExponentialTheme {
                    CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
                        AppBackground {
                            Column(
                                Modifier.fillMaxSize().statusBarsPadding().padding(16.dp),
                                verticalArrangement = Arrangement.spacedBy(24.dp),
                            ) {
                                // The drag source: another app's file, here a tile.
                                AndroidView(
                                    factory = { ctx ->
                                        View(ctx).apply {
                                            setBackgroundColor(AndroidColor.rgb(96, 165, 250))
                                            setOnLongClickListener { v ->
                                                val clip = ClipData(ClipDescription("screenshot.png", arrayOf("image/png")), ClipData.Item(uri))
                                                v.startDragAndDrop(clip, View.DragShadowBuilder(v), null, View.DRAG_FLAG_GLOBAL or View.DRAG_FLAG_GLOBAL_URI_READ)
                                            }
                                        }
                                    },
                                    modifier = Modifier.size(72.dp).testTag("drag-source"),
                                )
                                val assistantPick = rememberComposerAttachPicker { picked ->
                                    if (picked is ComposerPick.Read) assistant += PendingAttachment(picked.uri, picked.bytes, picked.filename, picked.mime, isImage = picked.mime.startsWith("image/"))
                                }
                                AgentComposer(
                                    value = TextFieldValue(""),
                                    onValueChange = {},
                                    onValueRewrite = {},
                                    fieldModifier = Modifier,
                                    placeholder = "Message the Assistant",
                                    pendingImages = assistant,
                                    imageError = null,
                                    sending = false,
                                    onOpenMenu = {},
                                    onRemoveImage = {},
                                    submitLabel = "Send",
                                    canSubmit = false,
                                    onSubmit = {},
                                    onDrop = assistantPick::drop,
                                    modifier = Modifier.testTag("assistant-card"),
                                )
                                val chatPick = rememberComposerAttachPicker { picked ->
                                    if (picked is ComposerPick.Read) chat += PendingAttachment(picked.uri, picked.bytes, picked.filename, picked.mime, isImage = picked.mime.startsWith("image/"))
                                }
                                Box(Modifier.weight(1f))
                                GlassComposer(
                                    modifier = Modifier.testTag("chat-card"),
                                    opaque = true,
                                    flat = true,
                                    onDrop = chatPick::drop,
                                    strip = { PendingAttachmentStrip(items = chat, enabled = true, onRemove = {}) },
                                ) {
                                    Box(Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 12.dp), contentAlignment = Alignment.CenterStart) {
                                        BasicTextField(value = "", onValueChange = {}, modifier = Modifier.fillMaxWidth())
                                        Text("Reply…", color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        compose.waitForIdle()
        val src = bounds("drag-source")
        val a = bounds("assistant-card")
        val c = bounds("chat-card")
        val start = src.center.x to src.center.y
        val overA = a.center.x to a.center.y
        val overC = c.center.x to (c.top + c.height * 0.6f)

        val down = SystemClock.uptimeMillis()
        touch(MotionEvent.ACTION_DOWN, down, start.first, start.second)
        // Long-press: the source starts the system drag.
        repeat(50) {
            Thread.sleep(16)
            touch(MotionEvent.ACTION_MOVE, down, start.first, start.second)
        }
        glide(down, start, overA)
        shot("android-assistant-dragover")
        glide(down, overA, overC)
        shot("android-chat-dragover")
        touch(MotionEvent.ACTION_UP, down, overC.first, overC.second)
        compose.waitUntil(15_000) { chat.isNotEmpty() }
        shot("android-chat-dropped")
        assertEquals(listOf("screenshot.png"), chat.map { it.filename })
        assertEquals(emptyList<String>(), assistant.map { it.filename })
    }
}
