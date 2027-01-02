package com.exponential.app.data.enet

import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.sealed.SealedKeys
import com.exponential.app.data.sealed.TreeKeyVault
import io.ktor.http.HttpStatusCode

/**
 * What a refused `installs.register` means for this device. Only the server's
 * own word ends its device key: the device was removed ([REMOVED]), or the key
 * belongs to another account ([TAKEN]). It can never register again then, so
 * it gets a fresh one. Anything else (a proxy's 403, a server that is not
 * itself) changes nothing: the next pass tries again with the same key.
 *
 * A refusal never deletes a chat key. Before the device key goes, every chat
 * key held is LOCKED ([TreeKeyVault.lock]).
 */
internal object RegisterRefusal {
    const val REMOVED = "This install was revoked"
    const val TAKEN = "Endpoint belongs to another account"

    fun endsDeviceKey(err: TrpcException): Boolean =
        (err.status == HttpStatusCode.Forbidden && err.code == "FORBIDDEN" && err.message == REMOVED) ||
            (err.status == HttpStatusCode.Conflict && err.code == "CONFLICT" && err.message == TAKEN)

    /** Whose chat keys a new device key for [refused] locks: every account signs in with a device key of its own here. */
    @Suppress("UNUSED_PARAMETER")
    fun accountsToLock(refused: String, accounts: Set<String>): Set<String> = setOf(refused)

    /**
     * The account's node and holder are stopped already (nothing hands out a
     * key). Saves the lock, then drops the device key; the new one starts
     * its own trust store. False = the lock could not be saved: the device
     * key stays and a later refusal tries again.
     */
    fun apply(refused: String, accounts: Set<String>, vault: TreeKeyVault, forgetDeviceKey: (accountId: String) -> Unit): Boolean {
        val known = accounts + refused
        val unassigned = SealedKeys.unassigned(vault, known)
        // Every one is tried: what is not saved stays unused until it is.
        val saved = accountsToLock(refused, accounts).map { vault.lock(it, if (it == refused) unassigned else emptyMap()) }.all { it }
        SealedKeys.reset(vault, known)
        if (saved) forgetDeviceKey(refused)
        return saved
    }

    /**
     * [accountId] has no device key that opens and gets a new one, without any
     * refusal: the same lock, when it keeps chat keys or [replaces] a device
     * key (its stored chats are from before). A first sign-in gets none.
     */
    fun lockForNewDeviceKey(accountId: String, accounts: Set<String>, vault: TreeKeyVault, replaces: Boolean = false): Boolean {
        val known = accounts + accountId
        val saved = vault.lockForNewDeviceKey(accountId, SealedKeys.unassigned(vault, known), replaces)
        if (vault.hasLock(accountId)) SealedKeys.reset(vault, known)
        return saved
    }
}
