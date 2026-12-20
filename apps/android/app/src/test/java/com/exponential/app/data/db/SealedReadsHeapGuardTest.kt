package com.exponential.app.data.db

import android.app.Application
import androidx.room.Room
import com.exponential.app.data.sealed.OpenedBody
import com.exponential.app.data.sealed.OpenedCard
import com.exponential.app.data.sealed.SealStatus
import com.exponential.app.data.sealed.SealedContent
import com.exponential.app.data.sealed.SealedCrypto
import com.exponential.app.data.sealed.SealedFfi
import com.exponential.app.data.sealed.SealedKeys
import com.exponential.app.data.sealed.TreeKey
import com.exponential.app.data.sealed.TreeKeys
import java.lang.ref.WeakReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * #ERR-53 / ANDROID-45 heap guard: Android 0.14.180 still ran a Pixel 7 out
 * of its 256 MB heap minutes after a chat opened. Its account is SEALED: the
 * screens read opened rows, and opening them as a `combine` with the tree
 * keys kept every reader's latest SYNCED rows beside the opened ones (a
 * second copy of every sealed digest; the plain-text rigs never saw it,
 * there the two are the same strings). These pin that the synced value is
 * dropped once opened, and that the sessions table re-reads into the opened
 * rows the app already holds.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class SealedReadsHeapGuardTest {

    /** Opens `exp-sealed:<text>` to `<text>` (any key). */
    private object EchoCrypto : SealedCrypto {
        override fun generateTreeKey(): TreeKey = error("unused")
        override fun wrapTreeKey(installPublic: String, treeSecret: ByteArray): String = error("unused")
        override fun unwrapTreeKey(installSecret: ByteArray, wrapped: String): ByteArray = error("unused")
        override fun sealBody(treePublicKey: String, epoch: Int, text: String): String = error("unused")
        override fun sealCard(treePublicKey: String, epoch: Int, cardJson: String): String = error("unused")
        override fun installSecret(identity: ByteArray): ByteArray = error("unused")
        override fun openBody(body: String, keys: Map<Int, ByteArray>): OpenedBody =
            OpenedBody(SealStatus.Opened, 1, body.removePrefix(SealedContent.BODY_PREFIX))
        override fun openCard(cardJson: String, keys: Map<Int, ByteArray>): OpenedCard = OpenedCard(SealStatus.Plain, 1, cardJson)
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private lateinit var db: ExponentialDatabase

    @Before
    fun setUp() {
        SealedContent.crypto = EchoCrypto
        SealedContent.clearCache()
        SealedKeys.drop(SealedKeys.keys.value.keys)
        db = Room.inMemoryDatabaseBuilder(RuntimeEnvironment.getApplication(), ExponentialDatabase::class.java).build()
    }

    @After
    fun tearDown() {
        scope.cancel()
        db.close()
        SealedContent.crypto = SealedFfi
        SealedContent.clearCache()
        SealedKeys.drop(SealedKeys.keys.value.keys)
    }

    /** A synced value only its source ever held, weakly watched. */
    private class Synced {
        var ref: WeakReference<List<String>>? = null
        fun make(): List<String> = List(100) { "exp-sealed:row $it" }.also { ref = WeakReference(it) }
    }

    @Test
    fun theSyncedValueIsDroppedOnceOpened() = runBlocking<Unit> {
        val synced = Synced()
        val keys = MutableStateFlow<TreeKeys>(emptyMap())
        val opened = flow { emit(synced.make()); awaitCancellation() }
            .openedWith(keys) { rows, held -> rows.map { it.removePrefix(SealedContent.BODY_PREFIX) } + "keys ${held.size}" }
        val latest = MutableStateFlow<List<String>?>(null)
        opened.onEach { latest.value = it }.launchIn(scope)
        val first = withTimeout(5_000) { latest.filter { it != null }.first()!! }
        assertEquals("row 0", first[0])
        // The reader still collects (a chat on screen): only the opened rows stay.
        withTimeout(10_000) {
            while (synced.ref?.get() != null) {
                System.gc()
                kotlinx.coroutines.delay(20)
            }
        }
        assertNull("the synced rows are not kept beside the opened ones", synced.ref?.get())
        // A new key re-reads and opens again.
        keys.value = mapOf("root" to mapOf(1 to byteArrayOf(1)))
        withTimeout(5_000) { latest.filter { it?.last() == "keys 1" }.first() }
    }

    private fun session(i: Int, busy: Boolean = false) = SessionEntity(
        id = "s-%04d".format(i),
        rootId = "s-%04d".format(i),
        teamId = "team-1",
        userId = "user-1",
        status = "idle",
        busy = busy,
        startedAt = "2026-12-15T00:00:00Z",
        createdAt = "2026-12-15T00:00:%02d.%03dZ".format(i / 1000, i % 1000),
        updatedAt = "2026-12-15T00:00:00Z",
        digest = """{"first":{"id":"m$i","body":"exp-sealed:${"brief $i ".repeat(200)}","authorKind":"user"},"preview":{"id":"p$i","body":"exp-sealed:${"done $i ".repeat(100)}","authorKind":"agent"}}""",
    )

    @Test
    fun aSessionsReReadHandsBackTheOpenedRowsAlreadyHeld() = runBlocking<Unit> {
        val n = 600
        val dao = db.sessionDao()
        for (i in 0 until n) dao.upsert(session(i))
        val latest = MutableStateFlow<List<SessionEntity>>(emptyList())
        dao.observeAll().onEach { latest.value = it }.launchIn(scope)
        val first = withTimeout(10_000) { latest.first { it.size == n } }
        assertFalse("opened", first[0].digest!!.contains(SealedContent.BODY_PREFIX))

        dao.upsert(session(7, busy = true))
        val second = withTimeout(10_000) { latest.first { rows -> rows.size == n && rows[7].busy } }
        for (i in 0 until n) {
            if (i == 7) continue
            assertSame("row $i is the opened row already held", first[i], second[i])
        }
        assertSame("the changed row keeps its opened digest", first[7].digest, second[7].digest)
    }

    private fun child(i: Int, root: String, busy: Boolean = false) = session(i, busy).copy(rootId = root, parentId = root)

    @Test
    fun aTreeIsReadOnceAndSharesItsOpenedRowsWithEveryReader() = runBlocking<Unit> {
        // #EXP-2901 (ANDROID-49): every screen of an open chat re-read and
        // re-opened the whole tree on each sessions write and kept its own
        // copy: ~6 copies of a 2,000-child tree's digests on a 256 MB heap.
        val n = 400
        val dao = db.sessionDao()
        val root = session(0)
        dao.upsert(root)
        for (i in 1 until n) dao.upsert(child(i, root.id))
        for (i in n until n + 50) dao.upsert(session(i)) // other chats

        val all = MutableStateFlow<List<SessionEntity>>(emptyList())
        val chat = MutableStateFlow<List<SessionEntity>>(emptyList())
        val agent = MutableStateFlow<List<SessionEntity>>(emptyList())
        val linked = MutableStateFlow<List<SessionEntity>>(emptyList())
        val one = MutableStateFlow<SessionEntity?>(null)
        dao.observeAll().onEach { all.value = it }.launchIn(scope)
        dao.observeTree(root.id).onEach { chat.value = it }.launchIn(scope)
        dao.observeTree(root.id).onEach { agent.value = it }.launchIn(scope)
        dao.observeByIds(listOf("s-0003", "s-0004")).onEach { linked.value = it }.launchIn(scope)
        dao.observeById("s-0005").onEach { one.value = it }.launchIn(scope)

        withTimeout(10_000) {
            all.first { it.size == n + 50 }
            chat.first { it.size == n }
            agent.first { it.size == n }
            linked.first { it.size == 2 }
            one.first { it != null }
        }
        // A burst of writes to one child (a turn streaming its digest).
        for (k in 0 until 5) dao.upsert(child(7, root.id, busy = k % 2 == 0))
        dao.upsert(child(7, root.id, busy = true))
        dao.upsert(child(8, root.id, busy = true))
        val tree = withTimeout(10_000) { chat.first { rows -> rows.size == n && rows[7].busy && rows[8].busy } }
        val table = withTimeout(10_000) { all.first { rows -> rows.size == n + 50 && rows[7].busy && rows[8].busy } }
        withTimeout(10_000) { agent.first { it === tree } }

        assertSame("one shared read: both tree readers hold the same list", tree, agent.value)
        assertEquals(root.id, tree[0].id)
        assertFalse("opened", tree[1].digest!!.contains(SealedContent.BODY_PREFIX))
        val byId = table.associateBy { it.id }
        tree.forEach { assertSame("tree row ${it.id} is the Chats list's row", byId[it.id], it) }
        linked.value.forEach { assertSame("a linked row is the same row", byId[it.id], it) }
        assertSame("one row read by id is the same row", byId["s-0005"], one.value)

        // One retained copy per digest across every holder.
        val digests = java.util.Collections.newSetFromMap(java.util.IdentityHashMap<String, Boolean>())
        (table + tree + agent.value + linked.value + listOfNotNull(one.value)).forEach { digests.add(it.digest!!) }
        assertEquals("one opened digest per session", n + 50, digests.size)
    }

    @Test
    fun aDigestLessTreeReadIsSharedAndKeepsItsRows() = runBlocking<Unit> {
        val n = 300
        val dao = db.sessionDao()
        val root = session(0)
        dao.upsert(root)
        for (i in 1 until n) dao.upsert(child(i, root.id))
        val a = MutableStateFlow<List<SessionEntity>>(emptyList())
        val b = MutableStateFlow<List<SessionEntity>>(emptyList())
        dao.observeTreeNoDigest(root.id).onEach { a.value = it }.launchIn(scope)
        dao.observeTreeNoDigest(root.id).onEach { b.value = it }.launchIn(scope)
        val first = withTimeout(10_000) { a.first { it.size == n } }
        assertNull("no digest read", first[1].digest)
        dao.upsert(child(9, root.id, busy = true))
        val second = withTimeout(10_000) { a.first { rows -> rows.size == n && rows[9].busy } }
        withTimeout(10_000) { b.first { it === second } }
        for (i in 0 until n) if (i != 9) assertSame("row $i kept", first[i], second[i])
    }

    @Test
    fun theOpeningCacheKeepsNoDigestARowNoLongerHolds() = runBlocking<Unit> {
        // #EXP-2901 (ANDROID-49): SealedContent's per-session opening cache
        // kept ~23 MB of opened digests no screen read any more (a chat left,
        // a digest replaced). It may only point at what a row still holds.
        val row = session(1)
        val (probe, expected) = openTwiceAndDrop(row)
        withTimeout(10_000) {
            while (probe.get() != null) {
                System.gc()
                kotlinx.coroutines.delay(20)
            }
        }
        assertNull("the cache alone keeps no opened digest", probe.get())
        // Read again: opened again, the same text.
        val reopened = SealedContent.session(row.copy())
        assertFalse(reopened.digest!!.contains(SealedContent.BODY_PREFIX))
        assertEquals(expected, reopened.digest)
    }

    /** Opens [row] twice (a hit shares the digest), keeps only a weak probe + a copy of the text. */
    private fun openTwiceAndDrop(row: SessionEntity): Pair<WeakReference<String>, String> {
        val opened = SealedContent.session(row)
        val again = SealedContent.session(row.copy())
        assertSame("a hit hands out the digest a row holds", opened.digest, again.digest)
        return WeakReference(opened.digest!!) to String(opened.digest!!.toCharArray())
    }
}
