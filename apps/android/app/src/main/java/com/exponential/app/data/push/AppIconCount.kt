package com.exponential.app.data.push

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * #ERR-59: the app icon's number, counted at most once while the app is
 * hidden and kept across processes ([load] / [save]: one string). The number
 * of other accounts than the ones asked for is never used.
 */
internal class AppIconCount(private val load: () -> String?, private val save: (String?) -> Unit) {
    /** [whole] = every account was read; a number that misses one is never kept. */
    class Read(val number: Int, val whole: Boolean)

    private val lock = Mutex()

    suspend fun count(accounts: List<String>, inFront: () -> Boolean, read: suspend () -> Read): Int {
        if (inFront()) return read().number
        return lock.withLock {
            val key = accounts.sorted().joinToString(",") + "="
            val kept = load()?.takeIf { it.startsWith(key) }?.removePrefix(key)?.toIntOrNull()
            if (kept != null) return@withLock kept
            val now = read()
            // Opened meanwhile: the rows change again.
            if (now.whole && !inFront()) save("$key${now.number}")
            now.number
        }
    }

    fun forget() = save(null)
}
