package com.exponential.app.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #ERR-35: a digest's `agentTimes` (up to 100 a session) became one bodiless
 * agent message each, kept live for every session by the Chats list's and the
 * home widget's caches. Only a ROOT's are ever counted ([Chats.unreadCount]);
 * of a child only the newest is read. [Chats.AgentTimes] keeps fewer, and the
 * list, its badges and Needs you read the same as with every time kept.
 */
class DigestAgentTimesTest {

    private val now = "2026-12-03T06:00:00.000Z"

    private fun stamp(i: Int) = "2026-12-%02dT%02d:%02d:%02d.000Z".format(1 + i / 86_400 % 2, i / 3600 % 24, i / 60 % 60, i % 60)

    private class Account(
        val sessions: List<SessionTree.Session>,
        val digests: List<Pair<String, String>>,
        val reads: List<SessionTree.SessionRead>,
    ) {
        val children: Set<String> = sessions.filter { it.parentId != null }.mapTo(HashSet()) { it.id }

        fun messages(byId: Map<String, List<SessionTree.Message>>) = sessions.flatMap { byId[it.id].orEmpty() }
    }

    /** [roots] chats of [perRoot] sessions; a child's agent times run past its root's. */
    private fun account(roots: Int, perRoot: Int, agentTimes: Int): Account {
        val sessions = ArrayList<SessionTree.Session>(roots * perRoot)
        val digests = ArrayList<Pair<String, String>>(roots * perRoot)
        val reads = ArrayList<SessionTree.SessionRead>()
        for (r in 0 until roots) {
            val root = "root-$r"
            val base = r * 1_000
            for (c in 0 until perRoot) {
                val id = if (c == 0) root else "$root-c$c"
                val at = base + c * 50
                sessions += SessionTree.Session(
                    id = id,
                    teamId = "team-${r % 3}",
                    parentId = if (c == 0) null else root,
                    rootId = root,
                    userId = "me",
                    status = if (r % 4 == 0) "ended" else "idle",
                    busy = c == 1 && r % 7 == 0,
                    needsInput = false,
                    blocked = null,
                    shared = true,
                    title = if (c == 0 && r % 2 == 0) null else "Chat $id",
                    guide = null,
                    startedAt = stamp(at),
                    endedAt = null,
                    createdAt = stamp(at),
                    updatedAt = stamp(at + 49),
                )
                val card = if (r % 5 == 0 && c == perRoot - 1) ""","card":{"kind":"question","question":"Ship $id?"}""" else ""
                // The preview's time is one of the agent times (the fold skips it).
                val times = (0 until agentTimes).joinToString(",") { "\"${stamp(at + 1 + it)}\"" }
                digests += id to (
                    """{"first":{"id":"$id-m0","authorKind":"user","body":"Fix the flaky test $id","createdAt":"${stamp(at)}"},""" +
                        """"preview":{"id":"$id-m1","authorKind":"agent","body":"Done: $id","createdAt":"${stamp(at + agentTimes)}"$card},""" +
                        """"waits":[],"agentTimes":[$times],"agentAt":"${stamp(at + 49)}"}"""
                    )
            }
            // Read marks across the root's times (none, part, all read), archived ones too.
            when (r % 4) {
                0 -> Unit
                1 -> reads += SessionTree.SessionRead(root, stamp(base + agentTimes / 2))
                2 -> reads += SessionTree.SessionRead(root, stamp(base + 49), archivedAt = if (r % 3 == 0) stamp(base) else null)
                else -> reads += SessionTree.SessionRead(root, stamp(base + 200))
            }
        }
        return Account(sessions, digests, reads)
    }

    @Test
    fun newestKeepsOnlyTheLastTimeAndNoneKeepsNone() {
        val digest = Chats.parseDigest(
            """{"first":null,"preview":{"id":"p","authorKind":"agent","body":"hi","createdAt":"${stamp(3)}"},""" +
                """"waits":[],"agentTimes":["${stamp(1)}","${stamp(2)}","${stamp(3)}","${stamp(4)}"],"agentAt":"${stamp(5)}"}""",
        )
        val all = Chats.digestMessages("s", digest).map { it.id }
        assertEquals(listOf("p", "digest:s:0", "digest:s:1", "digest:s:3", "digest:s:agent"), all)
        assertEquals(listOf("p", "digest:s:3", "digest:s:agent"), Chats.digestMessages("s", digest, Chats.AgentTimes.Newest).map { it.id })
        assertEquals(listOf("p", "digest:s:agent"), Chats.digestMessages("s", digest, Chats.AgentTimes.None).map { it.id })
        // The newest time is a kept message's: nothing more to add.
        val kept = Chats.parseDigest(
            """{"preview":{"id":"p","authorKind":"agent","body":"hi","createdAt":"${stamp(4)}"},"agentTimes":["${stamp(1)}","${stamp(4)}"],"agentAt":null}""",
        )
        assertEquals(listOf("p"), Chats.digestMessages("s", kept, Chats.AgentTimes.Newest).map { it.id })
    }

    @Test
    fun foldedChildrenReadTheSameListBadgesAndNeedsYou() {
        val account = account(roots = 40, perRoot = 4, agentTimes = 30)
        val full = account.messages(Chats.DigestMessagesCache().read(account.digests))
        val folded = account.messages(Chats.DigestMessagesCache().read(account.digests, children = account.children))
        assertTrue("${folded.size} of ${full.size}", folded.size * 2 < full.size)
        fun groups(messages: List<SessionTree.Message>) =
            SessionTree.partitionChats(account.sessions, emptyList(), emptyList(), messages, teamId = null, reads = account.reads, now = now)
        assertEquals(groups(full), groups(folded))
        for (view in Chats.ChatListView.entries) {
            fun list(messages: List<SessionTree.Message>) = Chats.chatList(
                groups = groups(messages), messages = messages, reads = account.reads, view = view, now = now,
                utcOffsetMinutes = 60, visible = account.sessions.mapTo(HashSet()) { it.id }, me = "me",
            )
            val expected = list(full)
            if (view == Chats.ChatListView.List) assertTrue(expected.rows.any { it.unreadCount > 1 })
            assertEquals(expected, list(folded))
        }
        assertEquals(
            SessionTree.chatsNavBadge(account.sessions, full, teamId = null, reads = account.reads, now = now),
            SessionTree.chatsNavBadge(account.sessions, folded, teamId = null, reads = account.reads, now = now),
        )
        assertEquals(Chats.rowBadges(account.sessions, full, account.reads), Chats.rowBadges(account.sessions, folded, account.reads))
        // Needs you (the widget, the app icon) reads no agent time at all.
        val none = account.messages(Chats.DigestMessagesCache(Chats.AgentTimes.None).read(account.digests))
        fun needs(messages: List<SessionTree.Message>) = com.exponential.app.ui.chats.needsYouRead(
            sessions = account.sessions, links = emptyList(), issues = emptyList(), messages = messages,
            definitions = emptyList(), pullRequests = emptyList(),
            teams = List(3) { com.exponential.app.data.db.TeamEntity(id = "team-$it", name = "Team $it", slug = "team-$it", createdAt = now, updatedAt = now) }, owned = emptySet(),
            devices = emptyList(), me = "me", now = WireTimestamps.parseEpochMs(now)!!,
        )
        assertTrue(needs(full).rows.isNotEmpty())
        assertEquals(needs(full), needs(none))
    }

    /** What [block]'s result keeps live (a full GC before and after; a JVM model of ART). */
    private fun <T : Any> retainedBytes(block: () -> T): Pair<Long, T> {
        val rt = Runtime.getRuntime()
        fun used(): Long {
            repeat(3) { System.gc(); Thread.sleep(50) }
            return rt.totalMemory() - rt.freeMemory()
        }
        val before = used()
        val result = block()
        val after = used()
        return (after - before) to result
    }

    @Test
    fun theErr35AccountKeepsAFifthOfTheMessages() {
        // The account's shape on 2026-12-04: 4,756 sessions, 819 roots (83 %
        // children); a coding session's digest carries the full 100 times.
        val account = account(roots = 820, perRoot = 6, agentTimes = 100)
        Chats.DigestMessagesCache().read(account.digests.take(50)) // warm up
        val (fullBytes, full) = retainedBytes { Chats.DigestMessagesCache().read(account.digests) }
        val (foldedBytes, folded) = retainedBytes { Chats.DigestMessagesCache().read(account.digests, children = account.children) }
        val (noneBytes, none) = retainedBytes { Chats.DigestMessagesCache(Chats.AgentTimes.None).read(account.digests) }
        val fullCount = full.values.sumOf { it.size }
        val foldedCount = folded.values.sumOf { it.size }
        val noneCount = none.values.sumOf { it.size }
        println(
            "ERR-35: ${account.sessions.size} sessions, one cache retains: every time $fullCount messages ${fullBytes / 1_000_000} MB, " +
                "children folded $foldedCount ${foldedBytes / 1_000_000} MB, none $noneCount ${noneBytes / 1_000_000} MB",
        )
        assertTrue("every time retained $fullBytes B", fullBytes > 3 * foldedBytes)
        assertTrue(fullCount > 400_000)
        assertTrue("folded keeps $foldedCount of $fullCount", foldedCount * 4 < fullCount)
        assertTrue("none keeps $noneCount", noneCount <= account.sessions.size * 3)
    }
}
