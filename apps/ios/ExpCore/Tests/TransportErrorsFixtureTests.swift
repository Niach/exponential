@testable import ExpCore
import Foundation
import XCTest

/// #EXP-2937: packages/domain-contract/fixtures/transport-errors.json.
final class TransportErrorsFixtureTests: XCTestCase {
    typealias Object = [String: Any]

    private func fixture() throws -> Object {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/transport-errors.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? Object)
    }

    func testTheCopyAndTheOutboxRules() throws {
        let f = try fixture()
        let outbox = try XCTUnwrap(f["outbox"] as? Object)
        let kinds = TransportErrors.Kind.allCases
        XCTAssertEqual(f["copy"] as? [String: String], Dictionary(uniqueKeysWithValues: kinds.map { ($0.rawValue, $0.copy) }))
        XCTAssertEqual(outbox["kept"] as? [String: String], Dictionary(uniqueKeysWithValues: kinds.map { ($0.rawValue, $0.kept) }))
        XCTAssertEqual(outbox["keptTitle"] as? String, TransportErrors.keptTitle)
        XCTAssertEqual(outbox["retrySeconds"] as? [Int], TransportErrors.retrySeconds)
        XCTAssertEqual(Set(try XCTUnwrap(outbox["keepStatuses"] as? [Int])), TransportErrors.keepStatuses)
    }

    func testKindCases() throws {
        for c in try XCTUnwrap(try fixture()["kindCases"] as? [Object]) {
            let failure = try XCTUnwrap(TransportErrors.Failure(rawValue: c["failure"] as! String))
            XCTAssertEqual(TransportErrors.kind(failure, online: c["online"] as! Bool).rawValue, c["kind"] as? String, "\(c)")
        }
    }

    func testOutcomeCases() throws {
        for c in try XCTUnwrap(try fixture()["outcomeCases"] as? [Object]) {
            let got = TransportErrors.outcome(status: c["status"] as? Int, code: c["code"] as? String, retry: c["retry"] as! Bool)
            XCTAssertEqual(got.rawValue, c["outcome"] as? String, c["name"] as! String)
        }
    }
}
