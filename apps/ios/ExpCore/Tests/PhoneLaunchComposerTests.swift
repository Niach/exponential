import Foundation
import XCTest
@testable import ExpCore

/// #EXP-2746 (phone-runner.json, composer-menu.json): the launch composer
/// offers an online phone like the web: its `local` agent, the `localModel`
/// rows (each disabled until the phone holds it), seeded on the active one,
/// and a send of `{cli: local, model}` only.
@MainActor
final class PhoneLaunchComposerTests: XCTestCase {
    private func item(_ model: String, state: String = "installed", active: Bool? = nil) -> DeviceModels.Item {
        DeviceModels.Item(
            id: "llm.\(model)", kind: "llm", role: "chat", name: model, bytes: 1, state: state, active: active
        )
    }

    private func phone(agents: [String]? = ["local"], items: [DeviceModels.Item]) -> SteerDevice {
        SteerDevice(
            deviceId: "phone-1",
            deviceLabel: "Danny's iPhone",
            agents: agents,
            caps: ["local-model"],
            kind: "phone",
            platform: "ios",
            models: DeviceModels.Report(dir: "", items: items)
        )
    }

    private let desktop = SteerDevice(deviceId: "mac", deviceLabel: "mac", agents: ["claude", "codex", "local"], kind: "desktop")

    // MARK: - Runnable agents

    func testPhoneRunsOnlyLocal() {
        let device = phone(agents: ["local", "claude"], items: [])
        XCTAssertTrue(device.isPhone)
        XCTAssertEqual(device.agentIds, ["local"])
        XCTAssertTrue(device.hasRunnableAgent)
        XCTAssertEqual(LaunchVocabulary.agents(of: device), ["local"])
        XCTAssertFalse(device.agentNotReady("local"))
        // No model downloaded: the row advertises no agent, nothing runs.
        let empty = phone(agents: [], items: [])
        XCTAssertFalse(empty.hasRunnableAgent)
        XCTAssertTrue(empty.agentNotReady("local"))
        // An absent list is no claude on a phone.
        XCTAssertEqual(phone(agents: nil, items: []).agentIds, [])
    }

    func testDesktopsAndServersNeverRunLocal() {
        XCTAssertFalse(desktop.isPhone)
        XCTAssertEqual(desktop.agentIds, ["claude", "codex"])
        XCTAssertEqual(LaunchVocabulary.agents(of: desktop), ["claude", "codex"])
        XCTAssertEqual(SteerDevice(deviceId: "old", deviceLabel: "old").agentIds, ["claude"])
    }

    func testRowMappingKeepsAPhonesLocalAgentOnly() throws {
        func map(_ kind: String) throws -> SteerDevice {
            let json = #"{"id":"r","user_id":"me","device_id":"d","label":"x","kind":"\#(kind)","agents":["local","claude"],"caps":[],"last_seen_at":"2026-08-03T10:00:00.000Z"}"#
            let entity = try JSONDecoder().decode(DeviceEntity.self, from: Data(json.utf8))
            return SteerDevice(entity: entity, currentUserId: "me")
        }
        XCTAssertEqual(try map("phone").agents, ["local"])
        XCTAssertEqual(try map("desktop").agents, ["claude"])
        XCTAssertEqual(try map("server").agents, ["claude"])
    }

    // MARK: - Vocabulary

    func testLabelsFollowTheFixture() {
        XCTAssertEqual(LaunchVocabulary.agentLabel("local"), "On-device")
        XCTAssertEqual(LaunchVocabulary.modelLabel("qwen3.5-2b"), "Qwen 3.5 2B")
        XCTAssertEqual(LaunchVocabulary.modelLabel("qwen3.5-0.8b"), "Qwen 3.5 0.8B")
        XCTAssertEqual(LaunchVocabulary.modelValues(for: "local"), DomainContract.localModelValues)
        XCTAssertEqual(LaunchVocabulary.effortValues(for: "local"), [])
        XCTAssertEqual(LaunchVocabulary.defaultModel(for: "local"), "qwen3.5-2b")
        // Unchanged for the coding agents.
        XCTAssertEqual(LaunchVocabulary.modelValues(for: "claude"), DomainContract.codingModelValues)
        XCTAssertEqual(LaunchVocabulary.effortValues(for: "codex"), DomainContract.codexEffortValues)
    }

    func testInstalledAndActiveModels() {
        let report = DeviceModels.Report(dir: "", items: [
            item("qwen3.5-0.8b"),
            item("qwen3.5-2b", active: true),
            DeviceModels.Item(id: "ui.x", kind: "ui", role: "ui", name: "x", bytes: 1, state: "installed"),
        ])
        XCTAssertEqual(PhoneRunnerSpec.installedModels(report), ["qwen3.5-0.8b", "qwen3.5-2b"])
        XCTAssertEqual(PhoneRunnerSpec.activeModel(report), "qwen3.5-2b")
        XCTAssertEqual(PhoneRunnerSpec.activeModel(.init(dir: "", items: [item("qwen3.5-0.8b")])), "qwen3.5-0.8b")
        XCTAssertNil(PhoneRunnerSpec.activeModel(.init(dir: "", items: [item("qwen3.5-2b", state: "downloading")])))
        XCTAssertNil(PhoneRunnerSpec.activeModel(nil))
    }

    func testModelRowsDisableWhatThePhoneDoesNotHold() {
        let device = phone(items: [item("qwen3.5-0.8b"), item("qwen3.5-2b", state: "downloading")])
        XCTAssertEqual(LaunchVocabulary.modelChoices(agent: "local", device: device), [
            .init(value: "qwen3.5-2b", label: "Qwen 3.5 2B", disabled: true),
            .init(value: "qwen3.5-0.8b", label: "Qwen 3.5 0.8B", disabled: false),
        ])
        XCTAssertTrue(LaunchVocabulary.modelChoices(agent: "claude", device: desktop).allSatisfy { !$0.disabled })
    }

    // MARK: - The launch state

    func testPickingThePhoneSeedsLocalOnTheActiveModel() {
        let state = LaunchOptionsState()
        let device = phone(items: [item("qwen3.5-2b"), item("qwen3.5-0.8b", active: true)])
        state.reconcile(device: device)
        XCTAssertEqual(state.agent, "local")
        XCTAssertEqual(state.model, "qwen3.5-0.8b")
        XCTAssertTrue(state.isLocal)
        XCTAssertEqual(state.accountOptions(on: device), [])
        // Back to a desktop: a coding agent again.
        state.reconcile(device: desktop)
        XCTAssertEqual(state.agent, "claude")
        XCTAssertEqual(state.model, LaunchVocabulary.defaultModel(for: "claude"))
    }

    func testTheSendCarriesTheModelOnly() throws {
        let state = LaunchOptionsState()
        state.reconcile(device: phone(items: [item("qwen3.5-2b", active: true)]))
        state.mcpServerIds = ["m"]
        state.skillIds = ["s"]
        state.computerUse = false
        state.account = "p"
        XCTAssertEqual(state.buildOptions(), SessionLaunchOptions(cli: "local", model: "qwen3.5-2b"))
        let input = SessionsSendInput.newChat(
            teamId: "t", deviceId: "phone-1", options: state.buildOptions(), text: "hi"
        )
        let json = try JSONSerialization.jsonObject(with: JSONEncoder().encode(input)) as? [String: Any]
        XCTAssertEqual(json?["deviceId"] as? String, "phone-1")
        XCTAssertEqual(json?["cli"] as? String, "local")
        XCTAssertEqual(json?["model"] as? String, "qwen3.5-2b")
        XCTAssertNil(json?["effort"])
        XCTAssertNil(json?["account"])
        XCTAssertNil(json?["repositoryId"])
    }

    // MARK: - The New composer (#EXP-2696)

    /// A phone's device tab: the Model alone (no Account, no Repository);
    /// a desktop's keeps repository, model + effort and account.
    func testAPhonesDeviceTabRowIsTheModelAlone() {
        let row = NewComposer.composerBottomRow(kind: .device, local: true)
        XCTAssertEqual(row.fields, [NewComposer.Field(id: .model, mode: .pick)])
        XCTAssertEqual(row.action, .send)
        XCTAssertEqual(NewComposer.composerBottomRow(kind: .device).fields.map(\.id), [.repository, .model, .account])
        // `local` never touches the other tabs.
        XCTAssertEqual(NewComposer.composerBottomRow(kind: .agent, local: true), NewComposer.composerBottomRow(kind: .agent))
        XCTAssertEqual(NewComposer.composerBottomRow(kind: .issue, local: true), NewComposer.composerBottomRow(kind: .issue))
    }

    /// The context row's rule (composer-context-row.json `local`): a phone
    /// has no account value; start and device follow the usual rules.
    func testAPhoneHasNoAccountValue() {
        let launch = ComposerContextRow.contextRow(.init(surface: .launch, recipient: .temporary, multiTeam: true, local: true))
        XCTAssertEqual(launch, .init(start: .teams, device: .pick, account: nil))
        let session = ComposerContextRow.contextRow(
            .init(surface: .session, live: true, canSteer: true, deviceOnline: true, local: true)
        )
        XCTAssertEqual(session, .init(start: nil, device: .move, account: nil))
        XCTAssertEqual(
            ComposerContextRow.contextRow(.init(surface: .session, live: true, canSteer: true, deviceOnline: true)).account,
            .switch
        )
    }

    // MARK: - The "+" menu

    func testEffortRowDropsWithItsSeparators() {
        let conditions = ComposerMenu.Conditions(temporary: true, device: true, model: true)
        let layout = ComposerMenu.composerMenuLayout(conditions, surface: .launch, hidden: [.effort])
        let ids = layout.compactMap { entry -> ComposerMenu.RowId? in
            if case let .row(row) = entry { return row.id }
            return nil
        }
        XCTAssertFalse(ids.contains(.effort))
        // #EXP-2668: Device left the "+" (the composer's bottom row holds it).
        XCTAssertEqual(ids, [.addFile, .implementIssue, .model])
        XCTAssertNotEqual(layout.last, .separator)
        for (a, b) in zip(layout, layout.dropFirst()) {
            XCTAssertFalse(a == .separator && b == .separator)
        }
        // Without `hidden` the row stays.
        XCTAssertTrue(ComposerMenu.composerMenuLayout(conditions, surface: .launch).contains(.row(ComposerMenu.row(.effort))))
    }
}
