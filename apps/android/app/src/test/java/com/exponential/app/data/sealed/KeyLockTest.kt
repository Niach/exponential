package com.exponential.app.data.sealed

import com.exponential.app.data.api.CreateSessionKeyInput
import com.exponential.app.data.api.DueTreeKey
import com.exponential.app.data.api.HeldTreeKey
import com.exponential.app.data.api.InstallTrustApi
import com.exponential.app.data.api.PendingTreeKey
import com.exponential.app.data.api.PendingWrap
import com.exponential.app.data.api.RootClaimApproval
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.enet.IdentitySlots
import com.exponential.app.data.enet.RegisterRefusal
import com.exponential.app.data.push.SecretSealer
import io.ktor.http.HttpStatusCode
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** A refused registration never deletes a chat key: only a real removal counts, and it locks them ([TreeKeyVault.lock]). */
class KeyLockTest {
    private class MapSlots : IdentitySlots {
        val map = mutableMapOf<String, String>()
        /** Slots with this prefix cannot be written. */
        var failing: String? = null
        override fun get(key: String) = map[key]
        override fun put(key: String, value: String): Boolean {
            if (failing?.let(key::startsWith) == true) return false
            map[key] = value
            return true
        }
        override fun remove(key: String) {
            map.remove(key)
        }
    }

    private object XorSealer : SecretSealer {
        override fun seal(plain: ByteArray) = plain.map { (it.toInt() xor 0x5a).toByte() }.toByteArray()
        override fun open(blob: ByteArray) = seal(blob)
    }

    private val a = "account-a"
    private val b = "account-b"
    private val root = "01234567-89ab-4def-8123-456789abcdef"
    private val shared = "11234567-89ab-4def-8123-456789abcdef"
    private val other = "21234567-89ab-4def-8123-456789abcdef"
    private val slots = MapSlots()
    private val vault = TreeKeyVault(slots, XorSealer)
    private val gone = mutableListOf<String>()

    private fun key(n: Int) = ByteArray(32) { n.toByte() }

    private fun refused(status: HttpStatusCode?, code: String?, message: String) = TrpcException(message, status, code = code)
    private val removed = refused(HttpStatusCode.Forbidden, "FORBIDDEN", "This install was revoked")

    /** What the node manager does with a refusal. */
    private fun register(account: String, err: TrpcException, signedIn: Set<String> = setOf(a, b), vault: TreeKeyVault = this.vault): Boolean =
        RegisterRefusal.endsDeviceKey(err) && RegisterRefusal.apply(account, signedIn, vault) { gone += it }

    private fun hold(account: String, keys: TreeKeys) {
        vault.put(account, keys)
        SealedKeys.merge(keys)
    }

    @After
    fun tearDown() = SealedKeys.drop(SealedKeys.keys.value.keys)

    @Test
    fun onlyTheServersOwnWordIsARemoval() {
        hold(a, mapOf(root to mapOf(1 to key(1))))
        for (
            err in listOf(
                // A proxy's page, a proxy repeating the words, other refusals of the server, no answer at all.
                refused(HttpStatusCode.Forbidden, null, "Request failed (HTTP 403)"),
                refused(HttpStatusCode.Forbidden, null, "This install was revoked"),
                refused(HttpStatusCode.Forbidden, "FORBIDDEN", "Forbidden"),
                refused(HttpStatusCode.BadGateway, "FORBIDDEN", "This install was revoked"),
                refused(HttpStatusCode.Conflict, null, "Request failed (HTTP 409)"),
                refused(HttpStatusCode.Conflict, "CONFLICT", "Something else"),
                refused(null, null, "register timed out"),
            )
        ) {
            assertFalse("${err.status} ${err.code} ${err.message}", register(a, err))
        }
        assertEquals(emptyList<String>(), gone)
        assertFalse(vault.hasLock(a))
        assertArrayEquals(key(1), vault.unlocked(a)[root]!![1])
        assertArrayEquals(key(1), SealedKeys.of(root)[1])
        assertTrue(RegisterRefusal.endsDeviceKey(removed))
        assertTrue(RegisterRefusal.endsDeviceKey(refused(HttpStatusCode.Conflict, "CONFLICT", "Endpoint belongs to another account")))
    }

    @Test
    fun aRemovalLocksEveryKeyAndDeletesNone() {
        hold(a, mapOf(root to mapOf(1 to key(1), 2 to key(2)), other to mapOf(1 to key(3))))
        val kept = slots.map["trees.$a"]
        assertTrue(register(a, removed))
        assertEquals(listOf(a), gone)
        assertEquals(kept, slots.map["trees.$a"])
        for (read in listOf(vault, TreeKeyVault(slots, XorSealer))) {
            assertEquals(mapOf(root to setOf(1, 2), other to setOf(1)), read.heldEpochs(a))
            assertTrue(read.all(a).isEmpty())
            assertTrue(read.unlocked(a).isEmpty())
            assertTrue(read.waits(a) && read.hasLock(a) && !read.allLocked(a))
            assertTrue(read.isLocked(a, root.uppercase(), 2))
            assertFalse(read.isLocked(a, root, 3))
        }
        assertTrue(SealedKeys.keys.value.isEmpty())
        SealedKeys.preload(vault, listOf(a))
        assertTrue(SealedKeys.keys.value.isEmpty())
        // A key of a later epoch or chat works as ever.
        hold(a, mapOf(root to mapOf(3 to key(4))))
        assertEquals(setOf(3), vault.all(a)[root]!!.keys)
        assertEquals(setOf(3), vault.unlocked(a)[root]!!.keys)
    }

    @Test
    fun anotherAccountOnThisPhoneKeepsItsKeys() {
        hold(a, mapOf(root to mapOf(1 to key(1)), shared to mapOf(1 to key(5))))
        hold(b, mapOf(other to mapOf(1 to key(2)), shared to mapOf(1 to key(5))))
        assertTrue(register(a, removed))
        assertEquals(listOf(a), gone)
        assertFalse(vault.hasLock(b))
        assertEquals(setOf(other, shared), vault.unlocked(b).keys)
        // A chat both accounts are in still opens for the other one.
        assertEquals(setOf(other, shared), SealedKeys.keys.value.keys)
    }

    @Test
    fun approvedAgainOnlyThatAccountsOldChatsOpen() {
        hold(a, mapOf(root to mapOf(1 to key(1))))
        hold(b, mapOf(other to mapOf(1 to key(2))))
        assertTrue(register(a, removed) && register(b, removed))
        assertTrue(vault.allowReading(a))
        assertFalse(vault.allowReading(a))
        for (read in listOf(vault, TreeKeyVault(slots, XorSealer))) {
            assertArrayEquals(key(1), read.all(a)[root]!![1])
            assertTrue(read.unlocked(a).isEmpty())
            assertTrue(read.isLocked(a, root, 1) && read.hasLock(a) && !read.waits(a))
            assertTrue(read.all(b).isEmpty() && read.waits(b))
        }
        // Removed once more: closed again, the keys from in between too.
        hold(a, mapOf(shared to mapOf(1 to key(3))))
        assertTrue(register(a, removed))
        assertTrue(vault.all(a).isEmpty())
        assertTrue(vault.isLocked(a, root, 1) && vault.isLocked(a, shared, 1))
    }

    @Test
    fun aLockThatCannotBeSavedKeepsTheDeviceKeyAndUsesNothing() {
        for (slot in listOf("locked.", "trees.")) {
            gone.clear()
            hold(a, mapOf(root to mapOf(1 to key(1))))
            // In memory only: it must be kept to be locked.
            SealedKeys.merge(mapOf(other to mapOf(1 to key(2))))
            slots.failing = slot
            assertFalse(register(a, removed))
            assertEquals(emptyList<String>(), gone)
            assertTrue(vault.all(a).isEmpty() && vault.unlocked(a).isEmpty())
            assertTrue(vault.isLocked(a, root, 1) && vault.allLocked(a) && vault.waits(a))
            assertFalse(vault.allowReading(a))
            slots.failing = null
            assertTrue(register(a, removed))
            assertEquals(listOf(a), gone)
            assertTrue(vault.isLocked(a, root, 1) && !vault.allLocked(a))
            vault.forget(a)
            SealedKeys.drop(setOf(root, other))
        }
    }

    @Test
    fun aKeyNoAccountClaimsIsLockedToo() {
        hold(b, mapOf(shared to mapOf(1 to key(2))))
        SealedKeys.merge(mapOf(other to mapOf(4 to key(1)), shared to mapOf(1 to key(2))))
        assertTrue(register(a, removed))
        assertTrue(vault.isLocked(a, other, 4))
        assertEquals(mapOf(other to setOf(4)), vault.heldEpochs(a))
        assertEquals(setOf(shared), SealedKeys.keys.value.keys)
    }

    @Test
    fun keysThatDoNotOpenRightNowWaitWithTheDeviceKey() {
        hold(a, mapOf(root to mapOf(1 to key(1))))
        var opens = false
        val sealer = object : SecretSealer {
            override fun seal(plain: ByteArray) = XorSealer.seal(plain)
            override fun open(blob: ByteArray) = if (opens) XorSealer.open(blob) else null
        }
        val read = TreeKeyVault(slots, sealer)
        assertFalse(register(a, removed, vault = read))
        assertEquals(emptyList<String>(), gone)
        opens = true
        assertTrue(register(a, removed, vault = read))
        assertTrue(read.isLocked(a, root, 1))
        assertEquals(mapOf(root to setOf(1)), read.heldEpochs(a))
    }

    @Test
    fun aDeviceThatLostItsPlaceWithoutAnyKeyCountsAsLockedANewOneDoesNot() {
        assertTrue(register(a, removed))
        assertTrue(RegisterRefusal.lockForNewDeviceKey(b, setOf(a, b), vault, replaces = true))
        for (read in listOf(vault, TreeKeyVault(slots, XorSealer))) for (account in listOf(a, b)) {
            assertTrue(read.hasLock(account) && read.waits(account) && !read.allLocked(account))
        }
        assertTrue(vault.allowReading(a))
        assertTrue(vault.hasLock(a) && !vault.waits(a))
        // Signed out and in again: a new device like any other.
        vault.forget(a)
        assertTrue(RegisterRefusal.lockForNewDeviceKey(a, setOf(a, b), vault))
        assertFalse(vault.hasLock(a))
        assertFalse("locked.$a" in slots.map)
    }

    @Test
    fun aNewDeviceKeyWithoutARefusalLocksTheKeysOfTheEarlierOne() {
        // A first sign-in keeps nothing yet: no lock.
        assertTrue(RegisterRefusal.lockForNewDeviceKey(a, setOf(a, b), vault))
        assertFalse(vault.hasLock(a))
        hold(a, mapOf(root to mapOf(1 to key(1))))
        hold(b, mapOf(other to mapOf(1 to key(2))))
        slots.failing = "locked."
        assertFalse(RegisterRefusal.lockForNewDeviceKey(a, setOf(a, b), vault))
        assertTrue(vault.all(a).isEmpty())
        slots.failing = null
        assertTrue(RegisterRefusal.lockForNewDeviceKey(a, setOf(a, b), vault))
        assertTrue(vault.isLocked(a, root, 1) && vault.waits(a))
        assertEquals(setOf(other), SealedKeys.keys.value.keys)
        assertFalse(vault.hasLock(b))
    }

    @Test
    fun keptKeysThatNeverOpenAgainAreSetAsideForANewDeviceKey() {
        hold(a, mapOf(root to mapOf(1 to key(1))))
        val blob = slots.map.getValue("trees.$a")
        val lost = object : SecretSealer {
            override fun seal(plain: ByteArray) = XorSealer.seal(plain)
            override fun open(blob: ByteArray) = if (String(XorSealer.open(blob)).contains(root)) null else XorSealer.open(blob)
        }
        val read = TreeKeyVault(slots, lost)
        // The lock comes first: without it nothing is moved.
        slots.failing = "locked."
        assertFalse(read.lockForNewDeviceKey(a))
        assertEquals(mapOf("trees.$a" to blob), slots.map)
        slots.failing = "aside."
        assertFalse(read.lockForNewDeviceKey(a))
        assertEquals(blob, slots.map["trees.$a"])
        assertTrue(read.hasLock(a) && read.waits(a))
        slots.failing = null
        assertTrue(read.lockForNewDeviceKey(a))
        assertEquals(blob, slots.map["aside.$a"])
        for (now in listOf(read, TreeKeyVault(slots, lost))) {
            assertTrue(now.heldEpochs(a).isEmpty() && !now.allLocked(a))
            assertTrue(now.hasLock(a) && now.waits(a))
        }
        read.put(a, mapOf(other to mapOf(1 to key(2))))
        assertEquals(setOf(other), read.unlocked(a).keys)
        // Approved again: stored chats show here, and still go to nobody.
        assertTrue(read.allowReading(a))
        for (now in listOf(read, TreeKeyVault(slots, lost))) assertTrue(!now.waits(a) && now.hasLock(a))
        read.forget(a)
        assertEquals(emptySet<String>(), slots.map.keys)
    }

    @Test
    fun keptKeysStayInTheirPlaceWhileNothingCanBeSealed() {
        hold(a, mapOf(root to mapOf(1 to key(1))))
        val before = slots.map.toMap()
        var works = false
        val read = TreeKeyVault(slots, object : SecretSealer {
            override fun seal(plain: ByteArray) = if (works) XorSealer.seal(plain) else null
            override fun open(blob: ByteArray) = if (works) XorSealer.open(blob) else null
        })
        assertFalse(read.lockForNewDeviceKey(a))
        assertEquals(before, slots.map)
        works = true
        assertTrue(read.lockForNewDeviceKey(a))
        assertTrue(read.isLocked(a, root, 1) && "aside.$a" !in slots.map)
    }

    @Test
    fun aLockThatCannotBeReadLocksEverything() {
        hold(a, mapOf(root to mapOf(1 to key(1))))
        assertTrue(register(a, removed))
        assertTrue(vault.allowReading(a))
        val whole = slots.map.getValue("locked.$a")
        slots.map["locked.$a"] = "AAAA"
        val read = TreeKeyVault(slots, XorSealer)
        read.put(a, mapOf(other to mapOf(1 to key(2))))
        assertTrue(read.all(a).isEmpty() && read.unlocked(a).isEmpty())
        assertTrue(read.isLocked(a, other, 1) && read.allLocked(a) && read.hasLock(a) && read.waits(a))
        assertFalse(read.allowReading(a))
        // Readable again: as it was.
        slots.map["locked.$a"] = whole
        assertEquals(setOf(root, other), read.all(a).keys)
        assertEquals(setOf(other), read.unlocked(a).keys)
    }

    @Test
    fun signingOutAndInAgainStartsClean() {
        hold(a, mapOf(root to mapOf(1 to key(1))))
        hold(b, mapOf(other to mapOf(1 to key(2))))
        assertTrue(register(a, removed) && register(b, removed))
        vault.forget(a)
        assertFalse(vault.hasLock(a))
        assertEquals(setOf("trees.$b", "locked.$b"), slots.map.keys)
        vault.put(a, mapOf(root to mapOf(1 to key(1))))
        assertEquals(setOf(root), vault.unlocked(a).keys)
        assertTrue(vault.waits(b))
    }

    // ── the key holder ────────────────────────────────────────────────────

    private val fx = TrustFixture()

    private inner class Server : HolderApi, InstallTrustApi {
        var mineRows = listOf<HeldTreeKey>()
        var pendingRows = listOf<PendingTreeKey>()
        var dueRows = listOf<DueTreeKey>()
        var answer = TrustAnswer()
        var tooOld = false
        val wrapped = mutableListOf<PendingWrap>()
        val created = mutableListOf<CreateSessionKeyInput>()
        var onPending: () -> Unit = {}
        override suspend fun mine(installId: String, rootIds: List<String>?) = mineRows.filter { rootIds == null || it.rootId in rootIds }
        override suspend fun pending(installId: String) = pendingRows.also { onPending() }
        override suspend fun wrap(installId: String, wraps: List<PendingWrap>) {
            wrapped += wraps
        }
        override suspend fun due(installId: String) = dueRows
        override suspend fun create(input: CreateSessionKeyInput) {
            created += input
        }
        override suspend fun trust(accountId: String, installId: String): TrustAnswer =
            if (tooOld) throw TrpcException("No procedure found", HttpStatusCode.NotFound, code = "NOT_FOUND") else answer
        override suspend fun requestApproval(accountId: String, installId: String) {}
        override suspend fun claimRoot(accountId: String, installId: String, signature: String, approvals: List<RootClaimApproval>) {}
        override suspend fun approve(accountId: String, installId: String, subjectInstallId: String, kind: ApprovalKind, signature: String) {}
        override suspend fun revoke(accountId: String, installId: String) {}
    }

    private fun approval(kind: ApprovalKind, subject: String, by: String) =
        ServedApproval(kind, fx.endpoint(subject), fx.endpoint(by), InstallApproval.sign(kind, fx.served("key" to subject), fx.identity(by), EnetTrustCrypto))

    private val server = Server()
    private val published = mutableListOf<TreeKeys>()

    /** This phone after the removal: its new device key N, not approved yet, beside A and B. */
    private fun holder(): TreeKeyHolder {
        server.answer = TrustAnswer(
            listOf(fx.served("key" to "A"), fx.served("key" to "B"), fx.served("key" to "N", "approvalRequested" to true)),
            listOf(approval(ApprovalKind.Root, "A", "A"), approval(ApprovalKind.Approve, "B", "A")),
        )
        val identity = fx.identity("N")
        val persistence = TrustStorePersistence.Memory()
        InstallTrustKeeper.markNew(a, identity, EnetTrustCrypto, persistence)
        return TreeKeyHolder(
            accountId = a,
            installId = "install-N",
            installSecret = fx.installSecret("N"),
            crypto = SealedFfi,
            vault = vault,
            api = server,
            installPublic = fx.served("key" to "N").x25519Public,
            identity = identity,
            signer = WrapSignerFfi,
            trust = InstallTrustKeeper(server, EnetTrustCrypto, persistence, { identity }),
            publish = { published += it },
        )
    }

    private fun approve() {
        server.answer = server.answer.copy(approvals = server.answer.approvals + approval(ApprovalKind.Approve, "N", "A"))
    }

    private fun pending(rootId: String, epoch: Int, key: TreeKey) = fx.served("key" to "B").let {
        PendingTreeKey(rootId, epoch, key.publicKey, it.installId, it.x25519Public, it.endpointId)
    }

    @Test
    fun aLockedKeyStaysOnThisDeviceWhateverTheServerSends() = runBlocking {
        val old = SealedFfi.generateTreeKey()
        val later = SealedFfi.generateTreeKey()
        hold(a, mapOf(root to mapOf(1 to old.secret)))
        assertTrue(register(a, removed))
        val holder = holder()
        val own = fx.served("key" to "N").x25519Public
        // The same key served again, the other device asking for it, a rotation due.
        server.mineRows = listOf(HeldTreeKey(root, 1, SealedFfi.wrapTreeKey(own, old.secret)))
        server.pendingRows = listOf(pending(root, 1, old))
        server.dueRows = listOf(DueTreeKey(root, 1))
        suspend fun nothingLeaves() {
            assertTrue(server.wrapped.isEmpty() && server.created.isEmpty())
            assertFalse(holder.sealAllowed(root, old.publicKey, 1, null))
            assertNull(holder.callSecret(root, 1))
            assertTrue(vault.unlocked(a).isEmpty())
        }
        repeat(2) { holder.pass() }
        nothingLeaves()
        assertTrue(published.isEmpty() && vault.all(a).isEmpty())

        server.dueRows = emptyList()
        approve()
        holder.pass()
        // Approved: the old chat opens here, once, and that is all.
        assertEquals(listOf(setOf(root)), published.map { it.keys })
        assertArrayEquals(old.secret, vault.all(a)[root]!![1])
        holder.pass()
        nothingLeaves()
        assertEquals(1, published.size)

        // Its next key is a new one, made for this device alone; the old one stays locked.
        server.dueRows = listOf(DueTreeKey(root, 1))
        holder.pass()
        assertEquals(listOf(2), server.created.map { it.epoch })
        assertEquals(listOf("install-N"), server.created.single().wraps.map { it.installId })
        assertEquals(setOf(2), vault.unlocked(a)[root]!!.keys)
        assertFalse(vault.unlocked(a)[root]!![2]!!.contentEquals(old.secret))
        assertTrue(vault.isLocked(a, root, 1))
        server.dueRows = emptyList()
        // A key from after the approval goes to the other device as ever; the locked one never.
        hold(a, mapOf(other to mapOf(1 to later.secret)))
        server.pendingRows = listOf(pending(root, 1, old), pending(other, 1, later))
        holder.pass()
        assertEquals(listOf(other), server.wrapped.map { it.rootId }.distinct())
        assertFalse(holder.sealAllowed(root, old.publicKey, 1, null))
        assertTrue(holder.sealAllowed(other, later.publicKey, 1, null))
    }

    @Test
    fun aServerTooOldForApprovalsOpensOldChatsHereAndNothingElse() = runBlocking {
        val old = SealedFfi.generateTreeKey()
        hold(a, mapOf(root to mapOf(1 to old.secret)))
        assertTrue(register(a, removed))
        val holder = holder()
        server.tooOld = true
        server.pendingRows = listOf(pending(root, 1, old))
        holder.pass()
        assertArrayEquals(old.secret, vault.all(a)[root]!![1])
        assertEquals(listOf(setOf(root)), published.map { it.keys })
        assertTrue(server.wrapped.isEmpty() && vault.unlocked(a).isEmpty())
        assertFalse(holder.sealAllowed(root, old.publicKey, 1, null))
        assertNull(holder.callSecret(root, 1))
    }

    @Test
    fun aPassUnderWayWhenTheDeviceIsRemovedSendsAndKeepsNothing() = runBlocking {
        val old = SealedFfi.generateTreeKey()
        hold(a, mapOf(root to mapOf(1 to old.secret)))
        val holder = holder()
        approve()
        server.pendingRows = listOf(pending(root, 1, old))
        // The control: without the removal it wraps.
        holder.pass()
        assertEquals(1, server.wrapped.size)
        server.wrapped.clear()
        server.onPending = { holder.close() }
        holder.pass()
        assertTrue(server.wrapped.isEmpty())
        server.mineRows = listOf(HeldTreeKey(other, 1, SealedFfi.wrapTreeKey(fx.served("key" to "N").x25519Public, old.secret)))
        holder.pass()
        assertFalse(other in vault.heldEpochs(a))
    }
}
