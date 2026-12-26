package com.exponential.app

import android.app.ActivityManager
import android.app.Application
import android.app.ApplicationExitInfo
import android.content.SharedPreferences
import android.os.Build
import androidx.annotation.RequiresApi
import io.sentry.Sentry
import io.sentry.SentryLevel
import kotlin.concurrent.thread

/**
 * #ERR-59: why Android ended the app's former processes. A process the system
 * kills (out of memory, a native abort) writes no crash report of its own, so
 * at the next start each such exit not told yet becomes one event: the
 * reason, when, how visible the app was and how much memory it held. ANRs are
 * left out (Sentry reports them itself).
 */
object AppExits {
    internal data class Exit(
        val atMs: Long,
        val reason: Int,
        val status: Int,
        val importance: Int,
        val pssKb: Long,
        val rssKb: Long,
        val description: String?,
    )

    /** The exits worth an event, oldest first: newer than [toldMs], and not what Android does to any idle app. */
    internal fun untold(exits: List<Exit>, toldMs: Long): List<Exit> =
        exits.filter { it.atMs > toldMs && isFailure(it) }.sortedBy { it.atMs }

    private fun isFailure(exit: Exit): Boolean = when (exit.reason) {
        REASON_CRASH, REASON_CRASH_NATIVE, REASON_EXCESSIVE -> true
        // Reclaiming a cached app is normal; one the person is using is not.
        REASON_LOW_MEMORY, REASON_SIGNALED -> exit.importance <= IMPORTANCE_VISIBLE
        else -> false
    }

    internal fun name(reason: Int): String = when (reason) {
        REASON_CRASH -> "crash"
        REASON_CRASH_NATIVE -> "native crash"
        REASON_EXCESSIVE -> "excessive resource usage"
        REASON_LOW_MEMORY -> "low memory"
        REASON_SIGNALED -> "signal"
        else -> "reason $reason"
    }

    /** Once per process, off the main thread, after Sentry started. */
    fun report(app: Application, prefs: SharedPreferences) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        thread(name = "app-exits", isDaemon = true) {
            runCatching {
                val untold = untold(read(app), prefs.getLong(KEY_TOLD, 0L))
                for (exit in untold) send(exit)
                untold.lastOrNull()?.let { prefs.edit().putLong(KEY_TOLD, it.atMs).apply() }
            }
        }
    }

    @RequiresApi(Build.VERSION_CODES.R)
    private fun read(app: Application): List<Exit> =
        app.getSystemService(ActivityManager::class.java)
            .getHistoricalProcessExitReasons(app.packageName, 0, 0)
            .filter { it.processName == app.packageName }
            .map { Exit(it.timestamp, it.reason, it.status, it.importance, it.pss, it.rss, it.description) }

    private fun send(exit: Exit) {
        Sentry.captureMessage("App ended by Android: ${name(exit.reason)}", SentryLevel.WARNING) { scope ->
            scope.fingerprint = listOf("app-exit", exit.reason.toString())
            scope.setTag("exit_reason", name(exit.reason))
            scope.setExtra("at", java.time.Instant.ofEpochMilli(exit.atMs).toString())
            scope.setExtra("status", exit.status.toString())
            scope.setExtra("importance", exit.importance.toString())
            scope.setExtra("pssKb", exit.pssKb.toString())
            scope.setExtra("rssKb", exit.rssKb.toString())
            scope.setExtra("description", exit.description.orEmpty().take(200))
        }
    }

    // ApplicationExitInfo's constants (API 30), inlined at compile time.
    internal const val REASON_SIGNALED = ApplicationExitInfo.REASON_SIGNALED
    internal const val REASON_LOW_MEMORY = ApplicationExitInfo.REASON_LOW_MEMORY
    internal const val REASON_CRASH = ApplicationExitInfo.REASON_CRASH
    internal const val REASON_CRASH_NATIVE = ApplicationExitInfo.REASON_CRASH_NATIVE
    internal const val REASON_EXCESSIVE = ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE
    private const val IMPORTANCE_VISIBLE = ActivityManager.RunningAppProcessInfo.IMPORTANCE_VISIBLE
    private const val KEY_TOLD = "exits_told_at"
}
