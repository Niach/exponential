package com.exponential.app.data.composer

import com.exponential.app.domain.ComposerDraft
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

/**
 * #FEED-219 (fixture `composer-draft.json`): the writer for composer drafts,
 * the Android twin of web `lib/composer-drafts.ts`. Writes are DEBOUNCED per
 * (account, key) ([ComposerDraft.DEBOUNCE_MS] after the last keystroke) and
 * FLUSHED at once when a composer goes away, after a send settles and when
 * the app goes to the background. Until a write has landed, its text is the
 * key's LOCAL copy ([local]), so a composer that remounts in between never
 * shows an older synced row. A failed write is silent: the local copy stays
 * and the next write retries. #ERR-59: that local copy is also on disk
 * ([ComposerDraftJournal]) until the write lands, and comes back with
 * [restore] after a crash or a kill.
 *
 * Every call runs on [scope]'s (single, main) thread; no locks.
 */
class ComposerDraftWriter(
    private val scope: CoroutineScope,
    private val transport: Transport,
    private val debounceMs: Long = ComposerDraft.DEBOUNCE_MS,
    private val journal: ComposerDraftJournal? = null,
) {
    interface Transport {
        /** Upsert the row (and mirror it locally, so the synced copy matches). */
        suspend fun upsert(accountId: String, teamId: String, key: String, text: String)

        /** Delete the row (and locally). */
        suspend fun delete(accountId: String, key: String)

        /** #EXP-2696: upsert a `new` row with its restorable [state]. */
        suspend fun upsertState(accountId: String, teamId: String, key: String, text: String, state: JsonObject) =
            upsert(accountId, teamId, key, text)
    }

    data class Id(val accountId: String, val key: String)

    /**
     * #EXP-2696: a `new` row's write carries its [state]; [keep] =
     * `composerHasContent` (text, a title or a file), which replaces the
     * blank-text rule: picks alone never keep a row.
     */
    data class StateWrite(val state: JsonObject, val keep: Boolean)

    private class Entry(var teamId: String, var text: String, var state: StateWrite? = null) {
        var timer: Job? = null
        var writing = false
        var dirty = false
    }

    private val entries = mutableMapOf<Id, Entry>()
    private val locals = MutableStateFlow<Map<Id, String>>(emptyMap())

    private fun publish() {
        locals.value = entries.mapValues { it.value.text }
    }

    /** The key's own write not yet landed (null = nothing pending). */
    fun local(id: Id): String? = entries[id]?.text

    /** The state of that write (a `new` row only). */
    fun localState(id: Id): JsonObject? = entries[id]?.state?.state

    fun localFlow(id: Id): Flow<String?> = locals.map { it[id] }.distinctUntilChanged()

    /** Record the field's text; it is written [debounceMs] later, or at once. */
    fun write(id: Id, teamId: String, text: String, now: Boolean = false, state: StateWrite? = null) {
        val entry = entries.getOrPut(id) { Entry(teamId, text) }
        entry.teamId = teamId
        entry.text = text
        entry.state = state
        entry.dirty = true
        publish()
        record(id, entry)
        entry.timer?.cancel()
        entry.timer = null
        if (now) {
            flush(id)
            return
        }
        schedule(id, entry)
    }

    /** The key's team became known: text typed before that can go out now. */
    fun team(id: Id, teamId: String) {
        val entry = entries[id] ?: return
        if (teamId.isEmpty() || entry.teamId == teamId) return
        entry.teamId = teamId
        entry.dirty = true
        record(id, entry)
        entry.timer?.cancel()
        schedule(id, entry)
    }

    /**
     * #ERR-59: the drafts a former process never got to the server are local
     * copies again and go out now. A key typed into since the start wins.
     */
    fun restore(records: List<ComposerDraftJournal.Record>) {
        val back = records.mapNotNull { record ->
            val id = Id(record.accountId, record.key)
            if (id in entries) return@mapNotNull null
            entries[id] = Entry(record.teamId, record.text, record.state?.let { StateWrite(it, record.keep) })
                .apply { dirty = true }
            id
        }
        if (back.isEmpty()) return
        publish()
        back.forEach(::flush)
    }

    /** A deliberate sign-out: the account's unsent drafts go, on disk too. */
    fun forget(accountId: String) {
        for (id in entries.keys.filter { it.accountId == accountId }) {
            entries.remove(id)?.timer?.cancel()
            journal?.remove(id)
        }
        publish()
    }

    private fun record(id: Id, entry: Entry) {
        journal?.put(
            ComposerDraftJournal.Record(
                accountId = id.accountId,
                key = id.key,
                teamId = entry.teamId,
                text = entry.text,
                state = entry.state?.state,
                keep = entry.state?.keep == true,
            ),
        )
    }

    private fun schedule(id: Id, entry: Entry) {
        entry.timer = scope.launch {
            delay(debounceMs)
            entry.timer = null
            flushNow(id)
        }
    }

    /** Write the key's pending text now (no-op when nothing is due). */
    fun flush(id: Id) {
        val entry = entries[id] ?: return
        entry.timer?.cancel()
        entry.timer = null
        if (entry.writing || !entry.dirty) return
        scope.launch { flushNow(id) }
    }

    /** Write every pending draft now (the app is going to the background). */
    fun flushAll() {
        for (id in entries.keys.toList()) flush(id)
    }

    private suspend fun flushNow(id: Id) {
        val entry = entries[id] ?: return
        entry.timer?.cancel()
        entry.timer = null
        // No team yet: the server would refuse it; [team] sends it later.
        if (entry.writing || !entry.dirty || entry.teamId.isEmpty()) return
        val text = entry.text
        val state = entry.state
        entry.dirty = false
        entry.writing = true
        try {
            when {
                state != null && state.keep -> transport.upsertState(id.accountId, entry.teamId, id.key, text, state.state)
                state != null -> transport.delete(id.accountId, id.key)
                else -> when (val write = ComposerDraft.write(text)) {
                    is ComposerDraft.Write.Upsert -> transport.upsert(id.accountId, entry.teamId, id.key, write.text)
                    ComposerDraft.Write.Delete -> transport.delete(id.accountId, id.key)
                }
            }
        } catch (cancel: CancellationException) {
            entry.dirty = true
            throw cancel
        } catch (_: Throwable) {
            // Silent: the local copy stays, the next write retries.
            entry.dirty = true
        } finally {
            entry.writing = false
        }
        if (entries[id] !== entry) return
        if (entry.dirty && (entry.text != text || entry.state != state)) {
            // Typed while the write was in flight: write the newer text.
            if (entry.timer == null) flushNow(id)
            return
        }
        if (!entry.dirty && entry.timer == null) {
            entries.remove(id)
            journal?.remove(id)
            publish()
        }
    }
}
