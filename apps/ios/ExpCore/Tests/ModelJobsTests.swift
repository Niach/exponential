import Foundation
import XCTest
@testable import ExpCore

/// #AOS-4: `ModelJobs` replays packages/domain-contract/fixtures/model-jobs.json.
final class ModelJobsTests: XCTestCase {
    private typealias Object = [String: CardJSON]

    private func fixture() throws -> Object {
        try XCTUnwrap(CardJSON(any: try ciFixture("model-jobs.json"))?.objectValue)
    }

    private func objects(_ value: CardJSON?) throws -> [Object] {
        guard case let .array(values)? = value else { return try XCTUnwrap(nil as [Object]?) }
        return try values.map { try XCTUnwrap($0.objectValue) }
    }

    private func cases(_ key: String) throws -> [Object] {
        let found = try objects(try XCTUnwrap(try fixture()[key], key))
        XCTAssertFalse(found.isEmpty, key)
        return found
    }

    private func flag(_ value: CardJSON?) throws -> Bool {
        guard case let .bool(flag)? = value else { return try XCTUnwrap(nil as Bool?) }
        return flag
    }

    private func text(_ value: CardJSON?) throws -> String { try XCTUnwrap(value?.stringValue) }

    private func logins(_ value: CardJSON?) throws -> [ModelJobs.Login] {
        try objects(value).map {
            ModelJobs.Login(agent: try text($0["agent"]), email: $0["email"]?.stringValue, signedIn: try flag($0["signedIn"]))
        }
    }

    private func locals(_ value: CardJSON?) throws -> [ModelJobs.LocalModel] {
        try objects(value).map { ModelJobs.LocalModel(id: try text($0["id"]), installed: try flag($0["installed"])) }
    }

    private func view(_ value: CardJSON?) throws -> [ModelJobs.Row] {
        let ctx = try XCTUnwrap(value?.objectValue)
        return ModelJobs.view(
            jobs: ctx["jobs"]?.objectValue ?? [:],
            accounts: try logins(ctx["accounts"]),
            locals: try locals(ctx["locals"]),
            here: try flag(ctx["here"])
        )
    }

    func testTheTablesAreTheFixtures() throws {
        let jobs = try cases("jobs").map {
            ModelJobs.Job(
                job: try text($0["job"]), title: try text($0["title"]), subtitle: $0["subtitle"]?.stringValue,
                icon: try text($0["icon"]), off: try flag($0["off"]), local: try flag($0["local"]),
                account: try flag($0["account"]), whenLocal: try flag($0["whenLocal"]),
                preset: try XCTUnwrap($0["preset"]?.objectValue)
            )
        }
        XCTAssertEqual(ModelJobs.jobs, jobs)
        XCTAssertEqual(
            ModelJobs.locals, try cases("locals").map { ModelJobs.Local(id: try text($0["id"]), name: try text($0["name"])) }
        )
        XCTAssertEqual(ModelJobs.models, try cases("models").map {
            ModelJobs.Model(agent: try text($0["agent"]), model: try text($0["model"]), label: try text($0["label"]))
        })
        let copy = try XCTUnwrap(try fixture()["copy"]?.objectValue)
        let local = try XCTUnwrap(copy["local"]?.objectValue)
        XCTAssertEqual(ModelJobs.Copy.title, copy["title"]?.stringValue)
        XCTAssertEqual(ModelJobs.Copy.off, copy["off"]?.stringValue)
        XCTAssertEqual(ModelJobs.Copy.localHere, local["here"]?.stringValue)
        XCTAssertEqual(ModelJobs.Copy.localElsewhere, local["elsewhere"]?.stringValue)
        XCTAssertEqual(ModelJobs.Copy.localAbsent, local["absent"]?.stringValue)
    }

    func testEveryViewCaseMatchesTheFixture() throws {
        for testCase in try cases("viewCases") {
            let expect = try objects(testCase["expect"]).map { row in
                ModelJobs.Row(
                    job: try text(row["job"]), title: try text(row["title"]), subtitle: row["subtitle"]?.stringValue,
                    icon: try text(row["icon"]), value: try text(row["value"]),
                    options: try objects(row["options"]).map {
                        ModelJobs.Option(
                            key: try text($0["key"]), label: try text($0["label"]),
                            description: $0["description"]?.stringValue, pick: try XCTUnwrap($0["pick"]?.objectValue)
                        )
                    }
                )
            }
            XCTAssertEqual(try view(testCase["ctx"]), expect, testCase["name"]?.stringValue ?? "?")
        }
    }

    func testTheDocumentIsTheSharedOne() throws {
        for testCase in try cases("treeCases") {
            let rows = try view(testCase["ctx"])
            let expect = try XCTUnwrap(testCase["expect"]?.objectValue)
            XCTAssertEqual(ModelJobs.tree(rows), expect["tree"])
            XCTAssertEqual(CardJSON.object(ModelJobs.data(rows)), expect["data"])
        }
    }

    func testEverySaveCaseMatchesTheFixture() throws {
        for testCase in try cases("saveCases") {
            var saves = ModelJobs.Saves(saved: try XCTUnwrap(testCase["saved"]?.objectValue))
            for step in try objects(testCase["steps"]) {
                if let pick = step["pick"]?.objectValue {
                    _ = saves.pick(job: try text(pick["job"]), try XCTUnwrap(pick["pick"]?.objectValue))
                } else {
                    guard case let .number(n)? = step["saved"] ?? step["failed"] else { return XCTFail("a step without its pick") }
                    saves.answered(Int(n), saved: step["saved"] != nil)
                }
            }
            XCTAssertEqual(saves.shown, testCase["expect"]?.objectValue, testCase["name"]?.stringValue ?? "?")
        }
    }

    func testEveryFleetCaseMatchesTheFixture() throws {
        for testCase in try cases("fleetCases") {
            let name = testCase["name"]?.stringValue ?? "?"
            let devices = try objects(testCase["devices"]).map {
                ModelJobs.Device(agentAccounts: $0["agentAccounts"], models: $0["models"])
            }
            let expect = try XCTUnwrap(testCase["expect"]?.objectValue, name)
            let got = ModelJobs.fleet(devices)
            XCTAssertEqual(got.accounts, try logins(expect["accounts"]), name)
            XCTAssertEqual(got.locals, try locals(expect["locals"]), name)
        }
    }
}
