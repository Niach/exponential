package com.exponential.app.domain

import com.exponential.app.navigation.Routes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

// #EXP-1830: the home widgets' exponential:// links (iOS HomeWidgets.Links +
// LaunchTarget(url:)).
class WidgetLinksTest {
    private fun parse(host: String?, path: List<String> = emptyList(), query: Map<String, String> = emptyMap()) =
        WidgetLinks.parse(host, path) { query[it] }

    @Test
    fun `hosts without an id`() {
        assertEquals(WidgetLinks.Target.Home, parse("home"))
        assertEquals(WidgetLinks.Target.MyIssues, parse("my-issues"))
        assertEquals(WidgetLinks.Target.NeedsYou(), parse("needs-you"))
    }

    @Test
    fun `board and issue need their id`() {
        assertEquals(WidgetLinks.Target.Board("b1"), parse("board", listOf("b1")))
        assertEquals(WidgetLinks.Target.Issue("i1"), parse("issue", listOf("i1")))
        assertNull(parse("board"))
        assertNull(parse("issue", listOf("")))
    }

    // #EXP-2779 (home-widgets.json TAPS): a row = THE Needs you page at ITS card.
    @Test
    fun `a needs-you row opens the page at its card`() {
        assertEquals(WidgetLinks.Target.NeedsYou("m1"), parse("needs-you", query = mapOf("card" to "m1")))
        assertEquals(WidgetLinks.Target.NeedsYou(null), parse("needs-you", query = mapOf("card" to "")))
        assertEquals("chats-needs-you?card=m1", Routes.chatsNeedsYou("m1"))
        assertEquals("chats-needs-you", Routes.chatsNeedsYou())
        assertEquals("chats-needs-you?card={card}", Routes.CHATS_NEEDS_YOU_PATTERN)
    }

    @Test
    fun `anything else is not a widget link`() {
        assertNull(parse("inbox"))
        assertNull(parse("device", listOf("d1")))
        // A push's session link.
        assertNull(parse("session", listOf("r1")))
        assertNull(parse(null))
    }

    @Test
    fun `the builders produce what parse reads`() {
        assertEquals("exponential://board/b1", WidgetLinks.board("b1"))
        assertEquals("exponential://my-issues", WidgetLinks.MY_ISSUES)
        assertEquals("exponential://needs-you", WidgetLinks.NEEDS_YOU)
        assertEquals("exponential://home", WidgetLinks.HOME)
        assertEquals("exponential://issue/i1", WidgetLinks.issue("i1"))
        assertEquals("exponential://needs-you?card=m1", WidgetLinks.needsYou("m1"))
    }
}
