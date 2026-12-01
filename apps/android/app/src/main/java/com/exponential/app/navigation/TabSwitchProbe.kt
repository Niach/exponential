package com.exponential.app.navigation

import android.os.Build
import android.util.Log
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalView

/**
 * #EXP-2244: how long a top-tab switch waits. [start] stamps the switch
 * ([selectTab]); each tab root marks the frame that first draws it
 * ([FRAME]) and the frame that first draws its real rows ([CONTENT], never a
 * skeleton), and the probe logs both as milliseconds since the switch: once
 * when the stage is COMPOSED (`composed=`) and once when a frame holding it
 * is committed (`ms=`; a stage composed during layout, as a Scaffold's body
 * is, may be reported one frame late).
 *
 * OFF by default: `adb shell setprop log.tag.ExpTabProbe DEBUG` turns it on
 * (read when a switch starts), then `adb logcat -s ExpTabProbe`. Off, a mark
 * costs one volatile read per recomposition of its tab root.
 */
object TabSwitchProbe {
    const val TAG = "ExpTabProbe"
    const val FRAME = "frame"
    const val CONTENT = "content"

    private class Pending(val tab: String, val startNanos: Long, val seq: Int) {
        @Volatile var frame = false
        @Volatile var content = false
        @Volatile var frameComposed = false
        @Volatile var contentComposed = false
    }

    @Volatile
    private var pending: Pending? = null
    private var seq = 0

    fun start(tab: String) {
        if (!Log.isLoggable(TAG, Log.DEBUG)) {
            pending = null
            return
        }
        seq += 1
        pending = Pending(tab, System.nanoTime(), seq)
        Log.d(TAG, "switch seq=$seq tab=$tab")
    }

    /** True while [tab]'s switch still waits for [stage]. */
    fun waits(tab: String, stage: String): Boolean {
        val p = pending ?: return false
        return p.tab == tab && !(if (stage == FRAME) p.frame else p.content)
    }

    /** [stage] of [tab] was composed (logged once per switch). */
    fun composed(tab: String, stage: String) {
        val p = pending ?: return
        if (p.tab != tab) return
        if (stage == FRAME) {
            if (p.frameComposed) return
            p.frameComposed = true
        } else {
            if (p.contentComposed) return
            p.contentComposed = true
        }
        Log.d(TAG, "seq=${p.seq} tab=$tab stage=$stage composed=${millis(p)}")
    }

    private fun millis(p: Pending): String =
        "%.1f".format(java.util.Locale.ROOT, (System.nanoTime() - p.startNanos) / 1_000_000.0)

    /** The frame carrying [stage] of [tab] was committed. */
    fun reached(tab: String, stage: String) {
        val p = pending ?: return
        if (p.tab != tab) return
        if (stage == FRAME) {
            if (p.frame) return
            p.frame = true
        } else {
            if (p.content) return
            p.content = true
        }
        Log.d(TAG, "seq=${p.seq} tab=$tab stage=$stage ms=${millis(p)}")
        if (p.frame && p.content) pending = null
    }
}

/** The tab a screen deep inside a tab root marks for (the Assistant's
 *  transcript); null = no tab root above. */
val LocalTabProbe = staticCompositionLocalOf<String?> { null }

/**
 * Marks [stage] of [tab] once [ready] is composed: the mark lands when the
 * frame holding this composition is committed (the next loop turn before
 * API 29).
 */
@Composable
fun TabProbeMark(tab: String?, stage: String, ready: Boolean = true) {
    if (tab == null || !ready) return
    val view = LocalView.current
    SideEffect {
        if (!TabSwitchProbe.waits(tab, stage)) return@SideEffect
        TabSwitchProbe.composed(tab, stage)
        if (Build.VERSION.SDK_INT >= 29) {
            view.viewTreeObserver.registerFrameCommitCallback { TabSwitchProbe.reached(tab, stage) }
            view.invalidate()
        } else {
            view.post { TabSwitchProbe.reached(tab, stage) }
        }
    }
}
