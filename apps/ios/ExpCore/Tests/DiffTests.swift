import Foundation
import XCTest
@testable import ExpCore

// #EXP-2453: `Diff` is the shared domain core's (`cargo test -p domain
// -p domain-ffi` replays fixtures/diff/cases.json + summary.json in full).
// This ONE replay runs `cases.json` through the Swift wrappers, so a mapping
// slip between `Diff.*` and the core's `Dc…` records (counts, optional line
// numbers, statuses, the truncation marker) goes red here.
//
// How a case is parsed (the fixture's own contract):
//   - `form: "pullFile"` → `Diff.fromPullFile(…)`: GitHub's raw PullFile
//     (`filename`, `previous_filename`, raw `status`, `additions`, `deletions`,
//     `patch`), the ONE mapping every client's PR diff runs.
//   - `form: "hunks"` WITH a `path` → `Diff.parsePatch(path:status:patch:)`
//     (GitHub's PullFile shape: the path and status arrive beside the patch).
//   - every other case, `form: "hunks"` WITHOUT a path included →
//     `Diff.parse(_:)`, which auto-detects the form. A pathless `hunks` case is
//     exactly the auto-detect path: one file, empty path, `modified`.
//   - `expected` is `Diff.render(…)`, `summary` is
//     `Diff.summaryLabel(Diff.totals(…))`, and `unchanged` is the FIRST file's
//     `[unchangedBefore(h0), unchangedBetween(h0, h1), …]` (empty when it has no
//     hunks, or when there is no file at all).
//   - `expectedMerged`, when present, is `render` over `mergeFilesByPath(files)`.
final class DiffTests: XCTestCase {
    private struct FixtureCase: Decodable {
        let name: String
        let form: String
        let input: String?
        let pullFile: FixturePullFile?
        let path: String?
        let status: String?
        let expected: [String]
        let expectedMerged: [String]?
        let summary: String
        let unchanged: [Int]
    }

    /// GitHub's raw PullFile keys, snake_case as the API sends them.
    private struct FixturePullFile: Decodable {
        let filename: String
        let previous_filename: String?
        let status: String
        let additions: Int
        let deletions: Int
        let patch: String?
    }

    /// The committed contract fixtures, read through `#filePath` because the
    /// unit-test bundle carries no repo resources.
    private func fixtureURL(_ name: String) -> URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/diff/\(name)")
    }

    private func cases() throws -> [FixtureCase] {
        let data = try Data(contentsOf: fixtureURL("cases.json"))
        return try JSONDecoder().decode([FixtureCase].self, from: data)
    }

    /// The fixture's dispatch rule: a `pullFile` case is a whole GitHub
    /// PullFile, a `hunks` case that carries a path is its patch alone;
    /// everything else auto-detects.
    private func parse(_ entry: FixtureCase) -> Diff.Parsed {
        if entry.form == "pullFile", let file = entry.pullFile {
            return Diff.Parsed(files: [Diff.fromPullFile(
                filename: file.filename,
                previousFilename: file.previous_filename,
                status: file.status,
                additions: file.additions,
                deletions: file.deletions,
                patch: file.patch
            )])
        }
        if entry.form == "hunks", let path = entry.path {
            let status = Diff.Status(rawValue: entry.status ?? "modified") ?? .modified
            return Diff.Parsed(files: [Diff.parsePatch(path: path, status: status, patch: entry.input ?? "")])
        }
        return Diff.parse(entry.input ?? "")
    }

    private func unchangedRun(_ parsed: Diff.Parsed) -> [Int] {
        guard let first = parsed.files.first else { return [] }
        return first.hunks.enumerated().map { index, hunk in
            index == 0
                ? Diff.unchangedBefore(hunk)
                : Diff.unchangedBetween(first.hunks[index - 1], hunk)
        }
    }

    /// `every fixture case parses byte exact`
    func testEveryFixtureCaseParsesByteExact() throws {
        let fixture = try cases()
        XCTAssertGreaterThanOrEqual(fixture.count, 18)
        for entry in fixture {
            let parsed = parse(entry)
            XCTAssertEqual(Diff.render(parsed), entry.expected, entry.name)
            let sum = Diff.totals(parsed.files)
            XCTAssertEqual(
                Diff.summaryLabel(files: sum.files, additions: sum.additions, deletions: sum.deletions),
                entry.summary,
                "\(entry.name) (summary)"
            )
            XCTAssertEqual(unchangedRun(parsed), entry.unchanged, "\(entry.name) (unchanged)")
            if let merged = entry.expectedMerged {
                let folded = Diff.Parsed(
                    files: Diff.mergeFilesByPath(parsed.files),
                    truncatedLines: parsed.truncatedLines
                )
                XCTAssertEqual(Diff.render(folded), merged, "\(entry.name) (merged)")
            }
        }
    }
}
