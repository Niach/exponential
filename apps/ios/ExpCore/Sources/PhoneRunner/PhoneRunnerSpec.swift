import Foundation

// #EXP-2746 (packages/domain-contract/fixtures/phone-runner.json): the
// phone as a device that runs sessions. The logic is the shared Rust core
// (`hold_reason`, `plan_pickup`, `models_report`, `LocalRunner` in the
// ExponentialPhoneRunnerFFI binding); this file holds the fixture's copy and
// defaults and the pure pieces the host sends (the register payload, the
// status line, the doctor item), locked by `PhoneRunnerSpecTests`.

public enum PhoneRunnerSpec {
    public static let agentLabel = "On-device"
    public static let modelLabels = ["qwen3.5-2b": "Qwen 3.5 2B", "qwen3.5-0.8b": "Qwen 3.5 0.8B"]
    public static let heartbeatSeconds = 30
    public static let backgroundTaskId = "at.exponential.phone-runner"
    public static let stopBelowOptions = [0, 10, 20, 30]
    /// `devices.kind` / `devices.platform` of an iPhone or iPad.
    public static let kind = "phone"
    public static let platform = "ios"
    /// The agent (`local_agent()`) and the cap (`local_model_cap()`).
    public static let agent = "local"
    public static let cap = "local-model"
    /// `devices.models` item ids of the local models (`llm.<model id>`).
    public static let itemPrefix = "llm."

    public enum Defaults {
        public static let enabled = false
        public static let onlyWhileCharging = false
        public static let minBatteryPercent = 20
        public static let pauseWhenHot = true
    }

    public enum Doctor {
        public static let group = "phone"
        public static let groupLabel = "This phone"
        public static let key = "local"
        public static let label = "On-device model"
    }

    public enum Copy {
        public static let section = "This phone"
        public static let run = "Run sessions on this phone"
        public static let status = "Status"
        public static let limits = "Limits"
        public static let onlyWhileCharging = "Only while charging"
        public static let pauseWhenHot = "Pause when hot"
        public static let stopBelow = "Stop below"
        public static let never = "Never"
        public static let consentConfirm = "Download"
        public static let consentCancel = "Cancel"
        public static let failed = "The on-device model failed: "

        public static func percent(_ percent: Int) -> String { "\(percent) %" }

        /// A `stopBelowOptions` entry's label (0 = Never).
        public static func stopBelow(_ percent: Int) -> String { percent == 0 ? never : self.percent(percent) }

        public static func consentTitle(name: String) -> String { "Download \(name)?" }

        public static func consentBody(size: String, licence: String) -> String {
            "\(size) from Hugging Face, licence \(licence). It runs only on this phone."
        }
    }

    /// The status line's states (`statusCopy`); `held` carries a
    /// `holdReason` key (`off`, `notCharging`, `lowBattery`, `lowPower`, `tooHot`).
    public enum Status: Equatable, Sendable {
        case off
        case noModel
        case held(String)
        case ready
        case running
    }

    public static let holdCopy: [String: String] = [
        "off": "Off",
        "notCharging": "Paused: not charging",
        "lowBattery": "Paused: battery low",
        "lowPower": "Paused: Low Power Mode",
        "tooHot": "Paused: too hot",
    ]

    /// Which state the phone is in: off until turned on, then no model
    /// until one is downloaded, then the core's hold, then busy or ready.
    public static func status(enabled: Bool, hasModel: Bool, hold: String?, running: Bool) -> Status {
        if !enabled || hold == "off" { return .off }
        if !hasModel { return .noModel }
        if let hold { return .held(hold) }
        return running ? .running : .ready
    }

    /// `statusCopy` for a state: the Status row's value and the doctor's detail.
    public static func line(_ status: Status) -> String {
        switch status {
        case .off: return "Off"
        case .noModel: return "No model"
        case let .held(reason): return holdCopy[reason] ?? "Off"
        case .ready: return "Ready"
        case .running: return "Running"
        }
    }

    /// The doctor's one item (device-doctor.json states): ready / running =
    /// ok, a hold = action, no model = missing, off = off.
    public static func doctorItem(_ status: Status) -> PhoneDoctorItem {
        let state: String
        switch status {
        case .off: state = "off"
        case .noModel: state = "missing"
        case .held: state = "action"
        case .ready, .running: state = "ok"
        }
        return PhoneDoctorItem(key: Doctor.key, group: Doctor.group, label: Doctor.label, state: state, detail: line(status))
    }

    public static func doctor(_ status: Status, at date: Date) -> PhoneDoctor {
        PhoneDoctor(checkedAt: InstallRegistration.signedAt(date), items: [doctorItem(status)])
    }

    /// `devices.register` for the phone: the local agent only once a model
    /// is downloaded (else the row advertises no agent).
    public static func registerInput(
        deviceId: String, label: String, version: String, launch: Bool, hasModel: Bool, status: Status,
        modelsJson: String, at date: Date
    ) -> PhoneRegisterInput {
        PhoneRegisterInput(
            deviceId: deviceId,
            label: String(label.prefix(255)),
            kind: kind,
            platform: platform,
            agents: hasModel ? [agent] : [],
            caps: [cap],
            version: String(version.prefix(32)),
            launch: launch,
            doctor: doctor(status, at: date),
            models: WireJSON(json: modelsJson)
        )
    }

    /// The model a turn runs: the session's when downloaded, else the
    /// active one, else the first downloaded; nil = none downloaded.
    public static func pickModel(session: String?, active: String?, ready: [String]) -> String? {
        if let session, ready.contains(session) { return session }
        if let active, ready.contains(active) { return active }
        return ready.first
    }

    /// The model id of a `devices.models` item id (`llm.qwen3.5-2b`).
    public static func modelId(itemId: String) -> String {
        itemId.hasPrefix(itemPrefix) ? String(itemId.dropFirst(itemPrefix.count)) : itemId
    }

    /// #EXP-2746 (web `installedLocalModels`): the local models a phone's
    /// `devices.models` report holds installed, in the report's order.
    public static func installedModels(_ report: DeviceModels.Report?) -> [String] {
        (report?.items ?? [])
            .filter { $0.id.hasPrefix(itemPrefix) && $0.state == "installed" }
            .map { modelId(itemId: $0.id) }
    }

    /// #EXP-2746 (web `activeLocalModel`): the model a launch on the phone
    /// starts on: the active installed one, else the first installed one,
    /// else nil.
    public static func activeModel(_ report: DeviceModels.Report?) -> String? {
        let installed = (report?.items ?? []).filter { $0.id.hasPrefix(itemPrefix) && $0.state == "installed" }
        return (installed.first { $0.active == true } ?? installed.first).map { modelId(itemId: $0.id) }
    }

    /// The input of a turn: the person's lines in order, one paragraph each.
    public static func turnText(_ lines: [String]) -> String {
        lines.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }.joined(separator: "\n\n")
    }
}
