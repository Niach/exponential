package com.exponential.app.data.sealed

import android.content.Context
import com.exponential.app.data.enet.IdentitySlots
import com.exponential.app.data.push.KeystoreSealer
import com.exponential.app.data.push.SecretSealer
import dagger.hilt.android.qualifiers.ApplicationContext
import java.util.Base64
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** Tree secrets by root id, then epoch. */
typealias TreeKeys = Map<String, Map<Int, ByteArray>>

/**
 * EXP-1459: the tree keys every signed-in account of this install holds, in
 * memory, for the screens that open sealed content. Root ids are UUIDs, so
 * one map serves every account. The holder ([TreeKeyHolder]) fills it from
 * each account's [TreeKeyVault]; [missing] wakes the holder when a screen
 * met an epoch it holds no key for.
 */
object SealedKeys {
    private val state = MutableStateFlow<TreeKeys>(emptyMap())
    val keys: StateFlow<TreeKeys> = state.asStateFlow()

    /** Conflated: a screen meeting `noKey` asks the holder for `sessionKeys.mine` now. */
    val missing = Channel<Unit>(Channel.CONFLATED)

    fun of(rootId: String): Map<Int, ByteArray> = state.value[rootId].orEmpty()

    fun merge(more: TreeKeys) {
        if (more.isEmpty()) return
        state.update { current ->
            val next = current.toMutableMap()
            for ((rootId, epochs) in more) next[rootId] = next[rootId].orEmpty() + epochs
            next
        }
    }

    fun drop(rootIds: Set<String>) {
        if (rootIds.isEmpty()) return
        state.update { it - rootIds }
    }

    /** Exactly what the vaults of [accountIds] open now: a key no vault opens (any more) is gone from memory. */
    fun reset(vault: TreeKeyVault, accountIds: Iterable<String>) {
        state.update {
            val next = mutableMapOf<String, Map<Int, ByteArray>>()
            for (accountId in accountIds) for ((rootId, epochs) in vault.all(accountId)) next[rootId] = next[rootId].orEmpty() + epochs
            next
        }
    }

    /** The keys in memory that no vault of [accountIds] keeps: nobody can say whose they are. */
    fun unassigned(vault: TreeKeyVault, accountIds: Iterable<String>): TreeKeys {
        val kept = accountIds.map(vault::heldEpochs)
        return state.value.mapValues { (rootId, epochs) -> epochs.filterKeys { epoch -> kept.none { epoch in it[rootId].orEmpty() } } }
            .filterValues { it.isNotEmpty() }
    }

    fun requestMissing() {
        missing.trySend(Unit)
    }

    /**
     * Cold start (sealed-content.json `coldStart`): every account's cached
     * keys, merged before any networked step (registration, the holder), so
     * the first frame opens what the last run could.
     */
    fun preload(vault: TreeKeyVault, accountIds: Iterable<String>) {
        for (accountId in accountIds) merge(vault.all(accountId))
    }
}

/**
 * EXP-1459: one account's tree keys, sealed by the Android Keystore
 * (AES-GCM, like the eNet identity) in app-private storage excluded from
 * backups. One blob per account: `{rootId: {epoch: base64(secret)}}`. A blob
 * that no longer opens is dropped: the holder fetches the wraps again.
 *
 * THE LOCK ([lock], slot `locked.<accountId>`, `{open, keys: {rootId: [epochs]}}`):
 * the server removed this device, so every key held at that moment is locked,
 * never deleted (only the person's own sign-out does that, [forget]). While
 * the device waits to be approved again a locked key is not used at all; once
 * it is approved ([allowReading]) it opens the old chats HERE and nothing
 * else: [unlocked] never lists it, so it is never wrapped for another device,
 * sealed to or used in a call (the next key of its chat is a new random one,
 * which gives this one to nobody). Nothing takes a key out of the lock, not
 * the same key served again either. A lock that cannot be read locks everything.
 */
class TreeKeyVault(
    private val slots: IdentitySlots,
    private val sealer: SecretSealer,
) {
    private val lock = Any()
    private val cached = mutableMapOf<String, MutableMap<String, Map<Int, ByteArray>>>()

    /** Accounts whose kept keys are there but did not open. */
    private val unread = mutableSetOf<String>()

    /** The locks as read or saved. */
    private val locks = mutableMapOf<String, KeyLocks>()

    /** Accounts being locked: until the lock is saved nothing of them is used. */
    private val locking = mutableSetOf<String>()

    /** The keys that open [accountId]'s chats on this device now (a locked one only after [allowReading]). */
    fun all(accountId: String): TreeKeys = synchronized(lock) {
        val locks = locksOf(accountId)
        if (locks.open) load(accountId).toMap() else load(accountId).without(locks)
    }

    /** The keys this device may do anything with beyond opening: never a locked one. */
    fun unlocked(accountId: String): TreeKeys = synchronized(lock) { load(accountId).without(locksOf(accountId)) }

    /** Which epochs are kept per root, locked or not (never their keys). */
    fun heldEpochs(accountId: String): Map<String, Set<Int>> = synchronized(lock) { load(accountId).mapValues { it.value.keys.toSet() } }

    fun isLocked(accountId: String, rootId: String, epoch: Int): Boolean = synchronized(lock) { locksOf(accountId).holds(rootId, epoch) }

    /** Whether [accountId]'s keys were ever locked (or nobody can tell). */
    fun hasLock(accountId: String): Boolean = synchronized(lock) { locksOf(accountId) !== KeyLocks.NONE }

    /** Locked keys that may not open anything here yet. */
    fun waits(accountId: String): Boolean = synchronized(lock) { locksOf(accountId).let { it !== KeyLocks.NONE && !it.open } }

    /** The lock could not be saved or read: every key counts as locked. */
    fun allLocked(accountId: String): Boolean = synchronized(lock) { locksOf(accountId).everything }

    /**
     * Locks every key [accountId] holds now, and [more] (keys in memory no
     * account claims; kept with it from now on). False = not saved: nothing
     * of the account is used until a later call saves it.
     */
    fun lock(accountId: String, more: TreeKeys = emptyMap()): Boolean = synchronized(lock) {
        locking += accountId
        if (accountId in unread) {
            // The kept keys did not open: what they are must be known to lock them.
            cached.remove(accountId)
            load(accountId)
            if (accountId in unread) return false
        }
        val held = load(accountId)
        val extra = more.mapValues { (rootId, epochs) -> epochs - held[rootId].orEmpty().keys }.filterValues { it.isNotEmpty() }
        if (!put(accountId, extra)) return false
        val keys = readLocks(accountId).keys.toMutableMap()
        for ((rootId, epochs) in load(accountId)) keys[rootId.lowercase()] = keys[rootId.lowercase()].orEmpty() + epochs.keys
        if (!storeLocks(accountId, KeyLocks(open = false, keys = keys))) return false
        locking -= accountId
        true
    }

    /**
     * Before this install makes a new device key for [accountId] (it has none,
     * or its own does not open any more): chat keys kept under an earlier one
     * are locked ([replaces]: an earlier one is there, so also without any chat
     * key the account counts as locked). Kept ones that do not open either are set aside, never read
     * or deleted: the lock is saved first, so the account is never without one.
     * False = not saved: no new device key yet.
     */
    fun lockForNewDeviceKey(accountId: String, more: TreeKeys = emptyMap(), replaces: Boolean = false): Boolean = synchronized(lock) {
        if (accountId in unread) cached.remove(accountId)
        val held = load(accountId)
        if (accountId in unread) {
            if (!storeLocks(accountId, KeyLocks(open = false, keys = readLocks(accountId).keys))) return false
            if (!setAside(accountId)) return false
        }
        if (!replaces && held.isEmpty() && locksOf(accountId) === KeyLocks.NONE) return true
        lock(accountId, more)
    }

    private fun setAside(accountId: String): Boolean {
        val blob = slots.get(slotKey(accountId)) ?: return true
        if (!slots.put(asideKey(accountId), listOfNotNull(slots.get(asideKey(accountId)), blob).joinToString("\n"))) return false
        slots.remove(slotKey(accountId))
        cached.remove(accountId)
        unread -= accountId
        return true
    }

    /** This device was approved (again): its locked keys open the old chats here. True = that changed now. */
    fun allowReading(accountId: String): Boolean = synchronized(lock) {
        val locks = locksOf(accountId)
        if (locks === KeyLocks.NONE || locks.everything || locks.open) return false
        storeLocks(accountId, locks.copy(open = true))
    }

    /** Adds [keys] (merged per root); false when they could not be stored. */
    fun put(accountId: String, keys: TreeKeys): Boolean = synchronized(lock) {
        if (keys.isEmpty()) return true
        val held = load(accountId)
        val next = held.toMutableMap()
        for ((rootId, epochs) in keys) next[rootId] = next[rootId].orEmpty() + epochs
        if (!store(accountId, next)) return false
        held.clear()
        held.putAll(next)
        unread -= accountId
        true
    }

    fun forget(accountId: String) = synchronized(lock) {
        cached.remove(accountId)
        unread -= accountId
        slots.remove(slotKey(accountId))
        slots.remove(asideKey(accountId))
        // After the keys: a crash in between leaves a lock without keys, never keys without their lock.
        locks.remove(accountId)
        locking -= accountId
        slots.remove(lockKey(accountId))
    }

    private fun TreeKeys.without(locks: KeyLocks): TreeKeys = when {
        locks === KeyLocks.NONE -> toMap()
        locks.everything -> emptyMap()
        else -> mapValues { (rootId, epochs) -> epochs.filterKeys { !locks.holds(rootId, it) } }.filterValues { it.isNotEmpty() }
    }

    private fun locksOf(accountId: String): KeyLocks = if (accountId in locking) KeyLocks.ALL else readLocks(accountId)

    /** The saved lock; one that does not open is read again every time and locks everything meanwhile. */
    private fun readLocks(accountId: String): KeyLocks {
        locks[accountId]?.let { return it }
        val slot = slots.get(lockKey(accountId)) ?: return KeyLocks.NONE.also { locks[accountId] = it }
        val text = runCatching { Base64.getDecoder().decode(slot) }.getOrNull()?.let(sealer::open)?.toString(Charsets.UTF_8)
        val read = text?.let { runCatching { Json.decodeFromString(KeyLocks.serializer(), it) }.getOrNull() } ?: return KeyLocks.ALL
        locks[accountId] = read
        return read
    }

    private fun storeLocks(accountId: String, next: KeyLocks): Boolean {
        val sealed = sealer.seal(Json.encodeToString(KeyLocks.serializer(), next).toByteArray(Charsets.UTF_8)) ?: return false
        if (!slots.put(lockKey(accountId), Base64.getEncoder().encodeToString(sealed))) return false
        locks[accountId] = next
        return true
    }

    private fun load(accountId: String): MutableMap<String, Map<Int, ByteArray>> = cached.getOrPut(accountId) {
        val blob = slots.get(slotKey(accountId))
            ?.let { runCatching { Base64.getDecoder().decode(it) }.getOrNull() }
            ?.let(sealer::open)
        val keys = blob?.let { decode(it.toString(Charsets.UTF_8)) }
        if (keys == null && slots.get(slotKey(accountId)) != null) unread += accountId else unread -= accountId
        keys?.toMutableMap() ?: mutableMapOf()
    }

    private fun store(accountId: String, keys: Map<String, Map<Int, ByteArray>>): Boolean {
        val sealed = sealer.seal(encode(keys).toByteArray(Charsets.UTF_8)) ?: return false
        return slots.put(slotKey(accountId), Base64.getEncoder().encodeToString(sealed))
    }

    private fun slotKey(accountId: String) = "trees.$accountId"
    private fun asideKey(accountId: String) = "aside.$accountId"
    private fun lockKey(accountId: String) = "locked.$accountId"

    /** One account's locked (root, epoch) pairs; [open] = they open its chats on this device again. */
    @Serializable
    private data class KeyLocks(val open: Boolean, val keys: Map<String, Set<Int>>, @Transient val everything: Boolean = false) {
        fun holds(rootId: String, epoch: Int) = everything || epoch in keys[rootId.lowercase()].orEmpty()

        companion object {
            val NONE = KeyLocks(open = true, keys = emptyMap())
            val ALL = KeyLocks(open = false, keys = emptyMap(), everything = true)
        }
    }

    companion object {
        internal fun encode(keys: Map<String, Map<Int, ByteArray>>): String = JsonObject(
            keys.mapValues { (_, epochs) ->
                JsonObject(epochs.entries.associate { (epoch, secret) -> epoch.toString() to JsonPrimitive(Base64.getEncoder().encodeToString(secret)) })
            },
        ).toString()

        internal fun decode(text: String): Map<String, Map<Int, ByteArray>>? = runCatching {
            Json.parseToJsonElement(text).jsonObject.mapValues { (_, epochs) ->
                epochs.jsonObject.entries.associate { (epoch, secret) -> epoch.toInt() to Base64.getDecoder().decode(secret.jsonPrimitive.content) }
                    .filterValues { it.size == TREE_SECRET_BYTES }
            }
        }.getOrNull()

        const val TREE_SECRET_BYTES = 32
    }
}

/**
 * #EXP-1950 (install-trust.json THE PIN STORE, Android = the Keystore vault):
 * one account's pin store ([TrustStore] JSON), sealed by the same Keystore key
 * as its tree keys, in the same app-private storage excluded from backups,
 * slot `trust.<accountId>` beside `trees.<accountId>`. No slot = no store
 * (decision e: an install an earlier build registered); a slot that does not
 * open THROWS: a store that cannot be read is never taken for a missing one.
 */
class TrustVault(
    private val slots: IdentitySlots,
    private val sealer: SecretSealer,
) : TrustStorePersistence {
    private val lock = Any()

    override fun load(accountId: String): String? = synchronized(lock) {
        val slot = slots.get(slotKey(accountId)) ?: return null
        val sealed = runCatching { Base64.getDecoder().decode(slot) }.getOrNull() ?: throw IllegalStateException("pin store slot is not base64")
        val opened = sealer.open(sealed) ?: throw IllegalStateException("pin store does not open")
        opened.toString(Charsets.UTF_8)
    }

    override fun save(accountId: String, json: String): Boolean = synchronized(lock) {
        val sealed = sealer.seal(json.toByteArray(Charsets.UTF_8)) ?: return false
        slots.put(slotKey(accountId), Base64.getEncoder().encodeToString(sealed))
    }

    override fun remove(accountId: String) = synchronized(lock) { slots.remove(slotKey(accountId)) }

    private fun slotKey(accountId: String) = "trust.$accountId"
}

@Singleton
class TreeKeyStore @Inject constructor(@ApplicationContext context: Context) {
    private val prefs = context.getSharedPreferences(PREFS_FILE, Context.MODE_PRIVATE)

    private val slots = object : IdentitySlots {
        override fun get(key: String) = prefs.getString(key, null)
        override fun put(key: String, value: String) = prefs.edit().putString(key, value).commit()
        override fun remove(key: String) {
            prefs.edit().remove(key).commit()
        }
    }
    private val sealer = KeystoreSealer(KEY_ALIAS)

    val vault = TreeKeyVault(slots = slots, sealer = sealer)

    /** #EXP-1950: the pin store, beside the tree keys. */
    val trust = TrustVault(slots = slots, sealer = sealer)

    companion object {
        /** Excluded from cloud backup + device transfer (res/xml/data_extraction_rules.xml). */
        const val PREFS_FILE = "exp_tree_keys"
        const val KEY_ALIAS = "exp_tree_keys"
    }
}
