package com.exponential.app.data.steer

import java.io.File

// #EDE-114 (chat-store.json S3): the chat store replaced the #PERF-9 stored
// tail. A session opens from the store; nothing writes or reads tail files
// any more (android-v0.14.151 read them into the store once, #EXP-2710 dropped
// that migration below the floor). A tail file an older build left behind is
// only deleted, with the account's other local data on a deliberate sign-out.

/**
 * The old tails on disk, app-private and per account: `<root>/<account>/<session>.tail`.
 * [forget] (signing out) deletes an account's tails.
 */
class SteerTailFiles(private val root: File) {
    private val lock = Any()

    fun forget(accountId: String) {
        synchronized(lock) { File(root, safe(accountId)).deleteRecursively() }
    }

    private fun safe(id: String) = id.replace(Regex("[^A-Za-z0-9._-]"), "_")
}
