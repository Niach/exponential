package com.exponential.app.ui.chat

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.MutatePriority
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.node.RootForTest
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.session.TranscriptFollower
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLooper

/**
 * #EXP-2520 chats.json FOLLOW on Android: a reader scrolled up in a chat's
 * Conversation keeps the exact first visible row and its offset while new
 * messages land (no jump), and THE jump circle wears THE new-messages hint
 * (the CountBadge) counting them. `EXP_ANDROID_SHOTS=<dir>` also writes
 * `transcript-follow-{before,after}.png`.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
// Its OWN sandbox (a distinct instrumentation config = fresh statics): the
// scroll and the test thread's state writes otherwise strand Compose's global
// snapshot observer for the next Compose class in the shared sandbox
// (AnswerModeTest's writes then never recompose).
@Config(
    sdk = [35],
    qualifiers = "w412dp-h915dp-420dpi",
    application = android.app.Application::class,
    instrumentedPackages = ["com.exponential.app.ui.chat.transcriptfollow"],
)
class TranscriptFollowTest {

    private fun message(n: Int) = SessionTree.SessionChatRow.MessageRow(
        id = "m$n",
        author = if (n % 2 == 0) "user" else "agent",
        authorId = if (n % 2 == 0) "u1" else null,
        body = if (n % 2 == 0) "Message $n: how far along is the release?" else
            "Reply $n: three PRs are queued and the Android fix goes first. The merge train picks them up in order.",
        queued = false,
    )

    @Test
    fun `a new message while scrolled up keeps the first visible row and its offset`() {
        val rows = mutableStateOf((1..30).map(::message))
        val state = LazyListState()
        val controller = Robolectric.buildActivity(ComponentActivity::class.java)
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        val activity = controller.setup().get()
        activity.setContent {
            ExponentialTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground, androidx.compose.ui.platform.LocalInspectionMode provides true) {
                    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
                        ChatConversation(
                            rows = rows.value,
                            rootId = "r1",
                            meta = { null },
                            onOpenCard = {},
                            onAnswer = { _, _, _ -> },
                            onDecidePlan = { _, _, _ -> },
                            canUnqueue = { false },
                            onUnqueue = {},
                            modifier = Modifier.fillMaxSize(),
                            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
                            state = state,
                            jumpBottomInset = 24.dp,
                            viewerId = "u1",
                        )
                    }
                }
            }
        }
        val root = activity.window.decorView
        val metrics = activity.resources.displayMetrics
        fun settle(times: Int = 20) = repeat(times) {
            ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
            root.measure(View.MeasureSpec.makeMeasureSpec(metrics.widthPixels, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(metrics.heightPixels, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, metrics.widthPixels, metrics.heightPixels)
        }
        fun tagged(tag: String): SemanticsNode? {
            val owner = (findCompose(root) ?: error("no compose root")).semanticsOwner
            fun all(n: SemanticsNode): List<SemanticsNode> = listOf(n) + n.children.flatMap { all(it) }
            return all(owner.unmergedRootSemanticsNode).firstOrNull { it.config.getOrNull(SemanticsProperties.TestTag) == tag }
        }
        fun shot(name: String) {
            val dir = System.getenv("EXP_ANDROID_SHOTS")?.takeIf { it.isNotBlank() } ?: return
            val bitmap = Bitmap.createBitmap(metrics.widthPixels, metrics.heightPixels, Bitmap.Config.ARGB_8888)
            root.draw(Canvas(bitmap))
            File(dir).mkdirs()
            File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
        settle()
        // Opens on the newest row, following: no circle.
        assertFalse("opens at the bottom", state.canScrollForward)
        assertNull("no jump circle at the bottom", tagged("jump-to-bottom"))

        // The reader drags the history down, well past the slack: a
        // user-priority scroll that stays in progress across frames (as a
        // finger does), never a real MotionEvent (touch mode is process-wide
        // and would leak into the next Robolectric test).
        val scope = kotlinx.coroutines.MainScope()
        scope.launch {
            state.scroll(MutatePriority.UserInput) {
                repeat(12) {
                    scrollBy(-80f * metrics.density)
                    delay(16)
                }
            }
        }
        repeat(30) {
            ShadowLooper.idleMainLooper(16, TimeUnit.MILLISECONDS)
            root.measure(View.MeasureSpec.makeMeasureSpec(metrics.widthPixels, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(metrics.heightPixels, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, metrics.widthPixels, metrics.heightPixels)
        }
        settle()
        assertTrue("scrolled up", state.canScrollForward)
        assertNotNull("the jump circle shows off the tail", tagged("jump-to-bottom"))
        assertNull("no hint before anything lands", tagged("jump-to-bottom-hint"))
        shot("transcript-follow-before")

        val index = state.firstVisibleItemIndex
        val offset = state.firstVisibleItemScrollOffset
        // Three messages land one after another, the last a long one.
        for (n in 31..33) {
            rows.value = rows.value + message(n)
            settle(6)
        }
        settle()
        assertEquals("the first visible row stays", index, state.firstVisibleItemIndex)
        assertEquals("at its exact offset", offset, state.firstVisibleItemScrollOffset)
        assertTrue("still off the tail", state.canScrollForward)
        val hint = tagged("jump-to-bottom-hint")
        assertNotNull("THE new-messages hint shows", hint)
        assertEquals(
            "it counts the three",
            "3",
            hint!!.children.firstNotNullOfOrNull { it.config.getOrNull(SemanticsProperties.Text)?.firstOrNull()?.text }
                ?: hint.config.getOrNull(SemanticsProperties.Text)?.firstOrNull()?.text,
        )
        shot("transcript-follow-after")
        scope.cancel()
        controller.pause().stop().destroy()
    }

    @Test
    fun `the follower counts rows only off the tail and clears on send and jump`() {
        val f = TranscriptFollower(slackPx = 84f)
        assertTrue(f.rows(1, following = true).follow)
        assertEquals(0, f.unseen)
        assertFalse(f.scrolled(400f, down = false).follow)
        assertFalse(f.rows(2, following = false).follow)
        assertEquals(2, f.unseen)
        // Scrolling never adds; back inside the slack follows and clears.
        assertFalse(f.scrolled(200f, down = true).follow)
        assertEquals(2, f.unseen)
        assertTrue(f.scrolled(10f, down = true).follow)
        assertEquals(0, f.unseen)
        // Held (a deep link): rows still count, nothing follows.
        f.scrolled(400f, down = false)
        assertFalse(f.rows(1, following = true, held = true).follow)
        assertEquals(1, f.unseen)
        assertTrue(f.send().follow)
        assertEquals(0, f.unseen)
        f.scrolled(400f, down = false)
        f.rows(150, following = false)
        assertEquals(99, f.unseen)
        assertTrue(f.jump().follow)
        assertEquals(0, f.unseen)
    }

    private fun findCompose(view: View): RootForTest? = when {
        view is RootForTest -> view
        view is android.view.ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { findCompose(view.getChildAt(it)) }
        else -> null
    }
}
