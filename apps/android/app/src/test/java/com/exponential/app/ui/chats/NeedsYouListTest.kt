package com.exponential.app.ui.chats

import com.exponential.app.ui.theme.LocalReduceMotion
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.NeedsYou
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.chat.AskAnswer
import com.exponential.app.ui.chat.PlanAnswer
import com.exponential.app.ui.components.ComposeRig
import com.exponential.app.ui.components.ComposeRigTest
import com.exponential.app.ui.components.DecisionActions
import com.exponential.app.ui.components.DecisionAsk
import com.exponential.app.ui.components.DecisionDrafts
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * #EXP-2779 (needs-you.json LIST, decision-card.json IN THE NEEDS YOU LIST):
 * THE Needs you page is a column of THE decision cards, each answered right
 * there. `EXP_ANDROID_SHOTS=<dir>` also writes `needs-you-page-*.png`.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-420dpi", application = android.app.Application::class)
class NeedsYouListTest : ComposeRigTest() {
    private val screen = 915
    private val field = DecisionCard.TestIds.ANSWER_FIELD

    private val planCard = """{"kind":"plan","title":"Settings dialog","pages":[
        {"title":"Intro","text":"The plan.","pictures":[],"question":null},
        {"title":"Layout","text":null,"pictures":[],"question":{"id":"q-layout","prompt":"Which layout?","multi":false,"custom":true,"options":[{"label":"Two columns"},{"label":"One column"}]}}]}"""

    private fun questionCard(text: String) =
        """{"kind":"question","question":"$text","multi":false,"custom":true,"options":["Keep zinc","Warm gray"]}"""

    private fun entry(id: String, chat: String, card: String?, loading: Boolean = false, kind: NeedsYou.Kind = NeedsYou.Kind.Question): NeedsYouEntry {
        val ask = card?.let {
            val message = SessionTree.Message(id, "s-$id", "agent", null, "", Json.parseToJsonElement(it).jsonObject, null, null, "2026-12-14T00:00:00.000Z")
            DecisionAsk(SessionTree.askRow(message)!!, chat)
        }
        val plan = if (ask != null) ask.row is SessionTree.SessionChatRow.Plan else kind == NeedsYou.Kind.Plan
        return NeedsYouEntry(
            NeedsYou.Row(
                messageId = id, sessionId = "s-$id", rootId = "s-$id",
                kind = if (plan) NeedsYou.Kind.Plan else NeedsYou.Kind.Question,
                opens = if (plan) NeedsYou.Opens.Plan else NeedsYou.Opens.Card,
                title = "Digest title of $id", chat = chat, meta = "", age = "24m", createdAt = "",
            ),
            ask, loading,
        )
    }

    private class Calls {
        val answers = mutableListOf<Pair<String, AskAnswer>>()
        val plans = mutableListOf<Pair<String, PlanAnswer>>()
        val dismissed = mutableListOf<String>()
        val opened = mutableListOf<String>()

        // Settled as failed: an acked card spins until its row flips (an
        // endless animation under Robolectric's paused clock).
        val actions = DecisionActions(
            onAnswer = { id, a, settled -> answers += id to a; settled(false) },
            onDecidePlan = { id, d, settled -> plans += id to d; settled(false) },
            onDismiss = { id, settled -> dismissed += id; settled(false) },
            onOpenFull = null,
        )
    }

    private var entries by mutableStateOf<List<NeedsYouEntry>?>(emptyList())

    private fun page(calls: Calls, vararg list: NeedsYouEntry, target: String? = null, team: TeamEntity? = null): ComposeRig {
        entries = list.toList()
        // The loading card's skeleton pulses forever: under Robolectric's
        // paused clock that endless animation never lets the page recompose.
        return mount {
            CompositionLocalProvider(LocalReduceMotion provides true) { NeedsYouPageContent(
                entries = entries, actions = calls.actions, onBack = {}, onOpen = { calls.opened += it.messageId },
                target = target, teamOf = { team },
            ) }
        }
    }

    private fun ComposeRig.card(chat: String) = apply { within = NeedsYou.TestIds.ROW to chat }

    private fun ComposeRig.page() = apply { within = null }

    @Test
    fun `a question is answered right in the list`() {
        val calls = Calls()
        val rig = page(calls, entry("l-plan", "Cold start", planCard), entry("l-q", "Release page", questionCard("Which palette?")))
        rig.shoot("needs-you-page")
        rig.card("Release page")
        assertTrue("caption", rig.texts().containsAll(listOf("Question · Release page", " · 24m")))
        assertFalse("nothing to send yet", rig.enabled(DecisionCard.TestIds.ANSWER))
        assertTrue(rig.clickText("Warm gray"))
        assertTrue(rig.click(DecisionCard.TestIds.ANSWER))
        val (id, answer) = calls.answers.single()
        assertEquals("l-q", id)
        assertEquals(listOf("Warm gray"), answer.answers)
        // A failed answer leaves the card as it was.
        assertTrue(rig.enabled(DecisionCard.TestIds.ANSWER))
        assertEquals(setOf("Warm gray"), DecisionDrafts.of("l-q").picks[DecisionCard.QUESTION_ID])
    }

    @Test
    fun `a plan is approved through Review`() {
        val calls = Calls()
        val rig = page(calls, entry("l-approve", "Cold start", planCard), entry("l-other", "Release page", questionCard("Which palette?")))
        rig.card("Cold start")
        assertTrue(rig.texts().contains("1 / 3"))
        assertTrue(rig.click(DecisionCard.TestIds.NEXT))
        assertTrue(rig.clickText("Two columns"))
        assertTrue(rig.click(DecisionCard.TestIds.NEXT))
        assertTrue("Review", rig.texts().contains("3 / 3"))
        assertTrue("Review requests changes, never dismisses", rig.enabled(DecisionCard.TestIds.REQUEST_CHANGES) && !rig.enabled(DecisionCard.TestIds.DISMISS))
        assertTrue("Approve", rig.click("plan-card-decide"))
        val (id, decision) = calls.plans.single()
        assertEquals("l-approve", id)
        assertTrue(decision.approved)
        assertEquals(mapOf("q-layout" to listOf("Two columns")), decision.answers)
    }

    @Test
    fun `the corner button opens the plan page or the chat, a press elsewhere nothing`() {
        val calls = Calls()
        val rig = page(calls, entry("l-c1", "Cold start", planCard), entry("l-c2", "Release page", questionCard("Which palette?")))
        rig.card("Cold start")
        assertFalse(rig.enabled(DecisionCard.TestIds.OPEN_CHAT))
        assertFalse("no fold glyph in the list", rig.enabled(DecisionCard.TestIds.FOLD))
        assertFalse("the card itself is no button", rig.enabled(DecisionCard.TestIds.CARD) || rig.enabled(NeedsYou.TestIds.ROW))
        assertTrue(rig.click(DecisionCard.TestIds.OPEN_FULL))
        rig.card("Release page")
        assertFalse(rig.enabled(DecisionCard.TestIds.OPEN_FULL))
        assertTrue(rig.click(DecisionCard.TestIds.OPEN_CHAT))
        assertEquals(listOf("l-c1", "l-c2"), calls.opened)
    }

    @Test
    fun `every card dismisses, its shell too`() {
        val calls = Calls()
        val rig = page(
            calls,
            entry("l-d1", "Cold start", planCard),
            entry("l-d2", "Release page", questionCard("Which palette?")),
            entry("l-d3", "Private", card = null, kind = NeedsYou.Kind.Plan),
        )
        listOf("Cold start", "Release page").forEach { assertTrue(it, rig.card(it).click(DecisionCard.TestIds.DISMISS)) }
        rig.card("Private")
        assertTrue("the digest's title heads the shell", rig.texts().contains("Digest title of l-d3"))
        assertTrue(rig.click(DecisionCard.TestIds.DISMISS))
        assertTrue("a failed dismiss may be pressed again", rig.click(DecisionCard.TestIds.DISMISS))
        assertEquals(listOf("l-d1", "l-d2", "l-d3", "l-d3"), calls.dismissed)
        assertTrue("a shell still opens its chat", rig.click(DecisionCard.TestIds.OPEN_FULL))
        // Past its first page a plan goes back, it never dismisses.
        rig.card("Cold start").click(DecisionCard.TestIds.NEXT)
        assertTrue(rig.enabled(DecisionCard.TestIds.BACK) && !rig.enabled(DecisionCard.TestIds.DISMISS))
    }

    @Test
    fun `the keyboard never covers the open answer field`() {
        val calls = Calls()
        val list = (1..4).map { entry("l-k$it", "Chat $it", questionCard("Question $it: which palette should the page use?")) }
        val rig = page(calls, *list.toTypedArray())
        rig.scrollTo(NeedsYou.TestIds.LIST, 3)
        rig.card("Chat 4")
        assertTrue(rig.click(field))
        assertTrue(rig.focused(field))
        rig.keyboard(330)
        assertTrue(rig.type(field, List(6) { "line ${it + 1} of a long answer" }.joinToString("\n")))
        rig.shoot("needs-you-page-keyboard")
        val open = rig.bounds(field)
        val send = rig.bounds(DecisionCard.TestIds.ANSWER)
        val keyboardTop = screen - 330 + 1f
        assertTrue("the field stands over the keyboard ($open)", open != null && open.height >= 3 * 18 && open.top >= 64 && open.bottom <= keyboardTop)
        assertTrue("so does Send answer ($send)", send != null && send.height >= 24 && send.bottom <= keyboardTop)
        assertTrue("still typing", rig.focused(field))
    }

    @Test
    fun `a card answered away leaves the one being typed in alone`() {
        val calls = Calls()
        val first = entry("l-t1", "Chat one", questionCard("First?"))
        val second = entry("l-t2", "Chat two", questionCard("Second?"))
        val rig = page(calls, first, second)
        rig.card("Chat two")
        assertTrue(rig.click(field))
        assertTrue(rig.type(field, "Half an answ"))
        entries = listOf(second.copy(row = second.row.copy(age = "25m")))
        rig.pump()
        assertTrue("the same field, still focused", rig.focused(field) && rig.editable(field))
        assertEquals("Half an answ", DecisionDrafts.of("l-t2").text(DecisionCard.customField(DecisionCard.QUESTION_ID)))
        rig.page()
        assertFalse(rig.texts().any { "Chat one" in it })
    }

    @Test
    fun `a plan scrolled out of view comes back on its step`() {
        val list = listOf(entry("l-s", "Cold start", planCard)) +
            (1..5).map { entry("l-s$it", "Chat $it", questionCard("Question $it?")) }
        val rig = page(Calls(), *list.toTypedArray())
        assertTrue(rig.card("Cold start").click(DecisionCard.TestIds.NEXT))
        rig.page().scrollTo(NeedsYou.TestIds.LIST, 5)
        assertTrue("gone", rig.card("Cold start").texts().isEmpty())
        rig.page().scrollTo(NeedsYou.TestIds.LIST, 0)
        assertTrue(rig.card("Cold start").texts().contains("2 / 3"))
    }

    @Test
    fun `the deep link scrolls its card to the top once it is read`() {
        // Enough cards below the fourth that it can stand at the top.
        fun list(loading: Boolean) = (1..9).map {
            entry("l-x$it", "Chat $it", questionCard("Question $it?").takeUnless { _ -> loading && it == 4 }, loading = loading && it == 4)
        }
        val rig = page(Calls(), *list(loading = true).toTypedArray(), target = "l-x4")
        val top = rig.card("Chat 1").bounds(DecisionCard.TestIds.CARD)!!.top
        entries = list(loading = false)
        rig.pump()
        rig.pump()
        assertEquals("card 4 stands where the first one stood", top, rig.card("Chat 4").bounds(DecisionCard.TestIds.CARD)!!.top, 1f)
        // Once: the reader scrolls on, a new read never pulls them back.
        rig.page().scrollTo(NeedsYou.TestIds.LIST, 0)
        entries = list(loading = false).drop(1)
        rig.pump()
        assertEquals(top, rig.card("Chat 2").bounds(DecisionCard.TestIds.CARD)!!.top, 1f)
    }

    @Test
    fun `no entry is the empty state, a team's mark stands for the dot`() {
        val rig = page(Calls())
        assertTrue(rig.texts().contains(NeedsYou.Copy.EMPTY))
        val team = TeamEntity(id = "t1", name = "Mobile", slug = "mobile", createdAt = "", updatedAt = "")
        val marked = page(Calls(), entry("l-m", "Cold start", planCard), team = team)
        assertEquals(NeedsYou.Layout.TEAM_MARK.toFloat(), marked.card("Cold start").bounds("team-mark")!!.width, 1f)
    }
}
