import Foundation

// #EXP-2248 (packages/domain-contract/fixtures/device-models.json): THE
// Models block of a device: which local models the machine holds, their
// size, state and the owner's actions. The pure view (TS reference
// packages/domain-contract/src/device-models.ts), replayed byte-for-byte by
// DeviceModelsTests over the fixture's `cases`; every string is the
// fixture's `copy`. `tree` builds the genUI section a phone draws inside a
// device's settings, after the CI runner section.

public enum DeviceModels {
    /// Fixture `cap`: the device cap a build advertises once it runs the
    /// model commands.
    public static let cap = "models"

    /// Fixture `commands`: `device_commands.kind` per remote action.
    public static let commands: [String: String] = [
        "download": "model_download",
        "retry": "model_retry",
        "remove": "model_remove",
        "activate": "model_activate",
    ]

    public struct Kind: Equatable, Sendable {
        public let kind: String
        public let icon: String
        public let tone: String
        public let managed: Bool
    }

    /// Fixture `kinds`, in order.
    public static let kinds: [Kind] = [
        Kind(kind: "voice", icon: "audio-lines", tone: "primary", managed: true),
        Kind(kind: "ui", icon: "sparkles", tone: "info", managed: false),
        Kind(kind: "llm", icon: "brain", tone: "warning", managed: false),
        Kind(kind: "runtime", icon: "package", tone: "neutral", managed: true),
    ]

    /// Fixture `roleIcons`.
    public static let roleIcons: [String: String] = [
        "stt": "mic", "vad": "voice-level", "tts": "volume-2", "wake": "ear",
        "runtime": "package", "ui": "layout-grid", "llm": "cpu", "voice": "audio-lines",
        "uiRuntime": "package",
    ]

    public struct ActionCopy: Equatable, Sendable {
        public let label: String
        public let icon: String
        public let destructive: Bool
    }

    /// Fixture `actions`.
    public static let actions: [String: ActionCopy] = [
        "download": ActionCopy(label: "Download", icon: "download", destructive: false),
        "retry": ActionCopy(label: "Retry", icon: "refresh-cw", destructive: false),
        "activate": ActionCopy(label: "Make active", icon: "check", destructive: false),
        "reveal": ActionCopy(label: "Show in folder", icon: "folder-open", destructive: false),
        "remove": ActionCopy(label: "Remove", icon: "trash-2", destructive: true),
    ]

    /// Fixture `copy`.
    public enum Copy {
        public static let title = "Models"
        public static let reveal = "Open folder"
        public static let used = "{size} of models"
        public static let ram = "{gb} GB RAM"
        public static let needsGpu = "GPU {gb} GB"
        public static let needsRam = "RAM {gb} GB"
        public static let progress = "{received} of {total}"
        public static let failed = "Download failed"
        public static let failedUnknown = "The download stopped. Retry starts it again."
        public static let removeConfirm = "Remove {name}? It downloads again when you need it."
        /// #EXP-2302: a peer row's subtitle tail ({device} = the source's label).
        public static let onPeer = "on {device}"
        public static let groups: [String: String] = [
            "voice": "Voice", "ui": "UI generation", "llm": "Local LLM", "runtime": "Runtimes",
        ]
        public static let roles: [String: String] = [
            "stt": "Speech to text", "vad": "Voice activity", "tts": "Speech", "wake": "Wake word", "runtime": "Speech runtime",
            "uiRuntime": "UI generation runtime",
        ]
        public static let badges: [String: String] = [
            "active": "Active", "installed": "Installed", "bundled": "Bundled", "queued": "Waiting",
            "absent": "Not downloaded", "unsupported": "Not on this device", "unsupportedGpu": "Needs a GPU", "unknown": "Unknown",
        ]
        public static let notices: [String: Notice] = [
            "update": Notice(type: "warning", title: "Update {device}", message: "Its app is too old to manage models from here."),
            "offline": Notice(type: "info", title: "{device} is offline", message: "This is what it last reported."),
        ]

        public static func removeConfirm(name: String) -> String {
            removeConfirm.replacingOccurrences(of: "{name}", with: name)
        }
    }

    /// Fixture `testIds`.
    public enum TestIds {
        public static let section = "device-models"
        public static func row(_ id: String) -> String { "device-model-\(id)" }
        public static func menu(_ id: String) -> String { "device-model-menu-\(id)" }
        public static func button(_ id: String) -> String { "device-model-button-\(id)" }
    }

    // MARK: - The report (`devices.models`)

    public struct Needs: Codable, Equatable, Sendable {
        public var vramMb: Int?
        public var ramMb: Int?
        public init(vramMb: Int? = nil, ramMb: Int? = nil) {
            self.vramMb = vramMb
            self.ramMb = ramMb
        }
    }

    /// One model as the device reports it (`devices.models.items[]`); an
    /// unknown `kind` is skipped, an unknown `state` reads `badges.unknown`.
    public struct Item: Codable, Equatable, Sendable {
        public var id: String
        public var kind: String
        public var role: String
        public var name: String
        public var version: String?
        public var quant: String?
        public var bytes: Int
        public var state: String
        public var received: Int?
        public var error: String?
        public var active: Bool?
        public var needs: Needs?
        /// #EXP-2302: an imported `ui` model's manifest hash (peer rows need it).
        public var sha256: String?

        public init(
            id: String, kind: String, role: String, name: String, version: String? = nil, quant: String? = nil,
            bytes: Int, state: String, received: Int? = nil, error: String? = nil, active: Bool? = nil, needs: Needs? = nil,
            sha256: String? = nil
        ) {
            self.id = id
            self.kind = kind
            self.role = role
            self.name = name
            self.version = version
            self.quant = quant
            self.bytes = bytes
            self.state = state
            self.received = received
            self.error = error
            self.active = active
            self.needs = needs
            self.sha256 = sha256
        }
    }

    /// #EXP-2302: where a peer row pulls from (one of the owner's other devices).
    public struct Source: Equatable, Sendable {
        public let deviceId: String
        public let device: String
        public init(deviceId: String, device: String) {
            self.deviceId = deviceId
            self.device = device
        }
    }

    /// #EXP-2302: one of the viewer's OTHER devices of the same owner.
    public struct Peer: Equatable, Sendable {
        public var deviceId: String
        public var device: String
        public var online: Bool
        public var models: Report?
        public init(deviceId: String, device: String, online: Bool, models: Report?) {
            self.deviceId = deviceId
            self.device = device
            self.online = online
            self.models = models
        }
    }

    /// A report item, or a peer row (state `absent` + its `source`).
    public struct Entry: Equatable, Sendable {
        public var item: Item
        public var source: Source?
        public var sourceOnline: Bool = false
    }

    public struct Hardware: Codable, Equatable, Sendable {
        public var gpu: String?
        public var vramMb: Int?
        public var ramMb: Int?
        public init(gpu: String? = nil, vramMb: Int? = nil, ramMb: Int? = nil) {
            self.gpu = gpu
            self.vramMb = vramMb
            self.ramMb = ramMb
        }
    }

    /// `devices.models`: the device's report (register + heartbeat).
    public struct Report: Codable, Equatable, Sendable {
        public var dir: String
        public var freeBytes: Int?
        public var hardware: Hardware?
        public var items: [Item]

        public init(dir: String, freeBytes: Int? = nil, hardware: Hardware? = nil, items: [Item]) {
            self.dir = dir
            self.freeBytes = freeBytes
            self.hardware = hardware
            self.items = items
        }

        /// The synced column (JSON text); NULL or undecodable = no report,
        /// no block.
        public static func decode(json: String?) -> Report? {
            guard let json, !json.isEmpty else { return nil }
            return try? JSONDecoder().decode(Report.self, from: Data(json.utf8))
        }
    }

    public struct Context: Equatable, Sendable {
        /// The client IS this device (never on a phone).
        public var local: Bool
        /// The viewer owns the device.
        public var owner: Bool
        public var online: Bool
        /// The device's caps carry `cap`.
        public var capable: Bool
        /// The device's label, for the notices.
        public var device: String
        /// #EXP-2302: the owner's other devices (used only when `owner`).
        public var peers: [Peer]?

        public init(local: Bool, owner: Bool, online: Bool, capable: Bool, device: String, peers: [Peer]? = nil) {
            self.local = local
            self.owner = owner
            self.online = online
            self.capable = capable
            self.device = device
            self.peers = peers
        }
    }

    // MARK: - The view

    public struct Notice: Equatable, Sendable {
        public let type: String
        public let title: String
        public let message: String
    }

    public struct MenuItem: Equatable, Sendable {
        public let action: String
        public let label: String
        public let icon: String
        public let destructive: Bool
    }

    public struct Badge: Equatable, Sendable {
        public let text: String
        public let variant: String
    }

    public struct Button: Equatable, Sendable {
        public let action: String
        public let label: String
        public let icon: String
    }

    public struct Progress: Equatable, Sendable {
        public let value: Int
        public let text: String
    }

    public struct Alert: Equatable, Sendable {
        public let title: String
        public let message: String
    }

    public struct Row: Equatable, Sendable {
        public let id: String
        public let title: String
        public let subtitle: String
        public let icon: String
        public var badge: Badge?
        public var button: Button?
        public var progress: Progress?
        public var alert: Alert?
        public var menu: [MenuItem]
        /// #EXP-2302: a peer row's source (Download sends `fromDeviceId`), else nil.
        public var source: Source?
    }

    public struct Group: Equatable, Sendable {
        public let kind: String
        public let title: String
        public let icon: String
        public let rows: [Row]
    }

    public struct Segment: Equatable, Sendable {
        public let kind: String
        public let label: String
        public let value: Int
        public let tone: String
    }

    public struct Meter: Equatable, Sendable {
        public let label: String
        public let value: String
        public let max: Int
        public let segments: [Segment]
    }

    public struct View: Equatable, Sendable {
        public let hardware: String?
        public let meter: Meter?
        public let notice: Notice?
        public let groups: [Group]
    }

    private static let gb = 1_000_000_000.0
    private static let mb = 1_000_000.0

    /// MB below 1 GB, else GB with one decimal; `down` rounds down
    /// (voice.json's download sizes, the same rule).
    public static func size(_ bytes: Int, down: Bool = false) -> String {
        let rule: FloatingPointRoundingRule = down ? .down : .toNearestOrAwayFromZero
        let value = Double(bytes)
        if value < gb { return "\(Int((value / mb).rounded(rule))) MB" }
        let tenths = Int((value / (gb / 10)).rounded(rule))
        return "\(tenths / 10).\(tenths % 10) GB"
    }

    /// Mebibytes as whole GB, or one decimal when not whole (4096 → 4).
    private static func gib(_ mebibytes: Int) -> String {
        let tenths = Int((Double(mebibytes) / 1024 * 10).rounded(.toNearestOrAwayFromZero))
        return tenths % 10 == 0 ? "\(tenths / 10)" : "\(tenths / 10).\(tenths % 10)"
    }

    private static func needsText(_ item: Item) -> String? {
        if let vram = item.needs?.vramMb, vram != 0 { return Copy.needsGpu.replacingOccurrences(of: "{gb}", with: gib(vram)) }
        if let ram = item.needs?.ramMb, ram != 0 { return Copy.needsRam.replacingOccurrences(of: "{gb}", with: gib(ram)) }
        return nil
    }

    private static func menuItem(_ action: String) -> MenuItem {
        let copy = actions[action]!
        return MenuItem(action: action, label: copy.label, icon: copy.icon, destructive: copy.destructive)
    }

    private static func button(_ action: String) -> Button {
        let copy = actions[action]!
        return Button(action: action, label: copy.label, icon: copy.icon)
    }

    private static func row(_ entry: Entry, _ kind: Kind, _ ctx: Context) -> Row {
        let item = entry.item
        let roleTitle = Copy.roles[item.role]
        let onPeer = entry.source.map { Copy.onPeer.replacingOccurrences(of: "{device}", with: $0.device) }
        let subtitle = [onPeer, roleTitle != nil ? item.name : nil, item.version, item.quant, size(item.bytes), needsText(item)]
            .compactMap { $0 }
            .filter { !$0.isEmpty }
            .joined(separator: " · ")
        // Remote actions need the owner, an online device and a capable
        // build; the device itself always may.
        let act = ctx.local || (ctx.owner && ctx.online && ctx.capable)
        var out = Row(
            id: item.id, title: roleTitle ?? item.name, subtitle: subtitle,
            icon: roleIcons[item.role] ?? roleIcons[kind.kind] ?? kind.icon,
            badge: nil, button: nil, progress: nil, alert: nil, menu: [], source: entry.source
        )
        let badges = Copy.badges
        switch item.state {
        case "installed":
            // #AOS-4: what a `ui` model is used for is picked in Settings › Models.
            let ui = kind.kind == "ui"
            let active = item.active == true && !ui
            out.badge = active ? Badge(text: badges["active"]!, variant: "default") : Badge(text: badges["installed"]!, variant: "secondary")
            if act, !kind.managed, !ui, !active { out.menu.append(menuItem("activate")) }
            if ctx.local { out.menu.append(menuItem("reveal")) }
            if act, !kind.managed { out.menu.append(menuItem("remove")) }
        case "bundled":
            out.badge = Badge(text: badges["bundled"]!, variant: "outline")
        case "downloading":
            let received = Swift.max(0, Swift.min(item.received ?? 0, item.bytes))
            out.progress = Progress(
                value: item.bytes > 0 ? received * 100 / item.bytes : 0,
                text: Copy.progress
                    .replacingOccurrences(of: "{received}", with: size(received, down: true))
                    .replacingOccurrences(of: "{total}", with: size(item.bytes))
            )
        case "queued":
            out.badge = Badge(text: badges["queued"]!, variant: "secondary")
        case "failed":
            let error = item.error ?? ""
            out.alert = Alert(title: Copy.failed, message: error.isEmpty ? Copy.failedUnknown : error)
            if act { out.button = button("retry") }
        case "absent":
            if kind.managed || !act || (entry.source != nil && !entry.sourceOnline) {
                out.badge = Badge(text: badges["absent"]!, variant: "ghost")
            } else {
                out.button = button("download")
            }
        case "unsupported":
            let gpu = (item.needs?.vramMb ?? 0) != 0
            out.badge = Badge(text: gpu ? badges["unsupportedGpu"]! : badges["unsupported"]!, variant: "outline")
        default:
            out.badge = Badge(text: badges["unknown"]!, variant: "ghost")
        }
        return out
    }

    private static func hardwareLine(_ report: Report) -> String? {
        guard let hw = report.hardware else { return nil }
        var parts: [String] = []
        if let gpu = hw.gpu, !gpu.isEmpty {
            if let vram = hw.vramMb, vram != 0 { parts.append("\(gpu) \(gib(vram)) GB") } else { parts.append(gpu) }
        }
        if let ram = hw.ramMb, ram != 0 { parts.append(Copy.ram.replacingOccurrences(of: "{gb}", with: gib(ram))) }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private static func notice(_ ctx: Context) -> Notice? {
        if ctx.local || !ctx.owner { return nil }
        let key = !ctx.capable ? "update" : !ctx.online ? "offline" : nil
        guard let key, let n = Copy.notices[key] else { return nil }
        return Notice(
            type: n.type,
            title: n.title.replacingOccurrences(of: "{device}", with: ctx.device),
            message: n.message.replacingOccurrences(of: "{device}", with: ctx.device)
        )
    }

    /// #EXP-2302: the report's items, then (owner only) the peer rows: every
    /// installed `ui` item with a sha256 on the owner's other devices whose id
    /// the report lacks, as `absent` with its source (the first online peer
    /// holding it, else the first). A non-owner (not local) gets no `ui` item
    /// at all, not even its name.
    public static func items(_ report: Report?, owner: Bool, local: Bool, peers: [Peer]?) -> [Entry] {
        let own = (report?.items ?? [])
            .filter { owner || local || $0.kind != "ui" }
            .map { Entry(item: $0, source: nil) }
        guard owner, let peers else { return own }
        var seen = Set(own.map(\.item.id))
        func holds(_ peer: Peer, _ id: String) -> Bool {
            (peer.models?.items ?? []).contains { $0.id == id && $0.kind == "ui" && $0.state == "installed" && !($0.sha256 ?? "").isEmpty }
        }
        var out = own
        for peer in peers {
            for item in peer.models?.items ?? [] {
                if item.kind != "ui" || item.state != "installed" || (item.sha256 ?? "").isEmpty || seen.contains(item.id) { continue }
                seen.insert(item.id)
                let source = peers.first { $0.online && holds($0, item.id) } ?? peer
                var absent = item
                absent.state = "absent"
                absent.active = false
                absent.received = nil
                absent.error = nil
                out.append(Entry(item: absent, source: Source(deviceId: source.deviceId, device: source.device), sourceOnline: source.online))
            }
        }
        return out
    }

    public static func items(_ report: Report?, _ ctx: Context) -> [Entry] {
        items(report, owner: ctx.owner, local: ctx.local, peers: ctx.peers)
    }

    /// #EXP-2302 (STORAGE): an OWN device's report with its private `ui`
    /// items (`devices.privateModels`) put back after the synced items (a
    /// synced id wins). Nil stays nil.
    public static func withPrivate(_ report: Report?, _ privateItems: [Item]?) -> Report? {
        guard var report, let privateItems, !privateItems.isEmpty else { return report }
        let seen = Set(report.items.map(\.id))
        report.items += privateItems.filter { !seen.contains($0.id) }
        return report
    }

    /// The Models block for one device report; nil `report` (never
    /// reported) = no block at all.
    public static func view(_ report: Report?, _ ctx: Context) -> View? {
        guard let report else { return nil }
        let all = items(report, ctx)
        var groups: [Group] = []
        for kind in kinds {
            let items = all.filter { $0.item.kind == kind.kind }
            if items.isEmpty { continue }
            groups.append(Group(kind: kind.kind, title: Copy.groups[kind.kind]!, icon: kind.icon, rows: items.map { row($0, kind, ctx) }))
        }
        let segments = kinds.map { kind in
            Segment(
                kind: kind.kind,
                label: Copy.groups[kind.kind]!,
                value: all.filter { $0.item.kind == kind.kind && $0.item.state == "installed" }.reduce(0) { $0 + $1.item.bytes },
                tone: kind.tone
            )
        }.filter { $0.value > 0 }
        let used = segments.reduce(0) { $0 + $1.value }
        return View(
            hardware: hardwareLine(report),
            meter: used > 0
                ? Meter(
                    label: Copy.used.replacingOccurrences(of: "{size}", with: size(used)),
                    value: report.dir,
                    max: used + Swift.max(0, report.freeBytes ?? 0),
                    segments: segments
                )
                : nil,
            notice: notice(ctx),
            groups: groups
        )
    }

    // MARK: - The genUI section

    /// The events `tree` fires: a row's button (`{id, action}`) and a row's
    /// ⋯ menu (`{id}`, the picked action as the payload's `value`).
    public enum Events {
        public static let button = "device-model-button"
        public static let menu = "device-model-menu"
    }

    private static func node(
        _ id: String,
        _ component: String,
        props: [String: CardJSON],
        children: [CardJSON]? = nil,
        slots: [String: CardJSON]? = nil,
        on: (event: String, name: String, context: [String: CardJSON])? = nil
    ) -> CardJSON {
        var out: [String: CardJSON] = ["id": .string(id), "component": .string(component), "props": .object(props)]
        if let children { out["children"] = .array(children) }
        if let slots { out["slots"] = .object(slots) }
        if let on {
            out["on"] = .object([on.event: .object(["event": .object(["name": .string(on.name), "context": .object(on.context)])])])
        }
        return .object(out)
    }

    /// The fixture's LAYOUT for a device's settings (not the device itself),
    /// #EXP-2519: top-level Sections: one titled `copy.title` (hardware as
    /// its caption) holding the inline notice row and the storage
    /// SettingsRow (size over folder, the Meter trailing), then one Section
    /// per group of Rows, never nested inside Models (trailing badge or
    /// outline sm Button, then the ⋯ Menu; progress and the error Alert as
    /// the row's open children).
    public static func tree(_ view: View) -> CardJSON {
        var rows: [CardJSON] = []
        if let notice = view.notice {
            rows.append(CiRunView.inlineNotice("\(TestIds.section)-notice", type: notice.type, title: notice.title, message: notice.message))
        }
        if let meter = view.meter {
            rows.append(node("\(TestIds.section)-meter-row", "SettingsRow", props: [
                "label": .string(meter.label), "description": .string(meter.value), "stackBelow": .string("never"),
            ], children: [
                node("\(TestIds.section)-meter", "Meter", props: [
                    "max": .number(Double(meter.max)),
                    "segments": .array(meter.segments.map {
                        .object(["value": .number(Double($0.value)), "tone": .string($0.tone), "label": .string($0.label)])
                    }),
                ]),
            ]))
        }
        var props: [String: CardJSON] = ["title": .string(Copy.title)]
        if let hardware = view.hardware { props["caption"] = .string(hardware) }
        var sections: [CardJSON] = [node(TestIds.section, "Section", props: props, children: rows)]
        for group in view.groups {
            sections.append(node("\(TestIds.section)-group-\(group.kind)", "Section", props: [
                "title": .string(group.title), "icon": .string(group.icon), "count": .number(Double(group.rows.count)),
            ], children: group.rows.map(rowNode)))
        }
        return node("\(TestIds.section)-sections", "Stack", props: [
            "direction": .string("vertical"), "gap": .string("lg"), "align": .string("stretch"),
        ], children: sections)
    }

    private static func rowNode(_ row: Row) -> CardJSON {
        let id = TestIds.row(row.id)
        var trailing: [CardJSON] = []
        if let badge = row.badge {
            trailing.append(node("\(id)-badge", "Badge", props: ["text": .string(badge.text), "variant": .string(badge.variant)]))
        }
        if let button = row.button {
            trailing.append(node(TestIds.button(row.id), "Button", props: [
                "label": .string(button.label), "icon": .string(button.icon), "variant": .string("outline"), "size": .string("sm"),
            ], on: ("press", Events.button, ["id": .string(row.id), "action": .string(button.action)])))
        }
        if !row.menu.isEmpty {
            trailing.append(node(TestIds.menu(row.id), "Menu", props: [
                "items": .array(row.menu.map {
                    var item: [String: CardJSON] = ["label": .string($0.label), "value": .string($0.action), "icon": .string($0.icon)]
                    if $0.destructive { item["destructive"] = .bool(true) }
                    return .object(item)
                }),
            ], children: [
                node("\(TestIds.menu(row.id))-trigger", "Button", props: [
                    "icon": .string("ellipsis"), "variant": .string("ghost"), "size": .string("icon-xs"),
                ]),
            ], on: ("select", Events.menu, ["id": .string(row.id)])))
        }
        var inner: [CardJSON] = []
        if let progress = row.progress {
            inner.append(node("\(id)-progress", "Progress", props: [
                "value": .number(Double(progress.value)), "valueText": .string(progress.text),
            ]))
        }
        if let alert = row.alert {
            inner.append(node("\(id)-alert", "Alert", props: [
                "type": .string("error"), "title": .string(alert.title), "message": .string(alert.message),
            ]))
        }
        var props: [String: CardJSON] = ["title": .string(row.title), "subtitle": .string(row.subtitle), "icon": .string(row.icon)]
        if !inner.isEmpty { props["open"] = .bool(true) }
        var slots: [String: CardJSON]?
        if !trailing.isEmpty {
            slots = ["trailing": trailing.count == 1
                ? trailing[0]
                : node("\(id)-trailing", "Stack", props: [
                    "direction": .string("horizontal"), "gap": .string("xs"), "align": .string("center"),
                ], children: trailing)]
        }
        return node(id, "Row", props: props, children: inner.isEmpty ? nil : inner, slots: slots)
    }
}
