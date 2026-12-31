package com.exponential.app

import com.exponential.app.data.api.UpdateGate
import com.exponential.app.data.auth.ServerAccount
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * #ERR-63: the app's state is right from its first value, before any
 * coroutine ran. An empty first value read as "signed out" and mounted the
 * signed-out screens for a moment in every new activity.
 */
class AppStateTest {
    /** Its dispatcher never runs: only the first value is ever there. */
    private val scope = CoroutineScope(SupervisorJob() + StandardTestDispatcher())

    @After
    fun tearDown() = scope.cancel()

    private val url = "https://example.test"
    private val account = ServerAccount(id = "acc", instanceUrl = url, token = "t", lastUsedAt = 0)

    private fun state(
        url: String?,
        token: String?,
        accounts: List<ServerAccount>,
        gated: Map<String, UpdateGate.UpgradeInfo> = emptyMap(),
    ) = appStateIn(
        scope,
        instanceUrl = MutableStateFlow(url),
        token = MutableStateFlow(token),
        defaultAccountId = MutableStateFlow(accounts.firstOrNull()?.id),
        accounts = MutableStateFlow(accounts),
        gated = MutableStateFlow(gated),
    ).value

    @Test
    fun `a signed-in app is signed in from the first value`() {
        assertEquals(
            AppState(instanceUrl = url, token = "t", defaultAccountId = "acc", accounts = listOf(account)),
            state(url, "t", listOf(account)),
        )
    }

    @Test
    fun `a gated server shows from the first value`() {
        val info = UpdateGate.UpgradeInfo(min = "9", latest = "9")
        assertEquals(info, state(url, "t", listOf(account), mapOf(UpdateGate.originKey(url)!! to info)).updateRequired)
    }

    @Test
    fun `no account is signed out`() {
        assertEquals(AppState(), state(null, null, emptyList()))
        assertNull(state(null, null, emptyList()).token)
    }
}
