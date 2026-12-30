import Foundation
import XCTest
@testable import ExpCore

/// #EXP-2975: replays `fixtures/diff/viewed.json`, then the marks' own rules.
final class DiffViewedTests: XCTestCase {
    private struct Fixture: Decodable { let cases: [Case] }
    private struct Row: Decodable {
        let key: String?
        let viewed: Bool
    }
    private struct Expected: Decodable, Equatable {
        let viewed: [Bool]
        let label: String
        let all: Bool
        let next: Int?
        let action: String
        let resume: Int?
    }
    private struct Case: Decodable {
        let name: String
        let files: [Row]
        let overrides: [String: Bool]
        let complete: Bool
        let from: Int?
        let expected: Expected
    }

    func testEveryFixtureCaseReplays() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/diff/viewed.json")
        let cases = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url)).cases
        XCTAssertFalse(cases.isEmpty)
        for entry in cases {
            let viewed = DiffViewed.resolve(
                entry.files.map { DiffViewed.File(key: $0.key, viewed: $0.viewed) }, overrides: entry.overrides
            )
            XCTAssertEqual(
                Expected(
                    viewed: viewed,
                    label: DiffViewed.label(viewed, complete: entry.complete),
                    all: DiffViewed.all(viewed, complete: entry.complete),
                    next: DiffViewed.next(viewed, from: entry.from),
                    action: DiffViewed.action(viewed, from: entry.from),
                    resume: DiffViewed.resume(viewed)
                ),
                entry.expected,
                entry.name
            )
        }
        XCTAssertEqual(DiffViewed.position(1, total: 3), "2 of 3")
    }

    private func loaded(_ keys: [String]) -> DiffViewed.Marks {
        var marks = DiffViewed.Marks()
        marks.load(keys.map { .init(key: $0, viewed: false) }, complete: true, known: [])
        return marks
    }

    func testANewCommitMakesAChangedFileUnreadAgain() {
        var marks = loaded(["a", "b"])
        marks.settle("a", id: marks.set("a", viewed: true), saved: true)
        marks.settle("b", id: marks.set("b", viewed: true), saved: true)
        XCTAssertTrue(marks.all)
        let known = marks.settledMarks
        marks.load([.init(key: "a2", viewed: false), .init(key: "b", viewed: true)], complete: true, known: known)
        XCTAssertEqual(marks.viewed, [false, true])
        XCTAssertEqual(marks.label, "1 of 2 viewed")
    }

    func testARefusedMarkGoesBackAndALateAnswerNeverUndoesANewerOne() {
        var marks = loaded(["a"])
        let first = marks.set("a", viewed: true)
        let second = marks.set("a", viewed: false)
        marks.settle("a", id: first, saved: false)
        XCTAssertEqual(marks.viewed, [false])
        let third = marks.set("a", viewed: true)
        marks.settle("a", id: second, saved: false)
        XCTAssertEqual(marks.viewed, [true])
        marks.settle("a", id: third, saved: false)
        XCTAssertEqual(marks.viewed, [false])
    }

    func testAReadThatStartedBeforeAMarkKeepsIt() {
        var marks = loaded(["a"])
        let known = marks.settledMarks
        marks.settle("a", id: marks.set("a", viewed: true), saved: true)
        marks.load([.init(key: "a", viewed: false)], complete: true, known: known)
        XCTAssertEqual(marks.viewed, [true])
        // Taken back on another device: the next read says so.
        marks.load([.init(key: "a", viewed: false)], complete: true, known: marks.settledMarks)
        XCTAssertEqual(marks.viewed, [false])
    }
}
