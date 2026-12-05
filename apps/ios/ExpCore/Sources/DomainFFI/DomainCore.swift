import Foundation
import os

private let logger = Logger(subsystem: "at.exponential", category: "DomainCore")

/// #EXP-2453 (P4c of #EXP-2408): ExpCore's CI page, CI run, code view and
/// diff rules are the shared domain core's (`domain-ffi`, the binding beside
/// this file). Every export throws `DcError` only on a core bug (a panic caught
/// at the boundary, malformed JSON): the wrappers keep their old non-throwing
/// signatures, so a failure traps in debug and falls back in release (the
/// screen keeps a sane value instead of crashing).
func dc<T>(_ fallback: @autoclosure () -> T, _ call: () throws -> T) -> T {
    do {
        return try call()
    } catch {
        logger.fault("domain core: \(String(describing: error), privacy: .public)")
        assertionFailure("domain core: \(error)")
        return fallback()
    }
}

/// `dc` for a value a JSON round trip carries: a Codable value as JSON text.
func dcJSON<T: Encodable>(_ value: T) -> String {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.sortedKeys]
    guard let data = try? encoder.encode(value), let text = String(data: data, encoding: .utf8) else {
        assertionFailure("domain core: \(T.self) did not encode")
        return "null"
    }
    return text
}
