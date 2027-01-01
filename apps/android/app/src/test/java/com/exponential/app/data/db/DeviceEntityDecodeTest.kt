package com.exponential.app.data.db

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * EXP-481: wire-decode vectors for the devices/device_worktrees shape rows.
 * Every optional column must decode when ABSENT (a required field missing on
 * the wire silently drops the row forever — the attachments.uploader_id
 * lesson), jsonb columns must survive arriving as objects/arrays (stored as
 * their raw JSON text via JsonAsStringSerializer), and Postgres text booleans
 * ("t"/"f") must parse (PgBool).
 */
class DeviceEntityDecodeTest {

    // Mirrors HttpClientProvider's shared Json.
    private val json = Json {
        ignoreUnknownKeys = true
        explicitNulls = false
        encodeDefaults = true
    }

    @Test
    fun `full snake_case row decodes with jsonb columns kept as text`() {
        val row = """
            {
              "id": "row-1",
              "user_id": "user-1",
              "device_id": "dev-1",
              "label": "buildbox",
              "kind": "server",
              "icon": "os-linux",
              "platform": "linux",
              "version": "0.9.0",
              "agents": ["claude", "codex"],
              "caps": ["actions", "resume", "worktrees", "launch-defaults"],
              "unauthed_agents": ["codex"],
              "launch_defaults": {"defaultAgent": "claude", "agents": {"claude": {"model": "fable"}}},
              "launch_defaults_updated_at": "2026-08-10 10:00:00+00",
              "active_sessions": 2,
              "last_seen_at": "2026-08-11 10:00:00+00",
              "shared_team_ids": "{team-1}",
              "update_requested_at": null,
              "created_at": "2026-08-01 10:00:00+00",
              "updated_at": "2026-08-11 10:00:00+00"
            }
        """.trimIndent()
        val entity = json.decodeFromString(DeviceEntity.serializer(), row)
        assertEquals("dev-1", entity.deviceId)
        assertEquals("server", entity.kind)
        assertEquals("os-linux", entity.icon)
        assertEquals(2, entity.activeSessions)
        // jsonb lands as its raw JSON text, parsed later by DeviceRows.
        assertTrue(entity.agents!!.contains("claude"))
        assertTrue(entity.launchDefaults!!.contains("defaultAgent"))
        assertNull(entity.updateRequestedAt)
        // FEED-33: the uuid[] arrives as the Postgres text literal in a string.
        assertEquals(listOf("team-1"), entity.sharedTeamIds)
    }

    /**
     * EXP-1158: the account key a pre-EXP-1158 row may still store (spelled
     * in two halves so the retired name stays out of the source) is an
     * UNKNOWN key now — the row and its launch defaults decode around it.
     */
    @Test
    fun `a stored pre-EXP-1158 account key in launch_defaults still decodes`() {
        val legacyKey = "default" + "Account"
        val row = """
            {
              "id": "row-1",
              "user_id": "user-1",
              "device_id": "dev-1",
              "label": "mac",
              "launch_defaults": {"defaultAgent": "codex", "$legacyKey": "work", "agents": {}}
            }
        """.trimIndent()
        val entity = json.decodeFromString(DeviceEntity.serializer(), row)
        val defaults = com.exponential.app.domain.parseLaunchDefaults(entity.launchDefaults)
        assertEquals("codex", defaults?.defaultAgent)
    }

    /**
     * EXP-1236: the device-level `computerUseModel` alias (beside the EXP-1196
     * switch) survives the jsonb-as-text column and the retired-agent filter
     * that rebuilds the decoded defaults; absent stays null.
     */
    @Test
    fun `launch_defaults keeps the computer use switch and its model alias`() {
        val row = """
            {
              "id": "row-1",
              "user_id": "user-1",
              "device_id": "dev-1",
              "label": "mac",
              "launch_defaults": {"defaultAgent": "claude", "computerUse": true, "computerUseModel": "fable", "computerUseDisplayId": "uuid-b", "agents": {"pi": {"model": "x"}}}
            }
        """.trimIndent()
        val entity = json.decodeFromString(DeviceEntity.serializer(), row)
        val defaults = com.exponential.app.domain.parseLaunchDefaults(entity.launchDefaults)
        assertEquals(true, defaults?.computerUse)
        assertEquals("fable", defaults?.computerUseModel)
        // NEW-59: the Work screen survives the same way.
        assertEquals("uuid-b", defaults?.computerUseDisplayId)
        // The retired agent is filtered, the top-level keys untouched.
        assertTrue(defaults!!.agents.isEmpty())

        val bare = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id":"row-2","user_id":"user-1","device_id":"dev-2","launch_defaults":{"computerUse":false}}""",
        )
        val bareDefaults = com.exponential.app.domain.parseLaunchDefaults(bare.launchDefaults)
        assertEquals(false, bareDefaults?.computerUse)
        assertNull(bareDefaults?.computerUseModel)
        assertNull(bareDefaults?.computerUseDisplayId)
    }

    /**
     * #EXP-2524: the genUI keys (`genuiModel` / `genuiFallback`) survive the
     * jsonb-as-text column beside `computerUseModel`; the reader clamps them
     * (unknown aliases dropped) and absent stays null.
     */
    @Test
    fun `launch_defaults keeps the genUI model and fallback, clamped`() {
        val row = """
            {
              "id": "row-1",
              "user_id": "user-1",
              "device_id": "dev-1",
              "launch_defaults": {"computerUseModel": "fable", "genuiModel": "local:ui.2b", "genuiFallback": "off", "agents": {}}
            }
        """.trimIndent()
        val entity = json.decodeFromString(DeviceEntity.serializer(), row)
        val defaults = com.exponential.app.domain.parseLaunchDefaults(entity.launchDefaults)
        assertEquals("fable", defaults?.computerUseModel)
        assertEquals("local:ui.2b", defaults?.genuiModel)
        assertEquals("off", defaults?.genuiFallback)

        val unknown = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id":"row-2","user_id":"user-1","device_id":"dev-2","launch_defaults":{"genuiModel":"sonnet","genuiFallback":"local:ui.2b"}}""",
        )
        val unknownDefaults = com.exponential.app.domain.parseLaunchDefaults(unknown.launchDefaults)
        assertNull(unknownDefaults?.genuiModel)
        assertNull(unknownDefaults?.genuiFallback)

        val bare = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id":"row-3","user_id":"user-1","device_id":"dev-3","launch_defaults":{"computerUse":false}}""",
        )
        val bareDefaults = com.exponential.app.domain.parseLaunchDefaults(bare.launchDefaults)
        assertNull(bareDefaults?.genuiModel)
        assertNull(bareDefaults?.genuiFallback)
    }

    /** EXP-1734: a stored row still carrying the retired per-agent
     *  `threadModel` / `subagentModel` keys decodes; the keys are dropped. */
    @Test
    fun `launch_defaults with retired thread and subagent models still decodes`() {
        val row = """
            {
              "id": "row-1",
              "user_id": "user-1",
              "device_id": "dev-1",
              "launch_defaults": {"agents": {"claude": {"model": "opus", "threadModel": "fable", "subagentModel": "haiku"}, "codex": {"model": "gpt-5.6-sol"}}}
            }
        """.trimIndent()
        val entity = json.decodeFromString(DeviceEntity.serializer(), row)
        val defaults = com.exponential.app.domain.parseLaunchDefaults(entity.launchDefaults)!!
        assertEquals("opus", defaults.agents.getValue("claude").model)
        assertEquals("gpt-5.6-sol", defaults.agents.getValue("codex").model)
    }

    @Test
    fun `camelCase (tRPC-shaped) keys decode via JsonNames`() {
        val row = """
            {
              "id": "row-1",
              "userId": "user-1",
              "deviceId": "dev-1",
              "label": "mac",
              "lastSeenAt": "2026-08-11T10:00:00Z",
              "sharedTeamIds": ["team-1", "team-2"]
            }
        """.trimIndent()
        val entity = json.decodeFromString(DeviceEntity.serializer(), row)
        assertEquals("dev-1", entity.deviceId)
        assertEquals("2026-08-11T10:00:00Z", entity.lastSeenAt)
        assertEquals(listOf("team-1", "team-2"), entity.sharedTeamIds)
    }

    @Test
    fun `minimal row decodes — every optional column defaulted`() {
        val entity = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "row-1", "user_id": "u", "device_id": "d"}""",
        )
        assertEquals("", entity.label)
        assertEquals("desktop", entity.kind)
        // EXP-924: a row from a server without the column (or a machine that
        // never picked one) must still decode — NULL is the kind default.
        assertNull(entity.icon)
        assertNull(entity.agents)
        assertNull(entity.launchDefaults)
        assertEquals(0, entity.activeSessions)
        assertTrue(entity.sharedTeamIds.isEmpty())
    }

    @Test
    fun `quoted active_sessions (Postgres text int) decodes`() {
        // Electric delivers row values as text; kotlinx's lenient primitive
        // coercion must absorb the quoted form.
        val entity = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "row-1", "user_id": "u", "device_id": "d", "active_sessions": "3"}""",
        )
        assertEquals(3, entity.activeSessions)
    }

    // EXP-622: Electric delivers booleans as Postgres text ("t"/"f") on some
    // paths — is_default rides the PgBool serializer like busy/needs_input.
    @Test
    fun `is_default decodes from a Postgres text boolean and defaults to false`() {
        fun row(extra: String) =
            """{"id": "row-1", "user_id": "u", "device_id": "d"$extra}"""
        assertTrue(
            json.decodeFromString(
                DeviceEntity.serializer(),
                row(", \"is_default\": \"t\""),
            ).isDefault,
        )
        assertTrue(
            json.decodeFromString(
                DeviceEntity.serializer(),
                row(", \"isDefault\": true"),
            ).isDefault,
        )
        assertFalse(json.decodeFromString(DeviceEntity.serializer(), row("")).isDefault)
    }

    // EXP-484: the two agent-status jsonb columns ride as raw JSON text like
    // launch_defaults; both are nullable.
    @Test
    fun `agent status jsonb columns decode as text and default absent`() {
        val row = """
            {
              "id": "row-1",
              "user_id": "u",
              "device_id": "d",
              "agent_accounts": {"claude": {"signedIn": true, "email": "danny@yourev.at", "plan": "max"}},
              "agent_usage": {"claude": {"fetchedAt": "2026-08-28T09:58:00Z", "stale": false, "windows": [{"key": "session", "label": "5h", "percent": 42}]}},
              "agent_usage_at": "2026-08-28 09:58:00+00"
            }
        """.trimIndent()
        val entity = json.decodeFromString(DeviceEntity.serializer(), row)
        assertTrue(entity.agentAccounts!!.contains("danny@yourev.at"))
        assertTrue(entity.agentUsage!!.contains("\"key\""))
        assertEquals("2026-08-28 09:58:00+00", entity.agentUsageAt)

        val camel = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "row-1", "userId": "u", "deviceId": "d", "agentUsageAt": "2026-08-28T09:58:00Z"}""",
        )
        assertEquals("2026-08-28T09:58:00Z", camel.agentUsageAt)

        // A partial row carries none of the three — it must still decode.
        val bare = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "row-1", "user_id": "u", "device_id": "d"}""",
        )
        assertNull(bare.agentAccounts)
        assertNull(bare.agentUsage)
        assertNull(bare.agentUsageAt)
    }

    // EXP-749: the ACP-agent advertisement rides as raw JSON text like agents
    // and caps. The column is nullable, so a row whose machine never reported
    // one still decodes — the consumer reads that as "none".
    @Test
    fun `acp_agents decodes as text and defaults absent`() {
        val entity = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "row-1", "user_id": "u", "device_id": "d", "acp_agents": ["claude", "codex"]}""",
        )
        assertTrue(entity.acpAgents!!.contains("codex"))

        val camel = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "row-1", "userId": "u", "deviceId": "d", "acpAgents": ["claude"]}""",
        )
        assertTrue(camel.acpAgents!!.contains("claude"))

        val bare = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "row-1", "user_id": "u", "device_id": "d"}""",
        )
        assertNull(bare.acpAgents)
    }

    @Test
    fun `worktree row decodes with Postgres text booleans and absent optionals`() {
        val row = """
            {
              "id": "wt-1",
              "device_row_id": "row-1",
              "repo_full_name": "acme/api",
              "branch": "exp/EXP-42",
              "issue_identifier": "EXP-42",
              "agents": ["claude"],
              "dirty": "clean",
              "busy": "t",
              "reported_at": "2026-08-11 10:00:00+00"
            }
        """.trimIndent()
        val entity = json.decodeFromString(DeviceWorktreeEntity.serializer(), row)
        assertEquals("exp/EXP-42", entity.branch)
        assertTrue(entity.busy)
        assertTrue(entity.agents!!.contains("claude"))

        val minimal = json.decodeFromString(
            DeviceWorktreeEntity.serializer(),
            """{"id": "wt-2", "device_row_id": "row-1"}""",
        )
        assertNull(minimal.issueIdentifier)
        assertNull(minimal.agents)
        assertFalse(minimal.busy)
        assertEquals("unknown", minimal.dirty)
    }
}
