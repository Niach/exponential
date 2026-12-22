import Foundation
import XCTest
@testable import ExpCore

/// EXP-1277: the Agent page composer's launch options are SENDABLE from the
/// first render — claude's model is never blank, whichever path built or
/// reseeded the state. A blank rendered an empty Model chip and the server
/// refused the start ("Unknown claude model").
@MainActor
final class LaunchOptionsStateTests: XCTestCase {
    private func device(
        id: String,
        agents: [String] = ["claude"],
        claudeEmail: String? = "work@x.test",
        claudeModel: String? = nil,
        defaultAgent: String? = nil
    ) -> SteerDevice {
        var accounts: [String: AgentAccount] = [:]
        if let claudeEmail {
            accounts["claude"] = AgentAccount(
                signedIn: true,
                email: claudeEmail,
                profiles: [
                    AgentAccountProfile(id: "\(id)-p", active: true, signedIn: true, email: claudeEmail, health: "ok"),
                ]
            )
        }
        return SteerDevice(
            deviceId: id,
            deviceLabel: id,
            agents: agents,
            agentAccounts: accounts.isEmpty ? nil : accounts,
            launchDefaults: DeviceLaunchDefaults(
                defaultAgent: defaultAgent,
                agents: claudeModel.map { ["claude": AgentLaunchDefaults(model: $0)] }
            )
        )
    }

    func testFreshStateIsASendableClaudeLaunch() {
        let state = LaunchOptionsState()
        XCTAssertEqual(state.agent, "claude")
        XCTAssertEqual(state.model, DomainContract.deviceAgentDefaultsModel)
        XCTAssertEqual(state.buildOptions().model, "opus")
    }

    func testSeedWithoutADeviceKeepsAValidModel() {
        let state = LaunchOptionsState()
        state.seed(from: nil)
        XCTAssertEqual(state.model, "opus")
        XCTAssertEqual(state.buildOptions().model, "opus")
    }

    func testSeedTakesTheMachinesAdvertisedModel() {
        let state = LaunchOptionsState()
        state.seed(from: device(id: "mac", claudeModel: "haiku"))
        XCTAssertEqual(state.model, "haiku")
        // An advertised value outside today's contract falls back, never
        // blank (another login, so nothing carries over from the first box).
        state.seed(from: device(id: "other", claudeEmail: "else@x.test", claudeModel: "future-model"))
        XCTAssertEqual(state.model, "opus")
        // Owner 2026-12-21: Sonnet is retired; a machine still advertising it
        // reads as the default Opus (5.6).
        state.seed(from: device(id: "old", claudeEmail: "old@x.test", claudeModel: "sonnet"))
        XCTAssertEqual(state.model, "opus")
    }

    func testCarryOverKeepsTheLoginAndClampsTheModel() {
        let state = LaunchOptionsState()
        let mac = device(id: "mac")
        state.seed(from: mac)
        state.selectAccount(state.accountOptions(on: mac)[0], device: mac)
        state.model = "haiku"
        // Same login on the next machine (EXP-1278): the pick carries over.
        let laptop = device(id: "laptop", claudeModel: "haiku")
        state.seed(from: laptop)
        XCTAssertEqual(state.account, "laptop-p")
        XCTAssertEqual(state.model, "haiku")
        // A blank that slipped in (an unseeded state) is repaired on the way.
        state.model = ""
        state.seed(from: device(id: "third"))
        XCTAssertEqual(state.model, "opus")
    }

    func testSameAgentAccountPickNeverBlanksTheModel() {
        let state = LaunchOptionsState()
        let mac = device(id: "mac")
        // The agent is already claude, so `selectAgent` early-returns.
        state.selectAccount(state.accountOptions(on: mac)[0], device: mac)
        XCTAssertEqual(state.model, "opus")
        XCTAssertEqual(state.buildOptions().model, "opus")
    }

    func testWireNeverCarriesABlankClaudeModel() {
        let state = LaunchOptionsState()
        state.model = ""
        XCTAssertEqual(state.buildOptions().model, "opus")
        state.model = "not-a-model"
        XCTAssertEqual(state.buildOptions().model, "opus")
    }

    func testCodexSeedsItsExplicitContractDefault() {
        let state = LaunchOptionsState()
        // No login reported: the per-agent fallback rows, codex last used.
        let box = device(id: "box", agents: ["claude", "codex"], claudeEmail: nil, defaultAgent: "codex")
        state.seed(from: box)
        XCTAssertEqual(state.agent, "codex")
        XCTAssertEqual(state.model, DomainContract.deviceAgentDefaultsCodexModel)
        XCTAssertEqual(state.buildOptions().model, "gpt-6.3-astra")
        // A blank (a pre-explicit "CLI default") never rides the wire.
        state.model = ""
        XCTAssertEqual(state.buildOptions().model, "gpt-6.3-astra")
    }

    func testReconcileSeedsOnlyOnAnotherMachine() {
        let state = LaunchOptionsState()
        let mac = device(id: "mac", claudeModel: "opus")
        state.reconcile(device: mac)
        XCTAssertEqual(state.model, "opus")
        state.model = "haiku"
        // The same machine again keeps the person's edit.
        state.reconcile(device: mac)
        XCTAssertEqual(state.model, "haiku")
    }

    // EXP-1291: the options in `sessions.send` form — the agent rides as
    // `cli`, nothing picked = no MCP list, and an untouched computer-use
    // flip stays off the wire.
    func testBuildOptionsIsTheSendForm() {
        let state = LaunchOptionsState()
        let claude = state.buildOptions()
        XCTAssertEqual(claude.cli, "claude")
        // S-3: plan mode left the launch keys (and the type).
        XCTAssertNil(claude.mcpServerIds)
        XCTAssertNil(claude.skillIds)
        XCTAssertNil(claude.computerUse)
        XCTAssertNil(claude.account)

        state.selectAgent("codex", device: device(id: "mac", agents: ["claude", "codex"]))
        state.mcpServerIds = ["m-1"]
        state.skillIds = ["s-1"]
        state.computerUse = false
        let codex = state.buildOptions()
        XCTAssertEqual(codex.cli, "codex")
        XCTAssertEqual(codex.mcpServerIds, ["m-1"])
        XCTAssertEqual(codex.skillIds, ["s-1"])
        XCTAssertEqual(codex.computerUse, false)
        // #EXP-1899: switched back on = follows the device: no key.
        state.computerUse = true
        XCTAssertNil(state.buildOptions().computerUse)
    }

    // #EXP-1734: opus is the one claude default, and a machine row still
    // carrying the retired subagent/thread models decodes and seeds as before.
    func testOpusIsTheDefaultAndOldModelKeysAreIgnored() throws {
        XCTAssertEqual(LaunchOptionsState().model, "opus")
        let defaults = try JSONDecoder().decode(
            DeviceLaunchDefaults.self,
            from: Data(#"{"agents":{"claude":{"model":"haiku","subagentModel":"haiku","threadModel":"haiku"}}}"#.utf8)
        )
        let state = LaunchOptionsState()
        state.seed(from: SteerDevice(deviceId: "mac", deviceLabel: "mac", agents: ["claude"], launchDefaults: defaults))
        XCTAssertEqual(state.model, "haiku")
        XCTAssertEqual(state.buildOptions().model, "haiku")
    }
}
