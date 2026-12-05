import Foundation
import os

/// EXP-895 — the ONE diff model every client renders, byte-locked by
/// `packages/domain-contract/fixtures/diff/cases.json` +
/// `fixtures/diff/summary.json`.
///
/// Three producers feed the same model:
///   1. `git diff` output from the desktop worktree (`diff --git` sections),
///   2. the steer relay's per-call tool diffs (bare `--- a/x` / `+++ b/x`
///      sections with no `diff --git` line, optionally cut with a trailing
///      `\ N more lines truncated` marker),
///   3. GitHub's PullFile `patch` (hunks only; the path and status arrive
///      beside it, never inside it) — `parsePatch` / `Status.fromPullFile`.
///
/// #EXP-2453: the parser and every derivation are the shared domain core's
/// (`domain::diff` through `domain-ffi`); this file keeps the Swift model the
/// views render and maps it to the core's `Dc…` records.
public enum Diff {
    // ── Model ───────────────────────────────────────────────────────────────

    /// What happened to a file. GitHub's `changed`/`unchanged` and anything a
    /// future API adds fold into `modified`.
    public enum Status: String, Codable, Sendable {
        case added
        case removed
        case modified
        case renamed
        case copied

        /// GitHub's PullFile status vocabulary → ours.
        public static func fromPullFile(_ raw: String) -> Status {
            Status(rawValue: raw) ?? .modified
        }
    }

    /// A row's role inside a hunk. `meta` is unified-diff metadata (the
    /// `\ No newline at end of file` marker), numbered on neither side.
    public enum LineKind: String, Codable, Sendable {
        case add
        case del
        case context
        case meta
    }

    public struct Line: Equatable, Sendable {
        public let kind: LineKind
        /// 1-based line number on the old side; absent on `add`/`meta`.
        public let oldNo: Int?
        /// 1-based line number on the new side; absent on `del`/`meta`.
        public let newNo: Int?
        /// The line's content, its one-character sign stripped.
        public let text: String

        public init(kind: LineKind, oldNo: Int? = nil, newNo: Int? = nil, text: String) {
            self.kind = kind
            self.oldNo = oldNo
            self.newNo = newNo
            self.text = text
        }
    }

    public struct Hunk: Equatable, Sendable {
        public let oldStart: Int
        public let oldLines: Int
        public let newStart: Int
        public let newLines: Int
        /// The verbatim `@@ … @@` line, section heading and all.
        public let header: String
        public var lines: [Line]
        /// #EXP-2453: what `parse` already knows (the core computed it in the
        /// same call): the unchanged lines above this hunk, and the previous
        /// hunk's new side (`nil` = the file's first hunk). Not part of `==`.
        var parsedGap: Int?
        var parsedAfter: (newStart: Int, newLines: Int)?

        public init(
            oldStart: Int,
            oldLines: Int,
            newStart: Int,
            newLines: Int,
            header: String,
            lines: [Line] = []
        ) {
            self.oldStart = oldStart
            self.oldLines = oldLines
            self.newStart = newStart
            self.newLines = newLines
            self.header = header
            self.lines = lines
        }

        public static func == (a: Hunk, b: Hunk) -> Bool {
            a.oldStart == b.oldStart && a.oldLines == b.oldLines && a.newStart == b.newStart
                && a.newLines == b.newLines && a.header == b.header && a.lines == b.lines
        }
    }

    public struct File: Equatable, Sendable, Identifiable {
        public var path: String
        /// Only on `renamed`/`copied`: where the file came from.
        public var previousPath: String?
        public var status: Status
        public var additions: Int
        public var deletions: Int
        public var binary: Bool
        public var hunks: [Hunk]

        public var id: String { path }

        public init(
            path: String,
            previousPath: String? = nil,
            status: Status = .modified,
            additions: Int = 0,
            deletions: Int = 0,
            binary: Bool = false,
            hunks: [Hunk] = []
        ) {
            self.path = path
            self.previousPath = previousPath
            self.status = status
            self.additions = additions
            self.deletions = deletions
            self.binary = binary
            self.hunks = hunks
        }
    }

    /// One parsed diff. (The TS calls this `Diff`; nested here it would shadow
    /// the namespace, so it is `Diff.Parsed`.)
    public struct Parsed: Equatable, Sendable {
        public var files: [File]
        /// Lines the PUBLISHER dropped, read back off its `\ N more lines
        /// truncated` marker (EXP-786). Absent when the diff is whole.
        public var truncatedLines: Int?

        public init(files: [File], truncatedLines: Int? = nil) {
            self.files = files
            self.truncatedLines = truncatedLines
        }
    }

    /// Every line number and count saturates here (i32::MAX): the natives
    /// carry 32-bit counters and a hostile `@@` header must never wrap one.
    public static let lineMax = dc(2147483647) { Int(try diffLineMax()) }

    /// Read any of the three forms into the model, auto-detected: a full
    /// `git diff`, bare steer sections (`--- a/x` / `+++ b/x`), or hunks-only
    /// text (ONE file with an EMPTY path; a caller that knows the path uses
    /// `parsePatch`). Garbage, whitespace and the empty string yield no files.
    public static func parse(_ text: String) -> Parsed {
        if text.isEmpty { return Parsed(files: []) }
        return dc(Parsed(files: [])) { try Parsed(compact: try diffParseCompact(text: text)) }
    }

    /// A hunks-only patch whose path and status the CALLER knows (GitHub's
    /// PullFile, the desktop's per-file `git diff` wrappers). A missing or
    /// empty patch is a file with no hunks.
    public static func parsePatch(path: String, status: Status, patch: String?) -> File {
        dc(File(path: path, status: status)) {
            File(try diffParsePatch(path: path, status: status.dc, patch: patch))
        }
    }

    /// One GitHub PullFile → one `File` (the fixture's `pullFile` form). An
    /// empty `previousFilename` is no previous path; with no hunks GitHub's own
    /// counts are kept, clamped to `0...lineMax`.
    public static func fromPullFile(
        filename: String,
        previousFilename: String?,
        status: String,
        additions: Int,
        deletions: Int,
        patch: String?
    ) -> File {
        dc(File(path: filename, status: Status.fromPullFile(status))) {
            File(
                try diffFromPullFile(
                    filename: filename,
                    previousFilename: previousFilename,
                    status: status,
                    additions: Int64(clamping: additions),
                    deletions: Int64(clamping: deletions),
                    patch: patch
                )
            )
        }
    }

    // ── Derivations ─────────────────────────────────────────────────────────

    public struct Totals: Equatable, Sendable {
        public let files: Int
        public let additions: Int
        public let deletions: Int

        public init(files: Int, additions: Int, deletions: Int) {
            self.files = files
            self.additions = additions
            self.deletions = deletions
        }
    }

    public static func totals(_ files: [File]) -> Totals {
        dc(Totals(files: files.count, additions: 0, deletions: 0)) {
            let t = try diffTotals(files: files.map(\.dcHeadOnly))
            return Totals(files: Int(t.files), additions: Int(t.additions), deletions: Int(t.deletions))
        }
    }

    /// Fold sections that name the SAME path into one file, in order of first
    /// appearance: hunks concatenate, counts sum, the LATER section's status,
    /// binary flag and (when it has one) previousPath win.
    public static func mergeFilesByPath(_ files: [File]) -> [File] {
        dc(files) { try diffMergeFilesByPath(files: files.map(\.dc)).map(File.init) }
    }

    /// Unchanged lines above a file's FIRST hunk: the count a "show more"
    /// affordance offers to expand.
    public static func unchangedBefore(_ first: Hunk) -> Int {
        if let gap = first.parsedGap, first.parsedAfter == nil { return gap }
        return dc(0) { Int(try diffUnchangedBefore(first: first.dcHead)) }
    }

    /// Unchanged lines between two consecutive hunks of one file.
    public static func unchangedBetween(_ prev: Hunk, _ next: Hunk) -> Int {
        if let gap = next.parsedGap, let after = next.parsedAfter, after.newStart == prev.newStart,
           after.newLines == prev.newLines {
            return gap
        }
        return dc(0) { Int(try diffUnchangedBetween(prev: prev.dcHead, next: next.dcHead)) }
    }

    public static func unchangedLabel(_ n: Int) -> String {
        DiffLabels.shared.label(.unchanged, n) { try diffUnchangedLabel(n: Int32(clamping: n)) }
    }

    public static func additionsLabel(_ n: Int) -> String {
        DiffLabels.shared.label(.additions, n) { try diffAdditionsLabel(n: Int32(clamping: n)) }
    }

    /// U+2212 MINUS SIGN, not a hyphen.
    public static func deletionsLabel(_ n: Int) -> String {
        DiffLabels.shared.label(.deletions, n) { try diffDeletionsLabel(n: Int32(clamping: n)) }
    }

    public static func summaryLabel(files: Int, additions: Int, deletions: Int) -> String {
        dc("") {
            try diffSummaryLabel(
                files: Int64(files),
                additions: Int32(clamping: additions),
                deletions: Int32(clamping: deletions)
            )
        }
    }

    /// The byte-lock projection `fixtures/diff/cases.json` stores: one string
    /// per row, the whole `Parsed` flattened.
    public static func render(_ parsed: Parsed) -> [String] {
        dc([]) { try diffRender(parsed: parsed.dc) }
    }
}

// ── The domain core's records (#EXP-2453) ─────────────────────────────────

/// The core's labels by count: `parse` fills them (its payload carries every
/// label the diff's rows show), a miss asks the core once. A row's label is
/// then a lookup, not a call per row.
final class DiffLabels: Sendable {
    enum Kind: Int { case unchanged, additions, deletions }

    static let shared = DiffLabels()
    private let table = OSAllocatedUnfairLock(initialState: [[Int: String]](repeating: [:], count: 3))

    func label(_ kind: Kind, _ n: Int, _ make: () throws -> String) -> String {
        if let hit = table.withLock({ $0[kind.rawValue][n] }) { return hit }
        let made = dc("", make)
        if !made.isEmpty { remember(kind, n, made) }
        return made
    }

    func remember(_ kind: Kind, _ n: Int, _ label: String) {
        table.withLock { table in
            // Bounded: counts are unbounded in principle, a screen shows few.
            if table[kind.rawValue].count >= 4096 { table[kind.rawValue].removeAll(keepingCapacity: true) }
            table[kind.rawValue][n] = label
        }
    }
}

extension Diff.File {
    /// The file without its hunks (what the file tree reads).
    var dcHeadOnly: DcDiffFile {
        DcDiffFile(
            path: path, previousPath: previousPath, status: status.dc, additions: Int32(clamping: additions),
            deletions: Int32(clamping: deletions), binary: binary, hunks: []
        )
    }
}

extension Diff.Parsed {
    /// `diff_parse_compact`'s payload (its layout: domain-ffi `diff.rs`).
    init(compact data: Data) throws {
        let statuses: [Diff.Status] = [.added, .removed, .modified, .renamed, .copied]
        let kinds: [Diff.LineKind] = [.add, .del, .context, .meta]
        var labels: [(DiffLabels.Kind, Int, String)] = []
        self = try data.withUnsafeBytes { (raw: UnsafeRawBufferPointer) throws -> Diff.Parsed in
            var at = 0
            func need(_ n: Int) throws {
                guard at + n <= raw.count else { throw DcError.Json(reason: "diff payload ends early") }
            }
            func u8() throws -> UInt8 {
                try need(1)
                defer { at += 1 }
                return raw[at]
            }
            func u32() throws -> Int {
                try need(4)
                defer { at += 4 }
                return Int(UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: at, as: UInt32.self)))
            }
            func i32() throws -> Int? {
                try need(4)
                defer { at += 4 }
                let n = Int32(littleEndian: raw.loadUnaligned(fromByteOffset: at, as: Int32.self))
                return n < 0 ? nil : Int(n)
            }
            func str() throws -> String {
                let n = try u32()
                try need(n)
                defer { at += n }
                return String(decoding: UnsafeRawBufferPointer(rebasing: raw[at..<(at + n)]), as: UTF8.self)
            }
            let truncated = try i32()
            var files: [Diff.File] = []
            let fileCount = try u32()
            files.reserveCapacity(fileCount)
            for _ in 0..<fileCount {
                let path = try str()
                let previous = try u8() == 1 ? try str() : nil
                let status = statuses[min(Int(try u8()), statuses.count - 1)]
                let additions = try u32()
                let deletions = try u32()
                let binary = try u8() == 1
                labels.append((.additions, additions, try str()))
                labels.append((.deletions, deletions, try str()))
                let hunkCount = try u32()
                var hunks: [Diff.Hunk] = []
                hunks.reserveCapacity(hunkCount)
                for index in 0..<hunkCount {
                    var hunk = Diff.Hunk(oldStart: try u32(), oldLines: try u32(), newStart: try u32(), newLines: try u32(), header: try str())
                    let gap = try u32()
                    let gapLabel = try str()
                    if gap > 0 { labels.append((.unchanged, gap, gapLabel)) }
                    hunk.parsedGap = gap
                    hunk.parsedAfter = index == 0 ? nil : (hunks[index - 1].newStart, hunks[index - 1].newLines)
                    let lineCount = try u32()
                    hunk.lines.reserveCapacity(lineCount)
                    for _ in 0..<lineCount {
                        let kind = kinds[min(Int(try u8()), kinds.count - 1)]
                        hunk.lines.append(Diff.Line(kind: kind, oldNo: try i32(), newNo: try i32(), text: try str()))
                    }
                    hunks.append(hunk)
                }
                files.append(Diff.File(
                    path: path, previousPath: previous, status: status, additions: additions, deletions: deletions,
                    binary: binary, hunks: hunks
                ))
            }
            guard at == raw.count else { throw DcError.Json(reason: "diff payload has trailing bytes") }
            return Diff.Parsed(files: files, truncatedLines: truncated)
        }
        for (kind, n, label) in labels { DiffLabels.shared.remember(kind, n, label) }
    }
}

extension Diff.Status {
    init(_ dc: DcDiffStatus) {
        switch dc {
        case .added: self = .added
        case .removed: self = .removed
        case .modified: self = .modified
        case .renamed: self = .renamed
        case .copied: self = .copied
        }
    }

    var dc: DcDiffStatus {
        switch self {
        case .added: .added
        case .removed: .removed
        case .modified: .modified
        case .renamed: .renamed
        case .copied: .copied
        }
    }
}

extension Diff.LineKind {
    init(_ dc: DcDiffLineKind) {
        switch dc {
        case .add: self = .add
        case .del: self = .del
        case .context: self = .context
        case .meta: self = .meta
        }
    }

    var dc: DcDiffLineKind {
        switch self {
        case .add: .add
        case .del: .del
        case .context: .context
        case .meta: .meta
        }
    }
}

extension Diff.Line {
    init(_ dc: DcDiffLine) {
        self.init(kind: Diff.LineKind(dc.kind), oldNo: dc.oldNo.map(Int.init), newNo: dc.newNo.map(Int.init), text: dc.text)
    }

    var dc: DcDiffLine {
        DcDiffLine(
            kind: kind.dc,
            oldNo: oldNo.map { Int32(clamping: $0) },
            newNo: newNo.map { Int32(clamping: $0) },
            text: text
        )
    }
}

extension Diff.Hunk {
    init(_ dc: DcDiffHunk) {
        self.init(
            oldStart: Int(dc.oldStart),
            oldLines: Int(dc.oldLines),
            newStart: Int(dc.newStart),
            newLines: Int(dc.newLines),
            header: dc.header,
            lines: dc.lines.map(Diff.Line.init)
        )
    }

    var dc: DcDiffHunk {
        DcDiffHunk(
            oldStart: Int32(clamping: oldStart),
            oldLines: Int32(clamping: oldLines),
            newStart: Int32(clamping: newStart),
            newLines: Int32(clamping: newLines),
            header: header,
            lines: lines.map(\.dc)
        )
    }

    /// The header alone: the gap counts read only the `@@` numbers, so a
    /// per-hunk call never ships the hunk's rows across.
    var dcHead: DcDiffHunk {
        DcDiffHunk(
            oldStart: Int32(clamping: oldStart),
            oldLines: Int32(clamping: oldLines),
            newStart: Int32(clamping: newStart),
            newLines: Int32(clamping: newLines),
            header: "",
            lines: []
        )
    }
}

extension Diff.File {
    init(_ dc: DcDiffFile) {
        self.init(
            path: dc.path,
            previousPath: dc.previousPath,
            status: Diff.Status(dc.status),
            additions: Int(dc.additions),
            deletions: Int(dc.deletions),
            binary: dc.binary,
            hunks: dc.hunks.map(Diff.Hunk.init)
        )
    }

    var dc: DcDiffFile {
        DcDiffFile(
            path: path,
            previousPath: previousPath,
            status: status.dc,
            additions: Int32(clamping: additions),
            deletions: Int32(clamping: deletions),
            binary: binary,
            hunks: hunks.map(\.dc)
        )
    }
}

extension Diff.Parsed {
    init(_ dc: DcDiffParsed) {
        self.init(files: dc.files.map(Diff.File.init), truncatedLines: dc.truncatedLines.map(Int.init))
    }

    var dc: DcDiffParsed {
        DcDiffParsed(files: files.map(\.dc), truncatedLines: truncatedLines.map { Int32(clamping: $0) })
    }
}
