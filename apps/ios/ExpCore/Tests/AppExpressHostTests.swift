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

    /// #VAPP-340 (express-host.json `functionCases`): `expressHostFunctions`
    /// becomes the view's `functions`, so a screen's `exponential_<op>`
    /// press passes the package check and reaches format 6's gate: a typed
    /// action (`allows`: the grants, else the consent card), then its
    /// function; an op the body does not declare stays outside.
    func testTheViewLetsScreensCallTheDeclaredOps() throws {
        let functions = #"["records_*","exponential_attachments_delete","exponential_sessions_send"]"#
        let app = try XCTUnwrap(AppExpressHost.App(envelope: envelope, viewAnswer: viewAnswer, functions: functions))
        XCTAssertEqual(app.view, #"{"formatVersion":6,"id":"tt","express":{"actions":["log","remove"]},"functions":["records_*","exponential_attachments_delete","exponential_sessions_send"]}"#)
        let declared = try XCTUnwrap(JSONRaw.object(app.view)?["functions"] as? [String])
        XCTAssertEqual(AppActions.declaredActions(declared), ["exponential_attachments_delete", "exponential_sessions_send"])
        XCTAssertNotNil(AppActions.parseActionName("exponential_sessions_send"))
        XCTAssertTrue(AppActions.grantAllows(["exponential_sessions_send"], "exponential_sessions_send", args: [:]))
        XCTAssertFalse(AppActions.grantAllows(["exponential_attachments_delete"], "exponential_attachments_delete", args: [:]), "destructive always asks")
        XCTAssertFalse(AppActions.declaredActions(declared).contains("exponential_issues_create"))

        let replaced = try XCTUnwrap(AppExpressHost.App(
            envelope: envelope,
            viewAnswer: viewAnswer.replacingOccurrences(of: #""express":"#, with: #""functions":["records_*"],"express":"#),
            functions: functions
        ))
        XCTAssertEqual(replaced.view, #"{"formatVersion":6,"id":"tt","functions":["records_*","exponential_attachments_delete","exponential_sessions_send"],"express":{"actions":["log","remove"]}}"#)
        XCTAssertEqual(try self.app().view, AppExpressHost.App(envelope: envelope, viewAnswer: viewAnswer, functions: "[]")?.view, "no list = the view unchanged")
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
        var runs: [String] = []
        var outcome: AppExpressHost.Outcome = .committed(json: "{}")
        /// The run itself (its port calls), else `outcome`.
        var script: ((AppExpressHost.Ports) -> AppExpressHost.Outcome)?
        var changes = #"{"changes":[]}"#
        var released = #"{"ui":[],"calls":[]}"#

        var engine: AppExpressHost.Engine {
            AppExpressHost.Engine(
                state: { self.requests["state"] = $0; return #"{"Entry":[{"id":"0f1e","hours":"7.5"}]}"# },
                args: { self.requests["args"] = $0; return #"{"hours":"2"}"# },
                changes: { self.requests["changes"] = $0; return self.changes },
                run: { request, ports in
                    self.requests["run"] = request
                    self.runs.append(request)
                    return self.script?(ports) ?? self.outcome
                },
                portKinds: #"{"exponential":{"ops":{}}}"#,
                // express-host.json `portCallCases`' rule, enough of it: a declared `exponential` port.
                portCall: { request in
                    guard let head = JSONRaw.object(request), head["port"] as? String == "exponential" else { return #"{"error":"portUnavailable"}"# }
                    let op = (head["op"] as? String ?? "").replacingOccurrences(of: ".", with: "_")
                    return #"{"function":"exponential_\#(op)","args":\#(JSONRaw.member(request, "args") ?? "{}")}"#
                },
                outbox: { self.requests["outbox"] = $0; return self.released }
            )
        }
    }

    func testAPressRunsTheEngineThenWritesThenTheUiEffects() async throws {
        let app = try app()
        let fake = Fake()
        fake.outcome = .committed(json: #"{"outcome":"committed","state":{"Entry":[{"id":"0f1e","hours":"9223372036854775807.5"}]},"outbox":[{"port":"ui","op":"setSurface","args":{"path":"/draft/open","value":false},"key":"k1"},{"port":"ui","op":"toast","args":{"message":"Logged"},"key":"k2"}]}"#)
        fake.changes = #"{"changes":[{"op":"update","kind":"Entry","id":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0","data":{"hours":2}}]}"#
        fake.released = #"{"ui":[{"op":"setSurface","args":{"path":"/draft/open","value":false}},{"op":"toast","args":{"message":"Logged"}}],"calls":[]}"#
        let rows = [AppExpressHost.Row(id: "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0", kind: "entry", data: #"{"hours":7.5}"#)]
        let press = await AppExpressHost.press(
            app: app, appId: "app-1", action: "log", args: #"{"hours":2}"#, rows: rows, device: "ios-1",
            now: Date(timeIntervalSince1970: 1_764_669_600.5), rand: "ab", engine: fake.engine
        )
        XCTAssertEqual(press, .commit(
            writes: [AppExpressHost.Write(op: "upsert", kind: "Entry", id: "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0", newId: nil, data: #"{"hours":2}"#)],
            calls: [],
            effects: [
                AppExpressHost.Effect(op: "setSurface", args: #"{"path":"/draft/open","value":false}"#),
                AppExpressHost.Effect(op: "toast", args: #"{"message":"Logged"}"#),
            ]
        ))
        let rowsJson = #"[{"id":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0","kind":"entry","data":{"hours":7.5}}]"#
        XCTAssertEqual(fake.requests["state"], #"{"body":\#(app.body),"rows":\#(rowsJson)}"#)
        XCTAssertEqual(fake.requests["args"], #"{"body":\#(app.body),"action":"log","args":{"hours":2},"rows":\#(rowsJson)}"#)
        XCTAssertEqual(
            fake.requests["run"],
            #"{"package":"tt","body":\#(app.engineBody),"portKinds":{"exponential":{"ops":{}}},"state":{"Entry":[{"id":"0f1e","hours":"7.5"}]},"invocation":{"action":"log","args":{"hours":"2"},"origin":"gesture","now":"2025-12-02T10:00:00.500Z","rand":"ab","device":"ios-1"},"screenForms":true}"#
        )
        // The outbox goes to the boundary verbatim, in step order.
        XCTAssertEqual(
            fake.requests["outbox"],
            #"{"body":\#(app.body),"outbox":[{"port":"ui","op":"setSurface","args":{"path":"/draft/open","value":false},"key":"k1"},{"port":"ui","op":"toast","args":{"message":"Logged"},"key":"k2"}]}"#
        )
        // The post state goes back verbatim (no Double on the way).
        XCTAssertEqual(
            fake.requests["changes"],
            #"{"app":"app-1","body":\#(app.body),"rows":\#(rowsJson),"post":{"Entry":[{"id":"0f1e","hours":"9223372036854775807.5"}]}}"#
        )
    }

    func testARollbackIsItsMessageElseItsCodeAndARefusalItsCode() async throws {
        let app = try app()
        let fake = Fake()
        fake.outcome = .rolledBack(code: "require", message: "Log more than 0 hours")
        let got1 = await AppExpressHost.press(app: app, appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine)
        XCTAssertEqual(got1, .failed("Log more than 0 hours"))
        XCTAssertNil(fake.requests["changes"], "nothing is written")
        fake.outcome = .rolledBack(code: "invariant", message: nil)
        let got2 = await AppExpressHost.press(app: app, appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine)
        XCTAssertEqual(got2, .failed("invariant"))
        fake.outcome = .refused(code: "args")
        let got3 = await AppExpressHost.press(app: app, appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine)
        XCTAssertEqual(got3, .failed("args"))
    }

    func testAnUnservedPortOrADrawnSeqLandsNothing() async throws {
        let app = try app()
        let fake = Fake()
        fake.outcome = .committed(json: #"{"state":{},"outbox":[{"port":"mail","op":"send","args":{}}]}"#)
        fake.released = #"{"error":"portUnavailable","port":"mail"}"#
        let got4 = await AppExpressHost.press(app: app, appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine)
        XCTAssertEqual(got4, .failed("portUnavailable"))
        fake.outcome = .committed(json: #"{"state":{"$seq":[{"name":"n","next":2}]},"outbox":[]}"#)
        let got5 = await AppExpressHost.press(app: app, appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine)
        XCTAssertEqual(got5, .failed("This app can't give out numbers yet."))
        XCTAssertNil(fake.requests["changes"])
    }

    func testNoChangesIsNoWrite() async throws {
        let fake = Fake()
        fake.outcome = .committed(json: #"{"state":{"Entry":[]},"outbox":[]}"#)
        let got6 = await AppExpressHost.press(app: try app(), appId: "a", action: "log", args: "{}", rows: [], device: "d", engine: fake.engine)
        XCTAssertEqual(got6, .commit(writes: [], calls: [], effects: []))
    }

    // #VAPP-340 (express-host.json `portCallCases` / `outboxCases`): the
    // `exponential` port, shaped like prod's linear-sync `start(device)`.

    private static let send = AppExpressHost.Call(function: "exponential_sessions_send", args: #"{"deviceId":"d1","text":"Sync Linear now"}"#)

    /// What the host did, in order.
    @MainActor private final class Log {
        var lines: [String] = []
        var refuse: String?
        var callError: String?

        nonisolated init() {}

        var serve: AppExpressHost.Serve {
            AppExpressHost.Serve(
                gate: { @MainActor call in self.lines.append("gate:\(call.function)"); return self.refuse },
                call: { @MainActor call in try await self.call(call) }
            )
        }

        func call(_ call: AppExpressHost.Call) async throws -> String {
            lines.append("call:\(call.function)")
            if let callError { throw AppExpressHost.LandFailure(message: callError) }
            return call.function == "exponential_issues_list" ? #"{"structuredContent":{"total":0}}"# : #"{"id":"s1"}"#
        }

        func land(_ press: AppExpressHost.Press) async -> Result<Int, AppExpressHost.LandFailure> {
            await AppExpressHost.land(
                press,
                commit: { writes in self.lines.append("commit:\(writes.count)") },
                call: { try await self.call($0) },
                effect: { self.lines.append("ui:\($0.op)") }
            )
        }
    }

    private func startFake() -> Fake {
        let fake = Fake()
        fake.outcome = .committed(json: #"{"state":{"Run":[{"id":"ab","device":"d1"}]},"outbox":[{"port":"exponential","op":"sessions.send","args":{"deviceId":"d1","text":"Sync Linear now"},"key":"k1"},{"port":"ui","op":"toast","args":{"message":"Started"},"key":"k2"}]}"#)
        fake.released = #"{"ui":[{"op":"toast","args":{"message":"Started"}}],"calls":[{"function":"exponential_sessions_send","args":{"deviceId":"d1","text":"Sync Linear now"},"key":"k1"}]}"#
        fake.changes = #"{"changes":[{"op":"insert","kind":"Run","id":"0b5c9a52-6f43-4c1e-9a8e-2f7c2d1e3a41","data":{"device":"d1"}}]}"#
        return fake
    }

    @MainActor
    func testStartGatesTheCallBeforeTheCommitRunsItAfterThenTheToast() async throws {
        let fake = startFake()
        let log = Log()
        let press = await AppExpressHost.press(app: try app(), appId: "a", action: "start", args: #"{"device":"d1"}"#, rows: [], device: "d", engine: fake.engine, serve: log.serve)
        guard case let .commit(writes, calls, effects) = press else { return XCTFail("\(press)") }
        XCTAssertEqual(writes.count, 1)
        XCTAssertEqual(calls, [Self.send])
        XCTAssertEqual(effects, [AppExpressHost.Effect(op: "toast", args: #"{"message":"Started"}"#)])
        XCTAssertEqual(log.lines, ["gate:exponential_sessions_send"], "gated before anything lands")
        let got7 = await log.land(press)
        XCTAssertEqual(got7, .success(1))
        XCTAssertEqual(log.lines, ["gate:exponential_sessions_send", "commit:1", "call:exponential_sessions_send", "ui:toast"])
    }

    @MainActor
    func testARefusedCallLandsNothing() async throws {
        let fake = startFake()
        let log = Log()
        log.refuse = "exponential_sessions_send was not allowed"
        let press = await AppExpressHost.press(app: try app(), appId: "a", action: "start", args: #"{"device":"d1"}"#, rows: [], device: "d", engine: fake.engine, serve: log.serve)
        XCTAssertEqual(press, .failed("exponential_sessions_send was not allowed"))
        XCTAssertNil(fake.requests["changes"], "nothing is written")
        let got8 = await log.land(press)
        XCTAssertEqual(got8, .failure(AppExpressHost.LandFailure(message: "exponential_sessions_send was not allowed")))
        XCTAssertEqual(log.lines, ["gate:exponential_sessions_send"])
    }

    @MainActor
    func testAFailedCallIsTheFailureAndSkipsTheUiEffects() async throws {
        let fake = startFake()
        let log = Log()
        log.callError = "Device is offline"
        let press = await AppExpressHost.press(app: try app(), appId: "a", action: "start", args: #"{"device":"d1"}"#, rows: [], device: "d", engine: fake.engine, serve: log.serve)
        let got9 = await log.land(press)
        XCTAssertEqual(got9, .failure(AppExpressHost.LandFailure(message: "Device is offline")))
        XCTAssertEqual(log.lines, ["gate:exponential_sessions_send", "commit:1", "call:exponential_sessions_send"])
    }

    @MainActor
    func testWithoutServingACallIsUnavailable() async throws {
        let fake = startFake()
        let press = await AppExpressHost.press(app: try app(), appId: "a", action: "start", args: #"{"device":"d1"}"#, rows: [], device: "d", engine: fake.engine)
        XCTAssertEqual(press, .failed("portUnavailable"))
        XCTAssertNil(fake.requests["changes"])
    }

    @MainActor
    func testReadsReplayEachGatedAndRunOnceInOrder() async throws {
        let fake = Fake()
        var seen: [[AppExpressHost.PortAnswer]] = []
        // Two reads, then a commit; a read past the answers rolls the run back.
        fake.script = { ports in
            var got: [AppExpressHost.PortAnswer] = []
            for search in ["sync", "linear"] {
                let answer = ports("exponential", "issues.list", #"{"search":"\#(search)","limit":5}"#)
                got.append(answer)
                if case .error = answer { seen.append(got); return .rolledBack(code: "portFailed", message: nil) }
            }
            seen.append(got)
            return .committed(json: #"{"state":{},"outbox":[]}"#)
        }
        let log = Log()
        let press = await AppExpressHost.press(app: try app(), appId: "a", action: "count", args: "{}", rows: [], device: "d", now: Date(timeIntervalSince1970: 0), rand: "ab", engine: fake.engine, serve: log.serve)
        XCTAssertEqual(press, .commit(writes: [], calls: [], effects: []))
        XCTAssertEqual(log.lines, ["gate:exponential_issues_list", "call:exponential_issues_list", "gate:exponential_issues_list", "call:exponential_issues_list"])
        let answer = AppExpressHost.PortAnswer.result(#"{"structuredContent":{"total":0}}"#)
        XCTAssertEqual(seen, [[.error("pending")], [answer, .error("pending")], [answer, answer]])
        XCTAssertEqual(fake.runs.count, 3)
        XCTAssertEqual(Set(fake.runs).count, 1, "the same now, rand and args every time")
    }

    @MainActor
    func testARefusedReadAndAnEndlessReadLandNothing() async throws {
        let fake = Fake()
        fake.script = { ports in
            _ = ports("exponential", "issues.list", "{}")
            return .rolledBack(code: "portFailed", message: nil)
        }
        let log = Log()
        log.refuse = "exponential_issues_list was not allowed"
        var press = await AppExpressHost.press(app: try app(), appId: "a", action: "count", args: "{}", rows: [], device: "d", engine: fake.engine, serve: log.serve)
        XCTAssertEqual(press, .failed("exponential_issues_list was not allowed"))
        log.refuse = nil
        // Every run reads once more than it has answers: past 32 it stops.
        fake.script = { ports in
            var i = 0
            while case .result = ports("exponential", "issues.list", "{}") { i += 1 }
            return .rolledBack(code: "portFailed", message: "\(i)")
        }
        press = await AppExpressHost.press(app: try app(), appId: "a", action: "count", args: "{}", rows: [], device: "d", engine: fake.engine, serve: log.serve)
        XCTAssertEqual(press, .failed("portFailed"))
        XCTAssertEqual(fake.runs.count, 1 + AppExpressHost.maxPortReads + 1)
        XCTAssertNil(fake.requests["changes"])
    }

    func testAnUnservedReadAnswersItsError() async throws {
        let fake = Fake()
        var answers: [AppExpressHost.PortAnswer] = []
        fake.script = { ports in
            answers.append(ports("http", "https.get", "{}"))
            return .rolledBack(code: "portFailed", message: nil)
        }
        let press = await AppExpressHost.press(app: try app(), appId: "a", action: "count", args: "{}", rows: [], device: "d", engine: fake.engine, serve: Log().serve)
        XCTAssertEqual(press, .failed("portFailed"))
        XCTAssertEqual(answers, [.error("portUnavailable")])
    }

    func testJSONRawKeepsTheText() {
        XCTAssertEqual(JSONRaw.member(#"{"a" : 1.50e3 , "b":{"c":"}\"]"}}"#, "b"), #"{"c":"}\"]"}"#)
        XCTAssertEqual(JSONRaw.member(#"{"a" : 1.50e3 , "b":2}"#, "a"), "1.50e3")
        XCTAssertNil(JSONRaw.member(#"{"a":1}"#, "z"))
        XCTAssertEqual(JSONRaw.elements(#"[ {"x":[1,2]} , "s" ,3]"#), [#"{"x":[1,2]}"#, #""s""#, "3"])
        XCTAssertEqual(JSONRaw.setting(#"{"a" : 1.50e3 , "b":2 }"#, "a", "[1]"), #"{"a" : [1] , "b":2 }"#)
        XCTAssertEqual(JSONRaw.setting(#"{"a":1.50e3}"#, "b", "2"), #"{"a":1.50e3,"b":2}"#)
        XCTAssertEqual(JSONRaw.setting(" { } ", "b", "2"), #"{"b":2}"#)
        XCTAssertNil(JSONRaw.setting("[]", "b", "2"))
        XCTAssertEqual(AppExpressHost.isoMillis(Date(timeIntervalSince1970: 0)), "1970-01-01T00:00:00.000Z")
        XCTAssertEqual(AppExpressHost.randHex().count, 64)
    }
}
