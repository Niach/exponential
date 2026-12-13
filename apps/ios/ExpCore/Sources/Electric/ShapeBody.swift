import Foundation

/// #ERR-54: decoded messages applied at once. One response (an Electric
/// chunk, up to ~10.5 MB) is applied in batches of this size inside one
/// transaction, so at most one batch of decoded rows is alive per shape
/// (Android `APPLY_BATCH`).
let shapeApplyBatch = 500

/// #ERR-54: where shape responses wait for the database. A response is
/// downloaded to a file (URLSession writes it, no in-memory body) and moved
/// here; the poll maps it and unlinks it at once, so a file only outlives a
/// poll when the process dies between the two. The first poll of a process
/// empties the directory of those.
enum ShapeSpool {
    static let directory = prepare(
        FileManager.default.temporaryDirectory.appendingPathComponent("shape-spool", isDirectory: true)
    )

    /// `dir`, emptied of the files an earlier process left behind.
    static func prepare(_ dir: URL) -> URL {
        try? FileManager.default.removeItem(at: dir)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    /// The body of a downloaded response: the file moved into the spool,
    /// memory-mapped (its pages are clean and file-backed, so they never
    /// count against the app's memory limit), and unlinked.
    static func take(_ downloaded: URL) throws -> Data {
        let spooled = directory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.moveItem(at: downloaded, to: spooled)
        defer { try? FileManager.default.removeItem(at: spooled) }
        return try Data(contentsOf: spooled, options: .alwaysMapped)
    }
}

/// #ERR-54: the elements of a shape response (a top-level JSON array), one at
/// a time: the bytes of the next element, never the whole array parsed.
/// A body that is not a well-formed array throws `ShapeError.malformedBody`
/// (a poll error, retried from the same offset), never "no messages".
struct ShapeBodyReader {
    private let body: Data
    private var position: Int
    private var opened = false
    private var finished = false

    init(_ body: Data) {
        self.body = body
        self.position = body.startIndex
    }

    /// The next element's bytes, nil after the closing `]` (or for a blank body).
    mutating func next() throws -> Data? {
        if finished { return nil }
        let body = body
        let end = body.endIndex
        var position = position
        var opened = opened
        var finished = false
        defer {
            self.position = position
            self.opened = opened
            self.finished = finished
        }
        let range: Range<Int>? = try body.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            let base = body.startIndex
            var i = position
            func skipSpace() {
                while i < end, Self.isSpace(bytes[i - base]) { i += 1 }
            }
            skipSpace()
            if !opened {
                if i == end { finished = true; return nil }
                guard bytes[i - base] == UInt8(ascii: "[") else { throw ShapeError.malformedBody }
                opened = true
                i += 1
                skipSpace()
                if i < end, bytes[i - base] == UInt8(ascii: "]") {
                    finished = true
                    return nil
                }
            } else {
                guard i < end else { throw ShapeError.malformedBody }
                switch bytes[i - base] {
                case UInt8(ascii: "]"):
                    finished = true
                    return nil
                case UInt8(ascii: ","):
                    i += 1
                    skipSpace()
                default:
                    throw ShapeError.malformedBody
                }
            }
            // One element: scan to its end, tracking nesting and strings.
            let start = i
            var depth = 0
            var inString = false
            var escaped = false
            while i < end {
                let byte = bytes[i - base]
                if inString {
                    if escaped {
                        escaped = false
                    } else if byte == UInt8(ascii: "\\") {
                        escaped = true
                    } else if byte == UInt8(ascii: "\"") {
                        inString = false
                    }
                } else {
                    switch byte {
                    case UInt8(ascii: "\""):
                        inString = true
                    case UInt8(ascii: "{"), UInt8(ascii: "["):
                        depth += 1
                    case UInt8(ascii: "}"), UInt8(ascii: "]"):
                        if depth == 0 {
                            position = i
                            return start..<i
                        }
                        depth -= 1
                        if depth == 0 {
                            position = i + 1
                            return start..<(i + 1)
                        }
                    case UInt8(ascii: ","):
                        if depth == 0 {
                            position = i
                            return start..<i
                        }
                    default:
                        break
                    }
                }
                i += 1
            }
            // Truncated: the array never closed.
            throw ShapeError.malformedBody
        }
        guard let range else { return nil }
        if range.isEmpty { throw ShapeError.malformedBody }
        return body.subdata(in: range)
    }

    private static func isSpace(_ byte: UInt8) -> Bool {
        byte == 0x20 || byte == 0x0A || byte == 0x0D || byte == 0x09
    }
}
