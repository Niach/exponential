package com.exponential.app.data.api

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * EXP-725: wire-format lock for the invite-link creator's call.
 *
 * `teamInvites.create` defaults `role` server-side, but the app sends it
 * explicitly — the wire shape IS the contract, and a member invite is the only
 * kind any client mints. The result carries the invite row and
 * `emailDelivered` too; only `token` is decoded, so the decode must tolerate
 * the rest.
 */
class TeamInvitesWireFormatTest {

    // Mirrors HttpClientProvider's shared Json — the one TrpcClient encodes
    // and decodes with.
    private val json = Json {
        ignoreUnknownKeys = true
        explicitNulls = false
        encodeDefaults = true
    }

    @Test
    fun `create names the team and an explicit member role`() {
        assertEquals(
            """{"teamId":"team-1","role":"member"}""",
            json.encodeToString(CreateInviteInput.serializer(), CreateInviteInput(teamId = "team-1")),
        )
    }

    @Test
    fun `create decodes only the token off the full result`() {
        val body = """{"invite":{"id":"inv-1","teamId":"team-1","role":"member",""" +
            """"expiresAt":"2026-09-11T00:00:00.000Z","createdAt":"2026-09-04T00:00:00.000Z"},""" +
            """"token":"tok123","emailDelivered":null}"""
        assertEquals(
            "tok123",
            json.decodeFromString(CreateInviteResult.serializer(), body).token,
        )
    }
}
