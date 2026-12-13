package com.exponential.app.navigation

import com.exponential.app.domain.AGENT_ROUTE_PATTERN
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A push tap must open the issue the notification is about (EXP-528). The
 * drain used to navigate with launchSingleTop, which replaces the top entry
 * and reuses its id — hence its ViewModelStore, hence an IssueDetailViewModel
 * still holding the PREVIOUS issue's id — so a tap arriving while another
 * issue was open re-rendered that other issue. Deduping on the concrete route
 * instead is what lets the drain push a fresh entry while a re-tap for what is
 * already on screen stays a no-op.
 */
class DeepLinkRoutesTest {

    private fun args(vararg pairs: Pair<String, String>): (String) -> String? {
        val map = pairs.toMap()
        return { name -> map[name] }
    }

    // MARK: - concreteRoute

    @Test
    fun `fills the issue route pattern`() {
        assertEquals(
            "issue/abc",
            DeepLinkRoutes.concreteRoute("issue/{issueId}", args("issueId" to "abc")),
        )
    }

    @Test
    fun `fills the other deep-link route patterns`() {
        assertEquals(
            "support/t1",
            DeepLinkRoutes.concreteRoute("support/{conversationId}", args("conversationId" to "t1")),
        )
        assertEquals(
            "invite/tok",
            DeepLinkRoutes.concreteRoute("invite/{token}", args("token" to "tok")),
        )
    }

    @Test
    fun `an argument-less pattern fills to itself`() {
        assertEquals("home", DeepLinkRoutes.concreteRoute("home", args()))
    }

    @Test
    fun `fills a placeholder that is not the last segment`() {
        // EXP-1251: the review is the issue's Guide FACE, a query arg.
        assertEquals(
            "issue/abc?face=guide",
            DeepLinkRoutes.concreteRoute("issue/{issueId}?face={face}", args("issueId" to "abc", "face" to "guide")),
        )
    }

    @Test
    fun `fills every placeholder and not just the first`() {
        assertEquals(
            "a/1/b/2",
            DeepLinkRoutes.concreteRoute("a/{one}/b/{two}", args("one" to "1", "two" to "2")),
        )
    }

    /**
     * EXP-825: the Agent page's route carries its seed as `?k={v}` query
     * placeholders — the filler treats them like path ones, so a re-tap of a
     * web `/t/{team}/agent` link on an already-open page still compares.
     */
    @Test
    fun `fills query placeholders`() {
        assertEquals(
            "agent?issues=a,b&action=p-1",
            DeepLinkRoutes.concreteRoute(
                "agent?issues={issues}&action={action}",
                args("issues" to "a,b", "action" to "p-1"),
            ),
        )
        // A nullable query arg the entry does not carry is an INCOMPLETE fill:
        // null, so the drain pushes rather than assumes.
        assertNull(
            DeepLinkRoutes.concreteRoute(
                "agent?issues={issues}&action={action}",
                args("issues" to "a,b"),
            ),
        )
    }

    /** EXP-825: the full Agent pattern, every arg filled. */
    @Test
    fun `fills the full agent pattern`() {
        assertEquals(
            "agent?issues=&action=p-1&device=&pr=i-1&text=&icon=&chat=&team=&repo=&tab=&board=",
            DeepLinkRoutes.concreteRoute(
                AGENT_ROUTE_PATTERN,
                args(
                    "issues" to "",
                    "action" to "p-1",
                    "device" to "",
                    "pr" to "i-1",
                    "text" to "",
                    "icon" to "",
                    "chat" to "",
                    "team" to "",
                    "repo" to "",
                    "tab" to "",
                    "board" to "",
                ),
            ),
        )
    }

    @Test
    fun `an unresolvable placeholder yields null`() {
        assertNull(DeepLinkRoutes.concreteRoute("issue/{issueId}", args()))
    }

    @Test
    fun `a null pattern yields null`() {
        assertNull(DeepLinkRoutes.concreteRoute(null, args("issueId" to "abc")))
    }

    @Test
    fun `an unclosed placeholder yields null`() {
        assertNull(DeepLinkRoutes.concreteRoute("issue/{issueId", args("issueId" to "abc")))
    }

    // MARK: - isOnTop

    @Test
    fun `a push for another issue is not already on top`() {
        // The regression itself: issue A open, notification for issue B.
        assertFalse(
            DeepLinkRoutes.isOnTop("issue/{issueId}", args("issueId" to "A"), "issue/B")
        )
    }

    @Test
    fun `a push for the issue already open is on top`() {
        assertTrue(
            DeepLinkRoutes.isOnTop("issue/{issueId}", args("issueId" to "A"), "issue/A")
        )
    }

    @Test
    fun `another destination is never on top`() {
        // Cold start and every bottom-bar root: the drain must navigate.
        assertFalse(DeepLinkRoutes.isOnTop("home", args(), "issue/A"))
        assertFalse(
            DeepLinkRoutes.isOnTop("support/{conversationId}", args("conversationId" to "A"), "issue/A")
        )
    }

    @Test
    fun `the changes face of the same issue is not the plain issue route`() {
        // EXP-1154: the standalone diff page is gone; its successor, the
        // issue on its Changes face, is still a different concrete route.
        assertFalse(
            DeepLinkRoutes.isOnTop(
                "issue/{issueId}?face={face}",
                args("issueId" to "A", "face" to "guide"),
                "issue/A",
            )
        )
    }

    @Test
    fun `an unidentifiable top is never on top`() {
        // No graph yet, or an argument the entry doesn't carry — push, never drop.
        assertFalse(DeepLinkRoutes.isOnTop(null, args(), "issue/A"))
        assertFalse(DeepLinkRoutes.isOnTop("issue/{issueId}", args(), "issue/A"))
    }
}
