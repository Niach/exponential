package com.exponential.app.domain

import java.time.Instant
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import kotlin.math.min
import kotlin.math.roundToLong

/**
 * #EXP-2362 (packages/domain-contract/fixtures/cloud-device.json, THE spec;
 * TS reference `cloud-device.ts`): cloud devices. The pure rules of the
 * lifecycle (system events, actions and their refusals), the limits and the
 * accounting, and what the device page draws, replayed by `CloudDeviceTest`
 * against every case list; the constants and copy are byte-identical ×4.
 */
object CloudDevice {
    data class Tier(
        val label: String,
        val vcpu: Int,
        val vcpuBurst: Int,
        val ramGb: Int,
        val diskGb: Long,
        val activeHours: Long,
        val sessions: Int,
        val egressMbit: Int,
        val egressMonthGb: Long,
    )

    val STATES = listOf("creating", "running", "suspended", "resetting", "failed", "deleted")
    val TIERS = mapOf(
        "s" to Tier("S", 1, 2, 2, 10, 60, 1, 50, 100),
        "m" to Tier("M", 2, 4, 4, 25, 200, 3, 100, 300),
    )
    const val THROTTLE_MBIT = 1
    const val IDLE_SUSPEND_MINUTES = 10L
    const val INSTALL_TOKEN_MINUTES = 15
    const val HOST_LOST_MINUTES = 3
    /** `restoreRetry.backoffMinutes`. */
    val RESTORE_BACKOFF_MINUTES = listOf(10, 30, 120)
    private const val HOUR = 3600L
    private const val GB = 1_000_000_000L

    val TRANSITIONS: Map<String, Map<String, String>> = mapOf(
        "creating" to mapOf("booted" to "running", "failed" to "failed"),
        "running" to mapOf("idle" to "suspended", "hoursUsedUp" to "suspended", "hostLost" to "suspended", "crashed" to "failed", "restoreFailed" to "failed"),
        "suspended" to emptyMap(),
        "resetting" to mapOf("booted" to "running", "failed" to "failed"),
        "failed" to emptyMap(),
        "deleted" to emptyMap(),
    )
    val ACTIONS: Map<String, List<String>> = mapOf(
        "wake" to listOf("creating", "running", "suspended", "resetting"),
        "suspend" to listOf("running"),
        "restart" to listOf("running", "suspended", "failed"),
        "reset" to listOf("running", "suspended", "failed"),
        "delete" to listOf("creating", "running", "suspended", "resetting", "failed"),
    )
    val ACTION_TARGETS = mapOf("suspend" to "suspended", "restart" to "running", "reset" to "resetting", "delete" to "deleted")
    val BOOTS_FROM: Map<String, List<String>> = mapOf(
        "wake" to listOf("suspended"),
        "restart" to listOf("suspended", "failed"),
        "reset" to listOf("running", "suspended", "failed"),
    )

    data class Refusal(val code: String, val copy: String)

    val REFUSALS = mapOf(
        "noEntitlement" to Refusal("FORBIDDEN", "Cloud devices need a plan"),
        "alreadyExists" to Refusal("CONFLICT", "You already have a cloud device"),
        "hoursUsedUp" to Refusal("PRECONDITION_FAILED", "Active hours used up · resets {date}"),
        "capacity" to Refusal("SERVICE_UNAVAILABLE", "No room for your device right now. Try again in a few minutes."),
        "wrongOwner" to Refusal("FORBIDDEN", "Only the device's owner can do that"),
        "notFound" to Refusal("NOT_FOUND", "Cloud device not found"),
        "invalidState" to Refusal("PRECONDITION_FAILED", "Not possible while the device is {state}"),
    )
    val WAKE_TRIGGERS = listOf("sessionSend", "accountLogin")

    data class Step(val key: String, val label: String)

    val CREATE_STEPS = listOf(
        Step("reserving", "Reserving"),
        Step("booting", "Booting"),
        Step("signingIn", "Signing in"),
        Step("repository", "Repository"),
    )

    data class MenuSpec(val key: String, val label: String, val destructive: Boolean)

    val MENU = listOf(
        MenuSpec("suspend", "Suspend", false),
        MenuSpec("restart", "Restart", false),
        MenuSpec("reset", "Reset to clean image", true),
        MenuSpec("delete", "Delete", true),
    )

    data class Badge(val label: String, val tone: String)

    val BADGES = mapOf(
        "creating" to Badge("Creating", "info"),
        "queued" to Badge("Queued", "info"),
        "running" to Badge("Running", "success"),
        "suspended" to Badge("Suspended", "neutral"),
        "resetting" to Badge("Resetting", "info"),
        "failed" to Badge("Failed", "danger"),
    )
    val KIND_ICONS = mapOf("desktop" to "monitor", "server" to "server", "cloud" to "cloud", "phone" to "smartphone")

    /** The fixture's `copy`, byte-identical ×4. */
    object Copy {
        const val TITLE = "Cloud device"
        const val USAGE = "Usage"
        const val ACTIVE_HOURS = "Active hours"
        const val DISK = "Disk"
        const val SESSIONS = "Sessions"
        const val HOURS_VALUE = "{used} of {limit} h"
        const val DISK_VALUE = "{used} of {limit} GB"
        const val SESSIONS_VALUE = "{used} of {limit}"
        const val HOURS_USED_UP = "Active hours used up · resets {date}"
        const val UPGRADE = "Upgrade to M"
        const val OWN_ACCOUNT = "Use own account"
        const val QUEUED = "Queued"
        const val RESET_TITLE = "Reset to clean image?"
        const val RESET_BODY = "The disk is replaced with a new one. Nothing on it is kept; hosted repositories clone again."
        const val RESET_CONFIRM = "Reset"
        const val DELETE_TITLE = "Delete cloud device?"
        const val DELETE_BODY = "The device, its disk and its backups are deleted."
        const val DELETE_CONFIRM = "Delete"
        const val CREATE = "Create cloud device"
        const val TIER_SPEC = "{vcpu} vCPU · {ramGb} GB · {diskGb} GB"
        const val FIRST_PROMPT = "Write the first prompt"
    }

    /** The fixture's `starter`: the hosted repository a cloud device clones first (#EXP-2372). */
    data class Starter(val name: String, val defaultBranch: String, val remote: String)

    val STARTER = Starter("hello", "main", "exp://{team}/hello")

    const val DEFAULT_TIER = "s"

    private fun tier(key: String) = TIERS[key] ?: TIERS.getValue("s")

    /** A system event's next state (null = ignored). */
    fun transition(state: String, event: String): String? = TRANSITIONS[state]?.get(event)

    /** After the `failures`-th failed restore of a host-lost device: retry after `afterMinutes`, or (null) the device fails. */
    data class RestoreVerdict(val verdict: String, val afterMinutes: Int?)

    /** `failures` below 1 counts as the first. */
    fun restoreRetry(failures: Int): RestoreVerdict {
        val after = RESTORE_BACKOFF_MINUTES.getOrNull(maxOf(failures, 1) - 1)
        return if (after == null) RestoreVerdict("failed", null) else RestoreVerdict("retry", after)
    }

    data class ActionInput(
        val action: String,
        val caller: String,
        val state: String?,
        val entitled: Boolean,
        val hoursLeft: Boolean,
        val capacity: Boolean,
        val periodEnd: String,
    )

    sealed interface ActionResult {
        data class Ok(val state: String, val queued: Boolean) : ActionResult
        data class Refused(val refusal: String, val code: String, val message: String) : ActionResult
    }

    private fun refuse(refusal: String, input: ActionInput): ActionResult {
        val spec = REFUSALS.getValue(refusal)
        val message = spec.copy.replace("{date}", resetsLabel(input.periodEnd)).replace("{state}", input.state ?: "")
        return ActionResult.Refused(refusal, spec.code, message)
    }

    /** What an action does to a member's cloud device: its next state or THE refusal. */
    fun cloudAction(input: ActionInput): ActionResult {
        val action = input.action
        if (action == "create") {
            if (!input.entitled) return refuse("noEntitlement", input)
            if (input.state != null && input.state != "deleted") return refuse("alreadyExists", input)
            if (!input.hoursLeft) return refuse("hoursUsedUp", input)
            return ActionResult.Ok("creating", !input.capacity)
        }
        val state = input.state
        if (state == null || state == "deleted") return refuse("notFound", input)
        if (action != "wake" && input.caller != "owner") return refuse("wrongOwner", input)
        if (ACTIONS[action]?.contains(state) != true) return refuse("invalidState", input)
        if (action == "wake" || action == "restart" || action == "reset") {
            if (!input.entitled) return refuse("noEntitlement", input)
            if (!input.hoursLeft) return refuse("hoursUsedUp", input)
            if (!input.capacity && BOOTS_FROM[action]?.contains(state) == true) return refuse("capacity", input)
        }
        val next = if (action == "wake") (if (state == "suspended") "running" else state) else ACTION_TARGETS.getValue(action)
        return ActionResult.Ok(next, false)
    }

    /** Whether a trigger wakes a suspended device (a session send, an account sign-in). */
    fun wakes(trigger: String): Boolean = trigger in WAKE_TRIGGERS

    fun hoursUsedUp(tier: String, activeSeconds: Long): Boolean = activeSeconds >= tier(tier).activeHours * HOUR

    /** Why a running device suspends now (null = it keeps running). */
    fun suspendDue(state: String, tier: String, busySessions: Int, lastActiveAt: String, now: String, activeSeconds: Long): String? {
        if (state != "running" || busySessions > 0) return null
        if (hoursUsedUp(tier, activeSeconds)) return "hoursUsedUp"
        val idleMs = Instant.parse(now).toEpochMilli() - Instant.parse(lastActiveAt).toEpochMilli()
        return if (idleMs >= IDLE_SUSPEND_MINUTES * 60_000) "idle" else null
    }

    /** A session start: `start` now or `queue` in the device queue. */
    fun sessionStart(tier: String, busySessions: Int): String = if (busySessions < tier(tier).sessions) "start" else "queue"

    data class Span(val state: String, val from: String, val to: String?)

    /** Whole seconds in `running` within [periodStart, now]. */
    fun activeSeconds(spans: List<Span>, periodStart: String, now: String): Long {
        val start = Instant.parse(periodStart).toEpochMilli()
        val end = Instant.parse(now).toEpochMilli()
        var ms = 0L
        for (span in spans) {
            if (span.state != "running") continue
            val from = maxOf(Instant.parse(span.from).toEpochMilli(), start)
            val to = minOf(span.to?.let { Instant.parse(it).toEpochMilli() } ?: end, end)
            if (to > from) ms += to - from
        }
        return ms / 1000
    }

    /** The period's end: one calendar month later in UTC, the day clamped. */
    fun periodEnd(periodStart: String): String =
        Instant.parse(periodStart).atZone(ZoneOffset.UTC).plusMonths(1).toInstant().truncatedTo(ChronoUnit.SECONDS)
            .let { DateTimeFormatter.ISO_INSTANT.format(it) }

    private val MONTHS = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")

    /** `{date}` of the reset: `MMM d`, English, UTC. */
    fun resetsLabel(date: String): String {
        val d = Instant.parse(date).atZone(ZoneOffset.UTC)
        return "${MONTHS[d.monthValue - 1]} ${d.dayOfMonth}"
    }

    /** The VM's egress limit now (Mbit/s). */
    fun egressMbit(tier: String, bytes: Long): Int {
        val t = tier(tier)
        return if (bytes >= t.egressMonthGb * GB) THROTTLE_MBIT else t.egressMbit
    }

    /** Tenths, floored: one decimal below 10, whole from 10. */
    private fun amount(tenths: Long): String =
        if (tenths < 100 && tenths % 10 != 0L) "${tenths / 10}.${tenths % 10}" else "${tenths / 10}"

    data class UsageRow(val key: String, val label: String, val value: String, val fraction: Double, val tone: String)

    private fun row(key: String, label: String, value: String, used: Double, limit: Double): UsageRow {
        val fraction = (min(1.0, used / limit) * 100).roundToLong() / 100.0
        val tone = if (fraction >= 1.0) "danger" else if (fraction >= 0.8) "warning" else "neutral"
        return UsageRow(key, label, value, fraction, tone)
    }

    private fun fill(template: String, used: String, limit: Any) = template.replace("{used}", used).replace("{limit}", "$limit")

    /** The device page's Usage rows: Active hours, Disk, Sessions. */
    fun usageRows(tier: String, activeSeconds: Long, diskBytes: Long, busySessions: Int): List<UsageRow> {
        val t = tier(tier)
        return listOf(
            row("activeHours", Copy.ACTIVE_HOURS, fill(Copy.HOURS_VALUE, amount(activeSeconds / 360), t.activeHours), activeSeconds.toDouble(), (t.activeHours * HOUR).toDouble()),
            row("disk", Copy.DISK, fill(Copy.DISK_VALUE, amount(diskBytes / 100_000_000), t.diskGb), diskBytes.toDouble(), (t.diskGb * GB).toDouble()),
            row("sessions", Copy.SESSIONS, fill(Copy.SESSIONS_VALUE, "$busySessions", t.sessions), busySessions.toDouble(), t.sessions.toDouble()),
        )
    }

    data class AlertAction(val key: String, val label: String)
    data class LimitAlert(val title: String, val actions: List<AlertAction>)

    /** The inline Alert once the period's hours are used up (null = none). */
    fun limitAlert(tier: String, activeSeconds: Long, periodEnd: String): LimitAlert? {
        if (!hoursUsedUp(tier, activeSeconds)) return null
        val own = AlertAction("ownAccount", Copy.OWN_ACCOUNT)
        val actions = if (tier == "s") listOf(AlertAction("upgrade", Copy.UPGRADE), own) else listOf(own)
        return LimitAlert(Copy.HOURS_USED_UP.replace("{date}", resetsLabel(periodEnd)), actions)
    }

    /** The header's state badge (null = none). */
    fun stateBadge(state: String, queued: Boolean): Badge? {
        if (state == "deleted") return null
        return BADGES[if (state == "creating" && queued) "queued" else state]
    }

    data class CloudLimitInput(val tier: String, val activeSeconds: Long, val periodEnd: String)

    /** `alert` = `cloud`, `weekly` or null. */
    data class SessionAlert(val alert: String?, val sendDisabled: Boolean)

    /**
     * At a session (`sessionAlertCases`): which inline Alert the slot over the
     * composer draws (the cloud one wins) and whether Send is disabled.
     * `cloud` = null: the session's device is not a cloud device.
     */
    fun sessionAlert(cloud: CloudLimitInput?, weeklyAlert: Boolean): SessionAlert {
        val alert = when {
            cloud != null && limitAlert(cloud.tier, cloud.activeSeconds, cloud.periodEnd) != null -> "cloud"
            weeklyAlert -> "weekly"
            else -> null
        }
        return SessionAlert(alert, alert != null)
    }

    data class CloudPresenceInput(val state: String, val queued: Boolean)
    /** [pickable] = a device picker offers it (a send wakes a suspended one). */
    data class Presence(val online: Boolean, val muted: Boolean, val badge: Badge?, val pickable: Boolean)

    /**
     * A device row in a list (`presenceCases`): a cloud device that is not
     * running shows its state badge, never online or offline.
     */
    fun devicePresence(online: Boolean, cloud: CloudPresenceInput?): Presence {
        if (cloud == null || cloud.state == "running") return Presence(online, !online, null, online)
        return Presence(false, false, stateBadge(cloud.state, cloud.queued), ACTIONS.getValue("wake").contains(cloud.state))
    }

    data class ProgressStep(val key: String, val label: String, val status: String, val detail: String?)
    data class CreateProgress(val value: Double, val steps: List<ProgressStep>)

    /** The create (and reset) card's steps. */
    fun createProgress(state: String, step: String?, queued: Boolean): CreateProgress {
        // A running device on a step (signing in, cloning the starter
        // repository) shows that step; without one it is all done.
        val at = if (state == "running" && step == null) CREATE_STEPS.size else maxOf(0, CREATE_STEPS.indexOfFirst { it.key == step })
        val steps = CREATE_STEPS.mapIndexed { i, s ->
            val status = when {
                i < at -> "done"
                i > at -> "pending"
                state == "failed" -> "error"
                else -> "running"
            }
            ProgressStep(s.key, s.label, status, if (i == at && s.key == "reserving" && queued) Copy.QUEUED else null)
        }
        return CreateProgress(at.toDouble() / CREATE_STEPS.size, steps)
    }

    data class MenuItem(val key: String, val label: String, val destructive: Boolean, val enabled: Boolean)

    /** The gear menu, each item enabled where its action is allowed. */
    fun menuItems(state: String): List<MenuItem> {
        if (state == "deleted") return emptyList()
        return MENU.map { MenuItem(it.key, it.label, it.destructive, ACTIONS[it.key]?.contains(state) == true) }
    }

    /** A device's default icon by kind (no icon picked). */
    fun kindIcon(kind: String): String = KIND_ICONS[kind] ?: KIND_ICONS.getValue("desktop")

    data class TierRow(val key: String, val label: String, val spec: String, val selected: Boolean)

    /** The create card's tier rows: S then M, the picked (else default) one ticked. */
    fun tierRows(selected: String?): List<TierRow> {
        val pick = selected ?: DEFAULT_TIER
        return TIERS.map { (key, t) ->
            val spec = Copy.TIER_SPEC.replace("{vcpu}", "${t.vcpu}").replace("{ramGb}", "${t.ramGb}").replace("{diskGb}", "${t.diskGb}")
            TierRow(key, t.label, spec, key == pick)
        }
    }

    /** Which card the device-setup block shows: `create`, `progress`,
     *  `firstPrompt` (= [firstPrompt], #EXP-2372) or `none`. */
    fun createCard(state: String?, step: String?, firstPrompt: Boolean = false): String = when {
        state == null || state == "deleted" -> "create"
        state == "creating" || state == "resetting" -> "progress"
        (state == "failed" || state == "running") && step != null -> "progress"
        (state == "running" || state == "suspended") && firstPrompt -> "firstPrompt"
        else -> "none"
    }

    // ── #EXP-2372: zero-setup onboarding ──

    /** The card offers the first prompt: a starter repository and no session
     *  on the device yet (ended ones count). */
    fun firstPrompt(starterRepositoryId: String?, sessions: Int): Boolean = starterRepositoryId != null && sessions == 0

    /** The create step after a boot, the guest's register, its clone (server). */
    fun nextStep(step: String?, event: String, starterTeam: Boolean): String? = when (event) {
        "booted" -> if (step == "reserving" || step == "booting") "signingIn" else step
        "registered" -> if (step == "signingIn") (if (starterTeam) "repository" else null) else step
        else -> if (step == "repository") null else step
    }

    /** The starter repository's remote in a team. */
    fun starterRemote(teamSlug: String): String = STARTER.remote.replace("{team}", teamSlug)

    /** The onboarding's plan step (#EXP-2286's Creem trial): shown only when a
     *  trial is offered to a person without a plan; nothing offers one yet. */
    fun planStep(entitled: Boolean, trialOffered: Boolean): Boolean = trialOffered && !entitled

    /** A sign-in can be queued: online, or a suspended cloud device (the
     *  `agent_login` queue wakes it). */
    fun loginReachable(online: Boolean, cloudState: String?): Boolean = online || cloudState == "suspended"

    /** THE seam's record (#EXP-2369): what every cloud-device surface reads. */
    data class View(
        val tier: String,
        val state: String,
        val queued: Boolean,
        val step: String?,
        val activeSeconds: Long,
        val diskBytes: Long,
        val busySessions: Int,
        val periodEnd: String,
    )

    /** The fixture's `specimen` views (create = null: no cloud device yet). */
    object Specimen {
        val create: View? = null
        val progress = View("s", "creating", false, "signingIn", 0, 0, 0, "2027-01-03T00:00:00Z")
        val queued = View("s", "creating", true, "reserving", 0, 0, 0, "2027-01-03T00:00:00Z")
        val page = View("s", "running", false, null, 44640, 3_100_000_000, 1, "2027-01-03T00:00:00Z")
        val limit = View("s", "suspended", false, null, 216000, 3_100_000_000, 0, "2027-01-03T00:00:00Z")
        val cloning = View("s", "running", false, "repository", 120, 0, 0, "2027-01-03T00:00:00Z")
        val firstPrompt = View("s", "running", false, null, 180, 1_200_000_000, 0, "2027-01-03T00:00:00Z")
        val all: Map<String, View?> = linkedMapOf(
            "create" to create, "progress" to progress, "queued" to queued, "page" to page, "limit" to limit,
            "cloning" to cloning, "firstPrompt" to firstPrompt,
        )
        /** The firstPrompt card's repository row (the team slug `acme`). */
        const val starterRemote = "exp://acme/hello"
    }
}
