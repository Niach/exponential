import Foundation

// #AOS-4 (fixtures/model-jobs.json, its `$comment` is the spec): ONE MODEL
// PER JOB, the half a phone needs: the picker rows, their genUI document and
// the logins and local models of the person's computers. A pick stays the JSON
// object the server clamped (`modelJobs.get`). `ModelJobsTests` replays
// `viewCases`, `treeCases`, `fleetCases` and `saveCases` and pins the tables
// below.

public enum ModelJobs {
    public typealias Pick = [String: CardJSON]

    public struct Job: Equatable, Sendable {
        public let job: String
        public let title: String
        public let subtitle: String?
        public let icon: String
        public let off: Bool
        public let local: Bool
        public let account: Bool
        public let whenLocal: Bool
        public let preset: Pick
    }

    public struct Local: Equatable, Sendable {
        public let id: String
        public let name: String
    }

    public struct Model: Equatable, Sendable {
        public let agent: String
        public let model: String
        public let label: String
    }

    public static let off: Pick = ["kind": .string("off")]

    private static func local(_ id: String) -> Pick { ["kind": .string("local"), "id": .string(id)] }

    private static func account(_ agent: String, _ email: String?, _ model: String) -> Pick {
        var pick: Pick = ["kind": .string("account"), "agent": .string(agent), "model": .string(model)]
        if let email { pick["email"] = .string(email) }
        return pick
    }

    public static let jobs: [Job] = [
        Job(job: "interface", title: "Interface", subtitle: nil, icon: "layout-grid", off: true, local: true, account: true, whenLocal: false, preset: off),
        Job(job: "computerUse", title: "Computer use", subtitle: nil, icon: "monitor", off: false, local: false, account: false, whenLocal: false, preset: account("claude", nil, "haiku")),
        Job(
            job: "fallback", title: "Emergency fallback", subtitle: "Draws interfaces when the usual model isn't available",
            icon: "circle-dot", off: true, local: true, account: true, whenLocal: true, preset: local("qwen3.5-4b")
        ),
    ]

    public static let locals: [Local] = [Local(id: "qwen3.5-4b", name: "Qwen3.5 4B"), Local(id: "qwen3.5-2b", name: "Qwen3.5 2B")]

    public static let models: [Model] = [
        Model(agent: "claude", model: "fable", label: "Claude Fable"),
        Model(agent: "claude", model: "opus", label: "Claude Opus"),
        Model(agent: "claude", model: "haiku", label: "Claude Haiku"),
    ]

    /// model-jobs.json `copy`.
    public enum Copy {
        public static let title = "Models"
        public static let off = "Off"
        public static let localHere = "On this computer"
        public static let localElsewhere = "On your computers"
        public static let localAbsent = "Not downloaded"
    }

    /// The event a row's Select fires: context `{job}`, payload the option's key.
    public static let pickEvent = "modelJob"

    public struct Login: Equatable, Sendable {
        public let agent: String
        public let email: String?
        public let signedIn: Bool

        public init(agent: String, email: String?, signedIn: Bool) {
            self.agent = agent
            self.email = email
            self.signedIn = signedIn
        }
    }

    /// A model of `locals` whose adapter is on a computer; `installed` = the
    /// model is there too.
    public struct LocalModel: Equatable, Sendable {
        public let id: String
        public let installed: Bool

        public init(id: String, installed: Bool) {
            self.id = id
            self.installed = installed
        }
    }

    public struct Option: Equatable, Sendable {
        public let key: String
        public let label: String
        public let description: String?
        public let pick: Pick

        public init(key: String, label: String, description: String?, pick: Pick) {
            self.key = key
            self.label = label
            self.description = description
            self.pick = pick
        }
    }

    public struct Row: Equatable, Sendable {
        public let job: String
        public let title: String
        public let subtitle: String?
        public let icon: String
        public let value: String
        public let options: [Option]

        public init(job: String, title: String, subtitle: String?, icon: String, value: String, options: [Option]) {
            self.job = job
            self.title = title
            self.subtitle = subtitle
            self.icon = icon
            self.value = value
            self.options = options
        }
    }

    // MARK: - Picks on their way

    /// The last saved picks and the sent ones, in the order they were made
    /// (`saveCases`).
    public struct Saves: Sendable {
        public var saved: [String: CardJSON]
        private var sent: [(n: Int, job: String, pick: Pick)] = []
        private var last = 0

        public init(saved: [String: CardJSON]) { self.saved = saved }

        /// A pick made now: its number.
        public mutating func pick(job: String, _ pick: Pick) -> Int {
            last += 1
            sent.append((last, job, pick))
            return last
        }

        /// The answer to pick `n`; one a newer save overtook changes nothing.
        public mutating func answered(_ n: Int, saved ok: Bool) {
            guard let at = sent.firstIndex(where: { $0.n == n }) else { return }
            let done = sent.remove(at: at)
            guard ok else { return }
            saved[done.job] = .object(done.pick)
            sent.removeAll { $0.job == done.job && $0.n < n }
        }

        public var shown: [String: CardJSON] {
            sent.reduce(into: saved) { $0[$1.job] = .object($1.pick) }
        }
    }

    // MARK: - The rows

    private static func trimmed(_ value: String?) -> String {
        (value ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func emailKey(_ email: String?) -> String { trimmed(email).lowercased() }

    /// The option key a picker holds for a pick.
    public static func key(_ pick: Pick) -> String {
        func text(_ name: String) -> String { pick[name]?.stringValue ?? "" }
        switch text("kind") {
        case "off": return "off"
        case "local": return "local:\(text("id"))"
        default: return "account:\(text("agent")):\(text("model")):\(emailKey(text("email")))"
        }
    }

    private static func option(_ pick: Pick, _ here: [LocalModel], isHere: Bool) -> Option {
        switch pick["kind"]?.stringValue {
        case "off":
            return Option(key: key(pick), label: Copy.off, description: nil, pick: pick)
        case "local":
            let id = pick["id"]?.stringValue ?? ""
            let place = !here.contains { $0.id == id && $0.installed }
                ? Copy.localAbsent
                : (isHere ? Copy.localHere : Copy.localElsewhere)
            return Option(key: key(pick), label: locals.first { $0.id == id }?.name ?? id, description: place, pick: pick)
        default:
            let model = pick["model"]?.stringValue ?? ""
            let known = models.first { $0.agent == pick["agent"]?.stringValue && $0.model == model }
            return Option(key: key(pick), label: known?.label ?? model, description: pick["email"]?.stringValue, pick: pick)
        }
    }

    /// The rows, in order. `stored` = the setting; a phone is never the
    /// computer (`here`).
    public static func view(
        jobs stored: [String: CardJSON], accounts: [Login], locals reported: [LocalModel], here: Bool = false
    ) -> [Row] {
        jobs.filter { !$0.whenLocal || stored[$0.job]?.objectValue != nil || !reported.isEmpty }.map { spec in
            var picks: [Pick] = []
            if spec.off { picks.append(off) }
            if spec.local {
                picks += locals.filter { known in reported.contains { $0.id == known.id } }.map { local($0.id) }
            }
            if spec.account {
                for login in accounts where login.signedIn {
                    let email = trimmed(login.email)
                    picks += models.filter { $0.agent == login.agent }
                        .map { account($0.agent, email.isEmpty ? nil : email, $0.model) }
                }
            } else {
                picks += models.map { account($0.agent, nil, $0.model) }
            }
            // A pick no list offers now (its login is gone) stays visible.
            let current = stored[spec.job]?.objectValue ?? spec.preset
            var seen = Set<String>()
            let options = (picks + [current]).map { option($0, reported, isHere: here) }.filter { seen.insert($0.key).inserted }
            return Row(job: spec.job, title: spec.title, subtitle: spec.subtitle, icon: spec.icon, value: key(current), options: options)
        }
    }

    // MARK: - The document

    /// The rows as the ONE genUI document every client and arcOS draw.
    public static func tree(_ rows: [Row]) -> CardJSON {
        .object([
            "id": .string("model_jobs"),
            "component": .string("Section"),
            "children": .array(rows.map(rowNode)),
        ])
    }

    /// The document's data: each Select is bound at `/jobs/<job>`.
    public static func data(_ rows: [Row]) -> [String: CardJSON] {
        ["jobs": .object(Dictionary(uniqueKeysWithValues: rows.map { ($0.job, CardJSON.string($0.value)) }))]
    }

    private static func rowNode(_ row: Row) -> CardJSON {
        let id = "model_job_\(row.job)"
        var props: [String: CardJSON] = ["label": .string(row.title)]
        if let subtitle = row.subtitle { props["description"] = .string(subtitle) }
        let icon: CardJSON = .object([
            "id": .string("\(id)_icon"),
            "component": .string("Icon"),
            "props": .object(["name": .string(row.icon), "size": .string("sm")]),
        ])
        let settings: CardJSON = .object([
            "id": .string("\(id)_row"),
            "component": .string("SettingsRow"),
            "props": .object(props),
            "style": .object([
                "flexGrow": .number(1),
                "flexShrink": .number(1),
                "minWidth": .number(0),
                "paddingLeft": .number(0),
                "paddingRight": .string("$spacing.md"),
                "paddingTop": .string("$spacing.sm"),
                "paddingBottom": .string("$spacing.sm"),
            ]),
            "children": .array([select(id, row)]),
        ])
        return .object([
            "id": .string(id),
            "component": .string("Stack"),
            "props": .object(["direction": .string("horizontal"), "align": .string("center"), "gap": .string("sm")]),
            "style": .object(["paddingLeft": .string("$spacing.md")]),
            "children": .array([icon, settings]),
        ])
    }

    private static func select(_ id: String, _ row: Row) -> CardJSON {
        let options: [CardJSON] = row.options.map { option in
            var out: [String: CardJSON] = ["label": .string(option.label), "value": .string(option.key)]
            if let description = option.description {
                out["description"] = .string(description)
                out["selectedLabel"] = .string("\(option.label) · \(description)")
            }
            return .object(out)
        }
        let event: CardJSON = .object(["name": .string(pickEvent), "context": .object(["job": .string(row.job)])])
        return .object([
            "id": .string("\(id)_pick"),
            "component": .string("Select"),
            "style": .object([
                "width": .number(280),
                "maxWidth": .string("100%"),
                "@media (form-factor: phone)": .object(["width": .string("100%")]),
                "@media (min-width: 520px)": .object(["minWidth": .number(280), "maxWidth": .number(280)]),
            ]),
            "props": .object([
                "name": .string(id),
                "value": .object(["@path": .string("/jobs/\(row.job)")]),
                "options": .array(options),
            ]),
            "on": .object(["change": .object(["event": event])]),
        ])
    }

    // MARK: - The person's computers

    /// One of the person's OWN devices: `agent_accounts` and `models` as reported.
    public struct Device: Equatable, Sendable {
        public let agentAccounts: CardJSON?
        public let models: CardJSON?

        public init(agentAccounts: CardJSON?, models: CardJSON?) {
            self.agentAccounts = agentAccounts
            self.models = models
        }
    }

    private static let signedOut: Set<String> = ["signed_out", "needs_relogin"]

    /// The logins and local models of the person's computers.
    public static func fleet(_ devices: [Device]) -> (accounts: [Login], locals: [LocalModel]) {
        func entries(_ value: CardJSON?) -> [[String: CardJSON]] {
            guard case let .array(values)? = value else { return [] }
            return values.compactMap(\.objectValue)
        }
        var agents: [String] = []
        for model in models where !agents.contains(model.agent) { agents.append(model.agent) }
        var accounts: [Login] = []
        for agent in agents {
            var emails = Set<String>()
            for device in devices {
                guard let entry = device.agentAccounts?.objectValue?[agent]?.objectValue else { continue }
                let profiles = entries(entry["profiles"])
                for login in profiles.isEmpty ? [entry] : profiles {
                    guard login["signedIn"] == .bool(true) else { continue }
                    if let health = login["health"]?.stringValue, signedOut.contains(health) { continue }
                    emails.insert(emailKey(login["email"]?.stringValue))
                }
            }
            accounts += emails.sorted().map { Login(agent: agent, email: $0.isEmpty ? nil : $0, signedIn: true) }
        }
        let items = devices.flatMap { entries($0.models?.objectValue?["items"]) }.filter { $0["kind"]?.stringValue == "ui" }
        let found: [LocalModel] = locals.compactMap { known in
            let reports = items.filter { $0["id"]?.stringValue == known.id }
            guard !reports.isEmpty else { return nil }
            return LocalModel(id: known.id, installed: reports.contains { $0["state"]?.stringValue == "installed" })
        }
        return (accounts, found)
    }
}
