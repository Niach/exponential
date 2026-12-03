import Foundation
#if canImport(ExponentialEngine)
import ExponentialEngine

/// #VAPP-317: App Express's engine (`eengine-core`) for the app, over the
/// Engine's `express*` calls. JSON text in and out, the shapes of
/// packages/eengine/fixtures/express-*.json; the answers carry the engine's
/// JSON verbatim, so state (i64 `end`, ids, Decimals) never passes through a
/// Double. Lives in the app target, not ExpCore: ExpCore does not link the
/// `ExponentialEngine` binding (Project.swift `hasEngine`). The calls are pure:
/// no store, no clock, no I/O; the host commits a run's state and releases
/// its outbox. Replayed by eengine-ffi/tests/swift-express.
enum AppExpress {
    /// The engine version App Express packages declare (`engine`).
    static var engine: UInt64 { expressEngine() }

    /// A checker or loader finding.
    struct Diagnostic: Equatable, Sendable {
        let code: String
        let path: String
    }

    enum Load: Equatable, Sendable {
        case ok(kind: String?, id: String?)
        case refused(reason: String, detail: String?)
    }

    enum Check: Equatable, Sendable {
        case ok(warnings: [Diagnostic], disabled: [String])
        case errors([Diagnostic])
        case refused([Diagnostic])
    }

    /// A committed run: `json` = the engine's whole answer (`state`, `outbox`,
    /// `inputs`, `blobs`, `declassify`, `imported`), verbatim.
    struct Committed: Equatable, Sendable {
        let json: String
        let preRoot: String
        let postRoot: String
        let argsHash: String
    }

    enum Run: Equatable, Sendable {
        case committed(Committed)
        case refused(code: String)
        case rolledBack(code: String, message: String?, path: String?)
    }

    /// Load a format 7 envelope against the host's port kind names.
    static func load(packageJson: String, hostPortKinds: [String]) throws -> Load {
        let kinds = String(data: try JSONSerialization.data(withJSONObject: hostPortKinds), encoding: .utf8) ?? "[]"
        let a = try answer(expressLoad(packageJson: packageJson, hostPortKindsJson: kinds))
        if a["ok"] as? Bool == true { return .ok(kind: a["kind"] as? String, id: a["id"] as? String) }
        return .refused(reason: a["refused"] as? String ?? "", detail: a["detail"] as? String)
    }

    /// Check a body (`{body, portKinds?, uses?, installed?, grants?}`).
    static func check(requestJson: String) throws -> Check {
        let a = try answer(expressCheck(requestJson: requestJson))
        if let errors = a["errors"] { return .errors(diagnostics(errors)) }
        if let refused = a["refused"] { return .refused(diagnostics(refused)) }
        return .ok(warnings: diagnostics(a["warnings"]), disabled: a["disabled"] as? [String] ?? [])
    }

    /// Run one action as a transaction (`{package, body, portKinds?, state,
    /// imports?, invocation}`), `ports` answering its `read`/`reserve` ops on
    /// the caller's thread.
    static func run(requestJson: String, ports: any AppExpressPorts) throws -> Run {
        let json = try expressRun(requestJson: requestJson, ports: PortsAdapter(ports: ports))
        let a = try answer(json)
        let code = a["code"] as? String ?? ""
        switch a["outcome"] as? String {
        case "committed":
            return .committed(Committed(json: json, preRoot: a["preRoot"] as? String ?? "", postRoot: a["postRoot"] as? String ?? "",
                                        argsHash: a["argsHash"] as? String ?? ""))
        case "rolledBack": return .rolledBack(code: code, message: a["message"] as? String, path: a["path"] as? String)
        default: return .refused(code: code)
        }
    }

    private static func answer(_ json: String) throws -> [String: Any] {
        try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] ?? [:]
    }

    private static func diagnostics(_ value: Any?) -> [Diagnostic] {
        (value as? [[String: Any]] ?? []).map { Diagnostic(code: $0["code"] as? String ?? "", path: $0["path"] as? String ?? "") }
    }
}

/// The host's ports for one run: answers an op of `package` (the invoked app
/// or an import it calls into) with its result as JSON, or throws.
protocol AppExpressPorts: AnyObject, Sendable {
    func call(package: String, port: String, op: String, argsJson: String) throws -> String
}

/// A port's refusal; its text is the run's port error.
struct AppExpressPortError: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

private final class PortsAdapter: ExpressPorts, @unchecked Sendable {
    let ports: any AppExpressPorts
    init(ports: any AppExpressPorts) { self.ports = ports }

    func call(package: String, port: String, op: String, argsJson: String) -> PortAnswer {
        do { return .result(json: try ports.call(package: package, port: port, op: op, argsJson: argsJson)) }
        catch { return .error(message: "\(error)") }
    }
}
#endif
