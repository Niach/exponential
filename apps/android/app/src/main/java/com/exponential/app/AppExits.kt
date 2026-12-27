package com.exponential.app

import android.app.ActivityManager
import android.app.Application
import android.app.ApplicationExitInfo
import android.content.SharedPreferences
import android.os.Build
import androidx.annotation.RequiresApi
import io.sentry.Breadcrumb
import io.sentry.Sentry
import io.sentry.SentryLevel
import kotlin.concurrent.thread

/**
 * #ERR-59: why Android ended the app's former processes. A process the system
 * kills (out of memory, a native abort) writes no crash report of its own, so
 * at the next start each such exit not told yet becomes one event: the
 * reason, when, how visible the app was and how much memory it held. ANRs are
 * left out (Sentry reports them itself). Everything is a TAG, not an extra:
 * GlitchTip's connector returns no extras, and Android's own [Exit.description]
 * is what names the cause ("excessive cpu … dur=… limit=…"). It shows only an
 * issue's newest event too, so each carries every remembered exit as a breadcrumb.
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
        REASON_CRASH, REASON_CRASH_NATIVE, REASON_EXCESSIVE, REASON_MEMORY_LIMITER, REASON_ANOMALY -> true
        // Android 17's per-app memory limit is REASON_OTHER until API 37.2.
        REASON_OTHER -> isMemoryLimiter(exit)
        // Reclaiming a cached app is normal; one the person is using is not.
        REASON_LOW_MEMORY, REASON_SIGNALED -> exit.importance <= IMPORTANCE_VISIBLE
        else -> false
    }

    private fun isMemoryLimiter(exit: Exit) =
        exit.reason == REASON_MEMORY_LIMITER || exit.description?.contains("MemoryLimiter") == true

    internal fun name(exit: Exit): String = if (isMemoryLimiter(exit)) "memory limit" else when (exit.reason) {
        REASON_CRASH -> "crash"
        REASON_CRASH_NATIVE -> "native crash"
        REASON_EXCESSIVE -> "excessive resource usage"
        REASON_LOW_MEMORY -> "low memory"
        REASON_SIGNALED -> "signal"
        REASON_ANOMALY -> "anomaly"
        else -> "reason ${exit.reason}"
    }

    /** What the event says of [exit]; [updatedMs] = when this version was installed. */
    internal fun tags(exit: Exit, updatedMs: Long): Map<String, String> = mapOf(
        "exit_reason" to name(exit),
        "exit_at" to java.time.Instant.ofEpochMilli(exit.atMs).toString(),
        "exit_version" to if (exit.atMs < updatedMs) "older" else "this",
        "exit_status" to exit.status.toString(),
        "exit_importance" to exit.importance.toString(),
        "exit_pss_mb" to (exit.pssKb / 1024).toString(),
        "exit_rss_mb" to (exit.rssKb / 1024).toString(),
        // A tag holds at most 200 characters, on one line.
        "exit_detail" to exit.description.orEmpty().replace(Regex("\\s+"), " ").trim().take(200).ifEmpty { "none" },
    )

    /** Once per process, off the main thread, after Sentry started. */
    fun report(app: Application, prefs: SharedPreferences) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        thread(name = "app-exits", isDaemon = true) {
            runCatching {
                val exits = read(app)
                val untold = untold(exits, prefs.getLong(KEY_TOLD, 0L))
                val updatedMs = app.packageManager.getPackageInfo(app.packageName, 0).lastUpdateTime
                val history = untold(exits, toldMs = 0L).map { tags(it, updatedMs) }
                for (exit in untold) send(exit, updatedMs, history)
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

    private fun send(exit: Exit, updatedMs: Long, history: List<Map<String, String>>) {
        Sentry.captureMessage("App ended by Android: ${name(exit)}", SentryLevel.WARNING) { scope ->
            scope.fingerprint = listOf("app-exit", name(exit))
            for ((key, value) in tags(exit, updatedMs)) scope.setTag(key, value)
            for (told in history) scope.addBreadcrumb(
                Breadcrumb().apply {
                    category = "app-exit"
                    message = told.entries.joinToString { (key, value) -> "${key.removePrefix("exit_")}=$value" }
                },
            )
        }
    }

    // ApplicationExitInfo's constants (API 30), inlined at compile time.
    internal const val REASON_SIGNALED = ApplicationExitInfo.REASON_SIGNALED
    internal const val REASON_LOW_MEMORY = ApplicationExitInfo.REASON_LOW_MEMORY
    internal const val REASON_CRASH = ApplicationExitInfo.REASON_CRASH
    internal const val REASON_CRASH_NATIVE = ApplicationExitInfo.REASON_CRASH_NATIVE
    internal const val REASON_EXCESSIVE = ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE
    internal const val REASON_OTHER = ApplicationExitInfo.REASON_OTHER
    // Added in API 37.2, later than this compileSdk.
    internal const val REASON_MEMORY_LIMITER = 17
    internal const val REASON_ANOMALY = 18
    private const val IMPORTANCE_VISIBLE = ActivityManager.RunningAppProcessInfo.IMPORTANCE_VISIBLE
    // A new key when the event says more: the exits Android still remembers are told once again.
    private const val KEY_TOLD = "exits_told_at_v2"
}
