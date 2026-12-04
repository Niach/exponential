import ExpCore
import Foundation
#if canImport(ExponentialEngine)
import ExponentialEngine
#endif

/// #VAPP-324 (express-host.json): the app's side of a synced FORMAT 7 app:
/// eengine-ffi's `expressHost*` and `expressRun` wired into ExpCore's pure
/// `AppExpressHost` (the press → writes + `ui` effects rule, replayed by
/// eengine-ffi's swift-express suite with the real engine). Hosts read ONLY
/// `apps.express` (members) or `express_draft ?? express` (the editor's head);
/// `package` / `draft_package` are never read. Without the engine linked
/// (`canImport(ExponentialEngine)`) nothing projects: the needs-update state.
enum AppExpressRuntime {
    /// The projection of an envelope (JSON text); nil = refused, unreadable
    /// or no engine. Cached by the envelope's text (the preview's body asks
    /// on every render).
    static func app(envelope: String?) -> AppExpressHost.App? {
        guard let envelope, !envelope.isEmpty else { return nil }
        return cache.value(envelope) {
            #if canImport(ExponentialEngine)
            guard let answer = try? expressHostView(envelopeJson: envelope) else { return nil }
            // #VAPP-340: the screens' direct `exponential_<op>` calls of the
            // declared ops (express-host.json `functionCases`).
            let functions = JSONRaw.member(envelope, "body").flatMap { try? expressHostFunctions(bodyJson: $0) }
            return AppExpressHost.App(envelope: envelope, viewAnswer: answer, functions: functions)
            #else
            return nil
            #endif
        }
    }

    /// The screens' package (marked `express: {actions}`) of an envelope.
    static func view(envelope: String?) -> String? {
        app(envelope: envelope)?.view
    }

    /// The envelope's `packageVersion` (a draft preview's `migrateFrom`).
    static func packageVersion(envelope: String?) -> String? {
        guard let envelope else { return nil }
        return JSONRaw.object(envelope)?["packageVersion"] as? String
    }

    /// The run's `device`: this install's stable id (`ios-<uuid>`, kept in
    /// the defaults; the web's `webDevice`).
    static var device: String {
        let key = "exp.express.device"
        if let id = UserDefaults.standard.string(forKey: key) { return id }
        let id = "ios-\(UUID().uuidString.lowercased())"
        UserDefaults.standard.set(id, forKey: key)
        return id
    }

    /// The engine as `AppExpressHost` calls it; every run gets the
    /// `exponential` port kind (#VAPP-340: `expressHostPortKinds`) and the
    /// host's ports (`AppExpressHost.press` answers the `exponential` reads,
    /// everything else `unavailable`).
    static var engine: AppExpressHost.Engine? {
        #if canImport(ExponentialEngine)
        return AppExpressHost.Engine(
            state: { try expressHostState(requestJson: $0) },
            args: { try expressHostArgs(requestJson: $0) },
            changes: { try expressHostChanges(requestJson: $0) },
            run: { request, ports in
                switch try AppExpress.run(requestJson: request, ports: HostPorts(answer: ports)) {
                case let .committed(answer): return .committed(json: answer.json)
                case let .refused(code): return .refused(code: code)
                case let .rolledBack(code, message, _): return .rolledBack(code: code, message: message)
                }
            },
            portKinds: portKinds,
            portCall: { try expressHostPortCall(requestJson: $0) },
            outbox: { try expressHostOutbox(requestJson: $0) }
        )
        #else
        return nil
        #endif
    }

    #if canImport(ExponentialEngine)
    private static let portKinds = expressHostPortKinds()
    #endif

    private static let cache = ProjectionCache()
}

#if canImport(ExponentialEngine)
/// One run's ports: `AppExpressHost`'s answers (a result, else the run's port error).
private final class HostPorts: AppExpressPorts {
    let answer: AppExpressHost.Ports
    init(answer: @escaping AppExpressHost.Ports) { self.answer = answer }

    func call(package: String, port: String, op: String, argsJson: String) throws -> String {
        switch answer(port, op, argsJson) {
        case let .result(json): return json
        case let .error(message): throw AppExpressPortError(message)
        }
    }
}
#endif

/// The last few projections by envelope text.
private final class ProjectionCache: @unchecked Sendable {
    private let lock = NSLock()
    private var entries: [(key: String, value: AppExpressHost.App?)] = []

    func value(_ key: String, _ make: () -> AppExpressHost.App?) -> AppExpressHost.App? {
        lock.lock()
        if let hit = entries.first(where: { $0.key == key }) {
            lock.unlock()
            return hit.value
        }
        lock.unlock()
        let made = make()
        lock.lock()
        entries.insert((key, made), at: 0)
        if entries.count > 8 { entries.removeLast() }
        lock.unlock()
        return made
    }
}
