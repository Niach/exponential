package com.exponential.app.data.auth

import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2710: AccountStore loads exactly what it stored. The one-shot
 * migrations below the floor (android-v0.14.173) are gone: the single-account
 * prefs of v0.4.0 are never read, and the v0.8.8 per-user id re-key never
 * runs, so loading writes nothing and keeps every stored id and token.
 */
class AccountStoreLoadTest {
    private class MemoryStore(initial: Map<String, String> = emptyMap()) : SecureStore({ error("no prefs in a unit test") }) {
        val values = initial.toMutableMap()
        var edits = 0
        override fun get(key: String): String? = values[key]
        override fun set(key: String, value: String?) {
            edits++
            if (value == null) values.remove(key) else values[key] = value
        }
        override fun setAll(values: Map<String, String?>) {
            edits++
            for ((key, value) in values) if (value == null) this.values.remove(key) else this.values[key] = value
        }
    }

    private val url = "https://example.test"

    @Test
    fun `the old single-account prefs are never read`() {
        val legacy = mapOf(
            "instance_url" to url,
            "session_token" to "legacy-token",
            "user_email" to "a@example.test",
            "user_id" to "user-1",
            "is_admin" to "true",
        )
        val store = MemoryStore(legacy)
        val accounts = AccountStore(store)
        assertTrue(accounts.accounts.value.isEmpty())
        assertNull(accounts.defaultAccountId.value)
        assertEquals("loading writes nothing", 0, store.edits)
        assertEquals(legacy, store.values)
    }

    @Test
    fun `stored accounts load as they are, never re-keyed`() {
        val urlKeyed = ServerAccount(id = ServerAccount.makeId(url), instanceUrl = url, token = "t", userId = "user-1")
        val noUser = ServerAccount(id = ServerAccount.makeId("https://other.test"), instanceUrl = "https://other.test", token = "t2")
        val stored = Json { encodeDefaults = true }.encodeToString(listOf(urlKeyed, noUser))
        val store = MemoryStore(mapOf("accounts" to stored, "active_account_id" to urlKeyed.id))
        val accounts = AccountStore(store)
        assertEquals(listOf(urlKeyed, noUser), accounts.accounts.value)
        assertEquals(urlKeyed.id, accounts.defaultAccountId.value)
        assertEquals("loading writes nothing", 0, store.edits)
        assertNull(store.values["peruser_migration_v1"])
    }
}
