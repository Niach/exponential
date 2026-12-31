package com.exponential.app.ui.components

import androidx.activity.ComponentActivity
import java.util.concurrent.TimeUnit
import org.junit.rules.ExternalResource
import org.robolectric.android.controller.ActivityController
import org.robolectric.shadows.ShadowChoreographer
import org.robolectric.shadows.ShadowLooper
import org.robolectric.shadows.ShadowTrace

/**
 * The activities a test's rigs open, closed after it (#EXP-3026). An open one
 * keeps its composition, and every `delay` loop in it (the working mark, a
 * clock) wakes on a wall-clock timer thread and posts to Compose's main
 * dispatcher and the main Choreographer during LATER tests. When that post
 * meets Robolectric's reset between two tests, its message is dropped while
 * the Choreographer still counts a frame as scheduled: no frame runs in the
 * next test, so its window never attaches ("Cannot locate windowRecomposer"),
 * and the dispatcher never recomposes again in this JVM.
 */
class RigActivities : ExternalResource() {
    private val open = mutableListOf<ActivityController<ComponentActivity>>()

    /**
     * Sets the activity up, its window attached. With [framesByClock] frames
     * then come only as the rig moves the clock: by default Robolectric runs a
     * requested frame at once, so one `idle` never returns while a spinner is
     * on screen (it shows 150 ms of wall-clock time into a pending press).
     */
    fun setup(controller: ActivityController<ComponentActivity>, framesByClock: Boolean = true): ComponentActivity {
        open += controller
        return controller.setup().get().also { ShadowChoreographer.setPaused(framesByClock) }
    }

    /** Closes them all, then runs what their compositions still had pending. */
    fun close() {
        open.forEach { it.close() }
        open.clear()
        repeat(10) {
            ShadowLooper.idleMainLooper(100, TimeUnit.MILLISECONDS)
            ShadowTrace.reset()
        }
    }

    override fun after() = close()
}
