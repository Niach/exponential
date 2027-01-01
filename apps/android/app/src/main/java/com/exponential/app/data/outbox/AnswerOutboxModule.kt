package com.exponential.app.data.outbox

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.exponential.app.Observability
import com.exponential.app.data.api.SessionsApi
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.electric.MessageSnapshot
import com.exponential.app.domain.TransportErrors
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.failedAction
import dagger.Module
import dagger.Provides
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.android.qualifiers.ApplicationContext
import dagger.hilt.components.SingletonComponent
import java.io.File
import java.util.concurrent.TimeUnit
import javax.inject.Singleton
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

@Module
@InstallIn(SingletonComponent::class)
object AnswerOutboxModule {
    private const val TAG = "AnswerOutbox"

    @Provides
    @Singleton
    fun answerOutbox(@ApplicationContext context: Context, auth: AuthRepository, holder: DatabaseHolder, sessionsApi: SessionsApi, snapshot: MessageSnapshot): AnswerOutbox = AnswerOutbox(
        // Never in a backup: another phone must not send it again.
        file = File(context.noBackupFilesDir, "answer-outbox.json"),
        scope = CoroutineScope(
            SupervisorJob() + Dispatchers.IO + CoroutineExceptionHandler { _, e -> Observability.nonFatal(TAG, "outbox job failed", e) },
        ),
        send = sessionsApi::answer,
        signedIn = { auth.accounts.value.filter { it.token != null }.map { it.id }.toSet() },
        card = { accountId, messageId ->
            val row = holder.database(accountId).messageDao().getById(messageId) ?: snapshot.fetch(accountId, messageId)
            when {
                row == null -> AnswerOutbox.Card.Gone
                row.answeredAt != null -> AnswerOutbox.Card.Answered
                else -> AnswerOutbox.Card.Waiting
            }
        },
        wake = { AnswerOutboxWorker.schedule(context) },
        report = { message, error -> Observability.nonFatal(TAG, message, error) },
    )
}

/** The OS's wake-up for a kept answer: once there is a network, also after the app was closed. */
class AnswerOutboxWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    @EntryPoint
    @InstallIn(SingletonComponent::class)
    interface Deps {
        fun answerOutbox(): AnswerOutbox
    }

    override suspend fun doWork(): Result {
        val outbox = EntryPointAccessors.fromApplication(applicationContext, Deps::class.java).answerOutbox()
        return if (outbox.flush()) Result.success() else Result.retry()
    }

    companion object {
        private const val NAME = "answer-outbox"

        fun schedule(context: Context) {
            val request = OneTimeWorkRequestBuilder<AnswerOutboxWorker>()
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .setBackoffCriteria(BackoffPolicy.LINEAR, 30, TimeUnit.SECONDS)
                .build()
            WorkManager.getInstance(context).enqueueUniqueWork(NAME, ExistingWorkPolicy.REPLACE, request)
        }
    }
}

/** The cards whose answer waits on this phone ([AnswerOutbox.locked]): a card drawn anywhere reads it. */
val LocalAnsweringCards = compositionLocalOf<Set<String>> { emptySet() }

@Composable
fun applicationAnswerOutbox(): AnswerOutbox {
    val context = LocalContext.current.applicationContext
    return remember(context) { EntryPointAccessors.fromApplication(context, AnswerOutboxWorker.Deps::class.java).answerOutbox() }
}

/** The outbox's word, toasted wherever the member is. */
@Composable
fun AnswerOutboxNotices(outbox: AnswerOutbox) {
    val toaster = LocalToaster.current
    LaunchedEffect(outbox) {
        outbox.notices.collect { notice ->
            when (notice) {
                is AnswerOutbox.Notice.Kept -> toaster.info(TransportErrors.KEPT_TITLE, notice.kind.kept)
                is AnswerOutbox.Notice.Refused -> toaster.failedAction(notice.verb, notice.thing, notice.message)
            }
        }
    }
}
