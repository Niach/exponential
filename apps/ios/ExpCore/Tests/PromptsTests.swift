import Foundation
import XCTest
@testable import ExpCore

// EXP-1215: every confirm/choice prompt's wording, locked against the ONE
// contract fixture `domain-contract/fixtures/prompts.json` (web
// `prompts.test.ts`, Android `PromptsTest`): the entry key set, every
// title/body variant, the params, the actions (id, label, role, display
// order) and the focus. #EXP-2514: the core renders them (`prompts_*`); this
// replays the fixture through the binding and the wrappers. A key added to
// the fixture without a wrapper fails instead of being silently ignored.
final class PromptsTests: XCTestCase {
    private var fixtureURL: URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/prompts.json")
    }

    private func fixture() throws -> [String: Any] {
        let root = try JSONSerialization.jsonObject(with: try Data(contentsOf: fixtureURL))
        return try XCTUnwrap(root as? [String: Any])
    }

    private func prompts() throws -> [String: [String: Any]] {
        try XCTUnwrap(try fixture()["prompts"] as? [String: [String: Any]])
    }

    /// Keys that explain an entry (not copy a card shows).
    private let structuralKeys: Set<String> = ["params", "actions", "focus", "variants", "slot"]

    func testRoles() throws {
        let roles = try XCTUnwrap(try fixture()["roles"] as? [String])
        XCTAssertEqual(PromptRole.allCases.map(\.rawValue), roles)
    }

    /// #EXP-2514: every entry as the core renders it (`prompts_specs`).
    private func specs() throws -> [DcPromptSpec] { try promptsSpecs() }

    /// Every wrapper's id, so a fixture entry without one fails.
    private let wrapperIds: [String] = [
        Prompts.DeleteIssue.id, Prompts.DeleteIssues.id, Prompts.PurgeIssue.id, Prompts.DeleteFile.id,
        Prompts.MoveIssue.id, Prompts.MergeIssuePr.id, Prompts.MergeRunPr.id, Prompts.MergeNowPr.id,
        Prompts.StopRun.id, Prompts.ResumeRun.id, Prompts.DeleteTrigger.id, Prompts.DeleteAction.id,
        Prompts.RemoveDevice.id, Prompts.RemoveDeviceShare.id, Prompts.UnshareDevice.id, Prompts.DeleteTeam.id, Prompts.TrashBoard.id,
        Prompts.DeleteLabel.id, Prompts.RemoveMember.id, Prompts.LeaveTeam.id, Prompts.MakeOwner.id,
        Prompts.MakeMember.id, Prompts.RemoveRepository.id, Prompts.UnlinkSignInMethod.id,
        Prompts.RemovePassword.id, Prompts.RemovePasskey.id, Prompts.DeleteAccount.id, Prompts.RemoveServer.id,
        Prompts.RotateWebhookSecret.id, Prompts.RevokeMcpClient.id, Prompts.ExponentialUiConsent.id,
        Prompts.ExponentialUiConsentDestructive.id,
    ]

    func testEntryKeySet() throws {
        XCTAssertEqual(Set(wrapperIds).count, wrapperIds.count, "an entry is wrapped twice")
        XCTAssertEqual(Set(wrapperIds), Set(try prompts().keys))
        XCTAssertEqual(Set(try specs().map(\.id)), Set(try prompts().keys))
    }

    func testEveryEntryMatchesTheFixture() throws {
        let fixture = try prompts()
        for entry in try specs() {
            let raw = try XCTUnwrap(fixture[entry.id], entry.id)

            // Every title*/body* string, and no other copy key.
            var texts: [String: String] = [:]
            for (key, value) in raw where !structuralKeys.contains(key) {
                texts[key] = try XCTUnwrap(value as? String, "\(entry.id).\(key)")
            }
            XCTAssertEqual(Dictionary(uniqueKeysWithValues: zip(entry.copyKeys, entry.copyTexts)), texts, entry.id)

            let params = try XCTUnwrap(raw["params"] as? [[String: String]], entry.id)
            XCTAssertEqual(entry.params, params.compactMap { $0["name"] }, entry.id)

            let actions = try XCTUnwrap(raw["actions"] as? [[String: String]], entry.id)
            XCTAssertEqual(
                entry.actions.map { [$0.id, $0.label, PromptRole($0.role).rawValue] },
                actions.map { [$0["id"] ?? "", $0["label"] ?? "", $0["role"] ?? ""] },
                entry.id
            )
            XCTAssertEqual(entry.focus, raw["focus"] as? String, entry.id)
            XCTAssertTrue(entry.actions.contains { $0.id == entry.focus }, entry.id)
        }
    }

    // The fixture's rules every entry keeps.

    func testFocusNeverLandsOnADestructiveAnswer() throws {
        for entry in try specs() {
            let focused = entry.actions.first { $0.id == entry.focus }.map { PromptRole($0.role) }
            XCTAssertNotEqual(focused, .destructive, entry.id)
            XCTAssertNotEqual(focused, .quietDestructive, entry.id)
        }
    }

    func testNoCurlyQuotesOrEmDashes() throws {
        for entry in try specs() {
            for text in entry.copyTexts + entry.actions.map(\.label) {
                XCTAssertFalse(text.contains { "\u{201C}\u{201D}\u{2018}\u{2019}\u{2014}".contains($0) }, text)
            }
        }
    }

    // Filling the variants.

    func testFillsTheParams() {
        let copy = Prompts.MoveIssue.copy(identifier: "EXP-12", board: "Mobile")
        XCTAssertEqual(copy.title, "Move EXP-12 to \"Mobile\"?")
        XCTAssertEqual(copy.body, "It gets a new identifier in that board.")
        XCTAssertEqual(copy.focus, "move")
        XCTAssertEqual(Prompts.DeleteAction.copy(name: "Triage").title, "Delete \"Triage\"?")
        // FEED-149: the team owner's Remove on a teammate's shared row.
        XCTAssertEqual(
            Prompts.RemoveDeviceShare.copy(name: "Acme build server").title,
            "Remove \"Acme build server\" from this team?"
        )
        // #EXP-2305: the device owner takes teams off a device's Sessions.
        XCTAssertEqual(Prompts.UnshareDevice.copy(team: "2 teams").title, "Stop sharing with \"2 teams\"?")
        XCTAssertNil(Prompts.StopRun.copy().body)
        XCTAssertEqual(
            Prompts.RemoveRepository.copy(fullName: "a/b").body,
            "Its pull requests and runs go with it. Boards that use it as their default repository keep none."
        )
    }

    // A value is inserted verbatim in ONE pass: a user-typed name holding
    // another `{param}` is never filled again, whatever the dictionary order;
    // an unnamed placeholder stays.
    func testFillIsASinglePass() {
        XCTAssertEqual(
            Prompts.fill("Delete \"{name}\"?", ["name": "{server}", "server": "Cloud"]),
            "Delete \"{server}\"?"
        )
        XCTAssertEqual(
            Prompts.fill("Delete \"{name}\"?", ["server": "Cloud", "name": "{server}"]),
            "Delete \"{server}\"?"
        )
        XCTAssertEqual(
            Prompts.DeleteTeam.copy(name: "{name}").title, "Delete \"{name}\"?"
        )
        XCTAssertEqual(Prompts.fill("Move {identifier} to {board}?", ["board": "Mobile"]), "Move {identifier} to Mobile?")
        XCTAssertEqual(Prompts.fill("{a}{a} {b}", ["a": "x", "b": "{"]), "xx {")
        XCTAssertEqual(Prompts.fill("no params", ["a": "x"]), "no params")
        XCTAssertEqual(Prompts.fill("{a}", [:]), "{a}")
    }

    func testCountVariants() {
        XCTAssertEqual(Prompts.DeleteIssues.copy(count: 1).title, "Move 1 issue to trash?")
        XCTAssertEqual(
            Prompts.DeleteIssues.copy(count: 1).body,
            "After 30 days it is deleted with its comments and files. Until then anyone on the team can restore it in team settings."
        )
        XCTAssertEqual(Prompts.DeleteIssues.copy(count: 3).title, "Move 3 issues to trash?")
        XCTAssertEqual(
            Prompts.DeleteIssues.copy(count: 3).body,
            "After 30 days they are deleted with their comments and files. Until then anyone on the team can restore them in team settings."
        )
        XCTAssertEqual(Prompts.PurgeIssue.copy(identifier: "EXP-12").title, "Delete EXP-12?")
    }

    func testMergeVariants() {
        XCTAssertEqual(Prompts.MergeIssuePr.copy(number: 42, issueCount: 1).title, "Merge PR #42?")
        XCTAssertEqual(Prompts.MergeNowPr.copy(number: 42, stack: false).title, "Merge PR #42 now?")
        XCTAssertEqual(Prompts.MergeNowPr.copy(number: 42, stack: true).title, "Merge the stack now?")
        XCTAssertEqual(Prompts.MergeNowPr.copy(number: 42, stack: false).body, "It skips the merge queue's tests.")
        XCTAssertEqual(Prompts.MergeNowPr.copy(number: 42, stack: false).focus, "cancel")
        XCTAssertEqual(Prompts.MergeIssuePr.copy(number: 42, issueCount: 1).body, "It is squash-merged.")
        XCTAssertEqual(
            Prompts.MergeIssuePr.copy(number: nil, issueCount: 3).title, "Merge this pull request?"
        )
        XCTAssertEqual(
            Prompts.MergeIssuePr.copy(number: nil, issueCount: 3).body,
            "It is squash-merged. It covers 3 issues."
        )
        XCTAssertEqual(Prompts.MergeRunPr.copy(number: 7).title, "Merge PR #7?")
        XCTAssertEqual(Prompts.MergeRunPr.copy(number: nil).title, "Merge this pull request?")
    }

    func testDeviceAndServerVariants() {
        XCTAssertEqual(Prompts.ResumeRun.copy(device: "Studio").title, "Resume this session on Studio?")
        XCTAssertEqual(Prompts.ResumeRun.copy(device: nil).title, "Resume this session?")
        XCTAssertEqual(Prompts.ResumeRun.copy(device: "").title, "Resume this session?")
        XCTAssertEqual(
            Prompts.DeleteAccount.copy(server: "Cloud").title, "Delete your account on Cloud?"
        )
        XCTAssertEqual(Prompts.DeleteAccount.copy(server: nil).title, "Delete your account?")
    }

    /// VAPP-107: the destructive consent rule (web `destructiveTool`, desktop
    /// `destructive_tool`): a word of the tool or its op.
    func testDestructiveTool() {
        XCTAssertTrue(Prompts.destructiveTool("exponential_issues", op: "delete"))
        XCTAssertTrue(Prompts.destructiveTool("exponential_pr", op: "merge"))
        XCTAssertTrue(Prompts.destructiveTool("harness_trash"))
        XCTAssertFalse(Prompts.destructiveTool("exponential_issues", op: "get"))
        XCTAssertFalse(Prompts.destructiveTool("exponential_sessions_send", op: "endless"))
        XCTAssertEqual(
            Prompts.exponentialUiConsent(tool: "exponential_pr", destructive: true).actions.first { $0.id == "allow" }?.role,
            .destructive
        )
    }
}
