package com.exponential.app.data.composer

import com.exponential.app.domain.ComposerDraft
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * #ERR-59: typed text outlives the process. A "process" here is a journal, a
 * writer and a bound field over the same directory; [Process.kill] drops all
 * of it with nothing flushed, and the server refuses every write unless told.
 * No fixed waits (EXP-2965: a slow disk outlasted them): a test waits for the
 * disk ([Process.onDisk]) or the server ([Process.landed], [Server.refusal]).
 */
class ComposerDraftJournalTest {
    @get:Rule val folder = TemporaryFolder()

    private val target = ComposerDraft.Target(ComposerDraft.Kind.Session, "chat-1")

    private class Server : ComposerDraftWriter.Transport {
        val rows = MutableStateFlow<Map<String, String>>(emptyMap())
        private val refused = MutableStateFlow(0)
        @Volatile var online = false

        /** The writer's debounce ran out and its write was refused. */
        suspend fun refusal() {
            withTimeout(LIMIT_MS) { refused.first { it > 0 } }
        }

        private fun refuse(): Nothing {
            refused.update { it + 1 }
            error("offline")
        }

        override suspend fun upsert(accountId: String, teamId: String, key: String, text: String) {
            if (!online) refuse()
            rows.value = rows.value + (key to text)
        }

        override suspend fun delete(accountId: String, key: String) {
            if (!online) refuse()
            rows.value = rows.value - key
        }
    }

    private inner class Process(val server: Server, private val dir: File) {
        val scope = CoroutineScope(Dispatchers.Unconfined + SupervisorJob())
        val journal = ComposerDraftJournal(dir, delayMs = 5) { throw AssertionError(it) }
        val writer = ComposerDraftWriter(scope, server, debounceMs = 20, journal = journal)
        val field = MutableStateFlow("")
        val binding = ComposerDraftBinding(
            scope,
            writer,
            { id ->
                combine(writer.localFlow(id), server.rows) { local, rows ->
                    ComposerDraft.field("", edited = false, local = local, synced = rows[id.key])
                }
            },
            field,
        ) { field.value = it }

        suspend fun start(teamId: String? = "team") = apply {
            writer.restore(journal.load())
            binding.bind("acc", target, teamId)
            settle()
        }

        /** Every change so far is on disk: both calls run on the journal's one thread. */
        suspend fun onDisk() {
            journal.flush()
            withTimeout(LIMIT_MS) { journal.load() }
        }

        /** The server took [text] and the writer let go of its local copy. */
        suspend fun landed(text: String) = withTimeout(LIMIT_MS) {
            server.rows.first { it[target.key] == text }
            writer.localFlow(ComposerDraftWriter.Id("acc", target.key)).first { it == null }
        }

        fun kill() = scope.cancel()
    }

    private suspend fun settle() = repeat(5) { yield() }

    private fun files(dir: File) = dir.list().orEmpty().toList()

    private fun rig(block: suspend (Server, File) -> Unit) = runBlocking { block(Server(), File(folder.root, "drafts")) }

    @Test
    fun `text the server never took is back after a kill`() = rig { server, dir ->
        val first = Process(server, dir).start()
        first.field.value = "a long"
        first.field.value = "a long thought\nüber zwei Zeilen"
        server.refusal()
        first.onDisk()
        first.kill()
        val second = Process(server, dir).start()
        assertEquals("a long thought\nüber zwei Zeilen", second.field.value)
        second.kill()
    }

    @Test
    fun `text typed before the team is known is kept and sent once it is`() = rig { server, dir ->
        val first = Process(server, dir).start(teamId = null)
        first.field.value = "typed early"
        first.onDisk()
        first.kill()
        server.online = true
        val second = Process(server, dir).start(teamId = null)
        assertEquals("typed early", second.field.value)
        assertEquals(emptyMap<String, String>(), server.rows.value)
        second.binding.bind("acc", target, "team")
        second.landed("typed early")
        assertEquals("typed early", server.rows.value[target.key])
        second.kill()
    }

    @Test
    fun `a restored draft goes to the server and its file goes`() = rig { server, dir ->
        val first = Process(server, dir).start()
        first.field.value = "kept"
        server.refusal()
        first.onDisk()
        assertEquals(1, files(dir).size)
        first.kill()
        server.online = true
        val second = Process(server, dir).start()
        second.landed("kept")
        second.onDisk()
        assertEquals("kept", server.rows.value[target.key])
        assertEquals("kept", second.field.value)
        assertEquals(emptyList<String>(), files(dir))
        second.kill()
    }

    @Test
    fun `a kill between Send and the outbox keeps the text`() = rig { server, dir ->
        val first = Process(server, dir).start()
        first.field.value = "send me"
        server.refusal()
        first.binding.holdForSend()
        first.field.value = ""
        first.onDisk()
        first.kill()
        val second = Process(server, dir).start()
        assertEquals("send me", second.field.value)
        second.kill()
    }

    @Test
    fun `a stored send clears the draft for good, offline too`() = rig { server, dir ->
        server.online = true
        val first = Process(server, dir).start()
        first.field.value = "send me"
        first.landed("send me")
        server.online = false
        val held = first.binding.holdForSend()
        first.field.value = ""
        first.binding.settleSent(held, "send me")
        first.onDisk()
        first.kill()
        val second = Process(server, dir).start()
        assertEquals("", second.field.value)
        second.kill()
    }

    @Test
    fun `a send that could not be stored puts the text back before newer text`() = rig { server, dir ->
        val process = Process(server, dir).start()
        process.field.value = "send me"
        val held = process.binding.holdForSend()
        process.field.value = ""
        process.field.value = "and this"
        process.binding.putBack(held, "send me")
        assertEquals("send me\n\nand this", process.field.value)
        process.kill()
    }

    @Test
    fun `a sign-out deletes the account's drafts`() = rig { server, dir ->
        val process = Process(server, dir).start()
        process.field.value = "private"
        server.refusal()
        process.onDisk()
        assertEquals(1, files(dir).size)
        process.writer.forget("acc")
        process.onDisk()
        assertEquals(emptyList<String>(), files(dir))
        process.kill()
    }

    private companion object {
        /** Far beyond any slow disk; only a wait that never ends reaches it. */
        const val LIMIT_MS = 30_000L
    }
}
