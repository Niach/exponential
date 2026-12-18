package com.exponential.app.domain

import com.exponential.app.data.api.SteerDevice

/**
 * #EXP-2231 (packages/domain-contract/fixtures/device-sandbox.json, THE spec;
 * TS reference `device-sandbox.ts`): the sandbox for shared team devices. The
 * pure rules, replayed by `DeviceSandboxTest` (`sandboxedCases`,
 * `firstShareCases`, `toggleCases`, `hostCases`, `addressCases`,
 * `availableCases`, `startCases`, `computerUseCases`, `badgeCases`).
 */
object DeviceSandbox {
    const val DOCTOR_KEY = "sandbox"
    const val DOCTOR_GROUP = "storage"
    const val MAX_HOSTS = 32

    /** The fixture's `copy`, byte-identical ×4. */
    object Copy {
        const val TOGGLE = "Sandbox"
        /** The doctor row's label (never the switch's). */
        const val DOCTOR_LABEL = "Sandbox support"
        const val HOSTS = "Allowed hosts"
        const val HOSTS_PLACEHOLDER = "host:port"
        const val HOST_INVALID = "Use host:port on the local network"
        const val BADGE_SANDBOXED = "Sandboxed"
        const val BADGE_FULL_ACCESS = "Not sandboxed"
        const val BADGE_UNAVAILABLE = "Sandbox unavailable"
        const val SESSION_CHIP = "Sandboxed on {device}"
        const val OFF_TITLE = "Allow full access?"
        const val OFF_BODY = "Teammates' sessions are then not sandboxed. They get full access to this machine: your files, credentials, logins, local network and screen."
        const val OFF_CONFIRM = "Allow full access"
        const val SHARE_TITLE = "Share with {team}?"
        const val SHARE_BODY = "The sandbox turns on: teammates' sessions see only their own worktree, with no access to your files, logins, local network or screen."
        const val SHARE_CONFIRM = "Share"
        const val UNAVAILABLE = "{device} can't sandbox teammates' sessions. Its owner can allow full access."
        const val COMPUTER_USE_OFF = "Computer use is off in the sandbox"
        const val NO_TOKEN = "This login can't be used in the sandbox"
        const val ROLLOUT_TITLE = "Sandbox turned on for {device}"
        const val ROLLOUT_BODY = "Teammates' sessions on this machine now run in the sandbox."
    }

    const val BADGE_SANDBOXED = "sandboxed"
    const val BADGE_FULL_ACCESS = "fullAccess"
    const val BADGE_UNAVAILABLE = "unavailable"

    /** THE badge of a device row: its kind (`badgeCases.expected`) and tone. */
    data class Badge(val kind: String, val warning: Boolean) {
        val tone: String get() = if (warning) "warning" else "neutral"
        val text: String
            get() = when (kind) {
                BADGE_SANDBOXED -> Copy.BADGE_SANDBOXED
                BADGE_FULL_ACCESS -> Copy.BADGE_FULL_ACCESS
                else -> Copy.BADGE_UNAVAILABLE
            }
    }

    /** Whether a session starting on a device runs in its sandbox. */
    fun isSandboxed(sandbox: Boolean, treeIsOwner: Boolean): Boolean = sandbox && !treeIsOwner

    data class ShareState(val sandbox: Boolean, val decided: Boolean)

    /** `devices.setShared`: the sandbox after a share change. */
    fun afterShare(decided: Boolean, sandbox: Boolean, adds: Boolean): ShareState =
        if (!adds || decided) ShareState(sandbox, decided) else ShareState(sandbox = true, decided = true)

    /** `devices.setSandbox`: who may move it to [sandbox]. */
    fun mayToggleSandbox(caller: String, sandbox: Boolean): Boolean =
        caller == "deviceOwner" || (caller == "teamOwner" && sandbox)

    /** The sandbox exists on Linux, once the daemon's probe reads ok. */
    fun sandboxAvailable(platform: String?, doctor: String?): Boolean = platform == "linux" && doctor == "ok"

    /** The doctor item's state in a device's report (null = none). */
    fun doctorState(doctor: DeviceDoctor?): String? = doctor?.items?.firstOrNull { it.key == DOCTOR_KEY }?.state

    /** What a start on a device does: `sandboxed`, `full` or `refused`. */
    fun sandboxStart(sandbox: Boolean, treeIsOwner: Boolean, available: Boolean): String = when {
        !isSandboxed(sandbox, treeIsOwner) -> "full"
        available -> "sandboxed"
        else -> "refused"
    }

    /** A sandboxed session never gets computer use. */
    fun sandboxComputerUse(sandboxed: Boolean, asked: Boolean): Boolean = !sandboxed && asked

    /** The badge of a device row (null = none). */
    fun sandboxBadge(shared: Boolean, sandbox: Boolean, available: Boolean): Badge? = when {
        !shared -> null
        !sandbox -> Badge(BADGE_FULL_ACCESS, warning = true)
        available -> Badge(BADGE_SANDBOXED, warning = false)
        else -> Badge(BADGE_UNAVAILABLE, warning = true)
    }

    /** THE badge of one device row: a teammate's row ([SteerDevice.owner])
     *  is shared by definition. */
    fun badge(device: SteerDevice): Badge? = sandboxBadge(
        shared = device.sharedTeamIds.isNotEmpty() || device.owner != null,
        sandbox = device.sandbox,
        available = sandboxAvailable(device.platform, doctorState(device.doctor)),
    )

    /** The session header's chip text ({device} = the device label). */
    fun sessionChip(device: String?): String = Copy.SESSION_CHIP.replace("{device}", device.orEmpty())

    /** `devices.setShared` adding a team asks first while nobody ever decided
     *  the sandbox. `sandbox_decided_at` is server-only, so the client reads
     *  "never decided" as no team shared yet AND the sandbox off (web
     *  `shareNeedsSandboxConfirm`). */
    fun shareNeedsConfirm(sharedTeamIds: List<String>, sandbox: Boolean, shared: Boolean): Boolean =
        shared && sharedTeamIds.isEmpty() && !sandbox

    const val ACTION_OFF = "off"
    const val ACTION_SHARE = "share"

    /** The off confirm (`copy.off*`): Cancel (focused) · Allow full access (destructive). */
    fun offPrompt(): Prompts.Prompt = Prompts.Prompt(
        title = Copy.OFF_TITLE,
        body = Copy.OFF_BODY,
        actions = listOf(
            Prompts.Action("cancel", "Cancel", Prompts.Role.Cancel),
            Prompts.Action(ACTION_OFF, Copy.OFF_CONFIRM, Prompts.Role.Destructive),
        ),
        focus = "cancel",
    )

    /** The first-share confirm (`copy.share*`, {team}): Cancel · Share (primary). */
    fun sharePrompt(team: String): Prompts.Prompt = Prompts.Prompt(
        title = Copy.SHARE_TITLE.replace("{team}", team),
        body = Copy.SHARE_BODY,
        actions = listOf(
            Prompts.Action("cancel", "Cancel", Prompts.Role.Cancel),
            Prompts.Action(ACTION_SHARE, Copy.SHARE_CONFIRM, Prompts.Role.Primary),
        ),
        focus = ACTION_SHARE,
    )

    /** The allowed hosts as stored: each through [validHost], duplicates
     *  dropped, at most [MAX_HOSTS]; [refused] = an entry [validHost] turned
     *  down (shown inline, never sent). */
    data class Hosts(val hosts: List<String>, val refused: Boolean)

    fun hostsFrom(entries: List<String>): Hosts {
        val hosts = mutableListOf<String>()
        var refused = false
        for (entry in entries) {
            val host = validHost(entry)
            if (host == null) refused = true
            else if (host !in hosts && hosts.size < MAX_HOSTS) hosts += host
        }
        return Hosts(hosts, refused)
    }

    private sealed interface Ip {
        data class V4(val octets: List<Int>) : Ip
        data class V6(val segments: List<Int>) : Ip
    }

    private val V4 = Regex("""^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$""")
    private val HEX = Regex("^[0-9a-fA-F:]+$")
    private val ENTRY = Regex("""^(\[[0-9a-f:]+\]|[a-z0-9.-]+):(\d{1,5})$""")

    private fun parseIp(text: String): Ip? {
        V4.matchEntire(text)?.let { match ->
            val octets = match.groupValues.drop(1).map(String::toInt)
            return if (octets.all { it <= 255 }) Ip.V4(octets) else null
        }
        if (':' !in text || !HEX.matches(text)) return null
        val halves = text.split("::")
        if (halves.size > 2) return null
        val head = halves[0]
        val tail = halves.getOrNull(1)
        fun part(s: String?): List<String> = if (s.isNullOrEmpty()) emptyList() else s.split(":")
        val left = part(head)
        val right = part(tail)
        val fill = if (tail == null) 0 else 8 - left.size - right.size
        if (fill < 0 || (tail == null && left.size != 8)) return null
        val groups = left + List(fill) { "0" } + right
        if (groups.size != 8 || groups.any { it.isEmpty() || it.length > 4 }) return null
        return Ip.V6(groups.map { it.toInt(16) })
    }

    /** An address the owner may never open to the sandbox: loopback,
     *  unspecified, link-local / metadata, the tailnet (100.64.0.0/10),
     *  multicast. */
    private fun forbidden(ip: Ip): Boolean = when (ip) {
        is Ip.V4 -> {
            val (a, b) = ip.octets
            a == 0 || a == 127 || (a == 169 && b == 254) || (a == 100 && b in 64 until 128) || a >= 224
        }
        is Ip.V6 -> {
            val s = ip.segments
            when {
                s.take(7).all { it == 0 } && (s[7] == 0 || s[7] == 1) -> true
                s.take(5).all { it == 0 } && s[5] == 0xffff ->
                    forbidden(Ip.V4(listOf(s[6] shr 8, s[6] and 255, s[7] shr 8, s[7] and 255)))
                else -> (s[0] and 0xffc0) == 0xfe80 || (s[0] and 0xff00) == 0xff00 || s[0] == 0xfd7a
            }
        }
    }

    /** One `sandbox_hosts` entry: `host:port` (IPv6 in brackets), normalised,
     *  or null when it is refused. */
    fun validHost(entry: String): String? {
        val text = entry.trim().lowercase()
        val match = ENTRY.matchEntire(text) ?: return null
        val port = match.groupValues[2].toInt()
        if (port < 1 || port > 65535) return null
        val bracketed = match.groupValues[1].startsWith("[")
        val host = match.groupValues[1].let { if (bracketed) it.substring(1, it.length - 1) else it }
        val ip = parseIp(host)
        if (bracketed && ip !is Ip.V6) return null
        if (ip != null) return if (forbidden(ip)) null else text
        if (host == "localhost" || host.endsWith(".localhost") || host.startsWith(".") || host.endsWith(".") || ".." in host) return null
        return text
    }

    /** Whether a connection from inside the sandbox to [ip]:[port] is one the
     *  owner allowed: an entry's address or a name it resolved to at launch,
     *  never a forbidden address. */
    fun hostAllowed(ip: String, port: Int, hosts: List<String>, resolved: Map<String, List<String>>): Boolean {
        val parsed = parseIp(ip) ?: return false
        if (forbidden(parsed)) return false
        return hosts.any { entry ->
            val valid = validHost(entry) ?: return@any false
            val at = valid.lastIndexOf(':')
            if (valid.substring(at + 1).toInt() != port) return@any false
            val host = valid.substring(0, at).removePrefix("[").removeSuffix("]")
            host == ip || resolved[host].orEmpty().contains(ip)
        }
    }
}
