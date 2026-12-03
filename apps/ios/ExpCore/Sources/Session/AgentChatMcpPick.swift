import Foundation

/// #EXP-1793 (composer-menu.json `mcpPick`, agent-settings.json `mcpRow`):
/// an agent chat's "+" MCP servers pick = its conversation's servers. The
/// seed is the conversation's own pick (`sessions.mcpPicks`) once it exists,
/// else the agent's `mcpServerIds`; a send carries `mcpServerIds` whenever
/// the pick differs from that seed (an empty pick clears), and after the
/// send the pick IS the seed.
public struct AgentChatMcpPick: Equatable, Sendable {
    /// The agent whose conversation the pick rides into (`sessions.send
    /// {agentId, mcpServerIds}`).
    public let agentId: String
    public private(set) var seed: [String]
    public var picked: [String]

    public init(agentId: String, seed: [String]) {
        self.agentId = agentId
        self.seed = seed
        self.picked = seed
    }

    /// What the next send carries: nil = the pick stands (not sent).
    public var outgoing: [String]? {
        Set(picked) == Set(seed) ? nil : picked
    }

    /// A new seed (the conversation's read-back, the agent's change): an
    /// untouched pick follows it, a pending one stays.
    public mutating func reseed(_ next: [String]) {
        if outgoing == nil { picked = next }
        seed = next
    }

    /// The send went out: its pick is the seed now.
    public mutating func sent() {
        seed = picked
    }
}

/// #FEED-316 (composer-menu.json `computerUse`, `conditions.computerUsePick`):
/// a message to an agent's "+" Computer use toggle = that turn's pick,
/// SEEDED from the viewer's conversation with the agent (its synced
/// `sessions.computer_use`; no conversation yet = off). A send carries the
/// key only while the row shows and the pick differs from the seed
/// (`ComposerMenu.computerUseSendKey`); after the send the pick IS the seed.
public struct AgentChatComputerUsePick: Equatable, Sendable {
    /// The agent whose conversation the pick rides into.
    public let agentId: String
    public private(set) var seed: Bool
    /// nil = untouched (the toggle shows the seed).
    public var picked: Bool?

    public init(agentId: String, seed: Bool) {
        self.agentId = agentId
        self.seed = seed
    }

    /// The toggle's state.
    public var on: Bool { picked ?? seed }

    /// What the next send carries (`offered` = the row shows): nil = no key.
    public func outgoing(offered: Bool) -> Bool? {
        ComposerMenu.computerUseSendKey(.agent, offered: offered, on: on, seed: seed)
    }

    /// The conversation's synced value: a pick it now holds is the seed again.
    public mutating func reseed(_ next: Bool) {
        seed = next
        if picked == next { picked = nil }
    }

    /// The send went out: its pick is the seed now.
    public mutating func sent() {
        seed = on
        picked = nil
    }
}
