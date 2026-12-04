import Foundation
import XCTest
@testable import ExpCore

// #EXP-2443: THE "Waiting on" view, locked ×4 against
// `packages/domain-contract/fixtures/waits.json`: `cases` (the view) and
// `surfaceCases` (the genUI surface), the WHOLE expected value.
final class WaitsTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/waits.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func input(_ raw: [String: Any]) throws -> Waits.Input {
        let watches = try XCTUnwrap(raw["watches"] as? [[String: Any]]).map { w in
            Waits.Watch(
                id: try XCTUnwrap(w["id"] as? String),
                kind: try XCTUnwrap((w["kind"] as? String).flatMap(Waits.WatchKind.init(rawValue:))),
                subjectId: w["subjectId"] as? String,
                label: try XCTUnwrap(w["label"] as? String),
                status: w["status"] as? String,
                at: w["at"] as? String,
                createdAt: w["createdAt"] as? String
            )
        }
        let sessions = try XCTUnwrap(raw["sessions"] as? [[String: Any]]).map { s in
            Waits.Session(
                id: try XCTUnwrap(s["id"] as? String),
                title: try XCTUnwrap(s["title"] as? String),
                identifier: s["identifier"] as? String,
                state: try XCTUnwrap((s["state"] as? String).flatMap(Waits.SessionState.init(rawValue:))),
                since: s["since"] as? String
            )
        }
        let pullRequests = try XCTUnwrap(raw["pullRequests"] as? [[String: Any]]).map { p in
            Waits.PullRequest(
                id: try XCTUnwrap(p["id"] as? String),
                number: try XCTUnwrap((p["number"] as? NSNumber)?.intValue),
                title: try XCTUnwrap(p["title"] as? String),
                state: try XCTUnwrap((p["state"] as? String).flatMap(Waits.PullRequestState.init(rawValue:))),
                checks: (p["checks"] as? String).flatMap(Waits.Checks.init(rawValue:))
            )
        }
        let issues = try XCTUnwrap(raw["issues"] as? [[String: Any]]).map { i in
            Waits.Issue(
                id: try XCTUnwrap(i["id"] as? String),
                identifier: try XCTUnwrap(i["identifier"] as? String),
                title: try XCTUnwrap(i["title"] as? String),
                status: try XCTUnwrap(i["status"] as? String),
                category: try XCTUnwrap(i["category"] as? String)
            )
        }
        return Waits.Input(
            watches: watches, sessions: sessions, pullRequests: pullRequests, issues: issues,
            query: raw["query"] as? String ?? "",
            expanded: ((raw["expanded"] as? [String]) ?? []).compactMap(Waits.SectionKind.init(rawValue:)),
            now: try XCTUnwrap((raw["now"] as? NSNumber)?.doubleValue)
        )
    }

    func testConstantsMatchTheFixture() throws {
        let f = try fixture()
        let rules = try XCTUnwrap(f["rules"] as? [String: Int])
        XCTAssertEqual(rules["foldAbove"], Waits.Rules.foldAbove)
        XCTAssertEqual(rules["foldRows"], Waits.Rules.foldRows)
        XCTAssertEqual(rules["idleMinutes"], Waits.Rules.idleMinutes)
        XCTAssertEqual(rules["soonMinutes"], Waits.Rules.soonMinutes)
        XCTAssertEqual(f["events"] as? [String: String], [
            "open": Waits.Events.open, "menu": Waits.Events.menu, "search": Waits.Events.search,
            "more": Waits.Events.more, "bulk": Waits.Events.bulk, "toggle": Waits.Events.toggle,
        ])
        let copy = try XCTUnwrap(f["copy"] as? [String: Any])
        XCTAssertEqual(copy["stop"] as? String, Waits.Copy.stop)
        XCTAssertEqual(copy["stopFailed"] as? String, Waits.Copy.stopFailed)
        XCTAssertEqual(copy["stopped"] as? String, Waits.Copy.stopped)
        let icons = try XCTUnwrap(f["icons"] as? [String: Any])
        XCTAssertEqual(icons["menu"] as? String, Waits.Icons.menu)
    }

    func testCases() throws {
        let cases = try XCTUnwrap(try fixture()["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"] as? String ?? ""
            let got = Waits.view(try input(try XCTUnwrap(c["input"] as? [String: Any])))
            XCTAssertEqual(got?.json ?? .null, CardJSON(any: c["expected"]), name)
        }
    }

    func testSurfaceCases() throws {
        let f = try fixture()
        let cases = try XCTUnwrap(f["cases"] as? [[String: Any]])
        let surfaceCases = try XCTUnwrap(f["surfaceCases"] as? [[String: Any]])
        XCTAssertFalse(surfaceCases.isEmpty)
        for c in surfaceCases {
            let name = c["name"] as? String ?? ""
            let base = try XCTUnwrap(cases.first { $0["name"] as? String == c["case"] as? String }, name)
            let view = try XCTUnwrap(Waits.view(try input(try XCTUnwrap(base["input"] as? [String: Any]))), name)
            let options = try XCTUnwrap(c["options"] as? [String: Any])
            let surface = Waits.surface(view, options: Waits.SurfaceOptions(
                compact: options["compact"] as? Bool ?? false,
                times: options["times"] as? [String: String] ?? [:],
                query: options["query"] as? String ?? ""
            ))
            let expected = try XCTUnwrap(c["expected"] as? [String: Any])
            XCTAssertEqual(surface.body, CardJSON(any: expected["body"]), name)
            XCTAssertEqual(surface.footer ?? .null, CardJSON(any: expected["footer"]), name)
        }
    }

    /// The strip and its Dock card: `Dock.rows` wears the view's strip.
    func testTheDockCardWearsTheStrip() {
        let view = Waits.view(Waits.Input(
            watches: [Waits.Watch(id: "w1", kind: .session, subjectId: "s1", label: "Untitled")],
            sessions: [Waits.Session(id: "s1", title: "#EXP-1 Fix", identifier: "EXP-1", state: .needsInput, since: nil)],
            now: 0
        ))
        XCTAssertEqual(view?.strip, Waits.Strip(caption: "1 session", title: "EXP-1 needs input", meta: nil))
        let rows = Dock.rows([.watches([Dock.Watch(id: "w1", label: "Untitled")], strip: view?.strip)])
        XCTAssertEqual(rows.first?.title, "EXP-1 needs input")
        XCTAssertEqual(rows.first?.caption, "1 session")
    }
}
