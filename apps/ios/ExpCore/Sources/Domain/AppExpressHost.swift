import Foundation

// #VAPP-324 (packages/eengine/fixtures/express-host.json, the web's
// lib/apps/express-run.ts): the iOS host of a synced FORMAT 7 app. The run
// view paints `expressHostView(envelope).view` through the existing eUI host;
// a press of one of the envelope's actions (`actions_<name>`, or a plain
// `Event(name)`) runs the ENGINE once (origin `gesture`) over the app's
// synced rows (`expressHostState`), and a committed run's `expressHostChanges`
// become ONE `records_batch` (`apps.records.batch`); only then the `ui`
// port's effects apply (setSurface, toast, navigate). A refusal or a rollback
// = the failed-action toast with the package's message (else the code);
// nothing is written. Every other port answers `unavailable`.
//
// Pure: the engine's calls are injected (`AppExpressHost.Engine`; the app
// target wires eengine-ffi, ExpCore links no engine), so ExpCore's tests and
// eengine-ffi's swift-express suite (with the real engine) replay it. JSON
// goes through as TEXT wherever the engine reads it back (the body, the
// state, the post state), so i64s and ids never pass through a Double.

public enum AppExpressHost {
    /// A stored kind as its format 7 name: split on `_`, each part's first
    /// character uppercased, joined (`time_entry` → `TimeEntry`; idempotent
    /// on PascalCase). Records match a view's kind through it until the
    /// cutover renames the stored kinds.
    public static func kindName7(_ kind: String) -> String {
        kind.split(separator: "_", omittingEmptySubsequences: true)
            .map { $0.prefix(1).uppercased() + $0.dropFirst() }
            .joined()
    }

    /// The engine's port answers: every `read` / `reserve` op of the host.
    public static let portUnavailable = "unavailable"

    /// A projected format 7 app (`expressHostView` said ok).
    public struct App: Equatable, Sendable {
        /// The envelope's `id` (the engine's `package`).
        public let id: String
        public let hash: String
        /// The sorted action names a press may run.
        public let actions: [String]
        /// The screens' package (marked `express: {actions}`), JSON text.
        public let view: String
        /// The keys engine 1 parses, JSON text: what the engine runs.
        public let engineBody: String
        /// The envelope's whole `body`, JSON text: what the boundary reads.
        public let body: String

        /// The projection of `envelope` from `expressHostView`'s answer; nil =
        /// refused (or unreadable): the host's needs-update state.
        public init?(envelope: String, viewAnswer: String) {
            guard JSONRaw.member(viewAnswer, "ok") == "true",
                  let view = JSONRaw.member(viewAnswer, "view"),
                  let engineBody = JSONRaw.member(viewAnswer, "engineBody"),
                  let body = JSONRaw.member(envelope, "body"),
                  let head = JSONRaw.object(viewAnswer)
            else { return nil }
            id = head["id"] as? String ?? ""
            hash = head["hash"] as? String ?? ""
            actions = head["actions"] as? [String] ?? []
            self.view = view
            self.engineBody = engineBody
            self.body = body
        }

        /// The port names the body declares with kind `ui`.
        public var uiPorts: Set<String> {
            let ports = (JSONRaw.object(body)?["ports"] as? [String: Any]) ?? [:]
            return Set(ports.compactMap { name, port in (port as? [String: Any])?["kind"] as? String == "ui" ? name : nil })
        }
    }

    /// One synced `app_records` row as the boundary reads it.
    public struct Row: Equatable, Sendable {
        public let id: String
        public let kind: String
        /// The stored `data`, JSON text.
        public let data: String

        public init(id: String, kind: String, data: String) {
            self.id = id
            self.kind = kind
            self.data = data
        }

        var json: String { "{\"id\":\(JSONRaw.string(id)),\"kind\":\(JSONRaw.string(kind)),\"data\":\(data.isEmpty ? "{}" : data)}" }
    }

    /// A run's verdict (eengine-ffi `expressRun`'s outcome).
    public enum Outcome: Equatable, Sendable {
        /// The engine's whole answer, verbatim.
        case committed(json: String)
        case refused(code: String)
        case rolledBack(code: String, message: String?)
    }

    /// The engine as the host calls it: JSON text in, JSON text out.
    public struct Engine: Sendable {
        public var state: @Sendable (String) throws -> String
        public var args: @Sendable (String) throws -> String
        public var changes: @Sendable (String) throws -> String
        public var run: @Sendable (String) throws -> Outcome

        public init(
            state: @escaping @Sendable (String) throws -> String,
            args: @escaping @Sendable (String) throws -> String,
            changes: @escaping @Sendable (String) throws -> String,
            run: @escaping @Sendable (String) throws -> Outcome
        ) {
            self.state = state
            self.args = args
            self.changes = changes
            self.run = run
        }
    }

    /// One write of `apps.records.batch` (`commitRecordBatch`): insert = an
    /// upsert with `newId`, update = an upsert of `id`, delete = a delete.
    public struct Write: Equatable, Sendable {
        public let op: String
        public let kind: String?
        public let id: String?
        public let newId: String?
        /// The data, JSON text (nil for a delete).
        public let data: String?

        public var json: String {
            var parts = ["\"op\":\(JSONRaw.string(op))"]
            if let kind { parts.append("\"kind\":\(JSONRaw.string(kind))") }
            if let id { parts.append("\"id\":\(JSONRaw.string(id))") }
            if let newId { parts.append("\"newId\":\(JSONRaw.string(newId))") }
            if let data { parts.append("\"data\":\(data)") }
            return "{" + parts.joined(separator: ",") + "}"
        }
    }

    /// A `ui` port effect, applied after the commit.
    public struct Effect: Equatable, Sendable {
        /// `setSurface` | `toast` | `navigate`.
        public let op: String
        /// The effect's args, JSON text.
        public let args: String
    }

    /// What a press comes to: the writes (empty = no call) and the effects,
    /// or the failure the toast shows.
    public enum Press: Equatable, Sendable {
        case commit(writes: [Write], effects: [Effect])
        case failed(String)
    }

    /// The engine request of one press (`{package, body, state, invocation}`).
    public static func runRequest(app: App, state: String, action: String, args: String, now: Date, rand: String, device: String) -> String {
        let invocation = "{\"action\":\(JSONRaw.string(action)),\"args\":\(args),\"origin\":\"gesture\",\"now\":\(JSONRaw.string(isoMillis(now))),\"rand\":\(JSONRaw.string(rand)),\"device\":\(JSONRaw.string(device))}"
        return "{\"package\":\(JSONRaw.string(app.id)),\"body\":\(app.engineBody),\"state\":\(state),\"invocation\":\(invocation),\"screenForms\":true}"
    }

    /// Run one press of `action` to its writes and effects. `args` = the
    /// press's args (JSON object text); `appId` = the apps row's UUID (a
    /// singleton's id derives from it).
    public static func press(
        app: App, appId: String, action: String, args: String, rows: [Row],
        device: String, now: Date = Date(), rand: String = randHex(), engine: Engine
    ) -> Press {
        let rowsJson = "[" + rows.map(\.json).joined(separator: ",") + "]"
        let state: String
        let hostArgs: String
        let outcome: Outcome
        do {
            state = try engine.state("{\"body\":\(app.body),\"rows\":\(rowsJson)}")
            hostArgs = try engine.args("{\"body\":\(app.body),\"action\":\(JSONRaw.string(action)),\"args\":\(args.isEmpty ? "{}" : args),\"rows\":\(rowsJson)}")
            outcome = try engine.run(runRequest(app: app, state: state, action: action, args: hostArgs, now: now, rand: rand, device: device))
        } catch {
            return .failed("\(error)")
        }
        let answer: String
        switch outcome {
        case let .committed(json): answer = json
        case let .refused(code): return .failed(code)
        case let .rolledBack(code, message): return .failed(message.flatMap { $0.isEmpty ? nil : $0 } ?? code)
        }
        guard let post = JSONRaw.member(answer, "state") else { return .failed("state") }
        // `seq` lives in the engine state (`$seq`), which no host stores yet: a
        // number drawn here would be drawn again next time (the web's rule).
        if !sameJson(JSONRaw.member(state, "$seq"), JSONRaw.member(post, "$seq")) { return .failed(portUnavailable) }
        let ui = app.uiPorts
        var effects: [Effect] = []
        for entry in (JSONRaw.object(answer)?["outbox"] as? [[String: Any]]) ?? [] {
            guard let port = entry["port"] as? String, ui.contains(port) else { return .failed(portUnavailable) }
            // #VAPP-337: the screens' forms (a Dec a number, a Ref the stored uuid).
            let args = ((entry["screenArgs"] ?? entry["args"]) as? [String: Any]).flatMap(JSONRaw.text) ?? "{}"
            effects.append(Effect(op: entry["op"] as? String ?? "", args: args))
        }
        let changes: String
        do {
            changes = try engine.changes("{\"app\":\(JSONRaw.string(appId)),\"body\":\(app.body),\"rows\":\(rowsJson),\"post\":\(post)}")
        } catch {
            return .failed("\(error)")
        }
        guard let list = JSONRaw.member(changes, "changes") else { return .failed("changes") }
        return .commit(writes: writes(changes: list), effects: effects)
    }

    /// `expressHostChanges`' list → the batch's writes, in order.
    public static func writes(changes: String) -> [Write] {
        JSONRaw.elements(changes).compactMap { change in
            guard let head = JSONRaw.object(change), let op = head["op"] as? String else { return nil }
            let kind = head["kind"] as? String
            let id = head["id"] as? String
            let data = JSONRaw.member(change, "data") ?? "{}"
            switch op {
            case "insert": return Write(op: "upsert", kind: kind, id: nil, newId: id, data: data)
            case "update": return Write(op: "upsert", kind: kind, id: id, newId: nil, data: data)
            case "delete": return Write(op: "delete", kind: nil, id: id, newId: nil, data: nil)
            default: return nil
            }
        }
    }

    /// 64 hex from the platform CSPRNG (the run's `rand`).
    public static func randHex() -> String {
        var g = SystemRandomNumberGenerator()
        return (0..<32).map { _ in String(format: "%02x", UInt8.random(in: 0...255, using: &g)) }.joined()
    }

    /// ISO 8601 in UTC with milliseconds and `Z` (`toISOString`).
    public static func isoMillis(_ date: Date) -> String {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        f.timeZone = TimeZone(identifier: "UTC")
        return f.string(from: date)
    }

    /// Absent = `[]` (the web's `JSON.stringify(a ?? [])`).
    private static func sameJson(_ a: String?, _ b: String?) -> Bool {
        let (a, b) = (a ?? "[]", b ?? "[]")
        if a == b { return true }
        guard let x = try? JSONSerialization.jsonObject(with: Data(a.utf8), options: .fragmentsAllowed) as? NSObject,
              let y = try? JSONSerialization.jsonObject(with: Data(b.utf8), options: .fragmentsAllowed) as? NSObject
        else { return false }
        return x.isEqual(y)
    }
}

/// JSON as TEXT: a top-level member or array element's raw text, verbatim (a
/// scanner, no number ever parsed), plus the few Foundation conveniences.
public enum JSONRaw {
    /// The raw text of `key` in the top-level object `json`; nil = absent.
    public static func member(_ json: String, _ key: String) -> String? {
        let b = Array(json.utf8)
        var i = 0
        ws(b, &i)
        guard i < b.count, b[i] == UInt8(ascii: "{") else { return nil }
        i += 1
        while true {
            ws(b, &i)
            guard i < b.count, b[i] == UInt8(ascii: "\"") else { return nil }
            let keyStart = i
            guard skipString(b, &i) else { return nil }
            let k = String(decoding: b[keyStart..<i], as: UTF8.self)
            ws(b, &i)
            guard i < b.count, b[i] == UInt8(ascii: ":") else { return nil }
            i += 1
            ws(b, &i)
            let start = i
            guard skipValue(b, &i) else { return nil }
            if (try? JSONSerialization.jsonObject(with: Data(k.utf8), options: .fragmentsAllowed)) as? String == key {
                return String(decoding: b[start..<i], as: UTF8.self)
            }
            ws(b, &i)
            guard i < b.count else { return nil }
            if b[i] == UInt8(ascii: ",") { i += 1; continue }
            return nil
        }
    }

    /// The raw text of each element of the top-level array `json`.
    public static func elements(_ json: String) -> [String] {
        let b = Array(json.utf8)
        var i = 0
        ws(b, &i)
        guard i < b.count, b[i] == UInt8(ascii: "[") else { return [] }
        i += 1
        var out: [String] = []
        ws(b, &i)
        if i < b.count, b[i] == UInt8(ascii: "]") { return [] }
        while i < b.count {
            ws(b, &i)
            let start = i
            guard skipValue(b, &i) else { return out }
            out.append(String(decoding: b[start..<i], as: UTF8.self))
            ws(b, &i)
            guard i < b.count, b[i] == UInt8(ascii: ",") else { break }
            i += 1
        }
        return out
    }

    /// A JSON string literal.
    public static func string(_ s: String) -> String {
        (try? JSONSerialization.data(withJSONObject: s, options: .fragmentsAllowed)).map { String(decoding: $0, as: UTF8.self) } ?? "\"\""
    }

    /// The top-level object, parsed (for the small, non-numeric heads).
    public static func object(_ json: String) -> [String: Any]? {
        (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any]
    }

    public static func text(_ value: Any) -> String? {
        (try? JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed, .sortedKeys])).map { String(decoding: $0, as: UTF8.self) }
    }

    private static func ws(_ b: [UInt8], _ i: inout Int) {
        while i < b.count, b[i] == 0x20 || b[i] == 0x0a || b[i] == 0x0d || b[i] == 0x09 { i += 1 }
    }

    private static func skipString(_ b: [UInt8], _ i: inout Int) -> Bool {
        i += 1
        while i < b.count {
            if b[i] == UInt8(ascii: "\\") { i += 2; continue }
            if b[i] == UInt8(ascii: "\"") { i += 1; return true }
            i += 1
        }
        return false
    }

    private static func skipValue(_ b: [UInt8], _ i: inout Int) -> Bool {
        guard i < b.count else { return false }
        switch b[i] {
        case UInt8(ascii: "\""): return skipString(b, &i)
        case UInt8(ascii: "{"), UInt8(ascii: "["):
            var depth = 0
            while i < b.count {
                switch b[i] {
                case UInt8(ascii: "\""): if !skipString(b, &i) { return false }; continue
                case UInt8(ascii: "{"), UInt8(ascii: "["): depth += 1
                case UInt8(ascii: "}"), UInt8(ascii: "]"):
                    depth -= 1
                    if depth == 0 { i += 1; return true }
                default: break
                }
                i += 1
            }
            return false
        default:
            let start = i
            while i < b.count, ![UInt8(ascii: ","), UInt8(ascii: "}"), UInt8(ascii: "]"), 0x20, 0x0a, 0x0d, 0x09].contains(b[i]) { i += 1 }
            return i > start
        }
    }
}
