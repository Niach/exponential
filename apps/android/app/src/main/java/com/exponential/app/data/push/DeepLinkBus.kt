package com.exponential.app.data.push

import com.exponential.app.domain.AppLink
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * One-shot bridge from MainActivity (which receives Android intents) to
 * the Compose nav graph (which decides how to react). Stores the most
 * recent target; the consumer must call consume() after acting on it.
 */
@Singleton
class DeepLinkBus @Inject constructor() {
    sealed interface Target {
        // EXP-933: [face] = the Work screen face to open on (`results` for an
        // agent message's report); null = the default Issue face.
        // EXP-1241: [comment] = scroll to that comment and highlight it.
        // #ERR-27: [rooted] = opened from OUTSIDE the app's own screens (a
        // notification or push link, an app intent): it lands by THE back
        // stack rule (#EXP-1830: the Agent root, then the target), never
        // stacked over whatever was open. An in-app row (the inbox) pushes.
        // #EXP-2782: [account] = the signed-in server it lives on (a push's);
        // its screen opens there, no switch (null = the default).
        data class Issue(val id: String, val face: String? = null, val comment: String? = null, val rooted: Boolean = false, val account: String? = null) : Target
        data class Invite(val token: String) : Target
        // #EXP-2279 (app-intents.json): THE New issue page unboarded, [title]
        // filled in: the create-issue App Action with no board default.
        data class IssueDraft(val title: String) : Target

        // exponential://inbox — an agent_message push tap (EXP-801). The row
        // renders in the My Work inbox and nowhere else.
        data object Inbox : Target

        // exponential://session/{id} — a session_blocked push tap (EXP-980):
        // straight to the run that hit the wall.
        // waiting-cards.json DEEP LINKS: [card] = the card a push is about
        // (null = the session's own waiting card, if any).
        data class Session(val id: String, val card: PushDeepLinks.Card? = null, val rooted: Boolean = false, val account: String? = null) : Target

        // exponential://device/{id} — an agent_signed_out push tap or inbox
        // row (#EXP-1534): the Devices page with that device's (devices row
        // id) settings open.
        data class Device(val deviceId: String, val rooted: Boolean = false, val account: String? = null) : Target

        // exponential://app/{id}: an app's own push tap or inbox row
        // (#VAPP-356): the app running on that screen, else its home.
        data class App(val app: com.exponential.app.domain.InboxRoute.AppTarget, val rooted: Boolean = false, val account: String? = null) : Target

        // #EXP-1674: ONE LINK SYSTEM (app-link.json). Any in-app link, a tapped
        // one or a verified https App Link: AppNavHost resolves it against the
        // local DB of the account matching `host` and applies `linkOpenOutcome`.
        // `uri` = the absolute URL: its query (`?comment=`, `?view=guide`) and
        // the Custom Tab of a page with no native screen.
        data class Link(
            val link: AppLink,
            val uri: android.net.Uri,
            val host: String,
        ) : Target

        // #EXP-1638 (app-shortcuts.json): an app icon long-press shortcut;
        // a recent chat opens like a session push tap, a chat that is gone
        // leaves the app on its start screen.
        // #EXP-1830: an agent chat (`agent:<id>`) opens THE agent's
        // conversation. Every app shortcut lands with THE back stack rule
        // (the Agent tab root under it).
        data class AppShortcut(val target: com.exponential.app.domain.AppShortcuts.Target) : Target

        // #EXP-1830: a home widget's header or row (WidgetLinks, an explicit
        // intent with MainActivity.EXTRA_FROM_WIDGET), THE back stack rule.
        data class Widget(val target: com.exponential.app.domain.WidgetLinks.Target) : Target

        // A web source, or a claimed https link off the instance: a Custom Tab,
        // which never re-triggers App Links.
        data class WebUrl(val uri: android.net.Uri) : Target

        // Content shared into the app from another app (ACTION_SEND). Image URIs
        // are stable file:// cache URIs (see ShareIntentParser). Same-process, so
        // holding Uri in a singleton-held data class is fine.
        data class ShareContent(
            val text: String?,
            val subject: String?,
            val imageUris: List<android.net.Uri>,
            // EXP-1635: non-image files (the chat path's file attachments), a
            // file refused unread for its size, the sharing shortcut's id.
            val files: List<com.exponential.app.data.share.SharedFile> = emptyList(),
            val oversizeFiles: Boolean = false,
            val directShareId: String? = null,
        ) : Target
    }

    private val _target = MutableStateFlow<Target?>(null)
    val target: StateFlow<Target?> = _target.asStateFlow()

    // exponential://github-connected[?error=<code>] — the GitHub App
    // install/reconnect finished in the Custom Tab and the server's page
    // deep-linked back into the app. Delivered on a monotonic `seq`, NOT via
    // `target` (EXP-365): the repo picker AND team settings can both be alive,
    // and the consume()-based one-shot let whichever collector won the race
    // null the value before the other saw it — the loser stayed stale. Every
    // collector observes every increment; collectors `drop(1)` to skip the
    // StateFlow replay. `error` is the server's failure slug (EXP-390) — null
    // means the connect succeeded.
    data class GithubConnected(val seq: Int = 0, val error: String? = null)

    private val _githubConnected = MutableStateFlow(GithubConnected())
    val githubConnected: StateFlow<GithubConnected> = _githubConnected.asStateFlow()

    fun openIssue(id: String, face: String? = null, comment: String? = null, rooted: Boolean = false, account: String? = null) {
        _target.value = Target.Issue(id, face, comment, rooted, account)
    }

    fun openIssueDraft(title: String) {
        _target.value = Target.IssueDraft(title)
    }

    fun openInvite(token: String) {
        _target.value = Target.Invite(token)
    }

    fun openInbox() {
        _target.value = Target.Inbox
    }

    fun openSession(id: String, card: PushDeepLinks.Card? = null, rooted: Boolean = false, account: String? = null) {
        _target.value = Target.Session(id, card, rooted, account)
    }

    fun openDevice(deviceId: String, rooted: Boolean = false, account: String? = null) {
        _target.value = Target.Device(deviceId, rooted, account)
    }

    fun openApp(app: com.exponential.app.domain.InboxRoute.AppTarget, rooted: Boolean = false, account: String? = null) {
        _target.value = Target.App(app, rooted, account)
    }

    fun openLink(link: AppLink, uri: android.net.Uri, host: String) {
        _target.value = Target.Link(link, uri, host)
    }

    fun openAppShortcut(target: com.exponential.app.domain.AppShortcuts.Target) {
        _target.value = Target.AppShortcut(target)
    }

    fun openWidget(target: com.exponential.app.domain.WidgetLinks.Target) {
        _target.value = Target.Widget(target)
    }

    // #EXP-1830: a My issues widget's header lands on the Board tab's My
    // issues chip; the board root reads and clears it (iOS pendingMyIssues).
    private val _pendingMyIssues = kotlinx.coroutines.flow.MutableStateFlow(false)
    val pendingMyIssues: kotlinx.coroutines.flow.StateFlow<Boolean> = _pendingMyIssues

    fun requestMyIssues() {
        _pendingMyIssues.value = true
    }

    fun consumeMyIssues() {
        _pendingMyIssues.value = false
    }

    // #EXP-1638 (app-shortcuts.json `new-chat` = THE composer): the New chat
    // shortcut focuses the Agent tab's composer, a cold start too (the flag
    // waits for the composer to mount; it reads and clears it).
    private val _pendingComposerFocus = kotlinx.coroutines.flow.MutableStateFlow(false)
    val pendingComposerFocus: kotlinx.coroutines.flow.StateFlow<Boolean> = _pendingComposerFocus

    fun requestComposerFocus() {
        _pendingComposerFocus.value = true
    }

    fun consumeComposerFocus() {
        _pendingComposerFocus.value = false
    }

    fun openWebUrl(uri: android.net.Uri) {
        _target.value = Target.WebUrl(uri)
    }

    fun openGithubConnected(error: String? = null) {
        _githubConnected.value = GithubConnected(_githubConnected.value.seq + 1, error)
    }

    fun openShare(payload: com.exponential.app.data.share.SharedPayload) {
        _target.value = Target.ShareContent(
            text = payload.text,
            subject = payload.subject,
            imageUris = payload.imageUris,
            files = payload.files,
            oversizeFiles = payload.oversizeFiles,
            directShareId = payload.directShareId,
        )
    }

    fun consume() {
        _target.value = null
    }
}
