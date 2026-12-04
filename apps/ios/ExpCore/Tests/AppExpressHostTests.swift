import Foundation
import XCTest
@testable import ExpCore

// #VAPP-324 (express-host.json): the iOS host of a format 7 app, its pure
// half: the projection, the stored kinds as format 7 names, a press's engine
// requests, the changes → `apps.records.batch` writes, the `ui` effects, and
// a refusal / rollback as the toast's message. The engine is faked here (the
// requests it gets are checked); eengine-ffi's swift-express suite replays
// the same code with the real engine on samples/apps/v7/time-tracker.
final class AppExpressHostTests: XCTestCase {
    private let envelope = #"{"format":"exponential-app","version":7,"kind":"app","id":"tt","body":{"records":{"Entry":{"fields":{"hours":{"type":"Dec"}}}},"ports":{"ui":{"kind":"ui"},"mail":{"kind":"mail"}},"actions":{"log":{}}},"hash":"blake3:ab"}"#
    private let viewAnswer = #"{"ok":true,"id":"tt","hash":"blake3:ab","actions":["log","remove"],"view":{"formatVersion":6,"id":"tt","express":{"actions":["log","remove"]}},"engineBody":{"records":{"Entry":{"fields":{"hours":{"type":"Dec"}}}},"actions":{"log":{}}}}"#

    private func app() throws -> AppExpressHost.App {
        try XCTUnwrap(AppExpressHost.App(envelope: envelope, viewAnswer: viewAnswer))
    }

    func testKindName7() {
        XCTAssertEqual(AppExpressHost.kindName7("entry"), "Entry")
        XCTAssertEqual(AppExpressHost.kindName7("time_entry"), "TimeEntry")
        XCTAssertEqual(AppExpressHost.kindName7("TimeEntry"), "TimeEntry")
        XCTAssertEqual(AppExpressHost.kindName7("a__b_"), "AB")
        let row = AppRecords.Row(id: "r", kind: "time_entry", data: [:], createdBy: nil, createdAt: "x", updatedAt: "x")
        XCTAssertEqual(row.format7.kind, "TimeEntry")
        XCTAssertEqual(row.format7.id, "r")
    }

    func testTheProjection() throws {
        let app = try app()
        XCTAssertEqual(app.id, "tt")
        XCTAssertEqual(app.hash, "blake3:ab")
        XCTAssertEqual(app.actions, ["log", "remove"])
        XCTAssertEqual(app.view, #"{"formatVersion":6,"id":"tt","express":{"actions":["log","remove"]}}"#)
        XCTAssertEqual(app.engineBody, #"{"records":{"Entry":{"fields":{"hours":{"type":"Dec"}}}},"actions":{"log":{}}}"#)
        XCTAssertTrue(app.body.hasPrefix(#"{"records""#))
        XCTAssertEqual(app.uiPorts, ["ui"])
    }

    func testARefusedEnvelopeProjectsNothing() {
        XCTAssertNil(AppExpressHost.App(envelope: envelope, viewAnswer: #"{"refused":"format"}"#))
        XCTAssertNil(AppExpressHost.App(envelope: "{}", viewAnswer: viewAnswer), "no body")
    }

    func testChangesBecomeTheBatchsWrites() {
        let changes = #"[{"op":"update","kind":"Entry","id":"u1","data":{"hours":8.25,"note":null}},{"op":"insert","kind":"Entry","id":"n1","data":{"hours":1}},{"op":"delete","kind":"Project","id":"d1"}]"#
        XCTAssertEqual(AppExpressHost.writes(changes: changes).map(\.json), [
            #"{"op":"upsert","kind":"Entry","id":"u1","data":{"hours":8.25,"note":null}}"#,
            #"{"op":"upsert","kind":"Entry","newId":"n1","data":{"hours":1}}"#,
            #"{"op":"delete","id":"d1"}"#,
        ])
        XCTAssertEqual(AppExpressHost.writes(changes: "[]"), [])
    }

    /// The engine requests a press makes, and what it answers.
    private final class Fake: @unchecked Sendable {
        var requests: [String: String] = [:]
        var outcome: AppExpressHost.Outcome = .committed(json: "{}")
        var changes = #"{"changes":[]}"#

        var engine: AppExpressHost.Engine {
            AppExpressHost.Engine(
                state: { self.requests["state"] = $0; return #"{"Entry":[{"id":"0f1e","hours":"7.5"}]}"# },
                args: { self.requests["args"] = $0; return #"{"hours":"2"}"# },
                changes: { self.requests["changes"] = $0; return self.changes },
                run: { self.requests["run"] = $0; return self.outcome }
            )
        }
    }

    func testAPressRunsTheEngineThenWritesThenTheUiEffects() throws {
        let app = try app()
        let fake = Fake()
        fake.outcome = .committed(json: #"{"outcome":"committed","state":{"Entry":[{"id":"0f1e","hours":"9223372036854775807.5"}]},"outbox":[{"port":"ui","op":"setSurface","args":{"path":"/draft/open","value":false},"key":"k1"},{"port":"ui","op":"toast","args":{"message":"Logged"},"key":"k2"}]}"#)
        fake.changes = #"{"changes":[{"op":"update","kind":"Entry","id":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0","data":{"hours":2}}]}"#
        let rows = [AppExpressHost.Row(id: "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0", kind: "entry", data: #"{"hours":7.5}"#)]
        let press = AppExpressHost.press(
            app: app, appId: "app-1", action: "log", args: #"{"hours":2}"#, rows: rows, device: "ios-1",
            now: Date(timeIntervalSince1970: 1_764_669_600.5), rand: "ab", engine: fake.engine
        )
        XCTAssertEqual(press, .commit(
            writes: [AppExpressHost.Write(op: "upsert", kind: "Entry", id: "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0", newId: nil, data: #"{"hours":2}"#)],
            effects: [
                AppExpressHost.Effect(op: "setSurface", args: #"{"path":"\/draft\/open","value":false}"#),
                AppExpressHost.Effect(op: "toast", args: #"{"message":"Logged"}"#),
            ]
        ))
        let rowsJson = #"[{"id":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0","kind":"entry","data":{"hours":7.5}}]"#
        XCTAssertEqual(fake.requests["state"], #"{"body":\#(app.body),"rows":\#(rowsJson)}"#)
        XCTAssertEqual(fake.requests["args"], #"{"body":\#(app.body),"action":"log","args":{"hours":2},"rows":\#(rowsJson)}"#)
        XCTAssertEqual(
            fake.requests["run"],
            #"{"package":"tt","body":\#(app.engineBody),"state":{"Entry":[{"id":"0f1e","hours":"7.5"}]},"invocation":{"action":"log","args":{"hours":"2"},"origin":"gesture","now":"2025-12-02T10:00:00.500Z","rand":"ab","device":"ios-1"},"screenForms":true}"#
        )
        // The post state goes back verbatim (no Double on the way).
        XCTAssertEqual(
            fake.requests["changes"],
            #"{"app":"app-1","body":\#(app.body),"rows":\#(rowsJson),"post":{"Entry":[{"id":"0f1e","hours":"9223372036854775807.5"}]}}"#
        )
    }

    func testARollbackIsItsMessageElseItsCodeAndARefusalItsCode() throws {
        let app = try app()
        let fake = Fake()
        fake.outcome = .rolledBack(code: "require", message: "Log more than 0 hours")
        XCTAssertEqual(AppExpressHost.press(app: app, appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine), .failed("Log more than 0 hours"))
        XCTAssertNil(fake.requests["changes"], "nothing is written")
        fake.outcome = .rolledBack(code: "invariant", message: nil)
        XCTAssertEqual(AppExpressHost.press(app: app, appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine), .failed("invariant"))
        fake.outcome = .refused(code: "args")
        XCTAssertEqual(AppExpressHost.press(app: app, appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine), .failed("args"))
    }

    func testAnEffectOnANonUiPortOrADrawnSeqIsUnavailable() throws {
        let app = try app()
        let fake = Fake()
        fake.outcome = .committed(json: #"{"state":{},"outbox":[{"port":"mail","op":"send","args":{}}]}"#)
        XCTAssertEqual(AppExpressHost.press(app: app, appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine), .failed("unavailable"))
        fake.outcome = .committed(json: #"{"state":{"$seq":[{"name":"n","next":2}]},"outbox":[]}"#)
        XCTAssertEqual(AppExpressHost.press(app: app, appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine), .failed("unavailable"))
        XCTAssertNil(fake.requests["changes"])
    }

    func testNoChangesIsNoWrite() throws {
        let fake = Fake()
        fake.outcome = .committed(json: #"{"state":{"Entry":[]},"outbox":[]}"#)
        XCTAssertEqual(AppExpressHost.press(app: try app(), appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine), .commit(writes: [], effects: []))
    }

    func testJSONRawKeepsTheText() {
        XCTAssertEqual(JSONRaw.member(#"{"a" : 1.50e3 , "b":{"c":"}\"]"}}"#, "b"), #"{"c":"}\"]"}"#)
        XCTAssertEqual(JSONRaw.member(#"{"a" : 1.50e3 , "b":2}"#, "a"), "1.50e3")
        XCTAssertNil(JSONRaw.member(#"{"a":1}"#, "z"))
        XCTAssertEqual(JSONRaw.elements(#"[ {"x":[1,2]} , "s" ,3]"#), [#"{"x":[1,2]}"#, #""s""#, "3"])
        XCTAssertEqual(AppExpressHost.isoMillis(Date(timeIntervalSince1970: 0)), "1970-01-01T00:00:00.000Z")
        XCTAssertEqual(AppExpressHost.randHex().count, 64)
    }
}
