package com.exponential.app.domain

import com.exponential.app.data.api.AgentAccount
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.DeviceEntity
import java.time.Instant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * EXP-484: the agent auth + usage presentation rules, on the SAME fixture and
 * the same test names as web, iOS and the desktop. These strings and
 * thresholds are the cross-client contract.
 */
class AgentUsagePresentationTest {

    private val nowMs = Instant.parse("2026-08-28T10:00:00Z").toEpochMilli()

    private val usageJson = """
        {
          "fetchedAt": "2026-08-28T09:58:00Z",
          "stale": false,
          "windows": [
            {"key": "session", "label": "5h", "percent": 42, "resetsAt": "2026-08-28T12:10:30Z"},
            {"key": "weekly", "label": "Week", "percent": 78, "resetsAt": "2026-09-01T00:00:00Z"},
            {"key": "model:fable", "label": "Fable", "percent": 96, "resetsAt": null}
          ]
        }
    """.trimIndent()

    /**
     * The grouping fixture: the shared windows plus a `credits` one, so the
     * "Other" group (claude's credits, codex's `Month`) has something in it.
     */
    private val groupsJson = """
        {
          "fetchedAt": "2026-08-28T09:58:00Z",
          "stale": false,
          "windows": [
            {"key": "session", "label": "5h", "percent": 42, "resetsAt": "2026-08-28T12:10:30Z"},
            {"key": "weekly", "label": "Week", "percent": 78, "resetsAt": "2026-09-01T00:00:00Z"},
            {"key": "model:fable", "label": "Fable", "percent": 96, "resetsAt": null},
            {"key": "credits", "label": "Credits", "percent": 16, "resetsAt": null}
          ]
        }
    """.trimIndent()

    private val accountsJson = """
        {
          "claude": {"signedIn": true, "email": "danny@yourev.at", "plan": "max", "checkedAt": "2026-08-28T09:58:00Z"},
          "codex": {"signedIn": false, "checkedAt": "2026-08-28T09:58:00Z"},
          "external": {"signedIn": true, "plan": "anthropic (oauth)", "checkedAt": "2026-08-28T09:58:00Z"}
        }
    """.trimIndent()

    private fun usageMapJson(agent: String = "claude") = """{"$agent": $usageJson}"""

    @Test
    fun `parse clamps percent and drops malformed windows`() {
        val usage = AgentUsagePresentation.parseUsage(usageJson)!!
        assertEquals("2026-08-28T09:58:00Z", usage.fetchedAt)
        assertFalse(usage.stale)
        assertEquals(listOf("session", "weekly", "model:fable"), usage.windows.map { it.key })
        assertEquals("Fable", usage.windows[2].label)
        assertEquals(96.0, usage.windows[2].percent, 0.001)
        assertNull(usage.windows[2].resetsAt)

        // Out-of-range percents clamp; a keyless / non-object window is dropped
        // instead of failing the whole snapshot.
        val messy = AgentUsagePresentation.parseUsage(
            """
            {
              "fetchedAt": "2026-08-28T09:58:00Z",
              "stale": true,
              "windows": [
                {"key": "session", "percent": 150},
                {"key": "weekly", "percent": -5},
                {"label": "keyless", "percent": 10},
                "nonsense",
                {"key": "credits"}
              ]
            }
            """.trimIndent(),
        )!!
        assertTrue(messy.stale)
        assertEquals(listOf("session", "weekly", "credits"), messy.windows.map { it.key })
        assertEquals(100.0, messy.windows[0].percent, 0.001)
        assertEquals(0.0, messy.windows[1].percent, 0.001)
        assertEquals("", messy.windows[2].label)

        // Unusable input is null, never an empty shell.
        assertNull(AgentUsagePresentation.parseUsage(null))
        assertNull(AgentUsagePresentation.parseUsage(""))
        assertNull(AgentUsagePresentation.parseUsage("not json"))
        assertNull(AgentUsagePresentation.parseUsage("""["nope"]"""))

        val map = AgentUsagePresentation.parseUsageMap(usageMapJson())!!
        assertEquals(setOf("claude"), map.keys)
        assertEquals(3, map.getValue("claude").windows.size)
        assertNull(AgentUsagePresentation.parseUsageMap("nope"))
    }

    @Test
    fun `usage groups split current, weekly and other`() {
        val groups = AgentUsagePresentation.usageGroups(
            AgentUsagePresentation.parseUsage(groupsJson)!!,
            nowMs,
        )
        // Fixed order, and the group titles are the contract. The weekly group
        // carries no title since EXP-694 — its cards are plain rows.
        assertEquals(listOf("session", "weekly", "other"), groups.map { it.key })
        assertEquals(
            listOf("Current session", "", "Other"),
            groups.map { it.title },
        )
        // `weekly` is the all-models window; a `model:` one names its model;
        // anything else keeps the label the machine reported.
        assertEquals(listOf("Current session"), groups[0].cards.map { it.title })
        assertEquals(listOf("All models", "Fable only"), groups[1].cards.map { it.title })
        assertEquals(listOf("Credits"), groups[2].cards.map { it.title })
        assertEquals(listOf("model:fable"), listOf(groups[1].cards[1].key))

        assertEquals(42, groups[0].cards[0].percent)
        assertEquals("resets in 2h 10m", groups[0].cards[0].caption)
        assertEquals(AgentUsageSeverity.Warning, groups[1].cards[0].severity)
        assertEquals("resets in 3d 14h", groups[1].cards[0].caption)
        // A window that never resets has nothing to add under its bar.
        assertEquals(AgentUsageSeverity.Danger, groups[1].cards[1].severity)
        assertEquals("", groups[1].cards[1].caption)
        assertEquals("", groups[2].cards[0].caption)

        // The idle session window Claude's own app shows before the first
        // message: 0%, no reset — it says so instead of reading like a dead bar.
        val idle = AgentUsagePresentation.usageGroups(
            AgentUsagePresentation.parseUsage(
                """
                {
                  "fetchedAt": "2026-08-28T09:58:00Z",
                  "windows": [{"key": "session", "label": "5h", "percent": 0, "resetsAt": null}]
                }
                """.trimIndent(),
            )!!,
            nowMs,
        )
        assertEquals(listOf("session"), idle.map { it.key })
        assertEquals("Starts when a message is sent", idle[0].cards[0].caption)

        // Empty groups are omitted, so a snapshot with no windows renders none.
        assertEquals(
            emptyList<UsageGroup>(),
            AgentUsagePresentation.usageGroups(
                AgentUsagePresentation.parseUsage("""{"fetchedAt": "2026-08-28T09:58:00Z"}""")!!,
                nowMs,
            ),
        )
    }

    @Test
    fun `severity thresholds at 75 and 95`() {
        assertEquals(AgentUsageSeverity.Normal, AgentUsagePresentation.severity(0.0))
        assertEquals(AgentUsageSeverity.Normal, AgentUsagePresentation.severity(42.0))
        assertEquals(AgentUsageSeverity.Normal, AgentUsagePresentation.severity(74.9))
        assertEquals(AgentUsageSeverity.Warning, AgentUsagePresentation.severity(75.0))
        assertEquals(AgentUsageSeverity.Warning, AgentUsagePresentation.severity(94.9))
        assertEquals(AgentUsageSeverity.Danger, AgentUsagePresentation.severity(95.0))
        assertEquals(AgentUsageSeverity.Danger, AgentUsagePresentation.severity(100.0))
        assertEquals(AgentUsageSeverity.Danger, AgentUsagePresentation.severity(150.0))
    }

    @Test
    fun `fresh inside 15 minutes`() {
        fun iso(deltaMs: Long) = Instant.ofEpochMilli(nowMs + deltaMs).toString()
        assertTrue(AgentUsagePresentation.isFresh(iso(-14 * 60_000L), nowMs))
        assertFalse(AgentUsagePresentation.isFresh(iso(-15 * 60_000L), nowMs))
        assertFalse(AgentUsagePresentation.isFresh(iso(-60 * 60_000L), nowMs))
        // A machine clock running ahead is still fresh.
        assertTrue(AgentUsagePresentation.isFresh(iso(30_000L), nowMs))
        // Fail closed.
        assertFalse(AgentUsagePresentation.isFresh(null, nowMs))
        assertFalse(AgentUsagePresentation.isFresh("whenever", nowMs))
        // The Postgres text form Electric delivers parses too.
        assertTrue(AgentUsagePresentation.isFresh("2026-08-28 09:58:00+00", nowMs))
    }

    @Test
    fun `reset countdown strings`() {
        assertEquals(
            "resets in 2h 10m",
            AgentUsagePresentation.resetCountdown("2026-08-28T12:10:30Z", nowMs),
        )
        assertEquals(
            "resets in 3d 14h",
            AgentUsagePresentation.resetCountdown("2026-09-01T00:00:00Z", nowMs),
        )
        assertEquals(
            "resets in 45m",
            AgentUsagePresentation.resetCountdown("2026-08-28T10:45:00Z", nowMs),
        )
        // A zero smaller unit is dropped, never rendered as `2h 0m` / `3d 0h`.
        assertEquals(
            "resets in 2h",
            AgentUsagePresentation.resetCountdown("2026-08-28T12:00:00Z", nowMs),
        )
        assertEquals(
            "resets in 3d",
            AgentUsagePresentation.resetCountdown("2026-08-31T10:00:00Z", nowMs),
        )
        assertEquals(
            "resets soon",
            AgentUsagePresentation.resetCountdown("2026-08-28T10:00:30Z", nowMs),
        )
        assertEquals(
            "resets soon",
            AgentUsagePresentation.resetCountdown("2026-08-28T09:00:00Z", nowMs),
        )
        assertNull(AgentUsagePresentation.resetCountdown(null, nowMs))
        assertNull(AgentUsagePresentation.resetCountdown("whenever", nowMs))
    }

    @Test
    fun `account captions`() {
        val accounts = AgentUsagePresentation.parseAccounts(accountsJson)!!
        assertEquals(setOf("claude", "codex", "external"), accounts.keys)

        // EXP-694: the caption is the identity alone — no `signed in as`
        // prefix, no ` · <plan>` suffix.
        assertEquals(
            "danny@yourev.at",
            AgentUsagePresentation.accountCaption(accounts["claude"]),
        )
        assertEquals("signed out", AgentUsagePresentation.accountCaption(accounts["codex"]))
        // An account with no email — its provider line IS the caption.
        assertEquals("anthropic (oauth)", AgentUsagePresentation.accountCaption(accounts["external"]))
        assertEquals(
            "danny@yourev.at",
            AgentUsagePresentation.accountCaption(
                AgentAccount(signedIn = true, email = "danny@yourev.at"),
            ),
        )
        assertEquals("signed in", AgentUsagePresentation.accountCaption(AgentAccount(signedIn = true)))
        assertEquals("unknown", AgentUsagePresentation.accountCaption(null))

        assertEquals(
            "claude · danny@yourev.at",
            AgentUsagePresentation.accountRow("claude", accounts["claude"]),
        )
        assertEquals("codex · signed out", AgentUsagePresentation.accountRow("codex", accounts["codex"]))
        assertEquals(
            "external · anthropic (oauth)",
            AgentUsagePresentation.accountRow("external", accounts["external"]),
        )
        assertEquals("claude · unknown", AgentUsagePresentation.accountRow("claude", null))

        assertNull(AgentUsagePresentation.parseAccounts(null))
        assertNull(AgentUsagePresentation.parseAccounts("nope"))
    }

    @Test
    fun `session usage hidden cases`() {
        fun session(
            status: String = "running",
            agent: String? = "claude",
            deviceId: String? = "dev-1",
            userId: String = "me",
        ) = SessionEntity(
            id = "sess-1",
            teamId = "team-1",
            userId = userId,
            deviceId = deviceId.orEmpty(),
            status = status,
            cli = agent,
            startedAt = "2026-08-28T09:00:00Z",
            createdAt = "2026-08-28T09:00:00Z",
            updatedAt = "2026-08-28T09:00:00Z",
        )

        fun device(
            id: String = "row-1",
            userId: String = "me",
            deviceId: String = "dev-1",
            usage: String? = usageMapJson(),
        ) = DeviceEntity(
            id = id,
            userId = userId,
            deviceId = deviceId,
            label = "macbook",
            agentUsage = usage,
        )

        val devices = listOf(device())

        // The happy path: a live run with a recorded agent on a machine
        // reporting fresh usage for it.
        val usage = AgentUsagePresentation.sessionUsage(session(), devices, nowMs)
        assertNotNull(usage)
        assertEquals(3, usage!!.windows.size)
        assertNotNull(AgentUsagePresentation.sessionUsage(session(status = "idle"), devices, nowMs))
        // #EXP-1791: a run that never recorded an agent (every chat root) is
        // claude, and reads claude's numbers.
        assertNotNull(AgentUsagePresentation.sessionUsage(session(agent = null), devices, nowMs))

        // Hidden: the run is over, it has no device stamp, no row matches, the
        // machine reports another agent, the numbers went stale, or the
        // snapshot has no windows.
        assertNull(AgentUsagePresentation.sessionUsage(session(status = "ended"), devices, nowMs))
        assertNull(AgentUsagePresentation.sessionUsage(session(deviceId = null), devices, nowMs))
        assertNull(AgentUsagePresentation.sessionUsage(session(), emptyList(), nowMs))
        assertNull(AgentUsagePresentation.sessionUsage(session(agent = "codex"), devices, nowMs))
        assertNull(
            AgentUsagePresentation.sessionUsage(
                session(),
                devices,
                nowMs + 20 * 60_000L,
            ),
        )
        assertNull(
            AgentUsagePresentation.sessionUsage(
                session(),
                listOf(
                    device(
                        usage = """{"claude": {"fetchedAt": "2026-08-28T09:58:00Z", "windows": []}}""",
                    ),
                ),
                nowMs,
            ),
        )
        assertNull(AgentUsagePresentation.sessionUsage(session(), listOf(device(usage = null)), nowMs))

        // A shared machine appears once per user — the OWNER's row wins, the
        // resolveSessionDevice rule.
        val shared = listOf(
            device(id = "row-mate", userId = "mate", usage = null),
            device(id = "row-mine", userId = "me"),
        )
        assertNotNull(AgentUsagePresentation.sessionUsage(session(), shared, nowMs))
    }

    @Test
    fun `parses an agent login publication`() {
        // Codex publishes a device code alongside the URL; claude only the URL.
        val both = parseAgentLoginResult(
            """{"agent":"codex","phase":"url","url":"https://auth.openai.com/device","code":"ABCD-EFGHI"}""",
        )
        assertEquals("https://auth.openai.com/device", both?.url)
        assertEquals("ABCD-EFGHI", both?.code)

        val urlOnly = parseAgentLoginResult(
            """{"agent":"claude","phase":"url","url":"https://claude.ai/oauth/authorize?x=1"}""",
        )
        assertEquals("https://claude.ai/oauth/authorize?x=1", urlOnly?.url)
        assertNull(urlOnly?.code)

        // Anything else falls through to the ordinary command caption.
        assertNull(parseAgentLoginResult("Removed 3 worktrees."))
        assertNull(parseAgentLoginResult("""{"agent":"claude","phase":"url"""))
        assertNull(parseAgentLoginResult(null))
    }

    // ── EXP-746: this run's own context window + spend ──────────────────────

    @Test
    fun `context usage reads used over size with a percent`() {
        // `124k / 200k (62%)`: k-rounded from 1000 up, no decimals, percent
        // FLOORED. Byte-identical ×4.
        assertEquals(
            "124k / 200k (62%)",
            AgentUsagePresentation.formatContextUsage(SessionUsageState(124_000, 200_000)),
        )
        assertEquals(62, AgentUsagePresentation.contextPercent(SessionUsageState(124_000, 200_000)))
        // Under a thousand keeps its exact count.
        assertEquals(
            "999 / 1k (99%)",
            AgentUsagePresentation.formatContextUsage(SessionUsageState(999, 1_000)),
        )
        assertEquals(
            "0 / 200k (0%)",
            AgentUsagePresentation.formatContextUsage(SessionUsageState(0, 200_000)),
        )
        // The fixtures that catch ×4 arithmetic drift, one per trap:
        // an exact fraction (the percent must be `used * 100 / size`)...
        assertEquals(
            "116k / 200k (58%)",
            AgentUsagePresentation.formatContextUsage(SessionUsageState(116_000, 200_000)),
        )
        assertEquals(58, AgentUsagePresentation.contextPercent(SessionUsageState(116_000, 200_000)))
        // ...a count that is not a round thousand (k ROUNDS, never truncates,
        // so this is 125k and not 124k)...
        assertEquals(
            "125k / 200k (62%)",
            AgentUsagePresentation.formatContextUsage(SessionUsageState(124_600, 200_000)),
        )
        assertEquals(
            "2k / 200k (0%)",
            AgentUsagePresentation.formatContextUsage(SessionUsageState(1_500, 200_000)),
        )
        // ...and a run past its own window, which reads full rather than 150%.
        assertEquals(
            "300 / 200 (100%)",
            AgentUsagePresentation.formatContextUsage(SessionUsageState(300, 200)),
        )
        assertEquals(100, AgentUsagePresentation.contextPercent(SessionUsageState(300, 200)))
        // Nothing to show reads as nothing, never as "0 / 0".
        assertEquals("", AgentUsagePresentation.formatContextUsage(null))
        assertEquals("", AgentUsagePresentation.formatContextUsage(SessionUsageState(10, 0)))
        assertNull(AgentUsagePresentation.contextPercent(null))
        assertNull(AgentUsagePresentation.contextPercent(SessionUsageState(10, 0)))
    }

    @Test
    fun `a cost under half a cent renders nothing`() {
        assertEquals(
            "\$1.24",
            AgentUsagePresentation.formatUsageCost(SessionUsageState(1, 2, costUsd = 1.239)),
        )
        assertEquals(
            "\$0.01",
            AgentUsagePresentation.formatUsageCost(SessionUsageState(1, 2, costUsd = 0.005)),
        )
        // A run that has spent effectively nothing shows no cost at all.
        assertNull(AgentUsagePresentation.formatUsageCost(SessionUsageState(1, 2, costUsd = 0.004)))
        assertNull(AgentUsagePresentation.formatUsageCost(SessionUsageState(1, 2, costUsd = 0.0)))
        assertNull(AgentUsagePresentation.formatUsageCost(SessionUsageState(1, 2)))
        assertNull(AgentUsagePresentation.formatUsageCost(null))
    }

    @Test
    fun `the context section title is the one every client shows`() {
        assertEquals("Context", AgentUsagePresentation.CONTEXT_SECTION_TITLE)
    }

    // ── EXP-909: the MINI form + the "as of" line (×4, same fixture) ─────────

    @Test
    fun `mini windows pick session, weekly, then the first model window`() {
        val usage = AgentUsagePresentation.parseUsage(groupsJson)!!
        val mini = AgentUsagePresentation.miniWindows(usage)
        // The WIRE labels, never the card titles — three "Current session" /
        // "Fable only" titles abreast would each truncate to nothing.
        assertEquals(listOf("5h", "Week", "Fable"), mini.map { it.label })
        assertEquals(listOf("session", "weekly", "model:fable"), mini.map { it.key })
        assertEquals(listOf(42, 78, 96), mini.map { it.percent })
        // The severity rides along, so the mini meters take the same tones.
        assertEquals(AgentUsageSeverity.Danger, mini[2].severity)
        assertEquals("2026-08-28T12:10:30Z", mini[0].resetsAt)
        // `credits` is in the report but never in the mini form: three is the cap.
        assertEquals(3, mini.size)
    }

    // EXP-944: the device list plans around a limit, so its mini bars caption
    // WHEN they reset — the two windows only. Mirrored ×4 (`windowReset`).
    @Test
    fun `only the two windows caption their reset under the mini bar`() {
        val mini = AgentUsagePresentation.miniWindows(
            AgentUsagePresentation.parseUsage(groupsJson)!!,
        )
        assertEquals(
            "resets in 2h 10m",
            AgentUsagePresentation.miniWindowReset(mini[0], nowMs),
        )
        assertEquals(
            "resets in 3d 14h",
            AgentUsagePresentation.miniWindowReset(mini[1], nowMs),
        )
        // The per-model bar rides the weekly window's reset — saying it twice
        // is the same time printed twice.
        assertNull(AgentUsagePresentation.miniWindowReset(mini[2], nowMs))
        // A window the agent reported no reset for says nothing at all.
        assertNull(
            AgentUsagePresentation.miniWindowReset(mini[0].copy(resetsAt = null), nowMs),
        )
    }

    @Test
    fun `mini windows fall back to report order`() {
        // A report with none of the three named windows (codex's credits +
        // month, or a future agent naming its own) still shows numbers.
        val usage = AgentUsagePresentation.parseUsage(
            """
            {
              "fetchedAt": "2026-08-28T09:58:00Z",
              "stale": false,
              "windows": [
                {"key": "credits", "label": "Credits", "percent": 16, "resetsAt": null},
                {"key": "month", "label": "Month", "percent": 40, "resetsAt": null},
                {"key": "other", "label": "Other", "percent": 3, "resetsAt": null},
                {"key": "extra", "label": "Extra", "percent": 1, "resetsAt": null}
              ]
            }
            """.trimIndent(),
        )!!
        val mini = AgentUsagePresentation.miniWindows(usage)
        assertEquals(listOf("Credits", "Month", "Other"), mini.map { it.label })
        // Nothing reported = nothing to render, never an empty bar.
        assertEquals(emptyList<UsageMiniWindow>(), AgentUsagePresentation.miniWindows(null))
    }

    @Test
    fun `usage age says as-of when not fresh or stale`() {
        val fresh = AgentUsagePresentation.parseUsage(usageJson)!!
        // Two minutes old and not flagged: the numbers are live, so no line.
        assertNull(AgentUsagePresentation.usageAge(fresh, nowMs))
        // The machine's own flag wins over the age — a failed refresh left
        // these as the last good numbers.
        assertEquals("as of 2 minutes ago", AgentUsagePresentation.usageAge(fresh.copy(stale = true), nowMs))
        // …and so does simply ageing past the freshness window.
        val old = AgentUsagePresentation.parseUsage(
            """{"fetchedAt": "2026-08-28T09:00:00Z", "stale": false, "windows": []}""",
        )!!
        assertEquals("as of 1 hour ago", AgentUsagePresentation.usageAge(old, nowMs))
        // Nothing to date it by = no line at all.
        assertNull(AgentUsagePresentation.usageAge(null, nowMs))
        assertNull(
            AgentUsagePresentation.usageAge(
                AgentUsagePresentation.parseUsage("""{"stale": true, "windows": []}""")!!,
                nowMs,
            ),
        )
    }

    @Test
    fun `the per-device empty line is the one every client shows`() {
        assertEquals("No login reported", AgentUsagePresentation.NO_LOGIN_REPORTED)
    }

    // NEW-1 (web `blockedBadgeLabel`): a watchdog flag reads its card word
    // (`copy.blockedKinds`) with no countdown; only a usage wall switches.
    @Test
    fun blockedBadgeOfAWatchdogFlagIsItsWordWithNoCountdown() {
        val now = java.time.Instant.parse("2026-10-21T10:00:00Z").toEpochMilli()
        val inTwoHours = "2026-10-21T12:00:00.000Z"
        fun label(kind: String?) = AgentUsagePresentation.blockedBadgeLabel(
            CodingSessionBlocked(kind = kind, resetsAt = inTwoHours),
            now,
        )
        // S-3: an interruption is invisible.
        assertEquals(null, label("device_offline"))
        assertEquals(null, label("restarted"))
        assertEquals("Not picked up", label("unclaimed"))
        assertEquals("Stuck", label("stuck"))
        // EXP-1536: a failed start reads as failed, no countdown.
        assertEquals("Couldn't start", label("start_failed"))
        assertEquals("Rate limited · resets in 2h", label("rate_limit"))
        assertEquals("Rate limited · resets in 2h", label(null))
        assertEquals("Blocked · resets in 2h", label("quota"))
        assertEquals(null, AgentUsagePresentation.blockedBadgeLabel(null, now))
    }

    // #FEED-350: the Dock banner over a watchdog flag never reads Usage limit.
    @Test
    fun theBannerOverAWatchdogFlagIsNoUsageLimit() {
        fun head(kind: String?) = AgentUsagePresentation.blockedBannerHead(CodingSessionBlocked(kind = kind))
        for (kind in listOf("unclaimed", "stuck", "start_failed")) {
            assertEquals("Needs you" to "ui-warning", head(kind))
        }
        assertEquals("Usage limit" to "ui-usage", head("rate_limit"))
        assertEquals("Usage limit" to "ui-usage", head(null))
        assertEquals("Usage limit" to "ui-usage", head("quota"))
    }

    @Test
    fun onlyAUsageWallOffersTheAccountSwitch() {
        assertEquals(true, AgentUsagePresentation.isUsageWall(CodingSessionBlocked(kind = "rate_limit")))
        assertEquals(true, AgentUsagePresentation.isUsageWall(CodingSessionBlocked(kind = null)))
        for (kind in listOf("device_offline", "unclaimed", "stuck", "start_failed")) {
            assertEquals(false, AgentUsagePresentation.isUsageWall(CodingSessionBlocked(kind = kind)))
        }
        assertEquals(false, AgentUsagePresentation.isUsageWall(null))
    }
}
