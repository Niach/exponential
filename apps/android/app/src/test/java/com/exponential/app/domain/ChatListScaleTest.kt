package com.exponential.app.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #PERF-29 (iOS #PERF-25): [Chats.chatList] on a large account. The Chats
 * tab rebuilds it on every sync emission, and a per-row scan of every digest
 * message made it rows × messages. #ERR-35's account shape (~1,500 chats,
 * ~4,500 sessions, 18,000+ digest messages) is measured here too.
 */
class ChatListScaleTest {

    private val now = "2026-12-03T06:00:00.000Z"

    private class Account(
        val sessions: List<SessionTree.Session>,
        val messages: List<SessionTree.Message>,
        val reads: List<SessionTree.SessionRead>,
    )

    private fun stamp(i: Int) = "2026-12-%02dT%02d:%02d:%02d.000Z".format(1 + i / 86_400 % 2, i / 3600 % 24, i / 60 % 60, i % 60)

    /** [roots] chats of [perRoot] sessions each; every session's digest
     *  turned back into messages ([Chats.digestMessages]), [agentTimes]
     *  bodiless agent times each, like the phone's list reads them. */
    private fun account(roots: Int, perRoot: Int, agentTimes: Int): Account {
        val sessions = ArrayList<SessionTree.Session>(roots * perRoot)
        val digests = ArrayList<Pair<String, String>>(roots * perRoot)
        val reads = ArrayList<SessionTree.SessionRead>()
        for (r in 0 until roots) {
            val root = "root-$r"
            for (c in 0 until perRoot) {
                val id = if (c == 0) root else "$root-c$c"
                val i = r * perRoot + c
                sessions += SessionTree.Session(
                    id = id,
                    teamId = "team-${r % 7}",
                    parentId = if (c == 0) null else root,
                    rootId = root,
                    userId = "me",
                    status = if (r % 4 == 0) "ended" else "idle",
                    busy = c == 0 && r % 7 == 0,
                    needsInput = false,
                    blocked = null,
                    shared = true,
                    title = "Chat $i",
                    guide = null,
                    startedAt = stamp(i * 20),
                    endedAt = null,
                    createdAt = stamp(i * 20),
                    updatedAt = stamp(i * 20 + 19),
                )
                val card = if (r % 5 == 0 && c == 0) ""","card":{"kind":"question","question":"Ship $i?"}""" else ""
                val times = (0 until agentTimes).joinToString(",") { "\"${stamp(i * 20 + 2 + it)}\"" }
                digests += id to (
                    """{"first":{"id":"$id-m0","authorKind":"user","body":"Fix **the** flaky test $i","createdAt":"${stamp(i * 20)}"},""" +
                        """"preview":{"id":"$id-m1","authorKind":"agent","body":"Done: opened the PR for $i","createdAt":"${stamp(i * 20 + 18)}"$card},""" +
                        """"waits":[],"agentTimes":[$times],"agentAt":"${stamp(i * 20 + 19)}"}"""
                    )
            }
            if (r % 3 == 0) {
                // Two reads of one root: the first one counts.
                reads += SessionTree.SessionRead(root, stamp(r * perRoot * 20 + 5), archivedAt = if (r % 9 == 0) stamp(r * perRoot * 20 + 5) else null)
                reads += SessionTree.SessionRead(root, stamp(r * perRoot * 20 + 19))
            }
        }
        val byId = Chats.DigestMessagesCache().read(digests)
        return Account(sessions, sessions.flatMap { byId[it.id].orEmpty() }, reads)
    }

    /** Every root as a list row (the Chats list's input, like iOS's test). */
    private fun groups(account: Account) = listOf(
        SessionTree.ChatsListGroup(
            key = SessionTree.ChatsGroupKey.Recent,
            title = "Recent",
            rows = account.sessions.filter { it.parentId == null }.mapIndexed { r, s ->
                SessionTree.ChatsListRow(
                    sessionId = s.id, teamId = s.teamId, title = s.title ?: "", busy = s.busy,
                    needsYou = r % 5 == 0, activityAt = s.updatedAt,
                )
            },
        ),
    )

    private fun list(account: Account, groups: List<SessionTree.ChatsListGroup>, view: Chats.ChatListView = Chats.ChatListView.List) =
        Chats.chatList(
            groups = groups,
            messages = account.messages,
            reads = account.reads,
            view = view,
            now = now,
            utcOffsetMinutes = 60,
            visible = account.sessions.mapTo(HashSet()) { it.id },
            me = "me",
        )

    @Test
    fun eachRowReadsItsOwnRootLikeTheWholeList() {
        val account = account(roots = 60, perRoot = 3, agentTimes = 2)
        val groups = groups(account)
        val visible = account.sessions.mapTo(HashSet()) { it.id }
        for (view in Chats.ChatListView.entries) {
            val list = list(account, groups, view)
            assertFalse(list.rows.isEmpty())
            for (row in list.rows) {
                // The old per-row read over the WHOLE list is the oracle.
                assertEquals(
                    row.sessionId,
                    Chats.chatPreview(row.sessionId, account.messages, row.needsYou, row.busy, visible, "me", null),
                    row.preview,
                )
                assertEquals(row.sessionId, Chats.unreadCount(row.sessionId, account.messages, account.reads), row.unreadCount)
            }
        }
    }

    @Test
    fun aLargeAccountBuildsInLinearTime() {
        val account = account(roots = 2_000, perRoot = 1, agentTimes = 4)
        val groups = groups(account)
        list(account, groups) // warm up (class loading, regexes)
        val start = System.nanoTime()
        val list = list(account, groups)
        val elapsedMs = (System.nanoTime() - start) / 1_000_000
        val listed = groups[0].rows.size
        assertEquals(listed, list.rows.size + list.archived)
        println("PERF-29: chatList over $listed chats, ${account.messages.size} digest messages: $elapsedMs ms")
        // Per-row scans took ~440 ms here on a desktop JVM (seconds on a phone); grouped once, ~25 ms.
        assertTrue("chatList took $elapsedMs ms", elapsedMs < 250)
    }

    @Test
    fun aRebuildOnTheErr35AccountStaysSmall() {
        // #ERR-35's account: ~1,500 chats, ~4,500 sessions, 18,000+ messages.
        val account = account(roots = 1_500, perRoot = 3, agentTimes = 2)
        assertTrue(account.messages.size >= 18_000)
        val groups = groups(account)
        list(account, groups)
        val (bytes, built) = allocatedBytes { list(account, groups) }
        val listed = groups[0].rows.size
        assertEquals(listed, built.rows.size + built.archived)
        println("PERF-29/ERR-35: chatList over $listed chats, ${account.sessions.size} sessions, ${account.messages.size} messages allocated $bytes bytes")
        assertTrue("one chatList rebuild allocated $bytes bytes", bytes < 8_000_000L)
    }
}
