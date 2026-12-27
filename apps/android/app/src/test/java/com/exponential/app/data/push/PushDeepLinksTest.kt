package com.exponential.app.data.push

import com.exponential.app.data.auth.ServerAccount
import com.exponential.app.domain.InboxRoute
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * Push taps must land on the notification's own account (REV2-81): Android used
 * to drop the deep link whenever the push targeted a non-active signed-in
 * account, so the notification's content was unreachable from the tap.
 */
class PushDeepLinksTest {

    private fun account(
        id: String,
        userId: String?,
        token: String? = "tok",
        url: String = "https://app.exponential.at",
        lastUsedAt: Long = 0L,
    ) = ServerAccount(
        id = id,
        instanceUrl = url,
        token = token,
        userId = userId,
        lastUsedAt = lastUsedAt,
    )

    // MARK: - target

    @Test
    fun `an issue push targets the issue`() {
        assertEquals(
            PushDeepLinks.Target.Issue("i1"),
            PushDeepLinks.target(type = "issue_assigned", issueId = "i1"),
        )
    }

    /** SLOP-4: a reporter's reply is issue-scoped and opens the issue. */
    @Test
    fun `a reporter reply push targets the issue`() {
        assertEquals(
            PushDeepLinks.Target.Issue("i1"),
            PushDeepLinks.target(type = "reporter_reply", issueId = "i1"),
        )
    }

    @Test
    fun `an agent message push targets the inbox`() {
        assertEquals(
            PushDeepLinks.Target.Inbox,
            PushDeepLinks.target(type = PushDeepLinks.TYPE_AGENT_MESSAGE, issueId = null),
        )
        assertEquals(
            "exponential://inbox?userId=user-1",
            PushDeepLinks.uri(PushDeepLinks.Target.Inbox, "user-1"),
        )
    }

    /**
     * EXP-980: a blocked run routes to the run; with no run id left (pruned
     * since the push was sent) it still lands in the inbox, where its row is.
     */
    @Test
    fun `a blocked run push targets the run`() {
        assertEquals(
            PushDeepLinks.Target.Session("run-1"),
            PushDeepLinks.target(
                type = PushDeepLinks.TYPE_SESSION_BLOCKED,
                issueId = null,
                sessionId = "run-1",
            ),
        )
        assertEquals(
            "exponential://session/run-1?userId=user-1",
            PushDeepLinks.uri(PushDeepLinks.Target.Session("run-1"), "user-1"),
        )
        assertEquals(
            PushDeepLinks.Target.Inbox,
            PushDeepLinks.target(
                type = PushDeepLinks.TYPE_SESSION_BLOCKED,
                issueId = null,
                sessionId = null,
            ),
        )
    }

    /**
     * #EXP-1534: a lost agent login (team-less) routes to its device's
     * settings; with the device removed since, it lands in the inbox.
     */
    @Test
    fun `an agent signed out push targets the device`() {
        assertEquals(
            PushDeepLinks.Target.Device("dev-row-1"),
            PushDeepLinks.target(
                type = PushDeepLinks.TYPE_AGENT_SIGNED_OUT,
                issueId = null,
                deviceId = "dev-row-1",
            ),
        )
        assertEquals(
            "exponential://device/dev-row-1?userId=user-1",
            PushDeepLinks.uri(PushDeepLinks.Target.Device("dev-row-1"), "user-1"),
        )
        assertEquals(
            PushDeepLinks.Target.Inbox,
            PushDeepLinks.target(
                type = PushDeepLinks.TYPE_AGENT_SIGNED_OUT,
                issueId = null,
                deviceId = null,
            ),
        )
        // A device id on any other type is ignored.
        assertEquals(
            PushDeepLinks.Target.Inbox,
            PushDeepLinks.target(
                type = PushDeepLinks.TYPE_SESSION_BLOCKED,
                issueId = null,
                deviceId = "dev-row-1",
            ),
        )
    }

    /** #EXP-1456: an Assistant's decision (or an @mention) carries its
     *  session and opens it, the same as a wall. */
    @Test
    fun `an agent message push naming a session targets the session`() {
        assertEquals(
            PushDeepLinks.Target.Session("s-assistant"),
            PushDeepLinks.target(
                type = PushDeepLinks.TYPE_AGENT_MESSAGE,
                issueId = null,
                sessionId = "s-assistant",
            ),
        )
        // An issue still wins: the issue's Results face.
        assertEquals(
            PushDeepLinks.Target.IssueGuide("i1"),
            PushDeepLinks.target(type = PushDeepLinks.TYPE_AGENT_MESSAGE, issueId = "i1", sessionId = "s-1"),
        )
    }

    /** fixtures/inbox-route.json: an unlisted issue-less type opens nothing. */
    @Test
    fun `a session id on an unlisted issue-less type is ignored`() {
        assertNull(
            PushDeepLinks.target(
                type = "issue_comment",
                issueId = null,
                sessionId = "run-1",
            ),
        )
    }

    @Test
    fun `a payload with nothing to open has no target`() {
        assertNull(PushDeepLinks.target(type = null, issueId = null))
        assertNull(PushDeepLinks.target(type = null, issueId = ""))
    }

    // MARK: - uri

    @Test
    fun `carries the recipient so MainActivity can switch accounts`() {
        assertEquals(
            "exponential://issue/i1?userId=user-1",
            PushDeepLinks.uri(PushDeepLinks.Target.Issue("i1"), "user-1"),
        )
    }

    @Test
    fun `omits the recipient when the server sent none`() {
        assertEquals(
            "exponential://issue/i1",
            PushDeepLinks.uri(PushDeepLinks.Target.Issue("i1"), null),
        )
    }

    @Test
    fun `percent-encodes the recipient uri-style`() {
        // Uri.getQueryParameter decodes %XX but leaves `+` literal, so form
        // encoding on this side would corrupt the id.
        assertEquals(
            "exponential://issue/i1?userId=a%20b%2Bc",
            PushDeepLinks.uri(PushDeepLinks.Target.Issue("i1"), "a b+c"),
        )
    }

    // MARK: - resolveAccount

    private val active = account("acc-active", userId = "user-active")
    private val other = account("acc-other", userId = "user-other")

    @Test
    fun `no recipient hint stays on the active account`() {
        assertEquals(
            PushDeepLinks.Account.Default,
            PushDeepLinks.resolveAccount(listOf(active, other), "acc-active", null),
        )
    }

    @Test
    fun `a push for the active account needs no switch`() {
        assertEquals(
            PushDeepLinks.Account.Default,
            PushDeepLinks.resolveAccount(listOf(active, other), "acc-active", "user-active"),
        )
    }

    @Test
    fun `a push for another signed-in account switches to it`() {
        assertEquals(
            PushDeepLinks.Account.Other("acc-other"),
            PushDeepLinks.resolveAccount(listOf(active, other), "acc-active", "user-other"),
        )
    }

    @Test
    fun `a push for a signed-out account is dropped`() {
        val signedOut = account("acc-other", userId = "user-other", token = null)
        assertEquals(
            PushDeepLinks.Account.Unknown,
            PushDeepLinks.resolveAccount(listOf(active, signedOut), "acc-active", "user-other"),
        )
        assertEquals(
            PushDeepLinks.Account.Unknown,
            PushDeepLinks.resolveAccount(listOf(active), "acc-active", "user-gone"),
        )
    }

    @Test
    fun `the same user on two servers resolves to the last used one`() {
        val older = account("acc-a", userId = "user-x", url = "https://a.example", lastUsedAt = 1L)
        val newer = account("acc-b", userId = "user-x", url = "https://b.example", lastUsedAt = 2L)
        assertEquals(
            PushDeepLinks.Account.Other("acc-b"),
            PushDeepLinks.resolveAccount(listOf(older, newer), "acc-active", "user-x"),
        )
    }

    // EXP-933: an agent message about an issue opens that issue's Guide.
    @Test
    fun `an agent message push with an issue targets the issue's guide`() {
        assertEquals(
            PushDeepLinks.Target.IssueGuide("i1"),
            PushDeepLinks.target(type = PushDeepLinks.TYPE_AGENT_MESSAGE, issueId = "i1"),
        )
        assertEquals(
            "exponential://issue/i1?face=guide&userId=user-1",
            PushDeepLinks.uri(PushDeepLinks.Target.IssueGuide("i1"), "user-1"),
        )
        assertEquals(
            "exponential://issue/i1?face=guide",
            PushDeepLinks.uri(PushDeepLinks.Target.IssueGuide("i1"), null),
        )
        // Any other type naming an issue keeps the plain issue link.
        assertEquals(
            PushDeepLinks.Target.Issue("i1"),
            PushDeepLinks.target(type = "issue_mention", issueId = "i1"),
        )
    }

    /** #VAPP-356: an app's own push opens the app on its screen, its params riding along. */
    @Test
    fun `an app push links to its screen`() {
        val app = InboxRoute.AppTarget("app-1", "today", mapOf("habit" to "a b"))
        val target = PushDeepLinks.target(type = PushDeepLinks.TYPE_AGENT_MESSAGE, issueId = null, app = app)
        assertEquals(PushDeepLinks.Target.App(app), target)
        assertEquals(
            "exponential://app/app-1?appScreen=today&appParams=%7B%22habit%22%3A%22a%20b%22%7D&userId=user-1",
            PushDeepLinks.uri(target!!, "user-1"),
        )
        assertEquals(
            "exponential://app/app-1",
            PushDeepLinks.uri(PushDeepLinks.Target.App(InboxRoute.AppTarget("app-1", null)), null),
        )
    }
}
