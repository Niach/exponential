// #VAPP-317: App Express's engine (eengine-core) through the Swift binding.
// Replays every packages/eengine/fixtures/express-*.json case the way the
// Rust, Kotlin and wasm replayers do: build the request from the case,
// compare with `expect`; then one action case through the app's `AppExpress`
// wrapper (apps/ios/Exponential/UI/Apps/AppExpress.swift).
//   bash apps/desktop/crates/eengine-ffi/run-binding-tests.sh swift
import ExponentialEngine
import Foundation

var failures = 0
var checks = 0

func check(_ ok: Bool, _ message: @autoclosure () -> String) {
    checks += 1
    if !ok {
        failures += 1
        print("FAIL: \(message())")
    }
}

/// A JSON object in insertion order; equality ignores the order.
struct Obj: Equatable {
    private(set) var keys: [String] = []
    private var values: [String: J] = [:]

    init(_ pairs: [(String, J)] = []) { for (k, v) in pairs { self[k] = v } }
    func has(_ key: String) -> Bool { values[key] != nil }
    var pairs: [(String, J)] { keys.map { ($0, values[$0]!) } }
    subscript(key: String) -> J? {
        get { values[key] }
        set {
            if let newValue {
                if values[key] == nil { keys.append(key) }
                values[key] = newValue
            } else if values.removeValue(forKey: key) != nil {
                keys.removeAll { $0 == key }
            }
        }
    }
    static func == (a: Obj, b: Obj) -> Bool { a.values == b.values }
}

// A tiny JSON reader/writer: numbers stay their text (ids, i64 bounds, hashes
// never pass through a Double) and compare as Decimals.
indirect enum J: Equatable {
    case null, bool(Bool), num(String), str(String), arr([J]), obj(Obj)

    static func == (a: J, b: J) -> Bool {
        switch (a, b) {
        case (.null, .null): return true
        case let (.bool(x), .bool(y)): return x == y
        case let (.num(x), .num(y)): return x == y || (Decimal(string: x).map { $0 == Decimal(string: y) } ?? false)
        case let (.str(x), .str(y)): return x == y
        case let (.arr(x), .arr(y)): return x == y
        case let (.obj(x), .obj(y)): return x == y
        default: return false
        }
    }

    var o: Obj { if case let .obj(o) = self { return o }; return Obj() }
    var l: [J] { if case let .arr(l) = self { return l }; return [] }
    var s: String? { if case let .str(s) = self { return s }; return nil }
    subscript(key: String) -> J { o[key] ?? .null }

    static func parse(_ text: String) -> J {
        var p = Parser(bytes: Array(text.utf8))
        return p.value()
    }

    var text: String {
        var out = ""
        emit(self, &out)
        return out
    }

    private func emit(_ v: J, _ out: inout String) {
        switch v {
        case .null: out += "null"
        case let .bool(b): out += b ? "true" : "false"
        case let .num(n): out += n
        case let .str(s):
            out += "\""
            for u in s.unicodeScalars {
                switch u {
                case "\"": out += "\\\""
                case "\\": out += "\\\\"
                case "\n": out += "\\n"
                case "\r": out += "\\r"
                case "\t": out += "\\t"
                default: out += u.value < 0x20 ? String(format: "\\u%04x", u.value) : String(u)
                }
            }
            out += "\""
        case let .arr(l):
            out += "["
            for (i, x) in l.enumerated() { if i > 0 { out += "," }; emit(x, &out) }
            out += "]"
        case let .obj(o):
            out += "{"
            for (i, (k, x)) in o.pairs.enumerated() { if i > 0 { out += "," }; emit(.str(k), &out); out += ":"; emit(x, &out) }
            out += "}"
        }
    }

    private struct Parser {
        let bytes: [UInt8]
        var i = 0

        mutating func ws() { while i < bytes.count, [0x20, 0x0a, 0x0d, 0x09].contains(bytes[i]) { i += 1 } }

        mutating func value() -> J {
            ws()
            switch bytes[i] {
            case UInt8(ascii: "{"):
                i += 1
                var o = Obj()
                ws()
                if bytes[i] == UInt8(ascii: "}") { i += 1; return .obj(o) }
                while true {
                    ws(); let k = str(); ws(); i += 1
                    o[k] = value(); ws()
                    if bytes[i] == UInt8(ascii: ",") { i += 1; continue }
                    i += 1; return .obj(o)
                }
            case UInt8(ascii: "["):
                i += 1
                var l: [J] = []
                ws()
                if bytes[i] == UInt8(ascii: "]") { i += 1; return .arr(l) }
                while true {
                    l.append(value()); ws()
                    if bytes[i] == UInt8(ascii: ",") { i += 1; continue }
                    i += 1; return .arr(l)
                }
            case UInt8(ascii: "\""): return .str(str())
            case UInt8(ascii: "t"): i += 4; return .bool(true)
            case UInt8(ascii: "f"): i += 5; return .bool(false)
            case UInt8(ascii: "n"): i += 4; return .null
            default:
                let start = i
                while i < bytes.count, (0x30...0x39).contains(bytes[i]) || "+-.eE".utf8.contains(bytes[i]) { i += 1 }
                return .num(String(decoding: bytes[start..<i], as: UTF8.self))
            }
        }

        mutating func hex4() -> UInt32 {
            let v = UInt32(String(decoding: bytes[(i + 1)...(i + 4)], as: UTF8.self), radix: 16)!
            i += 4
            return v
        }

        mutating func str() -> String {
            i += 1
            var out: [UInt8] = []
            while bytes[i] != UInt8(ascii: "\"") {
                guard bytes[i] == UInt8(ascii: "\\") else { out.append(bytes[i]); i += 1; continue }
                i += 1
                switch bytes[i] {
                case UInt8(ascii: "n"): out.append(0x0a)
                case UInt8(ascii: "t"): out.append(0x09)
                case UInt8(ascii: "r"): out.append(0x0d)
                case UInt8(ascii: "b"): out.append(0x08)
                case UInt8(ascii: "f"): out.append(0x0c)
                case UInt8(ascii: "u"):
                    var u = hex4()
                    if (0xD800..<0xDC00).contains(u), bytes[i + 1] == UInt8(ascii: "\\"), bytes[i + 2] == UInt8(ascii: "u") {
                        i += 2
                        u = 0x10000 + ((u - 0xD800) << 10) + (hex4() - 0xDC00)
                    }
                    out += Array(String(Unicode.Scalar(u).map(Character.init) ?? "\u{FFFD}").utf8)
                default: out.append(bytes[i])
                }
                i += 1
            }
            i += 1
            return String(decoding: out, as: UTF8.self)
        }
    }
}

func obj(_ pairs: (String, J)...) -> J { .obj(Obj(pairs)) }

/// Every key of `expect` matches the answer (`state: "unchanged"` = no state).
func matches(_ id: String, _ got: J, _ expect: J) {
    for (k, want) in expect.o.pairs {
        if k == "state" && want == .str("unchanged") { check(!got.o.has("state"), "\(id): state changed") }
        else { check(got[k] == want, "\(id): \(k): got \(got[k].text), want \(want.text)") }
    }
}

/// The fixture's `base` with a case's `body` merged in (sections by name; `invariants` appended, `[]` clears).
func merged(_ base: J, _ body: J) -> J {
    var b = base.o
    for (k, v) in body.o.pairs {
        if k == "invariants" { b[k] = .arr(v.l.isEmpty ? [] : (b[k]?.l ?? []) + v.l) }
        else {
            var section = b[k]?.o ?? Obj()
            for (sk, sv) in v.o.pairs { section[sk] = sv }
            b[k] = .obj(section)
        }
    }
    return .obj(b)
}

func sortedDiags(_ v: J) -> J {
    .arr(v.l.sorted { a, b in
        let (ca, cb) = (a["code"].s ?? "", b["code"].s ?? "")
        return ca != cb ? ca < cb : (a["path"].s ?? "") < (b["path"].s ?? "")
    })
}

func call(_ id: String, _ f: () throws -> String) -> J {
    do { return J.parse(try f()) } catch {
        check(false, "\(id): \(error)")
        return .null
    }
}

let dir = URL(fileURLWithPath: CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "packages/eengine/fixtures")
func fixture(_ name: String) -> J { J.parse(try! String(contentsOf: dir.appendingPathComponent(name), encoding: .utf8)) }

/// Answers a run's port ops from a case's recorded inputs, in order.
final class RecordedPorts: ExpressPorts, @unchecked Sendable {
    let id: String
    let inputs: [J]
    var next = 0
    init(_ id: String, _ inputs: [J]) { self.id = id; self.inputs = inputs }

    func call(package: String, port: String, op: String, argsJson: String) -> PortAnswer {
        let n = next
        next += 1
        guard n < inputs.count else {
            check(false, "\(id): no recorded input for \(port).\(op)")
            return .error(message: "no recorded input for \(port).\(op)")
        }
        let i = inputs[n]
        check(i["port"] == .str(port) && i["op"] == .str(op) && i["args"] == J.parse(argsJson), "\(id): input \(port).\(op) \(argsJson)")
        if let e = i.o["error"] { return .error(message: e.s ?? "") }
        return .result(json: i["result"].text)
    }
}

check(expressEngine() == 1, "engine 1")

// express-package: envelope refusals
for c in fixture("express-package.json")["envelopeCases"].l {
    let kinds = c["hostPortKinds"] == .null ? J.arr([.str("seq"), .str("app")]) : c["hostPortKinds"]
    let id = c["id"].s!
    matches(id, call(id) { try expressLoad(packageJson: c["package"].text, hostPortKindsJson: kinds.text) }, c["expect"])
}

// express-grammar: the lowered IR loads
for c in fixture("express-grammar.json")["cases"].l {
    let id = c["id"].s!
    let got = call(id) { try expressParseIr(bodyJson: c["ir"]["body"].text) }
    check(got == obj(("ok", .bool(true))), "\(id): \(got.text)")
}

// express-values: Decimal and CEL
let values = fixture("express-values.json")
for c in values["decimalCases"].l {
    let id = c["id"].s!
    let got = call(id) { try expressDecimal(a: c["a"].s!, op: c["op"].s!, b: c["b"].s!) }
    let want = c.o.has("value") ? obj(("value", c["value"])) : obj(("error", c["error"]))
    check(got == want, "\(id): \(got.text)")
}
for c in values["celCases"].l {
    let id = c["id"].s!
    let got = call(id) { try expressEval(requestJson: obj(("records", values["shapes"]), ("expr", c["expr"]), ("env", c["env"])).text) }
    let exp = c["expect"]
    if exp.o.has("error") { check(got == obj(("error", exp["error"])), "\(id): \(got.text)") }
    else {
        check(got["value"] == exp["value"], "\(id): \(got.text)")
        // types compare without a trailing `?` on either side (coalesce answers `T?`)
        var type = exp["type"].s ?? ""
        if type.hasSuffix("?") { type.removeLast() }
        var have = got["type"].s ?? ""
        if have.hasSuffix("?") { have.removeLast() }
        check(have == type, "\(id): type \(got["type"].text)")
    }
}

// express-check: the checker's verdicts
let chk = fixture("express-check.json")
let base = chk["base"]
var n = 0
for name in ["typeCases", "totalityCases", "portCases", "labelCases", "syncCases"] {
    for c in chk[name].l {
        n += 1
        let id = c["id"].s!
        var req = Obj([("body", merged(base, c["body"])), ("portKinds", chk["portKinds"])])
        for k in ["uses", "installed", "grants"] where c.o.has(k) { req[k] = c[k] }
        var want = c["expect"].o
        for k in ["errors", "refused", "warnings"] where want.has(k) { want[k] = sortedDiags(want[k]!) }
        let got = call(id) { try expressCheck(requestJson: J.obj(req).text) }
        check(got == .obj(want), "\(id): \(got.text), want \(J.obj(want).text)")
    }
}
check(n > 60, "check cases: \(n)")

// express-actions: one transaction per action, the ports answering the recorded inputs
let acts = fixture("express-actions.json")
var actionBaseObj = base.o
var actionPorts = base["ports"].o
for (k, v) in acts["extraPorts"].o.pairs { actionPorts[k] = v }
var actionActions = base["actions"].o
for (k, v) in acts["extraActions"].o.pairs { actionActions[k] = v }
actionBaseObj["ports"] = .obj(actionPorts)
actionBaseObj["actions"] = .obj(actionActions)
let actionBase = J.obj(actionBaseObj)
func actionRequest(_ c: J) -> J {
    obj(("package", acts["package"]), ("body", merged(actionBase, c["body"])), ("portKinds", chk["portKinds"]), ("state", c["state"]), ("invocation", c["invocation"]))
}
for c in acts["cases"].l {
    let id = c["id"].s!
    let ports = RecordedPorts(id, c["inputs"].l)
    let got = call(id) { try expressRun(requestJson: actionRequest(c).text, ports: ports) }
    matches(id, got, c["expect"])
    if got["outcome"] == .str("committed") { check(ports.next == ports.inputs.count, "\(id): every input consumed (\(ports.next) of \(ports.inputs.count))") }
}

// express-actions: cross-app calls run inside the caller's transaction (no recorded inputs)
for c in acts["crossAppCases"].l {
    let id = c["id"].s!
    var imports = Obj()
    for (k, i) in c["imports"].o.pairs {
        var imp = i.o
        if imp["body"] == .str("base") { imp["body"] = actionBase }
        imports[k] = .obj(imp)
    }
    let req = obj(("package", c["callerPackage"]), ("body", acts["crossAppBody"]), ("portKinds", chk["portKinds"]), ("state", c["state"]), ("imports", .obj(imports)), ("invocation", c["invocation"]))
    matches(id, call(id) { try expressRun(requestJson: req.text, ports: RecordedPorts(id, [])) }, c["expect"])
}

// express-log: CVE, state roots, entry hashes
let log = fixture("express-log.json")
check(expressEmptyRoot() == log["emptyRoot"].s, "emptyRoot")
for c in log["cveCases"].l {
    let id = c["id"].s!
    check((try? expressCveHex(taggedJson: c["value"].text)) == c["hex"].s, "\(id): cve")
}
for c in log["rootCases"].l {
    let id = c["id"].s!
    let got = call(id) { try expressRoot(recordsJson: c["records"].text) }
    check(got == obj(("leaves", c["leaves"]), ("root", c["root"])), "\(id): \(got.text)")
}
for c in log["entryCases"].l {
    let id = c["id"].s!
    check((try? expressEntryHash(entryJson: c["entry"].text)) == c["entry"]["hash"].s, "\(id): entry hash")
}

// A malformed request is an EngineError, never a crash.
do { _ = try expressCheck(requestJson: "{}"); check(false, "malformed check") }
catch EngineError.Invalid { check(true, "") }
catch { check(false, "malformed check: \(error)") }

// #VAPP-324 express-host: a synced format 7 app's boundary (view, state, changes, stored kinds)
let host = fixture("express-host.json")
for c in host["viewCases"].l {
    check(call(c["id"].s ?? "", { try expressHostView(envelopeJson: c["envelope"].text) }) == c["expect"], "\(c["id"].text): view")
}
for c in host["stateCases"].l {
    let req = obj(("body", host["body"]), ("rows", c["rows"]))
    check(call(c["id"].s ?? "", { try expressHostState(requestJson: req.text) }) == c["expect"], "\(c["id"].text): state")
}
for c in host["changeCases"].l {
    let req = obj(("app", host["app"]), ("body", host["body"]), ("rows", c["rows"]), ("post", c["post"]))
    check(call(c["id"].s ?? "", { try expressHostChanges(requestJson: req.text) }) == c["expect"], "\(c["id"].text): changes")
}
for c in host["argsCases"].l {
    let req = obj(("body", host["body"]), ("action", c["action"]), ("args", c["args"]), ("inputs", c["inputs"]), ("rows", c["rows"]))
    check(call(c["id"].s ?? "", { try expressHostArgs(requestJson: req.text) }) == c["expect"], "\(c["id"].text): args")
}
// #VAPP-340: the `exponential` port's calls and a committed run's outbox.
let portBody = host["portBody"]
for c in host["portCallCases"].l {
    let req = obj(("body", portBody), ("port", c["port"]), ("op", c["op"]), ("args", c["args"]))
    check(call(c["id"].s ?? "", { try expressHostPortCall(requestJson: req.text) }) == c["expect"], "\(c["id"].text): port call")
}
for c in host["outboxCases"].l {
    let req = obj(("body", portBody), ("outbox", c["outbox"]))
    check(call(c["id"].s ?? "", { try expressHostOutbox(requestJson: req.text) }) == c["expect"], "\(c["id"].text): outbox")
}
check(J.parse(expressHostPortKinds()) == fixture("exponential-port.json")["portKinds"], "port kinds = exponential-port.json")
// #VAPP-340: the screens' direct calls a format 7 view lets through.
for c in host["functionCases"].l {
    check(call(c["id"].s ?? "", { try expressHostFunctions(bodyJson: c["body"].text) }) == c["expect"], "\(c["id"].text): functions")
}
// #VAPP-337: `screenForms: true` = each outbox entry carries `screenArgs`; without it the answer is as before.
final class NoPorts: ExpressPorts, @unchecked Sendable {
    func call(package: String, port: String, op: String, argsJson: String) -> PortAnswer { .error(message: "unavailable") }
}
for c in host["screenCases"].l {
    let id = c["id"].s ?? ""
    let invocation = obj(("action", c["action"]), ("args", c["args"]), ("origin", .str("gesture")), ("now", .str("2026-12-03T09:00:00.000Z")), ("rand", .str(String(repeating: "0", count: 64))), ("device", .str("d")))
    for screen in [true, false] {
        let req = obj(("package", .str("p")), ("body", host["body"]), ("state", c["state"]), ("invocation", invocation), ("screenForms", .bool(screen)))
        let got = call(id) { try expressRun(requestJson: req.text, ports: NoPorts()) }
        check(got["outcome"] == .str("committed"), "\(id): \(got.text)")
        let outbox = J.arr(got["outbox"].l.map { e in var o = e.o; o["key"] = nil; return .obj(o) })
        let want = J.arr(c["expect"].l.map { e in var o = e.o; if !screen { o["screenArgs"] = nil }; return .obj(o) })
        check(outbox == want, "\(id) (screenForms \(screen)): \(outbox.text)")
    }
}
for c in host["storedKindCases"].l {
    check(expressHostStoredKind(kind: c["kind"].s ?? "", stored: c["stored"].l.compactMap(\.s)) == c["expect"].s, "storedKind \(c["kind"].text)")
}
do { _ = try expressHostState(requestJson: "{\"rows\": 1}"); check(false, "malformed host state") }
catch EngineError.Invalid { check(true, "") }
catch { check(false, "malformed host state: \(error)") }

// #VAPP-347 express-events: an app's events on the team log, every section through `expressEvents`.
let ev = fixture("express-events.json")
func events(_ id: String, _ req: J) -> J { call(id) { try expressEvents(requestJson: req.text) } }
check(events("limits", obj(("fn", .str("limits")))) == ev["limits"], "events limits")
for c in ev["nameCases"].l {
    let a = c["args"].l
    let fn = c["fn"].s ?? ""
    let req: J
    switch fn {
    case "appEventName": req = obj(("fn", .str("names")), ("slug", a[0]), ("name", a[1]))
    case "recordEventName": req = obj(("fn", .str("names")), ("slug", a[0]), ("op", a[1]))
    case "hookEventName": req = obj(("fn", .str("names")), ("slug", a[0]), ("hook", a[1]))
    default: req = obj(("fn", .str("names")), ("appId", a[0]))
    }
    check(events(fn, req)[fn] == c["expect"], "events name \(fn)")
}
for c in ev["declareCases"].l {
    let got = events(c["id"].s ?? "", obj(("fn", .str("decls")), ("body", c["body"])))
    check(got == c["expect"], "\(c["id"].text): decls \(got.text)")
}
for c in ev["emitCases"].l {
    let got = events(c["id"].s ?? "", obj(("fn", .str("emit")), ("slug", c["slug"]), ("body", c["body"]), ("name", c["emit"]["name"]), ("payload", c["emit"]["payload"])))
    check(got == c["expect"], "\(c["id"].text): emit \(got.text)")
}
for c in ev["descriptorCases"].l {
    let got = events(c["id"].s ?? "", obj(("fn", .str("descriptors")), ("slug", c["slug"]), ("body", c["body"])))
    check(got == c["expect"], "\(c["id"].text): descriptors \(got.text)")
}
for c in ev["patternCases"].l {
    let got = events("pattern", obj(("fn", .str("pattern")), ("pattern", c["pattern"]), ("name", c["name"]), ("slug", c["slug"])))
    check(got == obj(("matches", c["expect"])), "pattern \(c["pattern"].text) ~ \(c["name"].text): \(got.text)")
}
for c in ev["matchCases"].l {
    let got = events(c["id"].s ?? "", obj(("fn", .str("match")), ("app", obj(("slug", c["slug"]))), ("body", c["body"]), ("event", c["event"]), ("params", c["params"])))
    check(got == c["expect"], "\(c["id"].text): match \(got.text)")
}
for c in ev["replayCases"].l {
    let got = events(c["id"].s ?? "", obj(("fn", .str("replay")), ("app", obj(("slug", c["slug"]))), ("body", c["body"]), ("cursor", c["cursor"]), ("events", c["events"])))
    check(got == c["expect"], "\(c["id"].text): replay \(got.text)")
}
do { _ = try expressEvents(requestJson: "{\"fn\": \"nope\"}"); check(false, "unknown events fn") }
catch EngineError.Invalid { check(true, "") }
catch { check(false, "unknown events fn: \(error)") }

// The app's wrapper (AppExpress): the i64 case commits through it, `end` exact.
final class WrapperPorts: AppExpressPorts {
    func call(package: String, port: String, op: String, argsJson: String) throws -> String {
        throw AppExpressPortError("no recorded input for \(port).\(op)")
    }
}
if let c = acts["cases"].l.first(where: { $0["id"] == .str("issue-commits") }) {
    switch try AppExpress.run(requestJson: actionRequest(c).text, ports: WrapperPorts()) {
    case let .committed(answer):
        let got = J.parse(answer.json)
        matches("AppExpress issue-commits", got, c["expect"])
        check(answer.postRoot == c["expect"]["postRoot"].s, "AppExpress postRoot")
        check(got["state"]["$seq"].l.first?["end"] == .num("9223372036854775807") && answer.json.contains("\"end\":9223372036854775807"), "AppExpress i64 end")
    case let other: check(false, "AppExpress issue-commits: \(other)")
    }
} else { check(false, "issue-commits case") }
if let c = acts["cases"].l.first(where: { $0["id"] == .str("requires-refuses") }) {
    let got = try AppExpress.run(requestJson: actionRequest(c).text, ports: WrapperPorts())
    check(got == .refused(code: "requires"), "AppExpress requires-refuses: \(got)")
}
if case .ok = try AppExpress.check(requestJson: obj(("body", base), ("portKinds", chk["portKinds"])).text) {} else { check(false, "AppExpress check base") }
let firstLoad = fixture("express-package.json")["envelopeCases"].l[0]
if case .ok = try AppExpress.load(packageJson: firstLoad["package"].text, hostPortKinds: ["seq", "app"]) {} else { check(false, "AppExpress load") }
check(AppExpress.engine == 1, "AppExpress engine")

// #VAPP-324: the iOS host (ExpCore AppExpressHost) presses the v7 time
// tracker through the real engine: the writes `apps.records.batch` gets and
// the `ui` effects, a rollback's message, a refusal's code.
final class HostPorts: AppExpressPorts {
    let answer: AppExpressHost.Ports
    init(_ answer: @escaping AppExpressHost.Ports) { self.answer = answer }
    func call(package: String, port: String, op: String, argsJson: String) throws -> String {
        switch answer(port, op, argsJson) {
        case let .result(json): return json
        case let .error(message): throw AppExpressPortError(message)
        }
    }
}
let hostEngine = AppExpressHost.Engine(
    state: { try expressHostState(requestJson: $0) },
    args: { try expressHostArgs(requestJson: $0) },
    changes: { try expressHostChanges(requestJson: $0) },
    run: { request, ports in
        switch try AppExpress.run(requestJson: request, ports: HostPorts(ports)) {
        case let .committed(c): return .committed(json: c.json)
        case let .refused(code): return .refused(code: code)
        case let .rolledBack(code, message, _): return .rolledBack(code: code, message: message)
        }
    },
    portKinds: expressHostPortKinds(),
    portCall: { try expressHostPortCall(requestJson: $0) },
    outbox: { try expressHostOutbox(requestJson: $0) }
)
let trackerSample = try! String(contentsOf: dir.appendingPathComponent("../../../samples/apps/v7/time-tracker/package.json"), encoding: .utf8)
check(AppExpressHost.App(envelope: trackerSample, viewAnswer: try! expressHostView(envelopeJson: trackerSample)) != nil, "host: the v7 time tracker projects")
// The sample's `log` toast adds a Date to Text (engine 1: typeMismatch, a
// package bug reported on #VAPP-324): the press path is replayed without it.
let trackerText = trackerSample.replacingOccurrences(of: " + ' on ' + date", with: "")
let tracker = AppExpressHost.App(envelope: trackerText, viewAnswer: try! expressHostView(envelopeJson: trackerText))
check(AppExpressHost.App(envelope: "{}", viewAnswer: try! expressHostView(envelopeJson: "{\"format\":\"exponential-app\",\"version\":6}")) == nil, "host: a refused envelope projects nothing")
check(AppExpressHost.kindName7("time_entry") == "TimeEntry" && AppExpressHost.kindName7("Entry") == "Entry" && AppExpressHost.kindName7("entry") == "Entry", "host: kindName7")
if let tracker {
    check(J.parse(tracker.view)["express"]["actions"] == .arr(tracker.actions.map { .str($0) }) && tracker.actions.contains("log"), "host: the view is marked")
    check(tracker.uiPorts == ["ui"], "host: ui ports \(tracker.uiPorts)")
    let appId = "11111111-2222-4333-8444-555555555555"
    let now = Date(timeIntervalSince1970: 1_764_669_600)
    let rand = String(repeating: "0", count: 64)
    func press(_ action: String, _ args: String, _ rows: [AppExpressHost.Row] = []) async -> AppExpressHost.Press {
        await AppExpressHost.press(app: tracker, appId: appId, action: action, args: args, rows: rows, device: "ios-test", now: now, rand: rand, engine: hostEngine)
    }
    switch await press("log", #"{"date":"2026-12-01","hours":7.5,"note":"Review","project":null}"#) {
    case let .commit(writes, _, effects):
        check(writes.count == 1, "host log: one write \(writes)")
        if let w = writes.first {
            check(w.op == "upsert" && w.kind == "Entry" && w.id == nil && (w.newId?.count ?? 0) == 36, "host log: an insert \(w.json)")
            check(J.parse(w.data ?? "") == J.parse(#"{"date":"2026-12-01","hours":7.5,"note":"Review"}"#), "host log: data \(w.data ?? "")")
        }
        check(effects.map(\.op) == ["setSurface", "toast"], "host log: effects \(effects)")
        check(J.parse(effects.first?.args ?? "") == J.parse(#"{"path":"/draft/open","value":false}"#), "host log: setSurface \(effects.first?.args ?? "")")
        check(J.parse(effects.last?.args ?? "")["message"].s?.hasPrefix("Logged 7:30") == true, "host log: toast \(effects.last?.args ?? "")")
    case let other: check(false, "host log: \(other)")
    }
    // A stored lowercase `entry` row is the view's `Entry` (the state maps it).
    let stored = AppExpressHost.Row(id: "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0", kind: "entry", data: #"{"date":"2026-11-12","hours":7.5,"note":"Review","project":null}"#)
    // #VAPP-360: null = left out, the stored note stays; "" = an emptied field, it clears.
    for (note, data) in [("null", #"{"hours":8}"#), ("\"\"", #"{"hours":8,"note":null}"#)] {
        switch await press("edit", #"{"date":"2026-11-12","hours":8,"note":\#(note),"project":null,"entry":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"}"#, [stored]) {
        case let .commit(writes, _, _):
            check(writes.map(\.json).map(J.parse) == [J.parse(#"{"op":"upsert","kind":"Entry","id":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0","data":\#(data)}"#)], "host edit, note \(note): \(writes.map(\.json))")
        case let other: check(false, "host edit, note \(note): \(other)")
        }
    }
    switch await press("remove", #"{"entry":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"}"#, [stored]) {
    case let .commit(writes, _, _):
        check(writes.map(\.json) == [#"{"op":"delete","id":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"}"#], "host remove: \(writes.map(\.json))")
    case let other: check(false, "host remove: \(other)")
    }
    check(await press("log", #"{"date":"2026-12-01","hours":0,"note":null,"project":null}"#) == .failed("Log more than 0 hours"), "host: a rollback's message")
    if case let .failed(code) = await press("log", #"{"hours":"x"}"#) { check(!code.isEmpty, "host: a refusal's code") } else { check(false, "host: bad args refused") }
}

// #VAPP-340: the iOS host serves the `exponential` port through the real
// engine: a linear-sync-shaped app (apps/web express-run-ports.test.ts
// `LINEAR_SYNC_6`, through convertPackage6): `start(device)` gates
// sessions.send before anything lands, `count`'s two reads replay.
let linearSync = #"{"format":"exponential-app","version":7,"kind":"app","id":"acme-linear-sync","packageVersion":"1.0.0","engine":1,"name":"Linear sync","requires":["exponential"],"body":{"records":{"Run":{"fields":{"device":{"type":"Text?"}}}},"ports":{"exponential":{"kind":"exponential","ops":["sessions.send","issues.list"]},"ui":{"kind":"ui","ops":["toast"],"scope":{}}},"actions":{"start":{"params":[{"name":"device","type":"Text"}],"uses":["exponential","ui"],"steps":[{"op":"insert","kind":"Run","fields":{"device":"device"}},{"op":"port","port":"exponential","call":"sessions.send","args":{"deviceId":"device","text":"'Sync Linear now'"}},{"op":"port","port":"ui","call":"toast","args":{"message":"'Started'"}}]},"count":{"params":[],"uses":["exponential","ui"],"steps":[{"op":"port","port":"exponential","call":"issues.list","args":{"search":"'sync'","limit":"5"},"let":"found"},{"op":"port","port":"exponential","call":"issues.list","args":{"search":"'linear'","limit":"5"},"let":"again"},{"op":"port","port":"ui","call":"toast","args":{"message":"'Counted'"}}]}},"templates":{},"catalogId":"https://ui.exponential.at/catalogs/exponential-app/v1"},"hash":"blake3:147d56569df16f7222026f97aabebd8a48dbe09836ab74c9e2f3e908bdd9ec23"}"#
if let sync = AppExpressHost.App(envelope: linearSync, viewAnswer: try! expressHostView(envelopeJson: linearSync)) {
    final class Log: @unchecked Sendable {
        var lines: [String] = []
        var refuse: String?
        var serve: AppExpressHost.Serve {
            AppExpressHost.Serve(
                gate: { c in self.lines.append("gate:\(c.function)"); return self.refuse },
                call: { c in self.lines.append("call:\(c.function) \(c.args)"); return #"{"structuredContent":{"total":0}}"# }
            )
        }
    }
    let appId = "0b5c9a52-6f43-4c1e-9a8e-2f7c2d1e3a41"
    let device = "4b3c2d1e-0f9a-4b8c-8d7e-6f5a4b3c2d1e"
    let now = Date(timeIntervalSince1970: 1_764_756_000)
    let rand = String(repeating: "ab", count: 32)
    func press(_ action: String, _ args: String, _ log: Log, serve: Bool = true) async -> AppExpressHost.Press {
        await AppExpressHost.press(app: sync, appId: appId, action: action, args: args, rows: [], device: "ios-test", now: now, rand: rand, engine: hostEngine, serve: serve ? log.serve : nil)
    }
    let log = Log()
    switch await press("start", #"{"device":"\#(device)"}"#, log) {
    case let .commit(writes, calls, effects):
        check(log.lines == ["gate:exponential_sessions_send"], "sync start: gated once \(log.lines)")
        check(writes.count == 1 && writes.first?.kind == "Run", "sync start: the run's insert \(writes.map(\.json))")
        // The device id as hostArgs hands it over (#VAPP-337 keeps a Text uuid naming no stored row as it is).
        let sent = J.parse(calls.first?.args ?? "")
        check(calls.map(\.function) == ["exponential_sessions_send"] && sent["text"] == .str("Sync Linear now")
            && sent["deviceId"].s?.replacingOccurrences(of: "-", with: "") == device.replacingOccurrences(of: "-", with: ""), "sync start: the call \(calls)")
        check(effects.map(\.op) == ["toast"], "sync start: effects \(effects)")
    case let other: check(false, "sync start: \(other)")
    }
    let refused = Log()
    refused.refuse = "exponential_sessions_send was not allowed"
    check(await press("start", #"{"device":"\#(device)"}"#, refused) == .failed("exponential_sessions_send was not allowed"), "sync start: a refusal lands nothing")
    check(await press("start", #"{"device":"\#(device)"}"#, Log(), serve: false) == .failed("portUnavailable"), "sync start: unserved")
    let reads = Log()
    switch await press("count", "{}", reads) {
    case let .commit(writes, calls, effects):
        check(writes.isEmpty && calls.isEmpty && effects.map(\.op) == ["toast"], "sync count: \(writes) \(calls) \(effects)")
        check(reads.lines.count == 4 && reads.lines.enumerated().allSatisfy { $0.offset % 2 == 0 ? $0.element == "gate:exponential_issues_list" : $0.element.hasPrefix("call:exponential_issues_list") }, "sync count: two reads, in order \(reads.lines)")
        check(reads.lines[1].contains("sync") && reads.lines[3].contains("linear"), "sync count: read args \(reads.lines)")
    case let other: check(false, "sync count: \(other)")
    }
} else { check(false, "linear-sync projects") }
// #VAPP-340: as AppExpressRuntime projects it, the view lets the screens call the declared ops.
let syncFunctions = JSONRaw.member(linearSync, "body").flatMap { try? expressHostFunctions(bodyJson: $0) }
if let sync = AppExpressHost.App(envelope: linearSync, viewAnswer: try! expressHostView(envelopeJson: linearSync), functions: syncFunctions) {
    let view = J.parse(sync.view)
    check(view["functions"] == J.parse(#"["records_*","exponential_issues_list","exponential_sessions_send"]"#), "sync view functions \(view["functions"].text)")
    check(view["express"] == J.parse(try! expressHostView(envelopeJson: linearSync))["view"]["express"], "sync view: the rest unchanged")
} else { check(false, "linear-sync projects with functions") }

print("express: \(checks) checks, \(failures) failures")
if failures > 0 { exit(1) }
