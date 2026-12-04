import Foundation
import XCTest
@testable import ExpCore

/// #EXP-2412 (domain core P1): replays `rows-hydration.json`
/// (`packages/domain-contract/fixtures/`) on the `Entities.swift` decoders. A
/// case patches one column of its table's Electric-form base row; the row is
/// re-encoded with JSONSerialization and decoded with a plain JSONDecoder,
/// exactly as `ShapeClient.mapRawDict` does for a shape insert, and the probed
/// column reads back. A row that throws is the shape client's decode drop.
/// Today's iOS-only differences are the fixture's `platforms.ios` overrides.
final class RowsHydrationTests: XCTestCase {
    private enum Outcome: CustomStringConvertible {
        case dropped
        case decoded
        case value(Any)

        var description: String {
            switch self {
            case .dropped: return "dropped"
            case .decoded: return "decoded"
            case .value(let value): return "value(\(value))"
            }
        }
    }

    /// The committed fixture, read through `#filePath` (the unit-test bundle
    /// carries no repo resources), like `RowsManifestDriftTests`.
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/rows-hydration.json")
        return try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    /// One insert's value through ShapeClient's decode path.
    private func decode<T: Decodable>(_ type: T.Type, _ row: [String: Any]) -> T? {
        guard let data = try? JSONSerialization.data(withJSONObject: row) else { return nil }
        return try? JSONDecoder().decode(T.self, from: data)
    }

    private func probe<T: Decodable>(_ type: T.Type, _ row: [String: Any], _ read: (T) -> Any??) -> Outcome {
        guard let entity = decode(type, row) else { return .dropped }
        guard let value = read(entity) else { return .decoded }
        return .value(value ?? NSNull())
    }

    /// A jsonb column kept as text: its JSON structure, else the string itself.
    private func jsonText(_ text: String?) -> Any {
        guard let text else { return NSNull() }
        return (try? JSONSerialization.jsonObject(with: Data(text.utf8), options: .fragmentsAllowed)) ?? text
    }

    // `.some(nil)` = the column read null; `nil` = not a probe (an extra column).
    private func hydrate(_ table: String, _ column: String, _ row: [String: Any]) -> Outcome {
        switch table {
        case "issues":
            return probe(IssueEntity.self, row) { r -> Any?? in
                switch column {
                case "status_id": return .some(r.statusId)
                case "board_id": return .some(r.boardId)
                case "description": return .some(r.description)
                case "title": return .some(r.title)
                case "estimate": return .some(r.estimate)
                case "sort_order": return .some(r.sortOrder)
                case "due_date": return .some(r.dueDate)
                case "completed_at": return .some(r.completedAt)
                case "created_at": return .some(r.createdAt)
                case "status": return .some(r.status)
                case "priority": return .some(r.priority)
                case "source": return .some(r.source)
                default: return nil
                }
            }
        case "attachments":
            return probe(AttachmentEntity.self, row) { r -> Any?? in
                switch column {
                case "size_bytes": return .some(r.sizeBytes)
                case "as_file": return .some(r.asFile)
                default: return nil
                }
            }
        case "users":
            return probe(UserEntity.self, row) { r -> Any?? in
                switch column {
                case "email": return .some(r.email)
                case "created_at": return .some(r.createdAt)
                default: return nil
                }
            }
        case "devices":
            return probe(DeviceEntity.self, row) { r -> Any?? in
                switch column {
                case "active_sessions": return .some(r.activeSessions)
                case "sandbox": return .some(r.sandbox)
                case "launch_defaults": return .some(jsonText(r.launchDefaults))
                case "agents": return .some(jsonText(r.agents))
                case "shared_team_ids": return .some(r.sharedTeamIds)
                case "sandbox_hosts": return .some(r.sandboxHosts)
                default: return nil
                }
            }
        default:
            XCTFail("no iOS entity wired for probe table \(table)")
            return .dropped
        }
    }

    private func isBool(_ value: Any) -> Bool {
        if value is Bool, !(value is NSNumber) { return true }
        guard let number = value as? NSNumber else { return false }
        return CFGetTypeID(number) == CFBooleanGetTypeID()
    }

    /// JSON equality with numbers compared by value (`2` == `2.0`), exact for integers.
    private func same(_ a: Any, _ b: Any) -> Bool {
        if a is NSNull || b is NSNull { return a is NSNull && b is NSNull }
        if let a = a as? String, let b = b as? String { return a == b }
        if a is String || b is String { return false }
        if isBool(a) || isBool(b) {
            guard isBool(a), isBool(b), let a = a as? Bool, let b = b as? Bool else { return false }
            return a == b
        }
        if let a = a as? NSNumber, let b = b as? NSNumber {
            if CFNumberIsFloatType(a) || CFNumberIsFloatType(b) { return a.doubleValue == b.doubleValue }
            return a.int64Value == b.int64Value
        }
        if let a = a as? [Any], let b = b as? [Any] {
            return a.count == b.count && zip(a, b).allSatisfy { same($0, $1) }
        }
        if let a = a as? [String: Any], let b = b as? [String: Any] {
            return Set(a.keys) == Set(b.keys) && a.allSatisfy { key, value in same(value, b[key]!) }
        }
        return false
    }

    private func matches(_ outcome: Outcome, _ expect: [String: Any]) -> Bool {
        switch outcome {
        case .dropped: return expect["dropped"] as? Bool == true
        case .decoded: return expect["decoded"] as? Bool == true
        case .value(let value): return expect["value"].map { same(value, $0) } ?? false
        }
    }

    func testRowsHydrationReplaysOnTheEntities() throws {
        let fixture = try fixture()
        let bases = try XCTUnwrap(fixture["baseRows"] as? [String: [String: Any]])
        let families = try XCTUnwrap(fixture["families"] as? [[String: Any]])
        let extras = try XCTUnwrap(fixture["extraColumns"] as? [[String: Any]])
        let cases = families.flatMap { ($0["cases"] as? [[String: Any]]) ?? [] } + extras
        XCTAssertGreaterThan(cases.count, 60)
        var failures: [String] = []
        for testCase in cases {
            let table = try XCTUnwrap(testCase["table"] as? String)
            let column = try XCTUnwrap(testCase["column"] as? String)
            var row = try XCTUnwrap(bases[table])
            if testCase["kind"] as? String == "missing" {
                row.removeValue(forKey: column)
            } else {
                row[column] = try XCTUnwrap(testCase["wire"])
            }
            let override = (testCase["platforms"] as? [String: Any])?["ios"] as? [String: Any]
            let expect = try XCTUnwrap((override?["expect"] ?? testCase["expect"]) as? [String: Any])
            let outcome = hydrate(table, column, row)
            if !matches(outcome, expect) {
                failures.append("\(testCase["name"] ?? "?"): got \(outcome), want \(expect)")
            }
        }
        XCTAssertTrue(failures.isEmpty, "\(failures.count) of \(cases.count) cases differ:\n" + failures.joined(separator: "\n"))
    }

    func testEveryBaseRowDecodesAsIs() throws {
        let bases = try XCTUnwrap(try fixture()["baseRows"] as? [String: [String: Any]])
        for table in ["issues", "attachments", "users", "devices"] {
            let outcome = hydrate(table, "", try XCTUnwrap(bases[table]))
            guard case .decoded = outcome else {
                XCTFail("\(table): \(outcome)")
                continue
            }
        }
    }
}
