import Foundation
import XCTest
@testable import ExpCore

// EXP-1270 (EXP-1259 D6): the Getting started model, locked ×4 against
// `getting-started.json` — every case (pointer AND phone), the WHOLE expected
// object, the same cases web, the desktop and Android replay.
final class GettingStartedTests: XCTestCase {
    private struct Fixture: Decodable {
        struct Step: Decodable {
            let key: String
            let title: String
            let icon: String
            let target: String
            let needsDevice: Bool?
            let needsRepository: Bool?
            let needsRunner: Bool?
            let needsBoard: Bool?
            let core: Bool?
            let optional: Bool?
            let visibleWhen: String?
            let phones: Bool
            let why: String
            let cta: String
        }
        struct Signals: Decodable {
            let hasBoard: Bool
            let hasIssue: Bool
            let hasRepository: Bool
            let hasPushedCode: Bool
            let hasRunner: Bool
            let hasGreenRun: Bool
            let githubInstalled: Bool
            let hasDesktopDevice: Bool
            let hasServerDevice: Bool
            let hasCodingSession: Bool
            let hasInvitedTeam: Bool
            let mcpConnected: Bool
            let hasWidget: Bool
        }
        struct Permissions: Decodable {
            let canManageMembers: Bool
            let canManageWidgets: Bool
        }
        struct Entry: Decodable {
            let key: String
            let done: Bool
            let target: String
            let next: Bool
            let group: String
        }
        struct Expected: Decodable {
            let entries: [Entry]
            let work: String?
            let done: Int
            let total: Int
            let progress: String
            let complete: Bool
        }
        struct Case: Decodable {
            let name: String
            let signals: Signals
            let permissions: Permissions
            let platform: String
            let expected: Expected
        }
        struct Docs: Decodable {
            let label: String
            let icon: String
            let url: String
        }
        struct Row: Decodable {
            let height: Double
            let heightPhone: Double
            let iconSize: Double
            let padding: Double
            let expandedPadding: Double
        }
        struct PushCase: Decodable {
            let team: String
            let fullName: String
            let branch: String
            let expected: String
        }
        struct Push: Decodable {
            let title: String
            let language: String
            let commands: [String]
            let cases: [PushCase]
        }
        let title: String
        let progress: String
        let meter: Double
        let docs: Docs
        struct WorkRow: Decodable {
            let label: String
            let cta: String
        }
        let nextLabel: String
        let optionalLabel: String
        let completed: String
        let workRows: [String: WorkRow]
        let maxWidth: Double
        let row: Row
        let testIds: [String: String]
        let steps: [Step]
        let cases: [Case]
        let push: Push
    }

    private func fixture() throws -> Fixture {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/getting-started.json")
        return try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
    }

    func testReplaysEveryCaseAsAWholeObject() throws {
        let cases = try fixture().cases
        XCTAssertTrue(cases.contains { $0.platform == "phone" })
        XCTAssertTrue(cases.contains { $0.platform == "pointer" })
        for c in cases {
            let s = c.signals
            let state = GettingStarted.derive(
                GettingStarted.Signals(
                    hasBoard: s.hasBoard,
                    hasIssue: s.hasIssue,
                    hasRepository: s.hasRepository,
                    hasPushedCode: s.hasPushedCode,
                    hasRunner: s.hasRunner,
                    hasGreenRun: s.hasGreenRun,
                    githubInstalled: s.githubInstalled,
                    hasDesktopDevice: s.hasDesktopDevice,
                    hasServerDevice: s.hasServerDevice,
                    hasCodingSession: s.hasCodingSession,
                    hasInvitedTeam: s.hasInvitedTeam,
                    mcpConnected: s.mcpConnected,
                    hasWidget: s.hasWidget
                ),
                permissions: GettingStarted.Permissions(
                    canManageMembers: c.permissions.canManageMembers,
                    canManageWidgets: c.permissions.canManageWidgets
                ),
                platform: try XCTUnwrap(GettingStarted.Platform(rawValue: c.platform), c.name)
            )
            let expected = GettingStarted.State(
                entries: try c.expected.entries.map { entry in
                    GettingStarted.Entry(
                        key: try XCTUnwrap(GettingStarted.Key(rawValue: entry.key), c.name),
                        done: entry.done,
                        target: try XCTUnwrap(GettingStarted.Target(rawValue: entry.target), c.name),
                        next: entry.next,
                        group: try XCTUnwrap(GettingStarted.Group(rawValue: entry.group), c.name)
                    )
                },
                work: c.expected.work.flatMap(GettingStarted.Work.init(rawValue:)),
                done: c.expected.done,
                total: c.expected.total,
                progress: c.expected.progress,
                complete: c.expected.complete
            )
            XCTAssertEqual(state, expected, c.name)
        }
    }

    func testTheStepsAreTheFixtures() throws {
        let steps = try fixture().steps
        XCTAssertEqual(GettingStarted.steps.count, steps.count)
        for (mine, want) in zip(GettingStarted.steps, steps) {
            XCTAssertEqual(mine.key.rawValue, want.key)
            XCTAssertEqual(mine.title, want.title)
            XCTAssertEqual(GettingStarted.title(mine.key), want.title)
            XCTAssertEqual(mine.icon, want.icon)
            XCTAssertEqual(mine.target.rawValue, want.target)
            XCTAssertEqual(mine.needsDevice, want.needsDevice ?? false)
            XCTAssertEqual(mine.needsRepository, want.needsRepository ?? false)
            XCTAssertEqual(mine.needsRunner, want.needsRunner ?? false)
            XCTAssertEqual(mine.needsBoard, want.needsBoard ?? false)
            XCTAssertEqual(mine.core, want.core ?? false)
            XCTAssertEqual(mine.optional, want.optional ?? false)
            XCTAssertEqual(mine.visibleWhen?.rawValue, want.visibleWhen)
            XCTAssertEqual(mine.phones, want.phones)
            XCTAssertEqual(mine.why, want.why)
            XCTAssertEqual(GettingStarted.why(mine.key), want.why)
            XCTAssertEqual(mine.cta, want.cta)
            XCTAssertEqual(GettingStarted.cta(mine.key), want.cta)
        }
    }

    func testTheHeaderRowGeometryAndTestIdsAreTheFixtures() throws {
        let f = try fixture()
        XCTAssertEqual(GettingStarted.title, f.title)
        XCTAssertEqual(
            GettingStarted.progress(done: 4, total: 8),
            f.progress.replacingOccurrences(of: "{done}", with: "4").replacingOccurrences(of: "{total}", with: "8")
        )
        XCTAssertEqual(GettingStarted.meterWidth, f.meter)
        XCTAssertEqual(GettingStarted.docsLabel, f.docs.label)
        XCTAssertEqual(GettingStarted.docsIcon, f.docs.icon)
        XCTAssertEqual(GettingStarted.docsUrl.absoluteString, f.docs.url)
        XCTAssertEqual(GettingStarted.nextLabel, f.nextLabel)
        XCTAssertEqual(GettingStarted.optionalLabel, f.optionalLabel)
        XCTAssertEqual(GettingStarted.completed(4), f.completed.replacingOccurrences(of: "{n}", with: "4"))
        XCTAssertEqual(f.workRows.count, GettingStarted.Work.allCases.count)
        for work in GettingStarted.Work.allCases {
            XCTAssertEqual(work.label, f.workRows[work.rawValue]?.label)
            XCTAssertEqual(work.cta, f.workRows[work.rawValue]?.cta)
        }
        XCTAssertEqual(GettingStarted.maxWidth, f.maxWidth)
        XCTAssertEqual(GettingStarted.Row.height, f.row.height)
        XCTAssertEqual(GettingStarted.Row.heightPhone, f.row.heightPhone)
        XCTAssertEqual(GettingStarted.Row.iconSize, f.row.iconSize)
        XCTAssertEqual(GettingStarted.Row.padding, f.row.padding)
        XCTAssertEqual(GettingStarted.Row.expandedPadding, f.row.expandedPadding)
        XCTAssertEqual(GettingStarted.TestId.block, f.testIds["block"])
        XCTAssertEqual(GettingStarted.TestId.docs, f.testIds["docs"])
        XCTAssertEqual(GettingStarted.TestId.entry, f.testIds["entry"])
        XCTAssertEqual(GettingStarted.TestId.cta, f.testIds["cta"])
        XCTAssertEqual(GettingStarted.TestId.work, f.testIds["work"])
        XCTAssertEqual(GettingStarted.TestId.optional, f.testIds["optional"])
        XCTAssertEqual(GettingStarted.TestId.completed, f.testIds["completed"])
        for key in GettingStarted.Key.allCases {
            XCTAssertEqual(
                GettingStarted.TestId.row(key),
                f.testIds["row"]?.replacingOccurrences(of: "{key}", with: key.rawValue)
            )
        }
    }

    // #EXP-2175: the Push your code sheet's title, language and commands.
    func testPushCommandsReplayTheFixture() throws {
        let push = try fixture().push
        XCTAssertEqual(GettingStarted.Push.title, push.title)
        XCTAssertEqual(GettingStarted.Push.language, push.language)
        XCTAssertEqual(GettingStarted.Push.commands, push.commands)
        XCTAssertFalse(push.cases.isEmpty)
        for c in push.cases {
            XCTAssertEqual(
                GettingStarted.pushCommands(team: c.team, fullName: c.fullName, branch: c.branch),
                c.expected,
                c.fullName
            )
        }
    }
}
