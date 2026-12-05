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

extension CardJSON {
    /// A genUI tree the core returns as JSON text, parsed straight from its
    /// UTF-8 bytes (the same values `init(jsonText:)` gives, ~10× faster than
    /// `JSONSerialization` + bridging: the trees cross on every recompute).
    init?(coreJSON text: String) {
        var text = text
        let parsed: CardJSON? = text.withUTF8 { bytes in
            var parser = CoreJSONParser(bytes: bytes)
            guard let value = parser.value() else { return nil }
            parser.skipSpace()
            return parser.at == bytes.count ? value : nil
        }
        guard let parsed else { return nil }
        self = parsed
    }
}

/// RFC 8259 over UTF-8 bytes, into `CardJSON`.
private struct CoreJSONParser {
    let bytes: UnsafeBufferPointer<UInt8>
    var at = 0

    init(bytes: UnsafeBufferPointer<UInt8>) { self.bytes = bytes }

    mutating func skipSpace() {
        while at < bytes.count, bytes[at] == 0x20 || bytes[at] == 0x0A || bytes[at] == 0x0D || bytes[at] == 0x09 { at += 1 }
    }

    mutating func literal(_ word: StaticString, _ value: CardJSON) -> CardJSON? {
        let count = word.utf8CodeUnitCount
        guard at + count <= bytes.count else { return nil }
        for i in 0..<count where bytes[at + i] != word.utf8Start[i] { return nil }
        at += count
        return value
    }

    mutating func value() -> CardJSON? {
        skipSpace()
        guard at < bytes.count else { return nil }
        switch bytes[at] {
        case UInt8(ascii: "{"):
            at += 1
            var out: [String: CardJSON] = [:]
            skipSpace()
            if at < bytes.count, bytes[at] == UInt8(ascii: "}") { at += 1; return .object(out) }
            while true {
                skipSpace()
                guard let key = string() else { return nil }
                skipSpace()
                guard at < bytes.count, bytes[at] == UInt8(ascii: ":") else { return nil }
                at += 1
                guard let inner = value() else { return nil }
                out[key] = inner
                skipSpace()
                guard at < bytes.count else { return nil }
                if bytes[at] == UInt8(ascii: ",") { at += 1; continue }
                if bytes[at] == UInt8(ascii: "}") { at += 1; return .object(out) }
                return nil
            }
        case UInt8(ascii: "["):
            at += 1
            var out: [CardJSON] = []
            skipSpace()
            if at < bytes.count, bytes[at] == UInt8(ascii: "]") { at += 1; return .array(out) }
            while true {
                guard let inner = value() else { return nil }
                out.append(inner)
                skipSpace()
                guard at < bytes.count else { return nil }
                if bytes[at] == UInt8(ascii: ",") { at += 1; continue }
                if bytes[at] == UInt8(ascii: "]") { at += 1; return .array(out) }
                return nil
            }
        case UInt8(ascii: "\""): return string().map(CardJSON.string)
        case UInt8(ascii: "t"): return literal("true", .bool(true))
        case UInt8(ascii: "f"): return literal("false", .bool(false))
        case UInt8(ascii: "n"): return literal("null", .null)
        default: return number()
        }
    }

    mutating func number() -> CardJSON? {
        let start = at
        while at < bytes.count, Self.isNumberByte(bytes[at]) { at += 1 }
        guard at > start, let value = Double(String(decoding: UnsafeBufferPointer(rebasing: bytes[start..<at]), as: UTF8.self))
        else { return nil }
        return .number(value)
    }

    static func isNumberByte(_ b: UInt8) -> Bool {
        (b >= UInt8(ascii: "0") && b <= UInt8(ascii: "9")) || b == UInt8(ascii: "-") || b == UInt8(ascii: "+")
            || b == UInt8(ascii: ".") || b == UInt8(ascii: "e") || b == UInt8(ascii: "E")
    }

    mutating func hex4() -> UInt32? {
        guard at + 4 <= bytes.count else { return nil }
        var v: UInt32 = 0
        for _ in 0..<4 {
            let b = bytes[at]
            at += 1
            v <<= 4
            switch b {
            case UInt8(ascii: "0")...UInt8(ascii: "9"): v |= UInt32(b - UInt8(ascii: "0"))
            case UInt8(ascii: "a")...UInt8(ascii: "f"): v |= UInt32(b - UInt8(ascii: "a") + 10)
            case UInt8(ascii: "A")...UInt8(ascii: "F"): v |= UInt32(b - UInt8(ascii: "A") + 10)
            default: return nil
            }
        }
        return v
    }

    mutating func string() -> String? {
        guard at < bytes.count, bytes[at] == UInt8(ascii: "\"") else { return nil }
        at += 1
        let start = at
        // Fast path: no escapes.
        while at < bytes.count, bytes[at] != UInt8(ascii: "\""), bytes[at] != UInt8(ascii: "\\") { at += 1 }
        guard at < bytes.count else { return nil }
        if bytes[at] == UInt8(ascii: "\"") {
            let out = String(decoding: UnsafeBufferPointer(rebasing: bytes[start..<at]), as: UTF8.self)
            at += 1
            return out
        }
        var out = [UInt8](UnsafeBufferPointer(rebasing: bytes[start..<at]))
        while at < bytes.count {
            let b = bytes[at]
            at += 1
            if b == UInt8(ascii: "\"") { return String(decoding: out, as: UTF8.self) }
            guard b == UInt8(ascii: "\\") else { out.append(b); continue }
            guard at < bytes.count else { return nil }
            let e = bytes[at]
            at += 1
            switch e {
            case UInt8(ascii: "\""), UInt8(ascii: "\\"), UInt8(ascii: "/"): out.append(e)
            case UInt8(ascii: "b"): out.append(0x08)
            case UInt8(ascii: "f"): out.append(0x0C)
            case UInt8(ascii: "n"): out.append(0x0A)
            case UInt8(ascii: "r"): out.append(0x0D)
            case UInt8(ascii: "t"): out.append(0x09)
            case UInt8(ascii: "u"):
                guard var scalar = hex4() else { return nil }
                if (0xD800..<0xDC00).contains(scalar) {
                    guard at + 6 <= bytes.count, bytes[at] == UInt8(ascii: "\\"), bytes[at + 1] == UInt8(ascii: "u") else { return nil }
                    at += 2
                    guard let low = hex4(), (0xDC00..<0xE000).contains(low) else { return nil }
                    scalar = 0x10000 + ((scalar - 0xD800) << 10) + (low - 0xDC00)
                }
                guard let unicode = Unicode.Scalar(scalar) else { return nil }
                out.append(contentsOf: Array(String(Character(unicode)).utf8))
            default: return nil
            }
        }
        return nil
    }
}

/// #EXP-2453: the last answer of a pure core call, by its whole input. A
/// screen re-evaluates its body far more often than its data changes; an
/// unchanged input answers from here instead of crossing again.
final class LastCall<Key: Equatable & Sendable, Value: Sendable>: Sendable {
    private let last = OSAllocatedUnfairLock<(Key, Value)?>(initialState: nil)

    func callAsFunction(_ key: Key, _ make: () -> Value) -> Value {
        if let (held, value) = last.withLock({ $0 }), held == key { return value }
        let value = make()
        last.withLock { $0 = (key, value) }
        return value
    }
}
