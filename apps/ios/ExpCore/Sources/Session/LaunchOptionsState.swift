import Foundation

/// EXP-825: the launch options a new session carries — agent, model, effort,
/// the toggles and the account profile — with the seed/clamp
/// rules that used to live inside the Start-coding sheet (EXP-437/EXP-201):
///
/// - The run lands on the selected MACHINE, so that machine's advertised
///   per-agent defaults (`launchDefaults` on the presence row) are the ONLY
///   seed source: they apply on open, on every device switch and on every
///   agent switch. Nothing is remembered locally.
/// - A desktop that advertises none (an older build) falls back to the
///   static contract defaults, and every advertised value is validated
///   against today's contract lists + the agent's capabilities before it can
///   be shown or sent (a desktop of another vintage must never push a value
///   the server rejects).
/// - Reselecting the SAME machine keeps the user's edits; only a different
///   one reseeds (`lastSeededDeviceId`).
///
/// Lifted into its own object because the Agent page composer holds it
/// alongside a subject that changes underneath it; the sheet could keep it
/// as `@State` because it was rebuilt on every open.
///
/// EXP-1277: a FRESH state is already a sendable claude launch — the model
/// starts on the contract default, exactly like the web dialog seeds a static
/// default on open. A composer rebuilt for the same machine (the team
/// resolving after onAppear) never sees a device-id change and therefore
/// never seeds; a blank model there rendered an empty chip and the server
/// refused the start ("Unknown claude model"). Lives in ExpCore so the seed
/// rules are unit-tested.
@MainActor @Observable
public final class LaunchOptionsState {
    public var agent = "claude"
    public var model = LaunchVocabulary.defaultModel(for: "claude")
    public var effort = LaunchVocabulary.cliDefault
    /// EXP-825: the picked login profile id, sent verbatim (`system` = the
    /// ambient login); `""` = unnamed, the machine's last used login (sent as
    /// no account). Reset on every agent change and on a device change, unless
    /// the new machine has the same login (EXP-1278) — profiles are per
    /// machine and per agent.
    public var account = ""

    /// The machine the options currently reflect (EXP-437).
    public private(set) var lastSeededDeviceId: String?

    /// EXP-1278: the login the pick resolved to on that machine — what the
    /// next device change (a person's pick OR an implicit re-resolve) carries
    /// over when the new machine has it too. Nil after an agent switch.
    private var pickedLogin: AccountOption?

    public init() {}

    // MARK: - Agents

    /// The selected device's RUNNABLE agents, in contract order. An ABSENT
    /// advertisement is an old claude-only desktop, but an explicitly empty
    /// one means the machine can run nothing (EXP-409) — such devices never
    /// reach the candidate pool, so the claude fallback only covers the
    /// no-device case.
    /// #EXP-2746: a phone's = its `local` agent.
    public func availableAgents(for device: SteerDevice?) -> [String] {
        let supported = device?.agentIds ?? ["claude"]
        let ordered = LaunchVocabulary.launchAgentValues.filter { supported.contains($0) }
        return ordered.isEmpty ? ["claude"] : ordered
    }

    /// Switch agent: model/effort/toggles reseed from the machine's defaults
    /// for the NEW agent (EXP-437 — they are per-agent), falling back to the
    /// agent's static defaults, then clamp to what it supports.
    public func selectAgent(_ value: String, device: SteerDevice?) {
        guard value != agent else { return }
        agent = value
        applyAgentDefaults(for: value, device: device)
        pickedLogin = nil
    }

    /// The newly resolved machine may not run the chosen agent.
    public func clampAgent(to device: SteerDevice?) {
        let available = availableAgents(for: device)
        if !available.contains(agent) {
            selectAgent(available.first ?? "claude", device: device)
        }
    }

    /// After anything that can re-resolve the machine: clamp the agent, and
    /// when the pool settled on a DIFFERENT machine, reseed from its
    /// defaults exactly like an explicit pick would (EXP-437).
    public func reconcile(device: SteerDevice?) {
        clampAgent(to: device)
        if device?.deviceId != lastSeededDeviceId { seed(from: device) }
    }

    // MARK: - Seeding

    /// Reseed agent + every option from the resolved machine's advertised
    /// defaults (EXP-437). Runs on open and on every device switch.
    /// EXP-1278: the previous machine's login (`pickedLogin`) keeps the
    /// whole pick when the new machine has that login too (same agent +
    /// email) — model, effort and the toggles stay as the person left them.
    /// EXP-1277: the carried model is still clamped to the agent's list, so a
    /// blank from an unseeded state never rides a device switch.
    public func seed(from device: SteerDevice?) {
        if let carried = AccountOptions.carried(accountOptions(on: device), previous: pickedLogin),
           carried.agent == agent,
           availableAgents(for: device).contains(carried.agent) {
            account = carried.id
            pickedLogin = carried
            model = Self.seedModel(model, for: agent)
            lastSeededDeviceId = device?.deviceId
            return
        }
        let available = availableAgents(for: device)
        if let advertised = device?.defaultLaunchAgent {
            agent = advertised
        } else if !available.contains(agent) {
            // Nothing advertised: keep the current agent when the machine
            // can run it, else fall back exactly like `clampAgent`.
            agent = available.first ?? "claude"
        }
        applyAgentDefaults(for: agent, device: device)
        // EXP-1158: the machine's LAST USED login decides the agent too —
        // the options list is every login it reports and the last used one is
        // its first row. Only when that agent is actually runnable here: a
        // login for an agent the machine cannot start is still a login, but it
        // is not a seed. The id lands VERBATIM (`system` included).
        if let option = AccountOptions.lastUsed(accountOptions(on: device)),
           available.contains(option.agent) {
            if option.agent != agent {
                agent = option.agent
                applyAgentDefaults(for: agent, device: device)
            }
            account = option.id
        }
        pickedLogin = selectedAccount(in: accountOptions(on: device))
        lastSeededDeviceId = device?.deviceId
    }

    /// The per-agent half: reset to [value]'s static defaults, then overlay
    /// what the machine advertises FOR THAT AGENT.
    /// #EXP-2746: a phone's local agent starts on the model the phone has
    /// active (none = the first), web `deviceSeed`.
    private func applyAgentDefaults(for value: String, device: SteerDevice?) {
        let advertised = device?.agentDefaults(for: value)
        let active = LaunchVocabulary.isLocalAgent(value) ? PhoneRunnerSpec.activeModel(device?.models) : nil
        model = Self.seedModel(active ?? advertised?.model, for: value)
        effort = Self.seedEffort(advertised?.effort, for: value)
        account = ""
    }

    /// An advertised model, validated against the agent's contract list;
    /// absent, blank or unknown = the agent's contract default (every model
    /// is explicit).
    public static func seedModel(_ value: String?, for agent: String) -> String {
        LaunchVocabulary.seedModel(value, for: agent, fallback: LaunchVocabulary.defaultModel(for: agent))
    }

    /// An advertised effort/reasoning/thinking value; blank or unknown = the
    /// "CLI default" row (omit the flag).
    public static func seedEffort(_ value: String?, for agent: String) -> String {
        guard let value, LaunchVocabulary.effortValues(for: agent).contains(value) else {
            return LaunchVocabulary.cliDefault
        }
        return value
    }

    // MARK: - Accounts (EXP-825/EXP-872)

    /// EXP-872: the ONE launch list — every signed-in login the picked machine
    /// reports, across agents, the machine's last used login first
    /// (`AccountOptions.flatten`). Picking one picks its agent too: there is
    /// no separate agent pick any more.
    ///
    /// A machine that reports NO login still offers a row per runnable agent,
    /// named by the agent itself — there is nothing better to say, and a
    /// composer with no picker at all would hide which agent starts. Its id is
    /// blank: the start names no account.
    public func accountOptions(on device: SteerDevice?) -> [AccountOption] {
        // #EXP-2746: a phone's local agent has no login.
        if let device, !device.agentIds.isEmpty, device.agentIds.allSatisfy(LaunchVocabulary.isLocalAgent) {
            return []
        }
        let options = AccountOptions.flatten(
            accounts: device?.agentAccounts,
            usage: device?.agentUsage,
            launchDefaults: device?.launchDefaults
        )
        if !options.isEmpty { return options }
        let agents = availableAgents(for: device)
        let lastUsedAgent = device?.defaultLaunchAgent ?? agents.first
        return agents.map { value in
            AccountOption(
                id: "",
                agent: value,
                email: LaunchVocabulary.agentLabel(value),
                isLastUsed: value == lastUsedAgent
            )
        }
    }

    /// Which option the trigger reads as: the exact pick, else that agent's
    /// first login (its last used one — what an unnamed start runs on, after
    /// an agent clamp reset the account), else the first row — the picker
    /// never renders blank.
    public func selectedAccount(in options: [AccountOption]) -> AccountOption? {
        options.first { $0.agent == agent && $0.id == account }
            ?? options.first { $0.agent == agent }
            ?? options.first
    }

    /// EXP-872: take BOTH halves of a picked option — the agent reseeds the
    /// per-agent options (`selectAgent` clears the account), then the login
    /// lands on top, VERBATIM (EXP-1158); a blank id = the last used login.
    public func selectAccount(_ option: AccountOption, device: SteerDevice?) {
        selectAgent(option.agent, device: device)
        account = option.id
        pickedLogin = option
    }

    // MARK: - Wire

    /// The chosen options in `sessions.send` form — shared by every new
    /// session (chat, agent, child).
    public func buildOptions() -> SessionLaunchOptions {
        // #EXP-2746 (phone-runner.json): a phone's local agent carries its
        // model only: no account, effort, MCP servers, skills or computer use.
        if isLocal { return SessionLaunchOptions(cli: agent, model: wireModel) }
        return SessionLaunchOptions(
            cli: agent,
            // EXP-1158: the picked id VERBATIM; blank (or a legacy `system`)
            // = unnamed = the machine's last used login.
            account: AccountOptions.wireAccount(account),
            // EXP-1277: clamped once more on the way out — the server takes
            // contract values only (`seedModel` turns a blank into the default).
            model: wireModel,
            effort: LaunchVocabulary.wireEffort(effort),
            // S-3: no plan mode (contract `launchKeys`).
            // #EXP-1899: only an opt-out rides out (untouched or switched
            // back on = the run follows the device's switch); the composer
            // clears the pick on every device change, and the row exists only
            // where `ComposerMenu.computerUseOffered`.
            computerUse: computerUse == false ? false : nil,
            // EXP-792: omitted when nothing is picked.
            mcpServerIds: mcpServerIds.isEmpty ? nil : mcpServerIds,
            // #EXP-1661: omitted when nothing is picked.
            skillIds: skillIds.isEmpty ? nil : skillIds
        )
    }

    /// #EXP-2746: the picked agent is a phone's on-device one.
    public var isLocal: Bool { LaunchVocabulary.isLocalAgent(agent) }

    /// The model as the wire carries it: always a contract value for the
    /// agent (no blank, ever).
    public var wireModel: String {
        Self.seedModel(model, for: agent)
    }

    // MARK: - EXP-1249: the composer "+" menu's per-run picks

    /// The team MCP servers this run gets (`McpServers.preselect` seeds it).
    public var mcpServerIds: [String] = []
    /// #EXP-1661: the team skills this run gets (`Skills.preselectSkillIds`
    /// seeds it).
    public var skillIds: [String] = []
    /// Per-run computer use: the person's explicit pick; nil = untouched =
    /// on, following the device's switch (only `false` goes on the wire).
    public var computerUse: Bool?
}
