package com.exponential.app.data.push

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.RemoteInput
import com.exponential.app.ExponentialApp
import com.exponential.app.R
import com.exponential.app.data.api.AnswerInput
import com.exponential.app.data.api.NotificationsApi
import com.exponential.app.data.api.SessionsApi
import com.exponential.app.data.api.SessionsSendInput
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.outbox.AnswerOutbox
import com.exponential.app.data.outbox.AnswerOutboxWorker
import com.exponential.app.data.electric.MessageSnapshot
import com.exponential.app.data.sealed.SealedKeys
import com.exponential.app.data.sealed.TreeKeyStore
import com.exponential.app.domain.InboxRoute
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * #EXP-1641 (notification-actions.json WHAT THEY DO): a notification action,
 * run in the app's process without opening it. Every mutation goes through
 * THE app's answer / send code ([SessionsApi.answer] / [SessionsApi.send]),
 * which re-seals a sealed card and seals into an encrypted chat with the tree
 * key exactly like the session page. A `sealed=1` push never leaves in
 * clear ([NotificationActions.route]): a reply is sealed for the push's
 * `rootId` without the session row, a card not synced here is read first
 * ([MessageSnapshot]) so the answer path can re-seal it. Success removes the
 * notification; a failure replaces it with [NotificationActions.FAILED],
 * opening the session.
 *
 * #VAPP-357 (APP ACTIONS): an app's own notification names no session; its
 * `app:<i>` runs the app's action on the server ([NotificationsApi.runAction])
 * and a failure opens the app's screen.
 */
class NotificationActionReceiver : BroadcastReceiver() {

    @EntryPoint
    @InstallIn(SingletonComponent::class)
    interface Deps {
        fun sessionsApi(): SessionsApi
        fun notificationsApi(): NotificationsApi
        fun databaseHolder(): DatabaseHolder
        fun treeKeyStore(): TreeKeyStore
        fun messageSnapshot(): MessageSnapshot
        fun answerOutbox(): AnswerOutbox
    }

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION) return
        val actionId = intent.getStringExtra(EXTRA_ACTION) ?: return
        val accountId = intent.getStringExtra(EXTRA_ACCOUNT) ?: return
        val sessionId = intent.getStringExtra(EXTRA_SESSION)
        val rowId = intent.getStringExtra(EXTRA_ROW)
        val openUri = intent.getStringExtra(EXTRA_OPEN) ?: return
        val notificationId = intent.getIntExtra(EXTRA_NOTIFICATION, 0)
        // #EXP-1815: a push's notification is tagged by its thread.
        val notificationTag = intent.getStringExtra(EXTRA_TAG)
        val text = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(REMOTE_INPUT_KEY)?.toString()?.trim()
        val app = context.applicationContext
        val deps = EntryPointAccessors.fromApplication(app, Deps::class.java)
        val pending = goAsync()
        scope.launch {
            val outcome = try {
                withTimeoutOrNull(TIMEOUT_MS) {
                    val appAction = NotificationActions.appActionIndex(actionId)
                    when {
                        appAction != null -> if (rowId != null && runAppAction(deps, accountId, rowId, appAction, intent.getBooleanExtra(EXTRA_TYPED, false), text)) Outcome.Done else Outcome.Failed
                        sessionId != null -> perform(app, deps, intent, actionId, accountId, sessionId, text)
                        else -> Outcome.Failed
                    }
                } ?: Outcome.Failed
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                // Offline, CONFLICT (answered elsewhere), a locked sealed card.
                Log.w(TAG, "notification action failed: ${err.javaClass.simpleName}")
                Outcome.Failed
            }
            try {
                when (outcome) {
                    Outcome.Done -> PushNotifier.finish(app, notificationTag, notificationId, typed = text != null)
                    Outcome.Kept -> showResult(app, R.string.notification_action_kept, notificationTag, notificationId, openUri)
                    Outcome.Failed -> showResult(app, R.string.notification_action_failed, notificationTag, notificationId, openUri)
                }
            } finally {
                pending.finish()
            }
        }
    }

    /** #VAPP-357: the app's action, run by the server; an empty typed value is never sent. */
    private suspend fun runAppAction(deps: Deps, accountId: String, rowId: String, action: Int, typed: Boolean, text: String?): Boolean {
        if (typed && text.isNullOrEmpty()) return false
        deps.notificationsApi().runAction(accountId, rowId, action, text.takeIf { typed })
        return true
    }

    /** What became of the press; `Failed` = refused here (nothing was sent). */
    private enum class Outcome { Done, Kept, Failed }

    private suspend fun perform(
        context: Context,
        deps: Deps,
        intent: Intent,
        actionId: String,
        accountId: String,
        sessionId: String,
        text: String?,
    ): Outcome {
        val sealed = intent.getBooleanExtra(EXTRA_SEALED, false)
        // A cold process: this account's cached tree keys, as the UI's cold start.
        SealedKeys.preload(deps.treeKeyStore().vault, listOf(accountId))
        val db = deps.databaseHolder().database(accountId)
        val api = deps.sessionsApi()
        val messageId = intent.getStringExtra(EXTRA_MESSAGE)
        val cardLocal = messageId != null && db.messageDao().getById(messageId)?.card != null
        val route = NotificationActions.route(actionId, sealed, intent.getStringExtra(EXTRA_ROOT), cardLocal)
        when (route) {
            NotificationActions.Route.Refuse -> return Outcome.Failed
            NotificationActions.Route.Send, is NotificationActions.Route.SendSealed -> {
                if (text.isNullOrEmpty()) return Outcome.Failed
                val input = SessionsSendInput.message(sessionId, text)
                if (route is NotificationActions.Route.SendSealed) {
                    api.sendSealed(accountId, input, route.rootId)
                } else {
                    api.send(accountId, input)
                }
                return Outcome.Done
            }
            // The card off the shape on demand; still none = nothing to re-seal.
            NotificationActions.Route.FetchThenAnswer ->
                if (messageId == null || deps.messageSnapshot().fetch(accountId, messageId)?.card == null) return Outcome.Failed
            NotificationActions.Route.Answer -> Unit
        }
        messageId ?: return Outcome.Failed
        val input = when {
            actionId == NotificationActions.APPROVE -> AnswerInput(messageId = messageId, decision = DECISION_APPROVED)
            actionId == NotificationActions.REQUEST_CHANGES -> {
                if (text.isNullOrEmpty()) return Outcome.Failed
                AnswerInput(messageId = messageId, decision = DECISION_REJECTED, feedback = text)
            }
            actionId == NotificationActions.ANSWER -> {
                if (text.isNullOrEmpty()) return Outcome.Failed
                AnswerInput(messageId = messageId, answer = text)
            }
            actionId.startsWith(NotificationActions.OPTION_PREFIX) -> {
                val label = intent.getStringExtra(EXTRA_LABEL) ?: return Outcome.Failed
                val questionId = intent.getStringExtra(EXTRA_QUESTION)
                if (questionId.isNullOrEmpty()) {
                    AnswerInput(messageId = messageId, answer = label, answers = AnswerInput.questionAnswers(listOf(label)))
                } else {
                    // #EXP-2292: answer the plan's one question and approve it.
                    AnswerInput(
                        messageId = messageId,
                        decision = DECISION_APPROVED,
                        answers = AnswerInput.planAnswers(mapOf(questionId to listOf(label))),
                    )
                }
            }
            else -> return Outcome.Failed
        }
        // #EXP-2937: stored first; the outbox goes on when this receiver's time is up.
        val outbox = deps.answerOutbox()
        val thing = if (input.decision != null) "the plan" else "the question"
        val result = withTimeoutOrNull(ANSWER_WAIT_MS) { outbox.answer(accountId, input, thing) }
        if (result == null) AnswerOutboxWorker.schedule(context)
        return if (result is AnswerOutbox.Result.Sent) Outcome.Done else Outcome.Kept
    }

    private fun showResult(context: Context, title: Int, notificationTag: String?, notificationId: Int, openUri: String) {
        val open = PendingIntent.getActivity(
            context,
            notificationId,
            openIntent(context, openUri),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(context, ExponentialApp.ISSUE_CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_notification)
            .setContentTitle(context.getString(title))
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        try {
            NotificationManagerCompat.from(context).notify(notificationTag, notificationId, notification)
        } catch (err: SecurityException) {
            Log.w(TAG, "notify denied: ${err.message}")
        }
    }

    companion object {
        private const val TAG = "NotificationAction"
        private const val ACTION = "com.exponential.app.action.NOTIFICATION_ACTION"
        private const val EXTRA_ACTION = "actionId"
        private const val EXTRA_ACCOUNT = "accountId"
        private const val EXTRA_SESSION = "sessionId"
        private const val EXTRA_ROW = "notificationRowId"
        private const val EXTRA_TYPED = "typed"
        private const val EXTRA_OPEN = "openUri"
        private const val EXTRA_MESSAGE = "messageId"
        private const val EXTRA_ROOT = "rootId"
        private const val EXTRA_LABEL = "label"
        private const val EXTRA_QUESTION = "questionId"
        private const val EXTRA_SEALED = "sealed"
        private const val EXTRA_NOTIFICATION = "notificationId"
        private const val EXTRA_TAG = "notificationTag"
        private const val REMOTE_INPUT_KEY = "text"
        private const val DECISION_APPROVED = "approved"
        private const val DECISION_REJECTED = "rejected"
        // A notification action's broadcast must finish well inside the
        // receiver's ANR window; a slower call counts as failed.
        private const val TIMEOUT_MS = 9_000L
        private const val ANSWER_WAIT_MS = 7_000L

        private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

        private fun openIntent(context: Context, uri: String): Intent =
            Intent(Intent.ACTION_VIEW, Uri.parse(uri)).apply {
                setPackage(context.packageName)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            }

        /**
         * The OS-drawn actions of one push ([NotificationActions.notificationActions]):
         * buttons, a [RemoteInput] for a text one, `open` = [contentIntent]
         * (the tap's). [accountId] = the account the push's `userId` picks;
         * null = none here, no actions.
         */
        fun build(
            context: Context,
            actions: List<NotificationActions.Action>,
            data: Map<String, String>,
            accountId: String?,
            notificationId: Int,
            contentIntent: PendingIntent,
            /** #EXP-1815: the notification's tag (its thread). */
            notificationTag: String? = null,
        ): List<NotificationCompat.Action> {
            val sessionId = data["sessionId"]?.takeIf { it.isNotEmpty() }
            // What a failure opens: the session, or the app's screen (inbox-route.json).
            val target = sessionId?.let { PushDeepLinks.Target.Session(it) }
                ?: InboxRoute.pushAppTarget(data)?.let { PushDeepLinks.Target.App(it) }
            if (accountId == null || target == null) return emptyList()
            val openUri = PushDeepLinks.uri(target, data["userId"])
            return actions.mapIndexed { index, action ->
                if (action.id == NotificationActions.OPEN) {
                    return@mapIndexed NotificationCompat.Action.Builder(0, context.getString(R.string.notification_action_open), contentIntent).build()
                }
                val intent = Intent(context, NotificationActionReceiver::class.java).apply {
                    setAction(ACTION)
                    // Unique per notification + action, so PendingIntents never merge.
                    setData(Uri.parse("exponential-action://$notificationId/${Uri.encode(action.id)}"))
                    putExtra(EXTRA_ACTION, action.id)
                    putExtra(EXTRA_ACCOUNT, accountId)
                    putExtra(EXTRA_SESSION, sessionId)
                    putExtra(EXTRA_ROW, data[NotificationActions.KEY_NOTIFICATION_ID])
                    putExtra(EXTRA_TYPED, action.kind == NotificationActions.Kind.Text)
                    putExtra(EXTRA_OPEN, openUri)
                    putExtra(EXTRA_MESSAGE, data[NotificationActions.KEY_MESSAGE_ID])
                    putExtra(EXTRA_ROOT, data[QuestionPush.ROOT_ID_KEY])
                    putExtra(EXTRA_SEALED, data[NotificationActions.KEY_SEALED] == "1")
                    putExtra(EXTRA_NOTIFICATION, notificationId)
                    putExtra(EXTRA_TAG, notificationTag)
                    if (action.id.startsWith(NotificationActions.OPTION_PREFIX)) putExtra(EXTRA_LABEL, action.title)
                    // #EXP-2292: a paged plan's one question: the option approves too.
                    if (data[NotificationActions.KEY_CARD_KIND] == "plan") putExtra(EXTRA_QUESTION, data[NotificationActions.KEY_QUESTION_ID])
                }
                val text = action.kind == NotificationActions.Kind.Text
                // A RemoteInput fills the intent in: mutable; a button: immutable.
                val mutability = if (text && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    PendingIntent.FLAG_MUTABLE
                } else if (text) {
                    0
                } else {
                    PendingIntent.FLAG_IMMUTABLE
                }
                val pending = PendingIntent.getBroadcast(
                    context,
                    notificationId * 31 + index,
                    intent,
                    PendingIntent.FLAG_UPDATE_CURRENT or mutability,
                )
                val builder = NotificationCompat.Action.Builder(0, label(context, action), pending)
                    .setAuthenticationRequired(true)
                if (text) {
                    builder.addRemoteInput(
                        RemoteInput.Builder(REMOTE_INPUT_KEY).setLabel(placeholder(context, action)).build(),
                    )
                    builder.setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
                    builder.setShowsUserInterface(false)
                    builder.setAllowGeneratedReplies(false)
                }
                builder.build()
            }
        }

        /** The fixture's copy from resources; an option button wears its label. */
        private fun label(context: Context, action: NotificationActions.Action): String = when (action.id) {
            NotificationActions.APPROVE -> context.getString(R.string.notification_action_approve)
            NotificationActions.REQUEST_CHANGES -> context.getString(R.string.notification_action_request_changes)
            NotificationActions.ANSWER -> context.getString(R.string.notification_action_answer)
            NotificationActions.REPLY -> context.getString(R.string.notification_action_reply)
            else -> action.title
        }

        private fun placeholder(context: Context, action: NotificationActions.Action): String = when (action.id) {
            NotificationActions.REQUEST_CHANGES -> context.getString(R.string.notification_action_request_changes_placeholder)
            NotificationActions.ANSWER -> context.getString(R.string.notification_action_answer_placeholder)
            NotificationActions.REPLY -> context.getString(R.string.notification_action_reply_placeholder)
            else -> action.placeholder ?: action.title
        }
    }
}
