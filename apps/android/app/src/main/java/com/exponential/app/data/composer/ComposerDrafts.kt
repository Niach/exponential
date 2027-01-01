package com.exponential.app.data.composer

import com.exponential.app.data.api.ComposerDraftsApi
import com.exponential.app.data.api.UpsertComposerDraftInput
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.Observability
import com.exponential.app.domain.ComposerDraft
import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import java.io.File
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * #FEED-219: the app's one composer-draft writer ([ComposerDraftWriter] over
 * tRPC + Room) and the synced/local reads every [ComposerDraftBinding] follows.
 * App-scoped: a write outlives the screen that typed it.
 */
@Singleton
class ComposerDrafts @Inject constructor(
    @ApplicationContext context: Context,
    private val api: ComposerDraftsApi,
    private val holder: DatabaseHolder,
) {
    val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    /** #ERR-59: beside the databases, never in one (and never backed up). */
    private val journal = ComposerDraftJournal(File(context.noBackupFilesDir, "composer-drafts")) { err ->
        Observability.nonFatal("ComposerDrafts", "draft file failed", err)
    }

    val writer = ComposerDraftWriter(
        scope,
        object : ComposerDraftWriter.Transport {
            override suspend fun upsert(accountId: String, teamId: String, key: String, text: String) {
                val row = api.upsert(accountId, UpsertComposerDraftInput(teamId = teamId, key = key, text = text))
                // The shape echoes it too; mirroring now keeps `synced` equal
                // to what was written the moment the local copy goes.
                holder.database(forAccountId = accountId).composerDraftDao().upsert(row)
            }

            override suspend fun upsertState(
                accountId: String,
                teamId: String,
                key: String,
                text: String,
                state: kotlinx.serialization.json.JsonObject,
            ) {
                val row = api.upsert(accountId, UpsertComposerDraftInput(teamId = teamId, key = key, text = text, state = state))
                holder.database(forAccountId = accountId).composerDraftDao().upsert(row)
            }

            override suspend fun delete(accountId: String, key: String) {
                api.delete(accountId, key)
                holder.database(forAccountId = accountId).composerDraftDao().deleteByKey(key)
            }
        },
        journal = journal,
    )

    /** Done once the drafts of a former process are back ([ComposerDraftWriter.restore]). */
    val restored = scope.launch { writer.restore(journal.load()) }

    /** What an untouched field shows for [id]: local, else synced, else empty. */
    fun shown(id: ComposerDraftWriter.Id): Flow<String> =
        combine(
            writer.localFlow(id),
            holder.database(forAccountId = id.accountId).composerDraftDao().observeByKey(id.key).map { it?.text },
        ) { local, synced -> ComposerDraft.field(field = "", edited = false, local = local, synced = synced) }

    /** The app hides: every pending draft to disk and to the server now. */
    fun flushAll() {
        journal.flush()
        writer.flushAll()
    }

    /** The app is in front again: the writes that failed meanwhile. */
    fun retry() = writer.flushAll()

    /** A deliberate sign-out of [accountId] (never an expiry). */
    fun signOut(accountId: String) {
        scope.launch {
            restored.join()
            writer.forget(accountId)
        }
    }
}
