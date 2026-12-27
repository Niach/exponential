package com.exponential.app.data.net

import android.content.Context
import android.net.ConnectivityManager

/**
 * #EXP-2937: whether this phone has a network at all, asked at the moment a
 * request failed (never cached: a callback misses the network a background
 * restriction hid and gave back). Wi-Fi without internet counts as a network:
 * then the server is what can't be reached.
 */
object NetworkStatus {
    @Volatile internal var probe: () -> Boolean = { true }

    val online: Boolean get() = runCatching { probe() }.getOrDefault(true)

    fun install(context: Context) {
        val manager = context.getSystemService(ConnectivityManager::class.java) ?: return
        probe = { manager.activeNetwork != null }
    }
}
