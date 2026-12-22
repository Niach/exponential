package com.exponential.app.data.push

import android.app.PendingIntent
import android.content.Intent
import android.net.Uri
import android.util.Log
import com.exponential.app.MainActivity
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.electric.SyncManager
import com.exponential.app.data.sealed.SealedFfi
import com.exponential.app.data.sealed.SealedKeys
import com.exponential.app.data.sealed.TreeKeyStore
import com.google.firebase.messaging.FirebaseMessagingService
import com.exponential.app.domain.InboxRoute
import com.exponential.app.domain.NotificationDelivery
import com.google.firebase.messaging.RemoteMessage
import kotlinx.coroutines.runBlocking
import dagger.hilt.android.AndroidEntryPoint
import javax.inject.Inject

@AndroidEntryPoint
class FcmService : FirebaseMessagingService() {

    @Inject lateinit var pushTokenManager: PushTokenManager
    @Inject lateinit var auth: AuthRepository
    @Inject lateinit var syncManager: SyncManager
    @Inject lateinit var pushKeyStore: PushKeyStore
    @Inject lateinit var treeKeyStore: TreeKeyStore
    @Inject lateinit var liveActivities: LiveActivityNotifier
    @Inject lateinit var inApp: InAppNotifications
    @Inject lateinit var databaseHolder: DatabaseHolder
    @Inject lateinit var appIconBadge: AppIconBadge

    override fun onNewToken(token: String) {
        Log.i(TAG, "FCM token rotated")
        pushTokenManager.onNewToken(token)
    }

    override fun onMessageReceived(message: RemoteMessage) {
        // Any push means server state changed; catching up now (rather than at
        // tap time) is what makes the tapped issue already local when the
        // detail screen opens. Free when the process is only cached (EXP-656):
        // the shape gate is closed, so the kick arms freshness and queues a
        // token that no loop acts on until the app is opened.
        syncManager.kick("push")

        val data = message.data
        // EXP-1435: a sealed push (relay accountless mode) is data-only,
        // `{s: <base64url sealed>}`; only this install's X25519 secret opens
        // it. Anything unopenable or malformed is dropped silently — and its
        // content never reaches logcat.
        val sealed = data[SEALED_PUSH_DATA_KEY]
        if (sealed == null) {
            // NEW-14: this build registers sealed only; a plaintext push (the
            // relay's retired /send shim) shows nothing.
            Log.w(TAG, "unsealed push dropped")
            return
        }
        val secret = pushKeyStore.secret()
        val payload = secret?.let { openSealedPush(sealed) { bytes -> PushCrypto.open(it, bytes) } }
        if (payload == null) {
            Log.w(TAG, "sealed push dropped (${if (secret == null) "no key" else "unopenable"})")
            return
        }
        // #EXP-1639: a Live Update (`{s, activity}`), drawn, never a sound.
        data[LiveActivity.EVENT_KEY]?.let { event ->
            liveActivities.show(event, payload) { sessionId, userId ->
                val target = PushDeepLinks.Target.Session(sessionId)
                PendingIntent.getActivity(
                    this,
                    LiveActivityNotifier.notificationId(sessionId),
                    contentIntent(target, userId),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                )
            }
            return
        }
        // #EXP-1815: a read row's silent push clears what it matches and
        // shows NOTHING.
        if (payload.data["type"] == NotificationDelivery.Keys.DISMISS_TYPE) {
            PushNotifier.dismiss(this, payload.data)
            appIconBadge.refresh()
            return
        }
        // #VAPP-45: a question push carries its tree-sealed text; opened
        // here with the tree keys this install holds, else the push's body.
        val body = payload.body ?: payload.data["body"]
        val opened = QuestionPush.openedAskText(payload.data, ::treeKeys, SealedFfi)
        // #EXP-1641: the actions; a sealed card's options come from the ask
        // text opened above, a sealed chat's reply needs its tree key.
        val keyHeld = payload.data[QuestionPush.ROOT_ID_KEY]?.takeIf { it.isNotEmpty() }
            ?.let { runCatching { treeKeys(it) }.getOrNull()?.isNotEmpty() } == true
        showNotification(
            title = payload.title ?: payload.data["title"] ?: "Exponential",
            body = QuestionPush.bodyOf(opened, body),
            data = payload.data,
            actions = NotificationActions.notificationActions(payload.data, keyHeld, opened),
        )
    }

    /** [rootId]'s tree keys: the in-memory set, else every signed-in account's vault (the UI may not be running). */
    private fun treeKeys(rootId: String): Map<Int, ByteArray> {
        val keys = SealedKeys.of(rootId).toMutableMap()
        for (account in auth.accounts.value) treeKeyStore.vault.all(account.id)[rootId]?.let(keys::putAll)
        return keys
    }

    /** The ONE notification an opened push shows: one channel, routing and ids. */
    private fun showNotification(
        title: String,
        body: String?,
        data: Map<String, String>,
        actions: List<NotificationActions.Action>,
    ) {
        // Issue pushes carry an issueId (a reporter's reply too, SLOP-4);
        // issue-less agent_message / session_blocked pushes carrying a
        // sessionId (a decision, a mention, a wall) route to that session
        // (#EXP-1456, the inbox row's rule); a team-less agent_signed_out
        // push carrying a deviceId opens that device's settings (#EXP-1534).
        val target = PushDeepLinks.target(
            type = data["type"],
            issueId = data["issueId"],
            sessionId = data["sessionId"],
            deviceId = data["deviceId"],
            // waiting-cards.json DEEP LINKS: a question / plan push lands on its card.
            card = PushDeepLinks.card(
                data[NotificationActions.KEY_MESSAGE_ID],
                data[NotificationActions.KEY_CARD_KIND],
                data[QuestionPush.ROOT_ID_KEY],
            ),
            app = InboxRoute.pushAppTarget(data),
        )

        // The push carries its recipient's server user id. A push for a
        // NON-ACTIVE signed-in account keeps its deep link (REV2-81) — the id
        // rides along and MainActivity switches to that account before
        // navigating, instead of dropping the tap into the wrong local
        // database (or, as before, dropping it entirely). Only a push for an
        // account no longer on this device falls through to a bare launch.
        val targetUserId = data["userId"]
        val account = PushDeepLinks.resolveAccount(
            accounts = auth.accounts.value,
            defaultAccountId = auth.defaultAccountId.value,
            targetUserId = targetUserId,
        )
        val intent = contentIntent(target, targetUserId)

        val pendingIntent = PendingIntent.getActivity(
            this,
            target.hashCode(),
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        // #EXP-1815 (notification-delivery.json): the thread it stacks and
        // clears under; id = the notification id's hash.
        val thread = PushThreads.thread(data)
        val notificationId = PushThreads.notificationKey(data["notificationId"], target?.hashCode())
        // In the foreground nothing is posted: THE toast shows it, unless the
        // screen on top already is its thread (or the Inbox).
        if (inApp.foreground()) {
            val presentation = NotificationDelivery.notificationPresentation(
                platform = "android",
                active = true,
                viewing = viewingThread(),
                thread = thread,
                muted = false,
            )
            if (presentation == NotificationDelivery.Presentation.None) return
            if (inApp.toast(InAppNotifications.Push(title, body, intent))) return
        }
        // #EXP-1641: the push's account (its userId, as a tap resolves it)
        // runs the actions; none on this device = no actions.
        val actionAccount = when (account) {
            PushDeepLinks.Account.Default -> auth.defaultAccountId.value
                ?.takeIf { id -> auth.accounts.value.any { it.id == id && it.token != null } }
            is PushDeepLinks.Account.Other -> account.id
            PushDeepLinks.Account.Unknown -> null
        }
        val actionViews = NotificationActionReceiver.build(this, actions, data, actionAccount, notificationId, pendingIntent, thread)
        PushNotifier.post(
            context = this,
            post = PushNotifier.Post(
                thread = thread,
                id = notificationId,
                notificationId = data["notificationId"],
                teamId = data[NotificationDelivery.Keys.TEAM_ID],
                channel = NotificationDelivery.androidChannel(
                    data[NotificationDelivery.Keys.SOURCE]?.takeIf { it.isNotEmpty() },
                    data[NotificationDelivery.Keys.SOURCE_NAME],
                ),
                title = title,
                body = body,
            ),
            contentIntent = pendingIntent,
            actions = actionViews,
            number = runBlocking { appIconBadge.count() },
        )
    }

    /** The thread of the screen on top (a session view resolves to its chat). */
    private fun viewingThread(): String? = when (val screen = inApp.viewing.value) {
        null -> null
        is ViewingScreen.Thread -> screen.thread
        is ViewingScreen.Session -> {
            val root = auth.defaultAccountId.value?.let { account ->
                runCatching {
                    runBlocking { databaseHolder.database(account).sessionDao().getById(screen.sessionId)?.rootId }
                }.getOrNull()
            }
            "session:${root?.takeIf { it.isNotEmpty() } ?: screen.sessionId}"
        }
    }

    /** The intent a tap on a push opens: its target under its user, else a bare launch. */
    private fun contentIntent(target: PushDeepLinks.Target?, targetUserId: String?): Intent {
        val account = PushDeepLinks.resolveAccount(
            accounts = auth.accounts.value,
            defaultAccountId = auth.defaultAccountId.value,
            targetUserId = targetUserId,
        )
        return if (target != null && account != PushDeepLinks.Account.Unknown) {
            Intent(Intent.ACTION_VIEW, Uri.parse(PushDeepLinks.uri(target, targetUserId))).apply {
                setPackage(packageName)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            }
        } else {
            Intent(this, MainActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            }
        }
    }

    companion object {
        private const val TAG = "FcmService"
    }
}
