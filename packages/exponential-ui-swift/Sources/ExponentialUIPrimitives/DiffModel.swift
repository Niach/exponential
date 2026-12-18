import Foundation

/// #EDE-358 (packages/exponential-ui/docs/diff-graph-contract.md §1): the
/// Diff model, the SDK's src/diff.ts (eui-core `diff_view.rs`, Kotlin
/// `DiffModel.kt`); `DiffGraphTests` replays fixtures/diff.json through it.
/// ONE file's hunks-only patch (GitHub's PullFile `patch`) → its rows, by
/// the rules of the app's `parsePatch`. Lines are read by UTF-16 / scalars
/// like the reference (a `\r` stays on its line, a sign is one scalar).
public enum DiffModel {
    /// style.json `diff` (px).
    public struct Geometry: Equatable {
        public var headerHeight: Double = 28
        public var lineHeight: Double = 18
        public var gutterWidth: Double = 40
        public var signWidth: Double = 16
        public var paddingX: Double = 12
        public init() {}
    }

    public static let geometry = Geometry()

    /// Every line number and count saturates here (i32::MAX).
    public static let lineMax = 2_147_483_647

    public static let statuses = ["added", "removed", "modified", "renamed", "copied"]

    /// The header's one-letter status.
    public static let statusLetter: [String: String] = ["added": "A", "removed": "D", "modified": "M", "renamed": "R", "copied": "C"]

    public struct Row: Equatable, Hashable {
        /// `gap` | `hunk` | `add` | `del` | `context` | `meta`.
        public let kind: String
        /// 1-based old-side number (`del`, `context`).
        public let old: Int?
        /// 1-based new-side number (`add`, `context`).
        public let new: Int?
        /// The line without its sign; `hunk` = the verbatim `@@` line; `gap` = "".
        public let text: String
        /// `gap`: the unchanged lines it stands for; else 0.
        public let count: Int

        public init(kind: String, old: Int? = nil, new: Int? = nil, text: String = "", count: Int = 0) {
            self.kind = kind
            self.old = old
            self.new = new
            self.text = text
            self.count = count
        }
    }

    public struct Model: Equatable {
        public var additions = 0
        public var deletions = 0
        public var binary = false
        public var rows: [Row] = []
        public init() {}
    }

    /// An unknown or missing status reads `modified`.
    public static func status(_ value: Any?) -> String {
        if let s = value as? String, statuses.contains(s) { return s }
        return "modified"
    }

    private static let header = try! NSRegularExpression(pattern: "^@@ -([0-9]+)(?:,([0-9]+))? \\+([0-9]+)(?:,([0-9]+))? @@")

    private static func clampDigits(_ digits: String) -> Int {
        // Leading zeros never count; more than 10 digits is past the cap.
        let trimmed = digits.drop { $0 == "0" }
        if trimmed.isEmpty { return 0 }
        if trimmed.count > 10 { return lineMax }
        return min(lineMax, Int(trimmed) ?? lineMax)
    }

    private static func step(_ n: Int) -> Int { n >= lineMax ? lineMax : n + 1 }

    private static func starts(_ s: String, _ prefix: String) -> Bool { s.utf8.starts(with: prefix.utf8) }

    /// The line without its first `n` scalars (the signs are ASCII).
    private static func drop(_ s: String, _ n: Int) -> String { String(s.unicodeScalars.dropFirst(n)) }

    /// The patch → its rows. A `gap` row before each hunk whose skipped
    /// context is > 0, then the `hunk` row, then its lines bounded by the
    /// header's counts (`\` notes never count). A line past the counts ends
    /// the hunk; before any hunk `Binary files …` / `GIT binary patch` marks
    /// the file binary. Not a string (or "") = empty.
    public static func model(_ patch: Any?) -> Model {
        var model = Model()
        guard let patch = patch as? String, !patch.isEmpty else { return model }
        var inHunk = false
        var hunks = 0
        var prevEnd = 0
        var remOld = 0
        var remNew = 0
        var oldNo = 0
        var newNo = 0
        for line in patch.unicodeScalars.split(separator: "\n", omittingEmptySubsequences: false) {
            let raw = String(line)
            if starts(raw, "@@") {
                inHunk = false
                remOld = 0
                remNew = 0
                let ns = raw as NSString
                guard let m = header.firstMatch(in: raw, range: NSRange(location: 0, length: ns.length)) else { continue }
                func group(_ i: Int) -> String? {
                    let r = m.range(at: i)
                    return r.location == NSNotFound ? nil : ns.substring(with: r)
                }
                let oldStart = clampDigits(group(1)!)
                let oldLines = group(2).map(clampDigits) ?? 1
                let newStart = clampDigits(group(3)!)
                let newLines = group(4).map(clampDigits) ?? 1
                let skipped = max(0, hunks == 0 ? newStart - 1 : newStart - prevEnd)
                if skipped > 0 { model.rows.append(Row(kind: "gap", count: skipped)) }
                model.rows.append(Row(kind: "hunk", text: raw))
                hunks += 1
                prevEnd = min(lineMax, newStart + newLines)
                inHunk = true
                remOld = oldLines
                remNew = newLines
                oldNo = oldStart
                newNo = newStart
                continue
            }
            if inHunk, starts(raw, "\\") {
                model.rows.append(Row(kind: "meta", text: drop(raw, starts(raw, "\\ ") ? 2 : 1)))
                continue
            }
            if inHunk, remOld > 0 || remNew > 0 {
                let sign = raw.unicodeScalars.first
                if sign == "+" {
                    model.additions += 1
                    model.rows.append(Row(kind: "add", new: newNo, text: drop(raw, 1)))
                    newNo = step(newNo)
                    remNew -= 1
                    continue
                }
                if sign == "-" {
                    model.deletions += 1
                    model.rows.append(Row(kind: "del", old: oldNo, text: drop(raw, 1)))
                    oldNo = step(oldNo)
                    remOld -= 1
                    continue
                }
                if sign == " " || raw.isEmpty {
                    model.rows.append(Row(kind: "context", old: oldNo, new: newNo, text: raw.isEmpty ? "" : drop(raw, 1)))
                    oldNo = step(oldNo)
                    newNo = step(newNo)
                    remOld -= 1
                    remNew -= 1
                    continue
                }
                inHunk = false
                remOld = 0
                remNew = 0
            }
            if hunks == 0, starts(raw, "Binary files ") || starts(raw, "GIT binary patch") { model.binary = true }
        }
        return model
    }

    /// The strings.json id of the note a Diff without rows shows (the app's
    /// `noHunksNote`).
    public static func note(_ model: Model, status value: Any?) -> String {
        if model.binary { return "diffBinary" }
        switch status(value) {
        case "added": return "diffEmptyAdded"
        case "removed": return "diffRemoved"
        case "renamed": return "diffRenamed"
        case "copied": return "diffCopied"
        default: return "diffNoText"
        }
    }

    /// The header's path halves: the directory (with its trailing `/`) and
    /// the basename.
    public static func pathParts(_ path: Any?) -> (dir: String, base: String) {
        let text = (path as? String ?? "").unicodeScalars
        guard let slash = text.lastIndex(of: "/") else { return ("", String(text)) }
        return (String(text[...slash]), String(text[text.index(after: slash)...]))
    }

    /// `+12` and `−3` (U+2212 MINUS SIGN, as the app).
    public static func countLabels(_ model: Model) -> (additions: String, deletions: String) {
        ("+\(model.additions)", "\u{2212}\(model.deletions)")
    }
}
