package com.exponential.app.domain

import com.exponential.app.data.api.AgentAccount
import com.exponential.app.data.api.AgentUsage
import com.exponential.app.data.api.AgentUsageWindow
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.DeviceEntity
import com.exponential.app.ui.issue.relativeTime
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull

/** How loud a usage window reads (EXP-484): ≥75 warns, ≥95 is danger. */
enum class AgentUsageSeverity { Normal, Warning, Danger }

/**
 * One rendered usage window (EXP-688) — everything a card shows, decided once
 * in [AgentUsagePresentation.usageGroups] so the four clients cannot drift.
 * [caption] is empty when the card has nothing to add under its bar.
 */
data class UsageCard(
    val key: String,
    val title: String,
    val percent: Int,
    val severity: AgentUsageSeverity,
    val caption: String,
)

/**
 * A run of [UsageCard]s — "Current session", the untitled weekly limits, "Other".
 * An empty [title] means the group renders its cards with no header (EXP-694).
 */
data class UsageGroup(
    val key: String,
    val title: String,
    val cards: List<UsageCard>,
)

/**
 * EXP-909: one window in the MINI form — the three-bar line an account row (in
 * the usage overlay) and a device login row (on the Devices page) carry under
 * their identity line, and the hover preview EXP-872 will mount on the account
 * picker. The label is the WIRE label verbatim (`5h` / `Week` / `Fable`;
 * codex's `5h` / `Week` / `Month`), which is short by construction — the full
 * form's `cardTitle` ("Current session", "Fable only") would never fit three
 * abreast. Picked by [AgentUsagePresentation.miniWindows], ×4.
 */
data class UsageMiniWindow(
    val key: String,
    val label: String,
    val percent: Int,
    val severity: AgentUsageSeverity,
    val resetsAt: String?,
)

/**
 * EXP-484: how an agent's auth + usage status presents.
 *
 * Hand-mirrored on web (`lib/agent-usage.ts`), iOS
 * (`AgentUsagePresentation.swift`) and the desktop (`ui/src/usage_bar.rs`)
 * against the SAME fixture and the same test names — the strings and the
 * thresholds are the contract, so change all four or none.
 *
 * Everything here is pure and tolerant: the machine's payload is jsonb the
 * server only clamps structurally, so a malformed window is dropped rather
 * than blanking the row, and an unparseable timestamp reads NOT fresh
 * (fail closed — showing a stale percentage as live is the bad direction).
 */
/**
 * EXP-804: `coding_sessions.blocked` — the agent's usage wall as row state.
 * Every field is nullable for the same reason the server's zod mirror is
 * `.nullish()` throughout: a newer device naming a window this build has no
 * name for must degrade that field, never fail the whole parse and leave a
 * walled run rendering healthy.
 */
data class CodingSessionBlocked(
    val kind: String? = null,
    val agent: String? = null,
    val window: String? = null,
    val resetsAt: String? = null,
    val since: String? = null,
    /** #FEED-263: since when its device could continue it (null = never back). */
    val resumeSince: String? = null,
)

object AgentUsagePresentation {

    /** Usage older than this simply isn't rendered. */
    const val FRESH_WINDOW_MS = 15 * 60_000L

    /**
     * EXP-849: whether [agent] is an agent this build KNOWS (contract
     * `codingAgent`). Belt-and-braces against a RETIRED id (`pi`) still
     * sitting in a synced row: the server clamps every write now, but rows
     * written before that clamp — or served by a self-hosted instance on an
     * older image — must never produce an account row, a usage tab, a chip or
     * a picker entry for an agent this build has no name, glyph or launcher
     * for. Web `isContractAgent`.
     */
    fun isContractAgent(agent: String): Boolean = agent in DomainContract.codingAgentValues

    private val json = Json { ignoreUnknownKeys = true }

    // ── Parsing ──────────────────────────────────────────────────────────────

    /** One agent's `agent_usage` entry as stored/sent; null on anything unusable. */
    fun parseUsage(raw: String?): AgentUsage? =
        usageFrom(parseElement(raw))

    /** The whole `agent_usage` object → per-agent usage; null on anything unusable. */
    fun parseUsageMap(raw: String?): Map<String, AgentUsage>? {
        val root = parseElement(raw) as? JsonObject ?: return null
        return root.mapNotNull { (agent, value) ->
            usageFrom(value)?.let { agent to it }
        }.toMap()
    }

    /** The whole `agent_accounts` object → per-agent sign-in; null on anything unusable. */
    fun parseAccounts(raw: String?): Map<String, AgentAccount>? {
        val root = parseElement(raw) as? JsonObject ?: return null
        return root.mapNotNull { (agent, value) ->
            runCatching { json.decodeFromJsonElement(AgentAccount.serializer(), value) }
                .getOrNull()
                ?.let { agent to it }
        }.toMap()
    }

    /**
     * EXP-804: a run's usage wall from the stored jsonb text; null on absent
     * or unusable JSON — a run is then simply not shown as blocked, never
     * guessed.
     */
    fun parseBlocked(raw: String?): CodingSessionBlocked? {
        val obj = parseElement(raw) as? JsonObject ?: return null
        return CodingSessionBlocked(
            kind = obj.string("kind"),
            agent = obj.string("agent"),
            window = obj.string("window"),
            resetsAt = obj.string("resetsAt"),
            since = obj.string("since"),
            resumeSince = obj.string("resumeSince"),
        )
    }

    private fun parseElement(raw: String?): JsonElement? =
        raw?.takeIf { it.isNotBlank() }?.let {
            runCatching { json.parseToJsonElement(it) }.getOrNull()
        }

    private fun usageFrom(element: JsonElement?): AgentUsage? {
        val obj = element as? JsonObject ?: return null
        return AgentUsage(
            fetchedAt = obj.string("fetchedAt"),
            stale = obj.bool("stale"),
            windows = (obj["windows"] as? JsonArray).orEmpty().mapNotNull(::windowFrom),
        )
    }

    // A window without a key can't be grouped or titled, so it is dropped
    // instead of failing the whole snapshot; the percent is clamped here so
    // every renderer can trust 0-100.
    private fun windowFrom(element: JsonElement): AgentUsageWindow? {
        val obj = element as? JsonObject ?: return null
        val key = obj.string("key")?.takeIf { it.isNotBlank() } ?: return null
        return AgentUsageWindow(
            key = key,
            label = obj.string("label").orEmpty(),
            percent = obj.number("percent").coerceIn(0.0, 100.0),
            resetsAt = obj.string("resetsAt"),
        )
    }

    private fun JsonObject.primitive(name: String): JsonPrimitive? = this[name] as? JsonPrimitive

    private fun JsonObject.string(name: String): String? =
        primitive(name)?.takeIf { it.isString }?.content

    private fun JsonObject.bool(name: String): Boolean =
        primitive(name)?.let { it.booleanOrNull ?: (it.content == "t") } ?: false

    private fun JsonObject.number(name: String): Double =
        primitive(name)?.let { it.doubleOrNull ?: it.content.toDoubleOrNull() } ?: 0.0

    // ── Grouping + severity ──────────────────────────────────────────────────

    /**
     * Every reported window as the cards a Usage surface renders, grouped the
     * way the agent's own app groups them (EXP-688): the current session, the
     * weekly limits (all models, then each per-model window in report order),
     * and everything else (credits, codex's month) under "Other". Empty groups
     * are omitted and the order is fixed.
     *
     * EXP-694: the weekly group carries NO title — its cards are plain rows in
     * the surrounding group, so renderers skip an empty title.
     *
     * There is no picking any more: the pinned-window concept is gone, so this
     * is the ONLY selection rule and all four clients render the same list.
     */
    fun usageGroups(usage: AgentUsage, nowMs: Long): List<UsageGroup> {
        val session = mutableListOf<UsageCard>()
        val weekly = mutableListOf<UsageCard>()
        val models = mutableListOf<UsageCard>()
        val other = mutableListOf<UsageCard>()
        usage.windows.forEach { window ->
            val card = usageCard(window, nowMs)
            when {
                window.key == WINDOW_SESSION -> session += card
                window.key == WINDOW_WEEKLY -> weekly += card
                window.key.startsWith(MODEL_WINDOW_PREFIX) -> models += card
                else -> other += card
            }
        }
        return buildList {
            if (session.isNotEmpty()) add(UsageGroup(GROUP_SESSION, "Current session", session))
            val weeklyCards = weekly + models
            if (weeklyCards.isNotEmpty()) add(UsageGroup(GROUP_WEEKLY, "", weeklyCards))
            if (other.isNotEmpty()) add(UsageGroup(GROUP_OTHER, "Other", other))
        }
    }

    /**
     * One window as a card. The title names the LIMIT, not the wire key —
     * `Current session` / `All models` / `<Label> only` — and anything the
     * collector doesn't group keeps its own label (`Credits`, `Month`).
     *
     * The caption is the countdown while the window resets, and for an idle
     * session window (0% and no reset — what Claude's own app shows before the
     * first message) says so instead of reading like a dead bar.
     */
    private fun usageCard(window: AgentUsageWindow, nowMs: Long): UsageCard {
        val title = when {
            window.key == WINDOW_SESSION -> "Current session"
            window.key == WINDOW_WEEKLY -> "All models"
            window.key.startsWith(MODEL_WINDOW_PREFIX) -> "${window.label} only"
            else -> window.label
        }
        val caption = resetCountdown(window.resetsAt, nowMs)
            ?: if (window.key == WINDOW_SESSION && window.percent.toInt() == 0) {
                "Starts when a message is sent"
            } else {
                ""
            }
        return UsageCard(
            key = window.key,
            title = title,
            percent = window.percent.toInt(),
            severity = severity(window.percent),
            caption = caption,
        )
    }

    /** The current-session window's wire key. */
    private const val WINDOW_SESSION = "session"

    /** The all-models weekly window's wire key. */
    private const val WINDOW_WEEKLY = "weekly"

    /** Per-model weekly windows are `model:<display>` (`model:fable`). */
    private const val MODEL_WINDOW_PREFIX = "model:"

    const val GROUP_SESSION = "session"
    const val GROUP_WEEKLY = "weekly"
    const val GROUP_OTHER = "other"

    /**
     * EXP-944: the reset caption under ONE mini bar, or null when that bar
     * carries none. Only the two WINDOWS get one: the per-model bar (`model:…`,
     * "Fable") rides the weekly window's reset, so repeating it would print the
     * same time twice, and a window the agent reported no `resetsAt` for says
     * nothing at all. Byte-identical ×4 (web `windowReset`).
     */
    fun miniWindowReset(window: UsageMiniWindow, nowMs: Long): String? {
        if (window.key != WINDOW_SESSION && window.key != WINDOW_WEEKLY) return null
        return resetCountdown(window.resetsAt, nowMs)
    }

    /** How many windows the mini form ever shows. */
    private const val MINI_WINDOW_CAP = 3

    /**
     * EXP-909: at most three windows for the MINI form, in the order that
     * answers "how much is left on this login" fastest: the current session,
     * the all-models week, then the first per-model window. A report carrying
     * none of the three (codex's `credits`/`Month`, or a future agent naming
     * its windows differently) falls back to the first three in REPORT order,
     * so an unfamiliar shape still shows numbers instead of nothing.
     *
     * Byte-identical ×4 (`miniWindows` / `mini_windows`).
     */
    fun miniWindows(usage: AgentUsage?): List<UsageMiniWindow> {
        val windows = usage?.windows.orEmpty()
        if (windows.isEmpty()) return emptyList()
        val picked = buildList {
            windows.firstOrNull { it.key == WINDOW_SESSION }?.let(::add)
            windows.firstOrNull { it.key == WINDOW_WEEKLY }?.let(::add)
            windows.firstOrNull { it.key.startsWith(MODEL_WINDOW_PREFIX) }?.let(::add)
        }
        val chosen = picked.ifEmpty { windows.take(MINI_WINDOW_CAP) }
        return chosen.map { window ->
            UsageMiniWindow(
                key = window.key,
                // The WIRE label, never the card title: three of those in one
                // row would each truncate to nothing.
                label = window.label,
                percent = window.percent.toInt(),
                severity = severity(window.percent),
                resetsAt = window.resetsAt,
            )
        }
    }

    /**
     * EXP-909: `as of 18 minutes ago` whenever a report is no longer live —
     * either it aged past [FRESH_WINDOW_MS] or the machine flagged it `stale`
     * (a refresh failed and these are the last good numbers). Null while it is
     * current, and null when there is no stamp to date it by.
     *
     * The Accounts page's rule became THE rule: stale numbers are never
     * hidden, they DIM and say when they were true. Byte-identical ×4
     * (`usageAge` / `usage_age`).
     */
    fun usageAge(usage: AgentUsage?, nowMs: Long): String? {
        if (usage == null) return null
        val fetchedAt = usage.fetchedAt?.takeIf { it.isNotBlank() } ?: return null
        if (!usage.stale && isFresh(fetchedAt, nowMs)) return null
        val relative = relativeTime(fetchedAt, nowMs).takeIf { it.isNotEmpty() } ?: return null
        return "as of $relative"
    }

    /**
     * EXP-909: a device that HAS reported its agent accounts and holds none —
     * the per-device empty line under a machine row on the Devices page. A
     * device that has not reported yet says `Checking…` instead, which is a
     * different statement. Byte-identical ×4.
     */
    const val NO_LOGIN_REPORTED = "No login reported"

    fun severity(percent: Double): AgentUsageSeverity = when {
        percent >= 95.0 -> AgentUsageSeverity.Danger
        percent >= 75.0 -> AgentUsageSeverity.Warning
        else -> AgentUsageSeverity.Normal
    }

    // ── EXP-746: this RUN's context window + spend ───────────────────────────
    //
    // Deliberately BESIDE [usageGroups], never inside it: those groups are the
    // machine's rate-limit windows, fixture-locked ×4, and this is a different
    // quantity (tokens in the current conversation, not a percentage of a
    // plan). The Usage sheet renders this block first and the windows below.

    /** EXP-746 context section title. Byte-identical ×4. */
    const val CONTEXT_SECTION_TITLE = "Context"

    /** How full the window is, floored and clamped to 0-100; null when there
     *  is nothing to show. An agent that overshoots its own window still
     *  reads as full, never as 150%. */
    fun contextPercent(usage: SessionUsageState?): Int? {
        if (usage == null || usage.contextSize <= 0) return null
        return (usage.contextUsed.toLong() * 100 / usage.contextSize).toInt().coerceIn(0, 100)
    }

    /**
     * `124k / 200k (62%)` — thousands ROUNDED to `k` from 1000 up, no
     * decimals, percent floored. Empty when there is nothing to show.
     * Byte-identical ×4 (`formatContextUsage`).
     */
    fun formatContextUsage(usage: SessionUsageState?): String {
        val percent = contextPercent(usage) ?: return ""
        val used = usage ?: return ""
        return "${compactTokens(used.contextUsed)} / ${compactTokens(used.contextSize)} ($percent%)"
    }

    /** `$1.24`, or null under half a cent — a run that has spent effectively
     *  nothing shows no cost at all rather than `$0.00`. Byte-identical ×4. */
    fun formatUsageCost(usage: SessionUsageState?): String? {
        val cost = usage?.costUsd ?: return null
        if (cost < 0.005) return null
        // Locale.US, always: a comma decimal separator would break the ×4
        // string parity on a German phone.
        return String.format(java.util.Locale.US, "\$%.2f", cost)
    }

    /** `1234` → `1k`; below 1000 the exact count. ROUNDED, never truncated:
     *  `1500` reads `2k`, matching the other three clients (a truncated `1k`
     *  would under-report every non-round count, which is all of them). */
    private fun compactTokens(count: Int): String =
        if (count >= 1000) "${(count + 500) / 1000}k" else count.toString()

    // ── Freshness + countdown ────────────────────────────────────────────────

    /**
     * Whether [fetchedAt] is recent enough to render. FAIL-CLOSED: an absent or
     * unparseable stamp is NOT fresh. A stamp in the future (the machine's
     * clock runs ahead) counts as fresh.
     */
    fun isFresh(fetchedAt: String?, nowMs: Long): Boolean {
        val at = fetchedAt?.let(WireTimestamps::parseEpochMs) ?: return false
        return nowMs - at < FRESH_WINDOW_MS
    }

    /**
     * `resets in 2h 10m` / `resets in 3d 14h` / `resets in 45m` / `resets soon`
     * (under a minute, or already past). Null when the window never resets or
     * the stamp is unreadable. A zero smaller unit is dropped, so an exact
     * boundary reads `resets in 2h`, never `resets in 2h 0m`.
     */
    fun resetCountdown(resetsAt: String?, nowMs: Long): String? {
        val at = resetsAt?.let(WireTimestamps::parseEpochMs) ?: return null
        return resetCountdownAt(at, nowMs)
    }

    /** The same countdown off epoch milliseconds (the rate-limit banner's
     *  `resetsAt` is one, not a wire stamp). */
    fun resetCountdownAt(atMs: Long, nowMs: Long): String {
        val minutes = (atMs - nowMs) / 60_000L
        if (minutes < 1L) return "resets soon"
        val days = minutes / (60L * 24L)
        val hours = (minutes / 60L) % 24L
        return when {
            days > 0L -> if (hours > 0L) "resets in ${days}d ${hours}h" else "resets in ${days}d"
            hours > 0L -> {
                val rest = minutes % 60L
                if (rest > 0L) "resets in ${hours}h ${rest}m" else "resets in ${hours}h"
            }
            else -> "resets in ${minutes}m"
        }
    }

    /**
     * EXP-804: the one-line badge for a run's usage wall — `Rate limited ·
     * resets in 2h`, or bare `Rate limited` when the agent named no reset
     * time. Null when the run is not blocked.
     *
     * The wall is ORTHOGONAL to the session state: a blocked run still reads
     * `running`, so this NEVER replaces the display state — it renders beside
     * it. An unrecognised `kind` still gets a badge (`Blocked`): a future
     * device reporting a wall this build has no name for must not render
     * silent. Locked x4 (web `blockedBadgeLabel`).
     */
    fun blockedBadgeLabel(blocked: CodingSessionBlocked?, nowMs: Long): String? {
        if (blocked == null) return null
        // NEW-1: a watchdog flag (device offline, not picked up, stuck) names
        // itself with the session card's word (`copy.blockedKinds`); it has
        // no reset to count down to.
        val kind = blocked.kind ?: "rate_limit"
        // S-3: an interruption (device offline, runner restarted) is invisible.
        if (kind == "device_offline" || kind == "restarted") return null
        if (kind != "rate_limit") SessionTree.CardCopy.BLOCKED_KINDS[kind]?.let { return it }
        val label = if ((blocked.kind ?: "rate_limit") == "rate_limit") "Rate limited" else "Blocked"
        val countdown = resetCountdown(blocked.resetsAt, nowMs) ?: return label
        return "$label · $countdown"
    }

    /**
     * #FEED-350: the Dock banner's label and icon over [blockedBadgeLabel].
     * A usage wall (`rate_limit`, or a kind this build has no word for) reads
     * `Usage limit` with the usage icon; a watchdog flag (`unclaimed`,
     * `stuck`, `start_failed`) is no usage limit: it reads the card's
     * `Needs you` with the warning icon, its own word the banner's text.
     * Locked x4 (web `blockedBannerHead`).
     */
    fun blockedBannerHead(blocked: CodingSessionBlocked?): Pair<String, String> {
        val kind = blocked?.kind ?: "rate_limit"
        if (kind != "rate_limit" && SessionTree.CardCopy.BLOCKED_KINDS.containsKey(kind)) {
            return SessionTree.CardCopy.STATES.getValue(SessionTree.SessionState.NeedsYou) to "ui-warning"
        }
        return (SessionTree.CardCopy.BLOCKED_KINDS["rate_limit"] ?: "Usage limit") to "ui-usage"
    }

    /** NEW-1: a USAGE wall (`rate_limit`, or no kind) — the only block a
     *  switch of account gets out of; a watchdog flag never offers it. */
    fun isUsageWall(blocked: CodingSessionBlocked?): Boolean =
        blocked != null && (blocked.kind ?: "rate_limit") == "rate_limit"

    // ── Account captions ─────────────────────────────────────────────────────

    /**
     * What one agent's sign-in reads as. EXP-694 reduced it to the identity
     * alone: the bare email, the bare plan for an account with no email
     * (`anthropic (oauth)`), `signed in`, `signed out`, or `unknown` when the
     * machine reported nothing for the agent.
     */
    fun accountCaption(account: AgentAccount?): String {
        if (account == null) return "unknown"
        // EXP-1013: a signed-out login still says WHOSE it is.
        val email = account.email?.takeIf { it.isNotBlank() }
        if (email != null) return email
        if (!account.signedIn) return "signed out"
        val plan = account.plan?.takeIf { it.isNotBlank() }
        return when {
            email != null -> email
            plan != null -> plan
            else -> "signed in"
        }
    }

    /** The whole row: `claude · danny@yourev.at`. */
    fun accountRow(agent: String, account: AgentAccount?): String =
        "$agent · ${accountCaption(account)}"

    // ── Session join ─────────────────────────────────────────────────────────

    /**
     * The usage a LIVE session view renders (its Usage sheet since EXP-688):
     * the host machine's numbers for the agent that run launched with.
     *
     * Nothing renders unless every piece lines up — the run is still working
     * (`running` / `in_review`), it recorded its agent, its host row is the one
     * [resolveSessionDevice] would pick, that row reports fresh usage for the
     * agent, and there is at least one window. A missing piece is normal (old
     * rows, a machine that never reported), so this stays silent rather than
     * showing a placeholder.
     */
    fun sessionUsage(
        session: SessionEntity,
        devices: List<DeviceEntity>,
        nowMs: Long,
    ): AgentUsage? {
        if (session.isEnded) return null
        // #EXP-1791: a cli-less run (every chat root) is claude.
        val agent = SlashCommands.runAgent(session.cli)
        val deviceId = session.deviceId.takeIf { it.isNotBlank() } ?: return null
        val matches = devices.filter { it.deviceId == deviceId }
        val row = matches.firstOrNull { it.userId == session.userId } ?: matches.firstOrNull() ?: return null
        val usage = parseUsageMap(row.agentUsage)?.get(agent) ?: return null
        if (!isFresh(usage.fetchedAt, nowMs)) return null
        return usage.takeIf { it.windows.isNotEmpty() }
    }
}

/**
 * EXP-484: what a completed `agent_login` device command published — the
 * machine's own sign-in URL, plus the device code codex prints (claude has
 * none). The command result is the JSON
 * `{"agent":"codex","phase":"url","url":"https://…","code":"ABCD-EFGHI"}`,
 * capped at 2000 chars server-side.
 */
data class AgentLoginResult(val url: String, val code: String?)

/**
 * Parse a `done` [AgentLoginResult] out of a device command's result string.
 * Null for anything that isn't a login publication — a worktree command's
 * plain-text summary, a truncated payload, a JSON object without a URL — so
 * the caller falls through to the ordinary command caption instead of
 * rendering an empty link.
 */
fun parseAgentLoginResult(result: String?): AgentLoginResult? {
    val trimmed = result?.trim()?.takeIf { it.startsWith("{") } ?: return null
    val obj = runCatching { Json.parseToJsonElement(trimmed) }.getOrNull() as? JsonObject
        ?: return null
    fun text(name: String): String? =
        (obj[name] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotBlank() }
    val url = text("url") ?: return null
    return AgentLoginResult(url = url, code = text("code"))
}
