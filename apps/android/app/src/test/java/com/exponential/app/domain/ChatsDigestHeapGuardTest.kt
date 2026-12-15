package com.exponential.app.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2793 (ANDROID-45) heap guard: on the #ERR-53 rig (6k sessions with
 * multi-KB digests, 256 MB heap) the Chats list held every digest body about
 * 2.5 times: the digest text, every session's digest parsed back into
 * messages (12.5 MB of bodies), and every list row's whole preview (6.2 MB).
 * Only the agent and app chats' rows read a whole digest; every other
 * session keeps its waiting cards and title lines, and a row keeps what it
 * can draw. Needs you and the titles read the same as before.
 */
class ChatsDigestHeapGuardTest {

    private val now = "2026-12-15T06:00:00.000Z"

    private fun stamp(i: Int) = "2026-12-%02dT%02d:%02d:%02d.000Z".format(1 + i / 86_400 % 2, i / 3600 % 24, i / 60 % 60, i % 60)

    private class Account(val sessions: List<SessionTree.Session>, val digests: List<Pair<String, String>>, val whole: Set<String>) {
        val children: Set<String> = sessions.filter { it.parentId != null }.mapTo(HashSet()) { it.id }
        fun messages(byId: Map<String, List<SessionTree.Message>>) = sessions.flatMap { byId[it.id].orEmpty() }
    }

    /** [roots] chats of [perRoot] sessions with ~[briefChars] prompts and ~[reportChars] agent reports; every 50th root an agent's chat. */
    private fun account(roots: Int, perRoot: Int, briefChars: Int, reportChars: Int): Account {
        val sessions = ArrayList<SessionTree.Session>()
        val digests = ArrayList<Pair<String, String>>()
        val whole = HashSet<String>()
        for (r in 0 until roots) {
            val root = "root-$r"
            val agent = if (r % 50 == 0) "agent-${r / 50}" else null
            if (agent != null) whole += root
            for (c in 0 until perRoot) {
                val id = if (c == 0) root else "$root-c$c"
                val at = r * 1_000 + c * 50
                sessions += SessionTree.Session(
                    id = id,
                    teamId = "team-${r % 3}",
                    parentId = if (c == 0) null else root,
                    rootId = root,
                    userId = "me",
                    status = "idle",
                    busy = false,
                    needsInput = false,
                    blocked = null,
                    shared = true,
                    // Half the chats are titled by their first prompt.
                    title = if (r % 2 == 0) null else "Chat $id",
                    guide = null,
                    startedAt = stamp(at),
                    endedAt = null,
                    createdAt = stamp(at),
                    updatedAt = stamp(at + 49),
                    agentId = if (c == 0) agent else null,
                )
                // A prompt whose first line runs past a title (every 3rd), one under it, one led by a blank line and an image.
                val lead = when (r % 3) {
                    0 -> "Fix the flaky seat guard test in the compositor crate for $id and every sibling it shares a fd with"
                    1 -> "Fix $id"
                    else -> "\\n![shot](/api/attachments/a$r)\\n  Look at $id [Image #1] please"
                }
                val brief = "$lead\\n" + "more of the brief ".repeat(briefChars / 18)
                val report = "Done: " + "a long agent report line ".repeat(reportChars / 25)
                val waiting = if (r % 7 == 0 && c == perRoot - 1) {
                    ""","waiting":{"id":"$id-q","authorKind":"agent","body":"Ship $id?","createdAt":"${stamp(at + 40)}","card":{"kind":"question","question":"Ship $id?"}}"""
                } else {
                    ""
                }
                val times = (0 until 20).joinToString(",") { "\"${stamp(at + 1 + it)}\"" }
                digests += id to (
                    """{"first":{"id":"$id-m0","authorKind":"user","body":"$brief","createdAt":"${stamp(at)}"},""" +
                        """"preview":{"id":"$id-m1","authorKind":"agent","body":"$report","createdAt":"${stamp(at + 45)}"}$waiting,""" +
                        """"waits":[],"agentTimes":[$times],"agentAt":"${stamp(at + 49)}"}"""
                    )
            }
        }
        return Account(sessions, digests, whole)
    }

    private fun needs(account: Account, messages: List<SessionTree.Message>) = com.exponential.app.ui.chats.needsYouRead(
        sessions = account.sessions, links = emptyList(), issues = emptyList(), messages = messages,
        definitions = emptyList(),
        teams = List(3) { com.exponential.app.data.db.TeamEntity(id = "team-$it", name = "Team $it", slug = "team-$it", createdAt = now, updatedAt = now) },
        me = "me", now = WireTimestamps.parseEpochMs(now)!!,
    )

    @Test
    fun needsYouTitlesAndAgentRowsReadTheSameFromLeanDigests() {
        val account = account(roots = 120, perRoot = 3, briefChars = 600, reportChars = 600)
        val full = Chats.DigestMessagesCache().read(account.digests, children = account.children)
        val lean = Chats.DigestMessagesCache().read(account.digests, children = account.children, whole = account.whole)
        val fullMessages = account.messages(full)
        val leanMessages = account.messages(lean)
        // Needs you (its rows, their titles and texts).
        val fullNeeds = needs(account, fullMessages)
        assertTrue(fullNeeds.rows.isNotEmpty())
        assertEquals(fullNeeds, needs(account, leanMessages))
        // Every session's title.
        assertEquals(
            SessionTree.sessionTitles(account.sessions, emptyList(), emptyList(), fullMessages),
            SessionTree.sessionTitles(account.sessions, emptyList(), emptyList(), leanMessages),
        )
        // An agent's chat keeps its whole digest (its row's preview, time, unread count).
        for (id in account.whole) assertEquals(full.getValue(id), lean.getValue(id))
    }

    @Test
    fun aTitleLineTitlesLikeItsBody() {
        val bodies = listOf(
            "",
            "   \n\n",
            "Short",
            "  ![a](/x)\n\n [Image #2]  Real line [Image #3] here  \nsecond",
            "x".repeat(79),
            "x".repeat(80),
            "x".repeat(81),
            "word ".repeat(40),
            "a" + " ".repeat(200) + "b",
            "😀".repeat(60),
        )
        for (body in bodies) {
            val title = { b: String -> SessionTitle.sessionTitle(SessionTitle.TitleSession("s", "s", null), emptyList(), emptyList(), listOf(SessionTitle.TitleMessage("m", "s", "user", null, b, false, "2026-01-01T00:00:00Z"))) }
            assertEquals("body <$body>", title(body), title(SessionTitle.titleBody(body)))
        }
    }

    @Test
    fun theAndroid45AccountKeepsOneFormPerDigest() {
        // The #ERR-53 rig's shape: ~6k sessions, 2k roots, ~2 KB per digest.
        val account = account(roots = 2_000, perRoot = 3, briefChars = 900, reportChars = 1_000)
        val digestChars = account.digests.sumOf { it.second.length.toLong() }
        val full = Chats.DigestMessagesCache().read(account.digests, children = account.children)
        val lean = Chats.DigestMessagesCache().read(account.digests, children = account.children, whole = account.whole)
        // The digest texts are the sessions' (held anyway): never counted.
        val fullBytes = retainedSize(full, account)
        val leanBytes = retainedSize(lean, account)
        println("EXP-2793: ${account.sessions.size} digests, $digestChars chars; parsed whole retains ${fullBytes / 1_000} kB, lean ${leanBytes / 1_000} kB")
        // Was every body again beside its digest text (≈ the texts' size).
        assertTrue("whole parse retained $fullBytes B", fullBytes > digestChars)
        assertTrue("lean parse retained $leanBytes B of $digestChars digest chars", leanBytes * 5 < digestChars)
    }

    @Test
    fun aRowKeepsWhatItCanDraw() {
        assertEquals("short", Chats.rowPreviewText("short"))
        val long = "a report line ".repeat(500)
        assertEquals(Chats.ROW_PREVIEW_CHARS, Chats.rowPreviewText(long).length)
        assertTrue(long.startsWith(Chats.rowPreviewText(long)))
        // Never half an emoji.
        val emoji = "x" + "😀".repeat(400)
        val cut = Chats.rowPreviewText(emoji)
        assertTrue(cut.length <= Chats.ROW_PREVIEW_CHARS)
        assertTrue(!Character.isHighSurrogate(cut.last()))
    }
}
