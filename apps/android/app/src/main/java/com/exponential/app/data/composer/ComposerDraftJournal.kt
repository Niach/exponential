package com.exponential.app.data.composer

import java.io.File
import java.io.FileOutputStream
import java.security.MessageDigest
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject

/**
 * #ERR-59: what the person typed and the server has not taken yet, one small
 * file per (account, key) in app-private storage, so a crash or a kill never
 * loses it. Deliberately NOT a database: it must work while SQLite cannot
 * allocate. Every change reaches the disk [delayMs] later (keystrokes in
 * between are one write), off the caller's thread, by write + fsync + rename:
 * a kill leaves the old or the new text, never half of one. A blank text is
 * kept too: it is a delete the server still has to hear.
 */
class ComposerDraftJournal(
    private val dir: File,
    private val delayMs: Long = DELAY_MS,
    private val onError: (Throwable) -> Unit = {},
) {
    @Serializable
    data class Record(
        val accountId: String,
        val key: String,
        /** Empty = typed before the target's team was known. */
        val teamId: String,
        val text: String,
        val state: JsonObject? = null,
        val keep: Boolean = false,
    )

    private val executor: ScheduledExecutorService = Executors.newSingleThreadScheduledExecutor { run ->
        Thread(run, "composer-drafts").apply { isDaemon = true }
    }
    private val dispatcher = executor.asCoroutineDispatcher()

    /** Not on disk yet; null = the file goes. Guarded by itself. */
    private val pending = LinkedHashMap<ComposerDraftWriter.Id, Record?>()

    fun put(record: Record) = change(ComposerDraftWriter.Id(record.accountId, record.key), record)

    fun remove(id: ComposerDraftWriter.Id) = change(id, null)

    private fun change(id: ComposerDraftWriter.Id, record: Record?) {
        val first = synchronized(pending) {
            val empty = pending.isEmpty()
            pending[id] = record
            empty
        }
        if (first) executor.schedule(::drain, delayMs, TimeUnit.MILLISECONDS)
    }

    /** Everything pending to disk now (the app is going to the background). */
    fun flush() {
        executor.execute(::drain)
    }

    /** Every record a former process left behind; an unreadable file is skipped. */
    suspend fun load(): List<Record> = withContext(dispatcher) {
        dir.listFiles { file -> file.name.endsWith(SUFFIX) }.orEmpty().mapNotNull { file ->
            runCatching { JSON.decodeFromString(Record.serializer(), file.readText()) }.onFailure(onError).getOrNull()
        }
    }

    private fun drain() {
        val batch = synchronized(pending) { pending.toMap().also { pending.clear() } }
        for ((id, record) in batch) {
            runCatching { if (record == null) delete(id) else write(id, record) }.onFailure(onError)
        }
    }

    private fun write(id: ComposerDraftWriter.Id, record: Record) {
        dir.mkdirs()
        val file = file(id)
        val fresh = File(dir, "${file.name}.tmp")
        FileOutputStream(fresh).use { out ->
            out.write(JSON.encodeToString(Record.serializer(), record).toByteArray())
            out.fd.sync()
        }
        if (!fresh.renameTo(file)) error("the draft file could not be replaced")
    }

    private fun delete(id: ComposerDraftWriter.Id) {
        val file = file(id)
        if (!file.delete() && file.exists()) error("the draft file could not be deleted")
    }

    private fun file(id: ComposerDraftWriter.Id): File {
        val hash = MessageDigest.getInstance("SHA-256").digest("${id.accountId}\n${id.key}".toByteArray())
        return File(dir, hash.joinToString("") { "%02x".format(it) } + SUFFIX)
    }

    private companion object {
        const val DELAY_MS = 100L
        const val SUFFIX = ".json"
        val JSON = Json { ignoreUnknownKeys = true }
    }
}
