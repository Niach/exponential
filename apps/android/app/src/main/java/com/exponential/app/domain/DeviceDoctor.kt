package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject

// EXP-1196/1218/1219: THE device readiness block. A device builds `doctor`
// (desktop/CLI `coding::device_doctor`) and reports it on register +
// heartbeat; the server syncs it in the nullable `devices.doctor` jsonb.
// Every client renders the SAME block from it — the spec, labels, states,
// actions and cases live in `packages/domain-contract/fixtures/device-doctor.json`
// (locked by DeviceDoctorTest). The device writes `detail`; clients never
// compose it.

/** One reported check. [state] stays a raw string: an unknown one is kept, not dropped. */
data class DeviceDoctorItem(
    val key: String,
    val group: String,
    val parent: String? = null,
    /** EXP-1375: the row's own label (a kept worktree), over [DeviceReadiness.LABELS]. */
    val label: String? = null,
    val state: String,
    val detail: String? = null,
    val action: String? = null,
)

data class DeviceDoctor(
    val checkedAt: String? = null,
    val items: List<DeviceDoctorItem> = emptyList(),
    /**
     * NEW-59: the device's displays in the OS's order (`work-screen.json`);
     * null = not reported (an older build, the CLI daemon without a display).
     */
    val displays: List<WorkScreenDisplay>? = null,
    /** NEW-57: `doctor.desktopAudio` (`meeting.json`); absent = capability none, no apps. */
    val desktopAudio: DesktopAudioDoctor = DesktopAudioDoctor(),
    /** #EXP-2582: `doctor.lanes`, the device's job queue; null = no queue
     *  (or unreadable), which draws no Lanes section. */
    val lanes: List<DeviceLaneEntry>? = null,
)

/** One `doctor.lanes` entry (device-doctor.json, devices-list.json `lanes`). */
data class DeviceLaneEntry(
    val laneClass: String,
    /** `running` | `waiting` | `free`, raw. */
    val state: String,
    val owner: String? = null,
    val sessionId: String? = null,
    val since: String? = null,
    val place: Int? = null,
) {
    companion object {
        const val RUNNING = "running"
        const val WAITING = "waiting"
        const val FREE = "free"
    }
}

private val doctorJson = Json { ignoreUnknownKeys = true }

private fun JsonObject.str(name: String): String? =
    (this[name] as? JsonPrimitive)?.takeIf { it.isString }?.content

/**
 * The stored `doctor` jsonb text → the model, LENIENTLY: null/bad = null (an
 * older build, which renders no block), and one malformed item (no key, no
 * group, no state) drops that item, never the whole blob.
 */
fun parseDeviceDoctor(raw: String?): DeviceDoctor? {
    if (raw.isNullOrBlank()) return null
    val obj = runCatching { doctorJson.parseToJsonElement(raw).jsonObject }.getOrNull()
        ?: return null
    val items = runCatching { obj["items"]?.jsonArray }.getOrNull().orEmpty().mapNotNull { el ->
        val item = el as? JsonObject ?: return@mapNotNull null
        DeviceDoctorItem(
            key = item.str("key") ?: return@mapNotNull null,
            group = item.str("group") ?: return@mapNotNull null,
            parent = item.str("parent"),
            label = item.str("label")?.takeIf { it.isNotEmpty() },
            state = item.str("state") ?: return@mapNotNull null,
            detail = item.str("detail"),
            action = item.str("action"),
        )
    }
    return DeviceDoctor(checkedAt = obj.str("checkedAt"), items = items, displays = parseDisplays(obj), desktopAudio = parseDesktopAudio(obj), lanes = parseLanes(obj))
}

/** `doctor.desktopAudio`, leniently: absent/bad = none + no apps, a malformed app drops alone. */
private fun parseDesktopAudio(obj: JsonObject): DesktopAudioDoctor {
    val block = obj["desktopAudio"] as? JsonObject ?: return DesktopAudioDoctor()
    val apps = runCatching { block["apps"]?.jsonArray }.getOrNull().orEmpty().mapNotNull { el ->
        val app = el as? JsonObject ?: return@mapNotNull null
        AudioApp(id = app.str("id") ?: return@mapNotNull null, name = app.str("name") ?: return@mapNotNull null)
    }
    return DesktopAudioDoctor(capability = Meeting.Capability.of(block.str("capability")), apps = apps)
}

private fun JsonObject.int(name: String): Int? =
    (this[name] as? JsonPrimitive)?.takeIf { !it.isString }?.content?.toIntOrNull()

/** `doctor.displays`, leniently: absent/bad = null, a malformed entry (one
 *  without an `id` included, #FEED-161) drops alone. */
private fun parseDisplays(obj: JsonObject): List<WorkScreenDisplay>? {
    val array = runCatching { obj["displays"]?.jsonArray }.getOrNull() ?: return null
    return array.mapNotNull { el ->
        val display = el as? JsonObject ?: return@mapNotNull null
        WorkScreenDisplay(
            id = display.str("id")?.takeIf { it.isNotEmpty() } ?: return@mapNotNull null,
            number = display.int("number") ?: return@mapNotNull null,
            width = display.int("width") ?: return@mapNotNull null,
            height = display.int("height") ?: return@mapNotNull null,
            primary = (display["primary"] as? JsonPrimitive)?.content == "true",
        )
    }
}

/** `doctor.lanes`, leniently like `displays`: absent/not an array = null,
 *  a malformed entry (no class or state) drops alone. */
internal fun parseLanes(obj: JsonObject): List<DeviceLaneEntry>? {
    val array = runCatching { obj["lanes"]?.jsonArray }.getOrNull() ?: return null
    return array.mapNotNull { el ->
        val entry = el as? JsonObject ?: return@mapNotNull null
        DeviceLaneEntry(
            laneClass = entry.str("class")?.takeIf { it.isNotEmpty() } ?: return@mapNotNull null,
            state = entry.str("state")?.takeIf { it.isNotEmpty() } ?: return@mapNotNull null,
            owner = entry.str("owner"),
            sessionId = entry.str("sessionId"),
            since = entry.str("since"),
            place = entry.int("place"),
        )
    }
}

/** The fixture's `glyph` vocabulary; [None] = the computer_use switch row. */
enum class DoctorGlyph { Check, Alert, Dash, X, None }

/** The fixture's `tone` vocabulary. */
enum class DoctorTone { Success, Warning, Muted, Destructive }

/** One rendered row of the block. */
data class DoctorRow(
    val key: String,
    val label: String,
    /** The device-written detail; on the switch row only the device's reason
     *  while it cannot drive (#EXP-1899: the row's second line). */
    val detail: String?,
    val state: String,
    val glyph: DoctorGlyph,
    val tone: DoctorTone,
    /** A permission row under its parent (rendered indented). */
    val indented: Boolean,
    /** The `computer_use` item: label + switch, no glyph, no detail. */
    val isSwitch: Boolean = false,
    val switchOn: Boolean = false,
    /** The OFFERED action (null when none, or not offered remotely). */
    val action: String? = null,
    val actionLabel: String? = null,
    /** The ONE filled pill of the block. */
    val primary: Boolean = false,
)

data class DoctorGroup(
    val key: String,
    val label: String,
    /** `optional` on the agent, computer-use and voice groups; null on Required. */
    val tag: String?,
    val rows: List<DoctorRow>,
)

object DeviceReadiness {

    const val GROUP_REQUIRED = "required"
    const val GROUP_AGENTS = "agents"
    const val GROUP_COMPUTER_USE = "computer_use"
    /** NEW-78: the voice device's microphone row. */
    const val GROUP_VOICE = "voice"
    /** EXP-1375: free disk + the worktrees the cleanup kept. */
    const val GROUP_STORAGE = "storage"
    const val KEY_DISK = "disk"

    const val KEY_GIT = "git"
    const val KEY_COMPUTER_USE = "computer_use"

    const val STATE_OK = "ok"
    const val STATE_ACTION = "action"
    const val STATE_MISSING = "missing"
    const val STATE_OFF = "off"
    const val STATE_ERROR = "error"

    const val ACTION_INSTALL = "install"
    const val ACTION_UPDATE = "update"
    const val ACTION_SIGN_IN = "sign_in"
    const val ACTION_GRANT = "grant"

    /** Fixture `groups`, in block order. */
    val GROUPS: List<Triple<String, String, String?>> = listOf(
        Triple(GROUP_REQUIRED, "Required", null),
        Triple(GROUP_AGENTS, "Coding agents", "optional"),
        Triple(GROUP_COMPUTER_USE, "Computer use", "optional"),
        Triple(GROUP_VOICE, "Voice", "optional"),
        Triple(GROUP_STORAGE, "Storage", null),
        // #EXP-2746 (phone-runner.json `doctor`): a phone's own item.
        Triple("phone", "This phone", null),
    )

    /** Fixture `labels`. */
    val LABELS: Map<String, String> = mapOf(
        "git" to "Git",
        "claude" to "Claude Code",
        "codex" to "Codex",
        "computer_use" to "Computer use",
        "screen_recording" to "Screen Recording",
        "accessibility" to "Accessibility",
        "microphone" to "Microphone",
        "speech" to "Speech",
        "wake" to "Wake word",
        "disk" to "Disk",
        "member_space" to "Members' Assistants",
        "sandbox" to DeviceSandbox.Copy.DOCTOR_LABEL,
        "local" to "On-device model",
    )

    /** Fixture `actions`: label + whether ANOTHER device may run it. */
    data class Action(val label: String, val remote: Boolean)

    val ACTIONS: Map<String, Action> = mapOf(
        ACTION_INSTALL to Action("Install", remote = false),
        ACTION_UPDATE to Action("Update", remote = true),
        ACTION_SIGN_IN to Action("Sign in", remote = true),
        ACTION_GRANT to Action("Open System Settings", remote = false),
    )

    /** Fixture `copy.unavailable`: the switch row's second line while the
     *  machine cannot drive and gave no reason of its own (#EXP-1899). */
    const val UNAVAILABLE = "Not available here"

    /** Fixture `copy`: the duplicate sign-in toast. */
    fun alreadyAdded(email: String): String = AgentAccountsRows.alreadyAddedToast(email)

    fun label(key: String): String = LABELS[key] ?: key

    /** A row's label: its own (EXP-1375: a kept worktree), else [label]. */
    fun label(item: DeviceDoctorItem): String = item.label ?: label(item.key)

    /** Fixture `states`; an unknown state reads as the muted dash. */
    fun glyphAndTone(state: String): Pair<DoctorGlyph, DoctorTone> = when (state) {
        STATE_OK -> DoctorGlyph.Check to DoctorTone.Success
        STATE_ACTION -> DoctorGlyph.Alert to DoctorTone.Warning
        STATE_ERROR -> DoctorGlyph.X to DoctorTone.Destructive
        else -> DoctorGlyph.Dash to DoctorTone.Muted
    }

    private fun needsAttention(state: String) = state == STATE_ACTION || state == STATE_ERROR

    /** An action is offered on the device itself always, elsewhere only when `remote`. */
    private fun offered(action: String?, remote: Boolean): String? {
        val spec = action?.let(ACTIONS::get) ?: return null
        return action.takeIf { !remote || spec.remote }
    }

    /**
     * The block's groups for [doctor]. [remote] = rendered for ANOTHER device
     * (a phone is always remote). [computerUseOn] overrides the switch row's
     * state with the LOCAL launch-defaults value (the switch writes
     * `launch_defaults.computerUse`; the doctor follows on the next heartbeat);
     * null = read it off the doctor (`off` = off, anything else = on).
     */
    fun groups(
        doctor: DeviceDoctor,
        remote: Boolean,
        computerUseOn: Boolean? = null,
    ): List<DoctorGroup> {
        val stateOf = doctor.items.associate { it.key to it.state }
        fun effectiveState(item: DeviceDoctorItem): String =
            if (item.key == KEY_COMPUTER_USE && computerUseOn == false) STATE_OFF else item.state

        val visible = doctor.items.filter { item ->
            val parent = item.parent ?: return@filter true
            val parentItem = doctor.items.firstOrNull { it.key == parent }
            val parentState = parentItem?.let(::effectiveState) ?: stateOf[parent]
            parentState != STATE_OFF
        }

        // Block order: the fixture's groups first, any group this build does
        // not know after them, each in first-seen order.
        val known = GROUPS.map { it.first }
        val extra = visible.map { it.group }.distinct().filter { it !in known }
        val ordered = GROUPS + extra.map { Triple(it, it, null) }

        var primaryTaken = false
        return ordered.mapNotNull { (groupKey, groupLabel, tag) ->
            val rows = visible.filter { it.group == groupKey }.map { item ->
                val state = effectiveState(item)
                if (item.key == KEY_COMPUTER_USE) {
                    DoctorRow(
                        key = item.key,
                        label = label(item.key),
                        detail = if (state == STATE_MISSING) item.detail ?: UNAVAILABLE else null,
                        state = state,
                        glyph = DoctorGlyph.None,
                        tone = DoctorTone.Muted,
                        indented = false,
                        isSwitch = true,
                        switchOn = computerUseOn ?: (state != STATE_OFF),
                    )
                } else {
                    val (glyph, tone) = glyphAndTone(state)
                    val action = offered(item.action, remote)
                    // The primary pill = the first action/error row's offered
                    // action, in block order.
                    val primary = !primaryTaken && action != null && needsAttention(state)
                    if (primary) primaryTaken = true
                    DoctorRow(
                        key = item.key,
                        label = label(item),
                        detail = item.detail,
                        state = state,
                        glyph = glyph,
                        tone = tone,
                        indented = item.parent != null,
                        action = action,
                        actionLabel = action?.let { ACTIONS[it]?.label },
                        primary = primary,
                    )
                }
            }
            rows.takeIf { it.isNotEmpty() }?.let { DoctorGroup(groupKey, groupLabel, tag, it) }
        }
    }

    /**
     * The agents the doctor says can run: agent items whose state is `ok`,
     * and none at all while a REQUIRED item (Git) is not ok.
     */
    fun runnableAgents(doctor: DeviceDoctor): List<String> {
        if (doctor.items.any { it.group == GROUP_REQUIRED && it.state != STATE_OK }) return emptyList()
        return doctor.items.filter { it.group == GROUP_AGENTS && it.state == STATE_OK }.map { it.key }
    }

    /**
     * The composer's single row: for the picked [agent] on this device, the
     * Git row when Git is the failure, else that agent's row when it cannot
     * run; null when nothing is wrong (or the doctor does not know the agent).
     * Same row, same action — and, being alone, its pill is the primary one.
     */
    fun failingRow(
        doctor: DeviceDoctor,
        agent: String,
        remote: Boolean = true,
    ): DoctorRow? {
        val git = doctor.items.firstOrNull { it.key == KEY_GIT }
        val item = git?.takeIf { it.state != STATE_OK }
            ?: doctor.items.firstOrNull { it.key == agent && it.group == GROUP_AGENTS }
                ?.takeIf { it.state != STATE_OK }
            ?: return null
        return singleRow(item, remote)
    }

    /**
     * EXP-1375: the composer's row when NOTHING blocks the start but the
     * device is low on disk (its `disk` row is `action`): a warning with no
     * pill; the start stays enabled. Null otherwise.
     */
    fun warningRow(doctor: DeviceDoctor, remote: Boolean = true): DoctorRow? {
        val disk = doctor.items.firstOrNull { it.key == KEY_DISK }
            ?.takeIf { it.state == STATE_ACTION } ?: return null
        return singleRow(disk, remote)
    }

    /**
     * The rows that need attention (`action`/`error`), each standalone — the
     * own-device list's caption, in block order. Switch rows never qualify,
     * nor optional `missing`/`off` ones (grey, never a problem).
     */
    fun attentionRows(doctor: DeviceDoctor, remote: Boolean = true): List<DoctorRow> =
        groups(doctor, remote).flatMap { it.rows }
            .filter { !it.isSwitch && needsAttention(it.state) }

    private fun singleRow(item: DeviceDoctorItem, remote: Boolean): DoctorRow {
        val (glyph, tone) = glyphAndTone(item.state)
        val action = offered(item.action, remote)
        return DoctorRow(
            key = item.key,
            label = label(item),
            detail = item.detail,
            state = item.state,
            glyph = glyph,
            tone = tone,
            indented = false,
            action = action,
            actionLabel = action?.let { ACTIONS[it]?.label },
            primary = action != null,
        )
    }
}
