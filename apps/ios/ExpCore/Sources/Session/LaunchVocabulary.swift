import Foundation

// EXP-615: the ONE launch vocabulary. Agent / model / effort labels, the
// per-agent option lists, the plan-mode capability and the picker captions
// used to live three times over — the launcher's statics (now the Agent
// page composer), a private copy inside DeviceSettingsSheet, and a third set
// of shims in the trigger form sheet. Every launch-shaped surface (the Agent
// page composer, the trigger form, device launch defaults) now reads
// them from here, so a contract change lands once.
public enum LaunchVocabulary {
    /// Sentinel for the blank "CLI default" EFFORT choice (omit --effort).
    /// Models have no such row: every model is explicit (2026-10-15).
    public static let cliDefault = "cli-default"

    /// The effort a picker's choice puts on the wire: the "CLI default" row
    /// sends a BLANK (the server folds `""` to NULL = omit --effort); the
    /// sentinel itself is not a contract value and the server refuses it.
    public static func wireEffort(_ choice: String) -> String {
        choice == cliDefault ? "" : choice
    }

    /// The picker row a stored/sent effort reads as: NULL or blank = the
    /// "CLI default" row, else the value itself.
    public static func effortChoice(_ stored: String?) -> String {
        guard let stored, !stored.isEmpty else { return cliDefault }
        return stored
    }

    // MARK: - Option lists

    /// THE model list of an agent, for EVERY model pick (session model,
    /// computer use): claude = contract
    /// `codingModel`, codex = `codexModel`. No default row.
    /// Parameterized because a seed validates an advertised value against the
    /// agent it belongs to, which isn't always the selected one yet (EXP-437).
    /// #EXP-2746: `local` (a phone's on-device agent) = contract
    /// `localModel`.
    public static func modelValues(for agent: String) -> [String] {
        switch agent {
        case "codex": DomainContract.codexModelValues
        case PhoneRunnerSpec.agent: DomainContract.localModelValues
        default: DomainContract.codingModelValues
        }
    }

    /// #EXP-2746: the local agent has no effort (the Effort row drops).
    public static func effortValues(for agent: String) -> [String] {
        switch agent {
        case "codex": DomainContract.codexEffortValues
        case PhoneRunnerSpec.agent: []
        default: DomainContract.codingEffortValues
        }
    }

    /// #EXP-2746 (phone-runner.json, web `isLocalAgent`): `agent` is a
    /// phone's on-device agent: no login, effort, MCP servers, skills,
    /// computer use or repository.
    public static func isLocalAgent(_ agent: String?) -> Bool {
        agent == PhoneRunnerSpec.agent
    }

    /// One Model › row: the value, its label, and whether it can be picked.
    public struct ModelChoice: Equatable, Sendable {
        public let value: String
        public let label: String
        public let disabled: Bool

        public init(value: String, label: String, disabled: Bool = false) {
            self.value = value
            self.label = label
            self.disabled = disabled
        }
    }

    /// #EXP-2746 (web `deviceModelChoices`): the Model › rows of `agent` on
    /// `device`: a phone's local models are each disabled until its models
    /// report holds `llm.<id>` installed; every other agent = its models.
    public static func modelChoices(agent: String, device: SteerDevice?) -> [ModelChoice] {
        let installed = isLocalAgent(agent) ? Set(PhoneRunnerSpec.installedModels(device?.models)) : nil
        return modelValues(for: agent).map { value in
            ModelChoice(value: value, label: modelLabel(value), disabled: installed.map { !$0.contains(value) } ?? false)
        }
    }

    /// The session model a machine that never set one runs (contract
    /// `deviceAgentDefaults`).
    /// #EXP-2746: the local agent's first model (the launch composer seeds
    /// the phone's active one, `PhoneRunnerSpec.activeModel`).
    public static func defaultModel(for agent: String) -> String {
        if isLocalAgent(agent) { return DomainContract.localModelValues[0] }
        return agent == "codex"
            ? DomainContract.deviceAgentDefaultsCodexModel
            : DomainContract.deviceAgentDefaultsModel
    }

    /// The model the session composer's pill shows (web `session-composer.tsx`
    /// `fallbackModel`): the live relay model, else the row's own pick, else
    /// the device's session `model` for the row's agent, else the contract
    /// defaults.
    public static func composerModel(
        live: String?,
        rowModel: String?,
        cli: String?,
        launchDefaults: DeviceLaunchDefaults?
    ) -> String {
        if let live, !live.isEmpty { return live }
        if let rowModel, !rowModel.isEmpty { return rowModel }
        let agent = cli ?? "claude"
        if let value = launchDefaults?.agents?[agent]?.model, !value.isEmpty { return value }
        return defaultModel(for: agent)
    }

    /// [value] when it is one of [agent]'s models, else [fallback] — absent,
    /// blank (a pre-2026-10-15 "CLI default"), or a model this build cannot
    /// name.
    public static func seedModel(_ value: String?, for agent: String, fallback: String) -> String {
        guard let value, modelValues(for: agent).contains(value) else { return fallback }
        return value
    }

    /// The stored `launchDefaults.computerUseModel` as the picker's draft: a
    /// claude alias as itself, anything else the contract default.
    public static func seedComputerUseModel(_ advertised: String?) -> String {
        seedModel(advertised, for: "claude", fallback: DomainContract.deviceComputerUseDefaultsModel)
    }

    /// #EXP-2524: the stored `launchDefaults.genuiModel` / `genuiFallback`
    /// as the pickers' drafts, through the contract clamp: model Off
    /// (`GenuiModel.off`) when absent or unknown, fallback the default.
    public static func seedGenuiModel(_ defaults: DeviceLaunchDefaults?) -> String {
        GenuiModel.modelValue(defaults?.genuiSettings ?? .init())
    }

    public static func seedGenuiFallback(_ defaults: DeviceLaunchDefaults?) -> String {
        GenuiModel.fallbackValue(defaults?.genuiSettings ?? .init())
    }

    /// EXP-1005: auto-rotating accounts is a claude-only device setting.
    public static func supportsAccountRotation(_ agent: String) -> Bool {
        agent == "claude"
    }

    /// The agents [device] can actually RUN, in contract order
    /// (#EXP-2746: a phone's = `local`).
    public static func agents(of device: SteerDevice?) -> [String] {
        let supported = device?.agentIds ?? []
        return launchAgentValues.filter { supported.contains($0) }
    }

    /// #EXP-2746: every agent a launch can name, in contract order: the
    /// coding agents, then the phones' `localAgent`.
    public static var launchAgentValues: [String] {
        DomainContract.codingAgentValues + DomainContract.localAgentValues
    }

    /// The agent a machine starts on (EXP-437): its LAST USED agent
    /// (EXP-1158), clamped to what it advertises, else the first agent it
    /// runs. EXP-615 retired the trigger editors' "Device default" segment,
    /// so a binding seeds its strip with this and stores a CONCRETE agent.
    public static func lastUsedAgent(of device: SteerDevice?) -> String {
        let available = agents(of: device)
        if let advertised = device?.defaultLaunchAgent, available.contains(advertised) {
            return advertised
        }
        return available.first ?? ""
    }

    // MARK: - Labels

    /// EXP-849: an id outside the contract (a historical row, a future agent)
    /// falls through as itself rather than rendering blank.
    public static func agentLabel(_ value: String) -> String {
        switch value {
        case "claude": "Claude Code"
        case "codex": "Codex"
        case PhoneRunnerSpec.agent: PhoneRunnerSpec.agentLabel
        default: value
        }
    }

    public static func modelLabel(_ value: String) -> String {
        // #EXP-2746: a phone's on-device model by phone-runner.json `modelLabels`.
        if let label = PhoneRunnerSpec.modelLabels[value] { return label }
        return switch value {
        case "gpt-6.3-astra": "GPT-6.3 Astra"
        case "gpt-6.2-sol": "GPT-6.2 Sol"
        case "gpt-6.2-astra": "GPT-6.2 Astra"
        case "gpt-6.1-terra": "GPT-6.1 Terra"
        case "gpt-6.1-sol": "GPT-6.1 Sol"
        case "gpt-6-astra": "GPT-6 Astra"
        case "gpt-6-sol": "GPT-6 Sol"
        case "gpt-6-luna": "GPT-6 Luna"
        case "gpt-5.6-terra": "GPT-5.6 Terra"
        case "gpt-5.6-luna": "GPT-5.6 Luna"
        case "grok-4.5": "Grok 4.5"
        default: value.prefix(1).uppercased() + value.dropFirst()
        }
    }

    public static func effortLabel(_ value: String) -> String {
        value == "xhigh" ? "XHigh" : value.prefix(1).uppercased() + value.dropFirst()
    }

    /// The effort picker's TITLE follows the agent's own vocabulary.
    public static func effortTitle(for agent: String) -> String {
        switch agent {
        case "codex": "Reasoning"
        default: "Effort"
        }
    }

    /// Picker caption for a machine. A teammate's shared server (EXP-432) is
    /// attributed to its owner — two people's boxes can wear the same label,
    /// and a run lands on somebody else's hardware, so the picker says whose.
    /// EXP-615: no "(offline)" suffix anywhere — the trigger form offers
    /// every trigger-capable machine plainly (a sleeping box still owns the
    /// binding), and the run pickers only ever list online ones.
    public static func deviceCaption(_ device: SteerDevice) -> String {
        let name = device.deviceLabel.isEmpty ? device.deviceId : device.deviceLabel
        guard let owner = device.owner else { return name }
        return "\(name) — \(owner.name)"
    }

    /// The machine's plain name, no owner attribution — what a sentence about
    /// it reads best with.
    public static func deviceName(_ device: SteerDevice) -> String {
        device.deviceLabel.isEmpty ? device.deviceId : device.deviceLabel
    }

    /// The "nothing to start on" hint: the PICKED agent signed out on the
    /// online machines (EXP-409, the fix it names), else no desktop online.
    /// Another agent's missing sign-in never blocks this start.
    public static func noDeviceNote(agent: String, devices: [SteerDevice]) -> String {
        if devices.contains(where: { $0.isOnline && $0.unauthedAgentIds.contains(agent) }) {
            return "\(agent) not signed in on your machines. Sign in on the machine first."
        }
        return "No desktop online. Open the Exponential desktop app to start a session."
    }

    /// EXP-773: the note under the options when the picked agent is outside
    /// the machine's reported ACP set — with the PTY path gone it cannot start
    /// there at all, so the caller also disables the start button. Nil when
    /// the machine never reported its ACP agents (unknown = assume all) or
    /// drives this one. Never a filter: the agent stays pickable.
    public static func notReadyNote(device: SteerDevice?, agent: String) -> String? {
        guard let device, !agent.isEmpty, device.agentNotReady(agent) else { return nil }
        return "Not ready on \(deviceName(device)). Run the doctor there."
    }
}
