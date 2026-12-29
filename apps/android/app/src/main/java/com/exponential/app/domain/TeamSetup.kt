package com.exponential.app.domain

import com.exponential.app.data.api.SteerDevice

/**
 * #EXP-2277 (packages/domain-contract/fixtures/team-setup.json): the pure
 * rules of the ONE first-run / new-team / join flow (TS reference
 * `packages/domain-contract/src/team-setup.ts`, iOS ExpCore `TeamSetup`),
 * replayed whole by `TeamSetupTest`; every string is the fixture's `copy`.
 */
object TeamSetup {
    enum class Entry(val wire: String) { First("first"), NewTeam("newTeam"), Join("join") }

    enum class Step(val wire: String) {
        Welcome("welcome"), Team("team"), Board("board"), People("people"), Devices("devices"), Done("done"), Join("join");

        companion object {
            fun of(wire: String?): Step? = entries.firstOrNull { it.wire == wire }
        }
    }

    /** Fixture `frame`, `maxSuggestions`, `teamImage`. */
    const val MAX_WIDTH = 560
    const val PHONE_PADDING = 16
    const val MAX_SUGGESTIONS = 8
    const val MARK_SIZE = 40

    /** Fixture `testIds`. */
    object TestIds {
        const val FRAME = "team-setup"
        const val STEPPER = "team-setup-stepper"
        const val ADVANCE = "onboarding-advance"
        const val SKIP = "team-setup-skip"
        const val BACK = "team-setup-back"
        const val CLOSE = "team-setup-close"
    }

    /** Fixture `copy`, verbatim. */
    object Copy {
        const val PROGRESS = "Step {n} of {total}"
        const val SKIP = "Skip for now"
        const val CONTINUE = "Continue"
        const val BACK = "Back"
        const val CLOSE = "Close"
        const val SIGNED_IN = "Signed in as {email}"
        const val SIGN_OUT = "Sign out"

        fun stepLabel(step: Step): String = when (step) {
            Step.Team -> "Team"
            Step.Board -> "Board"
            Step.People -> "People"
            Step.Devices -> "Devices"
            Step.Join -> "Join"
            Step.Welcome, Step.Done -> ""
        }

        object Welcome {
            const val TITLE = "Welcome to Exponential"
            const val CREATE = "Create a team"
            const val CREATE_HINT = "Your own boards, devices and agents"
            const val JOIN = "Join a team"
            const val JOIN_HINT = "Paste an invite link"
        }

        object Team {
            const val TITLE = "Create a team"
            const val NEW_TITLE = "New team"
            const val NAME = "Team name"
            const val NAME_PLACEHOLDER = "e.g. Acme Inc"
            const val IMAGE = "Team image"
            const val COPY_FROM = "Use my devices and repositories from {team}"
            const val COPY_FROM_HINT = "Repositories are linked, devices are pre-selected"
            const val CREATE = "Create team"
        }

        object Board {
            const val TITLE = "Create your first board"
            const val SUBTITLE = "Boards hold your issues. Connect a GitHub repository to code on them. Everything can be changed later."
            const val REPO = "Code"
            const val REPO_USE = "Use {repository}"
            const val REPO_HOSTED = "New repository on Exponential"
            const val REPO_GITHUB = "Link a GitHub repository"
            const val REPO_NONE = "No code yet"
            const val CREATE = "Create board"
        }

        object People {
            const val TITLE = "Invite your teammates"
            const val SUBTITLE = "Teammates share boards, reviews and the inbox. You can also invite people later from team settings."
            const val EMAILS = "Invite by email"
            const val EMAILS_PLACEHOLDER = "name@company.com"
            const val SUGGESTIONS = "From your other teams"
            const val LINK = "Invite link"
            const val GENERATE = "Generate invite link"
            const val COPY = "Copy link"
            const val COPIED = "Copied"
            const val SEND_ONE = "Send 1 invite"
            const val SEND_MANY = "Send {n} invites"
        }

        object Devices {
            const val TITLE = "Set up your devices"
            const val SHARE_TITLE = "Share your devices with {team}"
            const val YOURS = "Your devices"
            const val NONE = "No devices yet. Sign in on the desktop app or a server and it shows up here."
            const val SANDBOX_TITLE = "Teammates run sandboxed"
            const val SANDBOX_BODY = "Their sessions see only their worktree and the public internet. Change it per device in Devices."
            const val SHARE_ONE = "Share 1 device"
            const val SHARE_MANY = "Share {n} devices"
        }

        object Done {
            const val TITLE = "{team} is ready"
            const val SET_UP = "Set up"
            const val NEXT = "Next in Getting started"
            const val OPEN = "Open {team}"
            const val BOARD = "Board {prefix}"
            const val INVITES_ONE = "1 invite sent"
            const val INVITES_MANY = "{n} invites sent"
            const val DEVICES_ONE = "{device} shared"
            const val DEVICES_MANY = "{n} devices shared"
            const val SANDBOXED = "Sandboxed"
            const val JOINED = "Joined {team}"
        }

        object Join {
            const val TITLE = "Join {team}"
            const val INVITED_BY = "{inviter} invited you"
            const val ACCEPT = "Join {team}"
            const val EXPIRED = "This invite has expired"
            const val USED = "This invite has already been used"
            const val LINK = "Invite link"
            const val LINK_PLACEHOLDER = "Paste an invite link"
        }

        fun fill(template: String, vararg values: Pair<String, String>): String =
            values.fold(template) { text, (key, value) -> text.replace("{$key}", value) }

        fun team(template: String, team: String): String = fill(template, "team" to team)

        /** `Step {n} of {total} · {label}` (the phones' collapsed Stepper). */
        fun progress(entry: Entry, step: Step): String? {
            val steps = stepperSteps(entry)
            val index = steps.indexOf(step)
            if (index < 0) return null
            val head = fill(PROGRESS, "n" to "${index + 1}", "total" to "${steps.size}")
            return "$head · ${stepLabel(step)}"
        }
    }

    // ── Entries and steps ──

    /** Which flow the onboarding route runs (null = none, open the team). */
    fun entry(pendingInvite: Boolean, hasTeam: Boolean, ownsTeam: Boolean, onboarded: Boolean): Entry? = when {
        pendingInvite -> Entry.Join
        !hasTeam -> Entry.First
        onboarded -> null
        ownsTeam -> Entry.First
        else -> Entry.Join
    }

    fun steps(entry: Entry): List<Step> = when (entry) {
        Entry.First -> listOf(Step.Welcome, Step.Team, Step.Board, Step.People, Step.Devices, Step.Done)
        Entry.NewTeam -> listOf(Step.Team, Step.Board, Step.People, Step.Devices, Step.Done)
        Entry.Join -> listOf(Step.Join, Step.Devices, Step.Done)
    }

    fun stepperSteps(entry: Entry): List<Step> = when (entry) {
        Entry.First, Entry.NewTeam -> listOf(Step.Team, Step.Board, Step.People, Step.Devices)
        Entry.Join -> listOf(Step.Join, Step.Devices)
    }

    val SKIPPABLE: List<Step> = listOf(Step.Board, Step.People, Step.Devices)

    fun isSkippable(step: Step): Boolean = step in SKIPPABLE

    /** The step a wizard opened on an existing team starts at. */
    fun resumeStep(entry: Entry, hasBoard: Boolean, hasPeople: Boolean, hasDevices: Boolean): Step {
        val done = mapOf(Step.Board to hasBoard, Step.People to hasPeople, Step.Devices to hasDevices)
        val all = steps(entry)
        val anchor = all.indexOf(if (entry == Entry.Join) Step.Join else Step.Team)
        return all.drop(anchor + 1).firstOrNull { it != Step.Done && done[it] != true } ?: Step.Done
    }

    // ── Team step ──

    /** The muted URL tail under the name field. */
    fun slugPreview(name: String): String =
        name.lowercase().replace(Regex("[^a-z0-9]+"), "-").trim('-').ifEmpty { "team" }

    /** Whether a new team offers the copy-from switch. */
    fun offersCopyFrom(linkedRepositories: Int, sharedDevices: Int): Boolean =
        linkedRepositories > 0 || sharedDevices > 0

    // ── People step ──

    private val EMAIL = Regex("^[^\\s@,;]+@[^\\s@,;]+\\.[^\\s@,;]+$")

    /** Typed or pasted text → new chips (lowercased, valid, unique). */
    fun parseInviteEmails(input: String, existing: List<String> = emptyList()): List<String> {
        val seen = existing.map { it.lowercase() }.toMutableSet()
        val out = mutableListOf<String>()
        for (raw in input.split(Regex("[\\s,;]+"))) {
            val email = raw.trim().lowercase()
            if (email.isEmpty() || !EMAIL.matches(email) || email in seen) continue
            seen += email
            out += email
        }
        return out
    }

    /** The primary button of a step. */
    fun primaryLabel(step: Step, count: Int): String = when (step) {
        Step.Team -> Copy.Team.CREATE
        Step.Board -> Copy.Board.CREATE
        Step.People -> when (count) {
            0 -> Copy.CONTINUE
            1 -> Copy.People.SEND_ONE
            else -> Copy.fill(Copy.People.SEND_MANY, "n" to "$count")
        }
        Step.Devices -> when (count) {
            0 -> Copy.CONTINUE
            1 -> Copy.Devices.SHARE_ONE
            else -> Copy.fill(Copy.Devices.SHARE_MANY, "n" to "$count")
        }
        else -> Copy.CONTINUE
    }

    /** The people step's buttons (`peopleNavCases`, #EXP-2973). */
    data class PeopleNav(val primary: String?, val skip: Boolean)

    /** The empty form only skips; a copied link counts as inviting, so it just continues. */
    fun peopleNav(count: Int, linkCopied: Boolean): PeopleNav =
        if (count == 0 && !linkCopied) PeopleNav(null, true) else PeopleNav(primaryLabel(Step.People, count), count > 0)

    // ── Devices step ──

    data class Device(
        val deviceId: String,
        val label: String,
        val kind: String,
        val platform: String?,
        val online: Boolean,
        val sharedTeamIds: List<String>,
        val sandbox: Boolean,
        val sandboxDecided: Boolean,
        /** The daemon's sandbox probe reads ok. */
        val sandboxReady: Boolean,
    ) {
        companion object {
            /** A synced machine as the step reads it: `sandbox_decided_at` is
             *  server-only, so "never decided" = no team shared yet and the
             *  sandbox off ([DeviceSandbox.shareNeedsConfirm]). */
            fun of(device: SteerDevice): Device = Device(
                deviceId = device.deviceId,
                label = device.deviceLabel,
                kind = device.kind,
                platform = device.platform,
                online = device.online,
                sharedTeamIds = device.sharedTeamIds,
                sandbox = device.sandbox,
                sandboxDecided = !DeviceSandbox.shareNeedsConfirm(device.sharedTeamIds, device.sandbox, shared = true),
                sandboxReady = DeviceSandbox.doctorState(device.doctor) == "ok",
            )
        }
    }

    /** One row: [badge] = a `DeviceSandbox.BADGE_*` kind, null = none. */
    data class DeviceRow(val deviceId: String, val checked: Boolean, val badge: String?)

    /** The devices step's rows (servers only: devices.setShared shares nothing
     *  else). [ticked] = the person's choice (null = the defaults: shared with
     *  this team, or with the copy-from source). */
    fun deviceRows(teamId: String, sourceTeamId: String?, devices: List<Device>, ticked: List<String>? = null): List<DeviceRow> =
        devices
            .filter { it.kind == "server" }
            .sortedWith(compareBy<Device> { !it.online }.thenBy { it.label.lowercase() })
            .map { d ->
                val checked = ticked?.contains(d.deviceId)
                    ?: (teamId in d.sharedTeamIds || (sourceTeamId != null && sourceTeamId in d.sharedTeamIds))
                val after = DeviceSandbox.afterShare(decided = d.sandboxDecided, sandbox = d.sandbox, adds = checked)
                val badge = DeviceSandbox.sandboxBadge(
                    shared = checked,
                    sandbox = after.sandbox,
                    available = DeviceSandbox.sandboxAvailable(d.platform, if (d.sandboxReady) "ok" else null),
                )
                DeviceRow(d.deviceId, checked, badge?.kind)
            }

    // ── Done step ──

    data class Result(
        val team: String,
        val board: Board? = null,
        val invites: Int = 0,
        val devices: List<SharedDevice> = emptyList(),
    ) {
        data class Board(val prefix: String, val repository: String?)
        data class SharedDevice(val label: String, val badge: String?)
    }

    data class DoneRow(val title: String, val subtitle: String?)

    /** The done step's `Set up` rows. */
    fun doneRows(entry: Entry, result: Result): List<DoneRow> = buildList {
        val c = Copy.Done
        if (entry == Entry.Join) add(DoneRow(Copy.team(c.JOINED, result.team), null))
        result.board?.let { add(DoneRow(Copy.fill(c.BOARD, "prefix" to it.prefix), it.repository)) }
        if (result.invites > 0) {
            add(DoneRow(if (result.invites == 1) c.INVITES_ONE else Copy.fill(c.INVITES_MANY, "n" to "${result.invites}"), null))
        }
        when (result.devices.size) {
            0 -> Unit
            1 -> result.devices[0].let { d ->
                add(DoneRow(Copy.fill(c.DEVICES_ONE, "device" to d.label), if (d.badge == DeviceSandbox.BADGE_SANDBOXED) c.SANDBOXED else null))
            }
            else -> add(DoneRow(Copy.fill(c.DEVICES_MANY, "n" to "${result.devices.size}"), null))
        }
    }
}
