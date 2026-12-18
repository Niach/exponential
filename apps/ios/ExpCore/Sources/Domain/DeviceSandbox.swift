import Foundation

// #EXP-2231 (packages/domain-contract/fixtures/device-sandbox.json): the
// sandbox for shared team devices. The pure rules (TS reference
// packages/domain-contract/src/device-sandbox.ts), replayed by
// DeviceSandboxFixtureTests; every string is the fixture's `copy`.

public enum DeviceSandbox {
    /// Fixture `doctorKey`: the doctor item a Linux server reports.
    public static let doctorKey = "sandbox"
    /// Fixture `maxHosts`.
    public static let maxHosts = 32
    /// The badge's and the session chip's mark (the fixture's `shield-check`).
    public static let shieldIcon = "shield-check"

    /// Fixture `copy`.
    public enum Copy {
        public static let toggle = "Sandbox"
        /// The doctor row of `doctorKey` (device-doctor.json `labels.sandbox`).
        public static let doctorLabel = "Sandbox support"
        public static let hosts = "Allowed hosts"
        public static let hostsPlaceholder = "host:port"
        public static let hostInvalid = "Use host:port on the local network"
        public static let badgeSandboxed = "Sandboxed"
        public static let badgeFullAccess = "Not sandboxed"
        public static let badgeUnavailable = "Sandbox unavailable"
        public static let sessionChip = "Sandboxed on {device}"
        public static let offTitle = "Allow full access?"
        public static let offBody = "Teammates' sessions are then not sandboxed. They get full access to this machine: your files, credentials, logins, local network and screen."
        public static let offConfirm = "Allow full access"
        public static let shareTitle = "Share with {team}?"
        public static let shareBody = "The sandbox turns on: teammates' sessions see only their own worktree, with no access to your files, logins, local network or screen."
        public static let shareConfirm = "Share"
        public static let unavailable = "{device} can't sandbox teammates' sessions. Its owner can allow full access."
        public static let computerUseOff = "Computer use is off in the sandbox"
        public static let noToken = "This login can't be used in the sandbox"
        public static let rolloutTitle = "Sandbox turned on for {device}"
        public static let rolloutBody = "Teammates' sessions on this machine now run in the sandbox."

        public static func sessionChip(device: String) -> String {
            Prompts.fill(sessionChip, ["device": device])
        }
    }

    public enum Badge: String, Sendable, Equatable, CaseIterable {
        case sandboxed, fullAccess, unavailable

        public var text: String {
            switch self {
            case .sandboxed: Copy.badgeSandboxed
            case .fullAccess: Copy.badgeFullAccess
            case .unavailable: Copy.badgeUnavailable
            }
        }
    }

    public enum Tone: String, Sendable, Equatable { case neutral, warning }

    public enum Start: String, Sendable, Equatable { case sandboxed, full, refused }

    /// Whether a session starting on a device runs in its sandbox.
    public static func isSandboxed(sandbox: Bool, treeIsOwner: Bool) -> Bool {
        sandbox && !treeIsOwner
    }

    /// `devices.setShared`: the sandbox after a share change.
    public static func afterShare(decided: Bool, sandbox: Bool, adds: Bool) -> (sandbox: Bool, decided: Bool) {
        if !adds || decided { return (sandbox, decided) }
        return (true, true)
    }

    /// `devices.setSandbox`: who may move it to `sandbox`.
    public static func mayToggle(caller: String, sandbox: Bool) -> Bool {
        if caller == "deviceOwner" { return true }
        return caller == "teamOwner" && sandbox
    }

    /// The sandbox exists on Linux, once the daemon's probe reads ok.
    public static func available(platform: String?, doctor: String?) -> Bool {
        platform == "linux" && doctor == "ok"
    }

    /// The doctor item's state in a device's report (nil = none).
    public static func doctorState(_ doctor: DeviceDoctor?) -> String? {
        doctor?.items.first { $0.key == doctorKey }?.state
    }

    /// What a start on a device does.
    public static func start(sandbox: Bool, treeIsOwner: Bool, available: Bool) -> Start {
        guard isSandboxed(sandbox: sandbox, treeIsOwner: treeIsOwner) else { return .full }
        return available ? .sandboxed : .refused
    }

    /// A sandboxed session never gets computer use.
    public static func computerUse(sandboxed: Bool, asked: Bool) -> Bool {
        !sandboxed && asked
    }

    /// The badge of a device row with its tone (nil = none: unshared).
    public static func badge(shared: Bool, sandbox: Bool, available: Bool) -> (badge: Badge, tone: Tone)? {
        guard shared else { return nil }
        guard sandbox else { return (.fullAccess, .warning) }
        return available ? (.sandboxed, .neutral) : (.unavailable, .warning)
    }

    // MARK: - Hosts

    private enum Ip: Equatable {
        case v4([Int])
        case v6([Int])
    }

    private static func parseIp(_ text: String) -> Ip? {
        let dotted = text.split(separator: ".", omittingEmptySubsequences: false)
        if dotted.count == 4, dotted.allSatisfy({ (1...3).contains($0.count) && $0.allSatisfy { $0.isASCII && $0.isNumber } }) {
            let octets = dotted.compactMap { Int($0) }
            return octets.allSatisfy { $0 <= 255 } ? .v4(octets) : nil
        }
        guard text.contains(":"), text.allSatisfy({ $0 == ":" || $0.isHexDigit }) else { return nil }
        let halves = text.components(separatedBy: "::")
        guard halves.count <= 2 else { return nil }
        let part = { (s: String) -> [String] in s.isEmpty ? [] : s.components(separatedBy: ":") }
        let left = part(halves[0])
        let right = halves.count == 2 ? part(halves[1]) : []
        let fill = halves.count == 2 ? 8 - left.count - right.count : 0
        if fill < 0 || (halves.count == 1 && left.count != 8) { return nil }
        let groups = left + Array(repeating: "0", count: fill) + right
        guard groups.count == 8, groups.allSatisfy({ !$0.isEmpty && $0.count <= 4 }) else { return nil }
        return .v6(groups.compactMap { Int($0, radix: 16) })
    }

    /// An address the owner may never open to the sandbox: loopback,
    /// unspecified, link-local / metadata, the tailnet (100.64.0.0/10),
    /// multicast.
    private static func forbidden(_ ip: Ip) -> Bool {
        switch ip {
        case let .v4(o):
            let (a, b) = (o[0], o[1])
            return a == 0 || a == 127 || (a == 169 && b == 254) || (a == 100 && b >= 64 && b < 128) || a >= 224
        case let .v6(s):
            if s[0..<7].allSatisfy({ $0 == 0 }), s[7] == 0 || s[7] == 1 { return true }
            if s[0..<5].allSatisfy({ $0 == 0 }), s[5] == 0xffff {
                return forbidden(.v4([s[6] >> 8, s[6] & 255, s[7] >> 8, s[7] & 255]))
            }
            return (s[0] & 0xffc0) == 0xfe80 || (s[0] & 0xff00) == 0xff00 || s[0] == 0xfd7a
        }
    }

    /// One `sandbox_hosts` entry: `host:port` (IPv6 in brackets), normalised,
    /// or nil when it is refused (`hostCases`).
    public static func validHost(_ entry: String) -> String? {
        let text = entry.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard let match = text.wholeMatch(of: #/(\[[0-9a-f:]+\]|[a-z0-9.\-]+):(\d{1,5})/#) else { return nil }
        guard let port = Int(match.output.2), (1...65535).contains(port) else { return nil }
        let raw = String(match.output.1)
        let bracketed = raw.hasPrefix("[")
        let host = bracketed ? String(raw.dropFirst().dropLast()) : raw
        let ip = parseIp(host)
        if bracketed {
            guard case .v6? = ip else { return nil }
        }
        if let ip { return forbidden(ip) ? nil : text }
        if host == "localhost" || host.hasSuffix(".localhost") || host.hasPrefix(".") || host.hasSuffix(".") || host.contains("..") {
            return nil
        }
        return text
    }

    /// Whether a connection from inside the sandbox to `ip:port` is one the
    /// owner allowed (`addressCases`): an entry's address or a name it
    /// resolved to at launch, never a forbidden address.
    public static func hostAllowed(ip: String, port: Int, hosts: [String], resolved: [String: [String]]) -> Bool {
        guard let parsed = parseIp(ip), !forbidden(parsed) else { return false }
        return hosts.contains { entry in
            guard let valid = validHost(entry), let colon = valid.lastIndex(of: ":") else { return false }
            guard Int(valid[valid.index(after: colon)...]) == port else { return false }
            var host = String(valid[..<colon])
            if host.hasPrefix("["), host.hasSuffix("]") { host = String(host.dropFirst().dropLast()) }
            return host == ip || (resolved[host] ?? []).contains(ip)
        }
    }

    /// The allowed hosts as stored (web `sandboxHostsFrom`): each through
    /// `validHost`, duplicates dropped, at most `maxHosts`; `refused` = an
    /// entry `validHost` turned down (shown inline, never sent).
    public static func hostsFrom(_ entries: [String]) -> (hosts: [String], refused: Bool) {
        var hosts: [String] = []
        var refused = false
        for entry in entries {
            if let host = validHost(entry) {
                if !hosts.contains(host), hosts.count < maxHosts { hosts.append(host) }
            } else {
                refused = true
            }
        }
        return (hosts, refused)
    }

    // MARK: - The Allowed hosts field

    /// The pointer the ChipInput's `values` is bound to (the host writes the
    /// stored list back, so a refused or normalised entry is rewritten).
    public static let hostsPath = "/hosts"
    public static let hostsEvent = "sandbox-hosts"
    public static let hostsId = "device-sandbox-hosts"

    /// THE ChipInput of `copy.hosts` (web `SandboxHostsField`), then the
    /// inline refusal (`copy.hostInvalid`) while one stands, as the CI
    /// runner's labels.
    public static func hostsTree(disabled: Bool, refused: Bool) -> CardJSON {
        var children: [CardJSON] = [
            .object([
                "id": .string(hostsId), "component": .string("ChipInput"),
                "props": .object([
                    "label": .string(Copy.hosts), "name": .string(hostsId),
                    "values": .object(["@path": .string(hostsPath)]),
                    "placeholder": .string(Copy.hostsPlaceholder),
                    "max": .number(Double(maxHosts)), "disabled": .bool(disabled),
                ]),
                "on": .object(["change": .object(["event": .object(["name": .string(hostsEvent)])])]),
            ]),
        ]
        if refused {
            children.append(.object([
                "id": .string("device-sandbox-hosts-error"), "component": .string("Text"),
                "props": .object(["text": .string(Copy.hostInvalid), "variant": .string("caption"), "tone": .string("danger")]),
            ]))
        }
        return .object([
            "id": .string("device-sandbox-hosts-field"), "component": .string("Stack"),
            "props": .object(["direction": .string("vertical"), "gap": .string("xs")]),
            "children": .array(children),
        ])
    }

    /// The field's `change` payload as stored (`hostsFrom`); nil = not a
    /// values change.
    public static func hostsAfter(event: String, payload: [String: CardJSON]?) -> (hosts: [String], refused: Bool)? {
        guard event == hostsEvent, case let .array(values)? = payload?["values"] else { return nil }
        return hostsFrom(values.map { value in
            if case let .string(text) = value { return text }
            return value.compactString
        })
    }

    // MARK: - Confirms

    /// `copy.off*`: Cancel (focused) + the destructive Allow full access.
    public static func offPrompt() -> PromptCopy {
        PromptCopy(
            title: Copy.offTitle, body: Copy.offBody,
            actions: [PromptAction(id: "cancel", label: "Cancel", role: .cancel), PromptAction(id: "off", label: Copy.offConfirm, role: .destructive)],
            focus: "cancel"
        )
    }

    /// `copy.share*` ({team}): Cancel + Share (focused).
    public static func sharePrompt(team: String) -> PromptCopy {
        PromptCopy(
            title: Prompts.fill(Copy.shareTitle, ["team": team]), body: Copy.shareBody,
            actions: [PromptAction(id: "cancel", label: "Cancel", role: .cancel), PromptAction(id: "share", label: Copy.shareConfirm, role: .primary)],
            focus: "share"
        )
    }

    /// `devices.setShared` adding a team asks first while nobody ever decided
    /// the sandbox (web `shareNeedsSandboxConfirm`): `sandbox_decided_at` is
    /// server-only, so "never decided" reads as no team shared yet AND the
    /// sandbox off.
    public static func shareNeedsConfirm(sharedTeamIds: [String], sandbox: Bool, shared: Bool) -> Bool {
        shared && sharedTeamIds.isEmpty && !sandbox
    }
}

public extension SteerDevice {
    /// #EXP-2231: THE badge of this device's card / row (nil = unshared). A
    /// teammate's row is shared by definition.
    var sandboxBadge: (badge: DeviceSandbox.Badge, tone: DeviceSandbox.Tone)? {
        DeviceSandbox.badge(
            shared: !sharedTeamIds.isEmpty || owner != nil,
            sandbox: sandbox,
            available: DeviceSandbox.available(platform: platform, doctor: DeviceSandbox.doctorState(doctor))
        )
    }
}
