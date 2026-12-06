import Foundation

// #EXP-1859 (agent-settings.json `voice.wake`, phase d of #EXP-1847): wake
// phrases per agent. The member's voice device listens for the phrases of
// `wakeListeners` (the voice agent first, then the team agents the member
// switched on); a TEAM agent's page carries the member's `wake-word` row
// (`wakeRow`), a flip goes through `wakeToggle` (the server applies the same
// rule in `voice.wakeAgent`). Phones have no wake word of their own: the row
// chooses who listens on the voice device. #EXP-2514 (P5b of #EXP-2408):
// the rules are the shared domain core's (`agent_wake_*`, 3-5x faster than
// the Swift port: the phrase folding and edit distances run in Rust).
extension AgentSettings {
    public enum Wake {
        /// The row's id in `VoiceRows.rows` (team agents' pages only).
        public static let rowId = "wake-word"
        public static let maxListeners = 5
        public static let maxIds = 32

        public enum Copy {
            public static let wakeWord = "Wake word"
            public enum Errors {
                public static let wakeTooShort = "The wake phrase needs at least 6 letters"
                public static let wakeClash = "Sounds like {agent}'s wake phrase"
                public static let wakeCap = "At most 5 agents listen at once"
            }
        }
    }

    /// An agent as synced (the fields the wake rules read).
    public struct WakeAgent: Equatable, Sendable {
        public let id: String
        public let role: String
        public let name: String
        public let voice: AgentVoice

        public init(id: String, role: String, name: String, voice: AgentVoice) {
            self.id = id
            self.role = role
            self.name = name
            self.voice = voice
        }

        /// A team agent (role agent or coordinator), never an Assistant.
        public var isTeamAgent: Bool {
            role == DomainContract.agentRoleAgent || role == DomainContract.agentRoleCoordinator
        }
    }

    public struct WakeListener: Equatable, Sendable {
        public let agentId: String
        public let phrase: String
        public let language: String

        public init(agentId: String, phrase: String, language: String) {
            self.agentId = agentId
            self.phrase = phrase
            self.language = language
        }
    }

    public struct WakeRowState: Equatable, Sendable {
        public let on: Bool
        /// Why an agent that is on does not listen (nil = none).
        public let error: String?

        public init(on: Bool, error: String?) {
            self.on = on
            self.error = error
        }
    }

    public struct WakeToggleResult: Equatable, Sendable {
        public let wakeWord: Bool
        public let wakeAgentIds: [String]
        /// The refusal's copy (nil = applied).
        public let error: String?

        public init(wakeWord: Bool, wakeAgentIds: [String], error: String?) {
            self.wakeWord = wakeWord
            self.wakeAgentIds = wakeAgentIds
            self.error = error
        }
    }

    /// `wakeListeners` (`listenersCases`): nobody without Wake word, a voice
    /// device or a voice agent; else the voice agent, then the switched-on
    /// team agents in order (skipping the unknown, Assistants, repeats, too
    /// short or clashing phrases), at most `maxListeners`.
    public static func wakeListeners(_ settings: Voice.Settings, agents: [WakeAgent]) -> [WakeListener] {
        dc([]) {
            try agentWakeListeners(input: settings.dcWake(agents)).map {
                WakeListener(agentId: $0.agentId, phrase: $0.phrase, language: $0.language)
            }
        }
    }

    /// The `wake-word` row (`rowCases`): on = Wake word on and the id
    /// switched on; the error says why an agent that is on does not listen.
    public static func wakeRow(_ settings: Voice.Settings, agents: [WakeAgent], agentId: String) -> WakeRowState {
        dc(WakeRowState(on: false, error: nil)) {
            let row = try agentWakeRow(input: settings.dcWake(agents), agentId: agentId)
            return WakeRowState(on: row.on, error: row.error)
        }
    }

    /// A flip (`toggleCases`): off = the id leaves (Wake word unchanged); on
    /// = refused when too short, clashing or over the cap (counted as if
    /// Wake word were on, the agent itself left out), else appended once and
    /// Wake word turns on. An agent that is not a team agent changes nothing
    /// (the server answers NOT_FOUND).
    public static func wakeToggle(
        _ settings: Voice.Settings, agents: [WakeAgent], agentId: String, on: Bool
    ) -> WakeToggleResult {
        dc(WakeToggleResult(wakeWord: settings.wakeWord, wakeAgentIds: settings.wakeAgentIds, error: nil)) {
            let toggle = try agentWakeToggle(input: settings.dcWake(agents), agentId: agentId, on: on)
            return WakeToggleResult(wakeWord: toggle.wakeWord, wakeAgentIds: toggle.wakeAgentIds, error: toggle.error)
        }
    }
}
