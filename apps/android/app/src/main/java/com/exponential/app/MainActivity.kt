package com.exponential.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.lifecycle.lifecycleScope
import com.exponential.app.data.api.AuthApi
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.OauthReturn
import com.exponential.app.data.intents.AppIntentRunner
import com.exponential.app.data.push.DeepLinkBus
import com.exponential.app.data.push.NotificationActions
import com.exponential.app.data.push.PushDeepLinks
import com.exponential.app.domain.InboxRoute
import com.exponential.app.data.push.QuestionPush
import com.exponential.app.data.share.ShareIntentParser
import com.exponential.app.data.share.ShareIntentPlan
import com.exponential.app.domain.AppShortcuts
import com.exponential.app.domain.WebLinks
import com.exponential.app.domain.WidgetLinks
import com.exponential.app.domain.AppLink
import com.exponential.app.domain.classifyAppLink
import com.exponential.app.navigation.AppNavHost
import com.exponential.app.ui.theme.ExponentialTheme
import dagger.hilt.android.AndroidEntryPoint
import javax.inject.Inject
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

// Outlives any one MainActivity instance (same idiom as descriptionFlushScope):
// a share's image copies must survive a rotation mid-copy, because handleIntent's
// fresh-delivery gate never re-parses the redelivered intent. ShareIntentParser
// hops to Dispatchers.IO itself; the read grant stays valid across the
// recreation — it is scoped to the receiving TASK, not the activity instance.
private val shareParseScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

// Last-share-wins across overlapping parses (main-thread only: bumped in
// handleIntent, compared on the Main.immediate resume): share A's slow copies
// finishing after a newer share B must not stomp B on the bus — the old
// synchronous parse ordered deliveries by blocking, this preserves that.
private var shareParseSeq = 0

@AndroidEntryPoint
class MainActivity : ComponentActivity() {
    @Inject lateinit var authRepository: AuthRepository
    @Inject lateinit var authApi: AuthApi
    @Inject lateinit var deepLinkBus: DeepLinkBus
    @Inject lateinit var appIntentRunner: AppIntentRunner

    private val notificationPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { /* ignored */ }

    @OptIn(ExperimentalComposeUiApi::class)
    override fun onCreate(savedInstanceState: Bundle?) {
        // Must run before super.onCreate(): applies postSplashScreenTheme so the
        // activity leaves Theme.Exponential.Splash once the content view is set.
        installSplashScreen()
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
        )
        // Intents are only consumed on a FRESH delivery: a recreation (config
        // change or process-death restore) redelivers the same launcher intent,
        // and EVERY branch of handleIntent publishes a one-shot navigation
        // target — re-parsing on a rotation would drag the user back into the
        // share composer (refilled with content they already discarded) or the
        // deep-linked issue, and re-copy the shared images into the cache.
        // savedInstanceState != null identifies the redelivery; a link that
        // arrives while the process is dead is delivered to onNewIntent after
        // the restore, never as this launch intent, so nothing is lost.
        // A launch from Recents replays the task's ORIGINAL intent (a share
        // already placed, its read grant gone): not fresh either.
        handleIntent(
            intent,
            freshDelivery = ShareIntentPlan.isFreshDelivery(savedInstanceState != null, intent?.flags ?: 0),
        )
        maybeRequestNotificationPermission()
        setContent {
            ExponentialTheme {
                // EXP-1521/1522: the test tags double as resource ids, so the
                // Macrobenchmarks (UiAutomator, another process) find the
                // composer and the transcript by the tags the suites use.
                Box(Modifier.semantics { testTagsAsResourceId = true }) {
                    AppNavHost()
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        // A singleTask re-delivery is always a fresh tap.
        handleIntent(intent, freshDelivery = true)
    }

    private fun handleIntent(intent: Intent?, freshDelivery: Boolean) {
        if (intent == null || !freshDelivery) return
        // Shared content (ACTION_SEND/_MULTIPLE) arrives with a null data URI, so
        // this must run before the exponential:// deep-link guard below. The
        // image copies start immediately — while the read grant is live — but
        // OFF the main thread (REV-16: a cloud-backed provider streams originals
        // over the network inside the copy, and 10 of those here froze the
        // launch frame into an ANR). shareParseScope (not lifecycleScope): the
        // fresh-delivery gate above means a rotation mid-copy never re-delivers
        // this intent, so cancelling with the activity would silently drop the
        // share; the payload lands in the singleton DeepLinkBus, which the
        // recreated activity's collector still observes. applicationContext so
        // the copy doesn't pin a destroyed activity either.
        if (ShareIntentParser.isShareIntent(intent)) {
            val appContext = applicationContext
            val bus = deepLinkBus
            val seq = ++shareParseSeq
            shareParseScope.launch {
                val payload = ShareIntentParser.parse(appContext, intent) ?: return@launch
                if (seq == shareParseSeq) {
                    bus.openShare(payload)
                }
            }
            return
        }
        // #EXP-1638 (app-shortcuts.json): an app icon long-press shortcut,
        // static (res/xml/shortcuts.xml) or a chat entry (DirectShareShortcuts);
        // #EXP-1830: a sharing shortcut's LAUNCHER intent (a pinned one) too.
        // #EXP-1640 (app-intents.json): an App Action (res/xml/shortcuts.xml
        // capabilities); the runner answers with a toast, then opens the result.
        when (intent.action) {
            AppIntentRunner.ACTION_CREATE_ISSUE -> {
                appIntentRunner.createIssue(intent.getStringExtra(AppIntentRunner.EXTRA_TITLE))
                return
            }
            AppIntentRunner.ACTION_ASK_AGENT -> {
                appIntentRunner.askAgent(
                    intent.getStringExtra(AppIntentRunner.EXTRA_AGENT),
                    intent.getStringExtra(AppIntentRunner.EXTRA_TEXT),
                )
                return
            }
        }
        intent.getStringExtra(EXTRA_APP_SHORTCUT)?.let { id ->
            handleAppShortcut(intent, id)
            return
        }
        val data = intent.data
        if (data == null) {
            // EXP-172: notification-type FCM messages are rendered by the FCM
            // SDK while the app is backgrounded (FcmService never runs — see the
            // AndroidManifest note), and the tap launches this activity with the
            // data payload ({type, issueId, identifier, userId}) as plain
            // launcher-intent EXTRAS, not a data URI. Route it through the same
            // bus as the foreground-built PendingIntent path.
            handlePushExtras(intent)
            return
        }
        // Verified App Links (EXP-92): https URLs from the manifest's autoVerify
        // filter. Kept dumb here — resolution (slugs → local ids) happens in
        // AppNavHost, which already parks targets until auth/sync are ready.
        if (data.scheme == "https" || data.scheme == "http") {
            val invite = WebLinks.parsePath(data.path) as? WebLinks.Parsed.Invite
            if (invite != null) {
                deepLinkBus.openInvite(invite.token)
                return
            }
            // #EXP-1674: the in-app link rule (app-link.json) reads the raw URL,
            // query included; AppNavHost opens it like a tapped link.
            val origin = "${data.scheme}://${data.encodedAuthority}"
            when (val link = classifyAppLink(data.toString(), origin)) {
                is AppLink.External, AppLink.Ignore -> deepLinkBus.openWebUrl(data)
                else -> deepLinkBus.openLink(link, data, data.host ?: return)
            }
            return
        }
        if (data.scheme != "exponential") return
        // #EXP-1830: a home widget's header or row (an explicit intent, so no
        // manifest filter): THE back stack rule, unlike a push's link.
        // An app's widget (#VAPP-358) opens like its push: `app` below.
        if (intent.getBooleanExtra(EXTRA_FROM_WIDGET, false) && data.host != "app") {
            handleWidgetLink(data)
            return
        }
        // A push-built link carries its recipient (REV2-81); switch to that
        // account before publishing so the id resolves against the right
        // local database. Absent on every other producer of these links.
        val linkUserId = data.getQueryParameter(PushDeepLinks.PARAM_USER_ID)
        when (data.host) {
            "oauth-return" -> handleOauthReturn(data)
            "issue" -> data.pathSegments.firstOrNull()?.let {
                // EXP-933: `?face=guide` = an agent message's report (old links
                // say `results`; `navigateIssueDeepLink` normalises the face).
                pushAccount(linkUserId)?.let { account ->
                    deepLinkBus.openIssue(
                        it,
                        face = data.getQueryParameter(PushDeepLinks.PARAM_FACE),
                        comment = data.getQueryParameter(PushDeepLinks.PARAM_COMMENT),
                        rooted = true,
                        account = account.id,
                    )
                }
            }
            "invite" -> data.pathSegments.firstOrNull()?.let { deepLinkBus.openInvite(it) }
            // agent_message push taps (EXP-801): the My Work inbox.
            "inbox" -> if (pushAccount(linkUserId) != null) deepLinkBus.openInbox()
            // session push taps (EXP-980 wall, #EXP-1456 decision/mention).
            "session" -> data.pathSegments.firstOrNull()?.let {
                // waiting-cards.json DEEP LINKS: `?card=` = the card it is about.
                val card = PushDeepLinks.card(
                    data.getQueryParameter(PushDeepLinks.PARAM_CARD),
                    data.getQueryParameter(PushDeepLinks.PARAM_CARD_KIND),
                    data.getQueryParameter(PushDeepLinks.PARAM_ROOT),
                )
                pushAccount(linkUserId)?.let { account -> deepLinkBus.openSession(it, card, rooted = true, account = account.id) }
            }
            // agent_signed_out push taps (#EXP-1534): that device's settings.
            "device" -> data.pathSegments.firstOrNull()?.let {
                pushAccount(linkUserId)?.let { account -> deepLinkBus.openDevice(it, rooted = true, account = account.id) }
            }
            // an app's own push tap (#VAPP-356): the app on its screen.
            "app" -> InboxRoute.appTarget(
                data.pathSegments.firstOrNull(),
                data.getQueryParameter(InboxRoute.PushAppKeys.SCREEN),
                data.getQueryParameter(InboxRoute.PushAppKeys.PARAMS),
            )?.let { app ->
                pushAccount(linkUserId)?.let { account -> deepLinkBus.openApp(app, rooted = true, account = account.id) }
            }
            // Fired by the server's post-GitHub-App-install page: closes the
            // Custom Tab (singleTask clear-top) and lands back on the repo
            // picker, which consumes this and re-fetches the repo list. The
            // `error` slug marks a FAILED connect (EXP-390) — dropped before,
            // which made every failure a silent no-op.
            "github-connected" -> deepLinkBus.openGithubConnected(data.getQueryParameter("error")?.ifEmpty { null })
        }
    }

    // Route a backgrounded push tap's launcher-intent extras to its target.
    // Same account resolution as FcmService.onMessageReceived (REV2-81): a push
    // for another signed-in account opens its screen ON that account
    // (#EXP-2782: no switch); one for an account that's gone stays dropped,
    // since its ids would dead-end in no local database at all.
    // AccountStore loads synchronously, so the resolution is valid even during
    // onCreate. AppNavHost parks the bus target until the auth token is ready,
    // so a cold-start tap navigates post-login.
    private fun handlePushExtras(intent: Intent) {
        val target = PushDeepLinks.target(
            type = intent.getStringExtra("type"),
            issueId = intent.getStringExtra("issueId"),
            sessionId = intent.getStringExtra("sessionId"),
            deviceId = intent.getStringExtra("deviceId"),
            card = PushDeepLinks.card(
                intent.getStringExtra(NotificationActions.KEY_MESSAGE_ID),
                intent.getStringExtra(NotificationActions.KEY_CARD_KIND),
                intent.getStringExtra(QuestionPush.ROOT_ID_KEY),
            ),
            app = InboxRoute.appTarget(
                intent.getStringExtra(InboxRoute.PushAppKeys.APP_ID),
                intent.getStringExtra(InboxRoute.PushAppKeys.SCREEN),
                intent.getStringExtra(InboxRoute.PushAppKeys.PARAMS),
            ),
        ) ?: return
        val account = pushAccount(intent.getStringExtra("userId"))?.id ?: return
        // Belt-and-braces beside the savedInstanceState gate: an in-process
        // recreation reuses this same Intent instance via getIntent().
        when (target) {
            is PushDeepLinks.Target.Issue -> {
                intent.removeExtra("issueId")
                deepLinkBus.openIssue(target.id, rooted = true, account = account)
            }
            is PushDeepLinks.Target.IssueGuide -> {
                intent.removeExtra("issueId")
                deepLinkBus.openIssue(target.id, face = PushDeepLinks.FACE_GUIDE, rooted = true, account = account)
            }
            is PushDeepLinks.Target.Session -> {
                intent.removeExtra("sessionId")
                deepLinkBus.openSession(target.id, target.card, rooted = true, account = account)
            }
            is PushDeepLinks.Target.Device -> {
                intent.removeExtra("deviceId")
                deepLinkBus.openDevice(target.deviceId, rooted = true, account = account)
            }
            is PushDeepLinks.Target.App -> {
                intent.removeExtra(InboxRoute.PushAppKeys.APP_ID)
                deepLinkBus.openApp(target.app, rooted = true, account = account)
            }
            PushDeepLinks.Target.Inbox -> {
                intent.removeExtra("type")
                deepLinkBus.openInbox()
            }
        }
    }

    // Signed out, or an id this build does not know: the normal start screen.
    // #EXP-2782: the shortcuts list every signed-in server's chats; AppNavHost
    // opens each on the server holding its id.
    private fun handleAppShortcut(intent: Intent, id: String) {
        intent.removeExtra(EXTRA_APP_SHORTCUT)
        if (authRepository.token.value == null) return
        val target = AppShortcuts.parseAppShortcut(id) ?: return
        deepLinkBus.openAppShortcut(target)
    }

    // #EXP-1830: a home widget's tap. #EXP-2782: the widgets read every
    // signed-in server; AppNavHost opens the id on the server holding it.
    // Signed out, `home` or a link this build does not know: the app on its
    // normal start screen.
    private fun handleWidgetLink(data: android.net.Uri) {
        if (authRepository.token.value == null) return
        val target = WidgetLinks.parse(data.host, data.pathSegments.orEmpty()) { name ->
            runCatching { data.getQueryParameter(name) }.getOrNull()
        } ?: return
        if (target == WidgetLinks.Target.Home) return
        deepLinkBus.openWidget(target)
    }

    /** #EXP-2782: the signed-in account a push opens on (no switch). */
    private class PushAccount(val id: String?)

    /**
     * The account a push belongs to, null when it belongs to no signed-in
     * account here (nothing to open). A null [targetUserId] is a link from
     * any other producer, or a server predating the hint: the default account.
     */
    private fun pushAccount(targetUserId: String?): PushAccount? =
        when (
            val account = PushDeepLinks.resolveAccount(
                accounts = authRepository.accounts.value,
                defaultAccountId = authRepository.defaultAccountId.value,
                targetUserId = targetUserId,
            )
        ) {
            PushDeepLinks.Account.Default -> PushAccount(authRepository.defaultAccountId.value)
            is PushDeepLinks.Account.Other -> PushAccount(account.id)
            PushDeepLinks.Account.Unknown -> null
        }

    private fun handleOauthReturn(data: android.net.Uri) {
        // The encoded fragment + query are parsed by the pure OauthReturn and
        // decoded URI-style with Uri.decode (`+` stays literal — a form decode
        // would corrupt a value carrying one).
        val result = OauthReturn.parse(data.encodedFragment, data.encodedQuery) { android.net.Uri.decode(it) }
        val code = when (result) {
            // Failure handoff (REV2-53): every failing branch of the web hop
            // deep-links back with `error=<reason>` instead of stranding the
            // user on an https page the Custom Tab can't hand back. A pending
            // LINK (EXP-1126) owns it — the settings screen shows it — else it
            // lands on the login screen (which mirrors + consumes it).
            is OauthReturn.Result.Error -> {
                if (authRepository.hasPendingLink()) {
                    authRepository.finishLink(null, OauthReturn.linkErrorMessage(result.reason))
                } else {
                    authRepository.consumeOauthVerifier() // this attempt is over
                    authRepository.reportLoginError(oauthErrorMessage(result.reason))
                }
                return
            }
            // EXP-1126 link mode: a method was added to the signed-in account.
            // Nothing to redeem and the session token is NEVER touched.
            is OauthReturn.Result.Linked -> {
                authRepository.finishLink(result.providerId, null)
                return
            }
            // The server delivers a single-use PKCE `code` (REV-13) we redeem
            // via /api/mobile-oauth-exchange with the in-memory verifier.
            is OauthReturn.Result.Code -> result.code
            OauthReturn.Result.None -> return
        }
        val verifier = authRepository.consumeOauthVerifier()
        if (verifier == null) {
            // A code arrived without an attempt this process started —
            // out-of-band (or interception replay); nothing to redeem with.
            authRepository.reportLoginError("Couldn't verify your account. Please try again.")
            return
        }
        lifecycleScope.launch {
            val account = authRepository.accounts.value
                .firstOrNull { it.id == authRepository.defaultAccountId.value }
                ?: return@launch
            val token = authApi.exchangeOauthCode(account.instanceUrl, code, verifier)
            if (token == null) {
                authRepository.reportLoginError("Couldn't verify your account. Please try again.")
                return@launch
            }
            completeOauthLogin(token)
        }
    }

    private suspend fun completeOauthLogin(token: String) {
        // completeLogin resolves the userId (session fetch, retried) and
        // captures the onboarding flag in the same step, persisting the token
        // as a per-user account. If no userId can be resolved it stores
        // nothing — the app stays on login rather than key the wrong account.
        // No identity hints (REV-44): the active row here may be a signed-out
        // account whose login screen the OAuth ran from, while the Custom Tab
        // completed as a DIFFERENT user — a hint from that row would key the
        // new token (and its synced data) under the wrong per-user account.
        // Unlike the password path, nothing on this path names the user the
        // token belongs to, so only the session read may supply the id
        // (iOS fetchSessionRetrying parity: fail closed, user retries).
        val account = authRepository.accounts.value
            .firstOrNull { it.id == authRepository.defaultAccountId.value }
            ?: return
        val ok = authApi.completeLogin(
            baseUrl = account.instanceUrl,
            token = token,
            userIdHint = null,
            emailHint = null,
            isAdminHint = false,
        )
        // No userId could be resolved → nothing was persisted and the app
        // stays on login; surface the same message the password path uses so
        // the return isn't a silent no-op.
        if (!ok) {
            authRepository.reportLoginError("Couldn't verify your account. Please try again.")
        }
    }

    // Human copy for the server's error reason (REV2-53). Mirrors the web's
    // `oauthErrorMessage` and iOS `LoginViewModel.oauthErrorMessage`; unknown
    // reasons get the generic line so a new server slug is never shown raw.
    private fun oauthErrorMessage(reason: String): String = when (reason) {
        "access_denied" -> "Sign-in was cancelled."
        "state_missing", "state_invalid", "state_mismatch", "state_not_found",
        "please_restart_the_process" -> "That sign-in link expired. Please try again."
        "no_session", "session_cookie_missing" ->
            "Sign-in didn't complete on the server. Please try again."
        else -> "Couldn't complete sign-in. Please try again."
    }

    private fun maybeRequestNotificationPermission() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val granted = ContextCompat.checkSelfPermission(
            this,
            Manifest.permission.POST_NOTIFICATIONS,
        ) == PackageManager.PERMISSION_GRANTED
        if (!granted) notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
    }

    companion object {
        /** #EXP-1638: the app shortcut id a long-press shortcut's intent carries. */
        const val EXTRA_APP_SHORTCUT = "com.exponential.app.extra.APP_SHORTCUT"

        /** #EXP-1830: set by a home widget's launch; its link obeys THE back stack rule. */
        const val EXTRA_FROM_WIDGET = "com.exponential.app.extra.FROM_WIDGET"

        /** #EXP-1830: the explicit intent a home widget opens [url] (`WidgetLinks`) with. */
        fun widgetIntent(context: Context, url: String): Intent =
            Intent(context, MainActivity::class.java)
                .setAction(Intent.ACTION_VIEW)
                .setData(android.net.Uri.parse(url))
                .putExtra(EXTRA_FROM_WIDGET, true)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
}
