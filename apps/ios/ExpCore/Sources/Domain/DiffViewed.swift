import Foundation

/// #EXP-2975 — a person's private viewed marks on a pull request's files. The
/// spec is `packages/domain-contract/fixtures/diff/viewed.json`; mirrors: TS
/// `diff-viewed.ts`, desktop `domain::diff_viewed`, Android `DiffViewed.kt`.
public enum DiffViewed {
    /// One file's row of `pullRequests.files`.
    public struct File: Equatable, Sendable {
        /// `viewKey`; nil = it can't be marked.
        public let key: String?
        public let viewed: Bool

        public init(key: String?, viewed: Bool) {
            self.key = key
            self.viewed = viewed
        }
    }

    /// Each file's state: the reader's mark still on its way, else the row's.
    public static func resolve(_ files: [File], overrides: [String: Bool]) -> [Bool] {
        files.map { file in
            guard let key = file.key else { return false }
            return overrides[key] ?? file.viewed
        }
    }

    private static func count(_ viewed: [Bool]) -> Int { viewed.filter { $0 }.count }

    public static func label(_ viewed: [Bool], complete: Bool) -> String {
        (complete ? DomainContract.diffUiViewedProgress : DomainContract.diffUiViewedCount)
            .replacingOccurrences(of: "{n}", with: String(count(viewed)))
            .replacingOccurrences(of: "{total}", with: String(viewed.count))
    }

    public static func all(_ viewed: [Bool], complete: Bool) -> Bool {
        complete && !viewed.isEmpty && count(viewed) == viewed.count
    }

    /// The first unread file after `from`, wrapping round, never `from` itself.
    public static func next(_ viewed: [Bool], from: Int?) -> Int? {
        let start = from.map { $0 + 1 } ?? 0
        for step in viewed.indices {
            let index = (start + step) % viewed.count
            if index != from, !viewed[index] { return index }
        }
        return nil
    }

    /// The button under the file `from`.
    public static func action(_ viewed: [Bool], from: Int?) -> String {
        next(viewed, from: from) == nil ? DomainContract.diffUiViewed : DomainContract.diffUiViewedNext
    }

    /// Where the page opens: the first unread file once some file is viewed.
    public static func resume(_ viewed: [Bool]) -> Int? {
        viewed.contains(true) ? next(viewed, from: nil) : nil
    }

    /// `2 of 3`: a card's place in the list.
    public static func position(_ index: Int, total: Int) -> String {
        DomainContract.diffUiFilePosition
            .replacingOccurrences(of: "{n}", with: String(index + 1))
            .replacingOccurrences(of: "{total}", with: String(total))
    }

    // MARK: - The reader's marks

    /// The loaded rows under the marks on their way. A mark names a PATCH, so a
    /// file a new commit changed has none.
    public struct Marks: Equatable, Sendable {
        private struct Mark: Equatable, Sendable {
            let viewed: Bool
            let seq: Int
            var settled = false
        }

        public private(set) var files: [File] = []
        public private(set) var complete = false
        private var marks: [String: Mark] = [:]
        private var seq = 0

        public init() {}

        public var viewed: [Bool] { DiffViewed.resolve(files, overrides: marks.mapValues(\.viewed)) }
        /// A server that names no key (an older one) has no marks to show.
        public var available: Bool { files.contains { $0.key != nil } }
        public var label: String { DiffViewed.label(viewed, complete: complete) }
        public var all: Bool { DiffViewed.all(viewed, complete: complete) }

        /// Call as a read starts: the marks its answer already knows.
        public var settledMarks: Set<Int> { Set(marks.values.filter(\.settled).map(\.seq)) }

        /// A read's answer; `known` = `settledMarks` from when it started.
        public mutating func load(_ files: [File], complete: Bool, known: Set<Int>) {
            self.files = files
            self.complete = complete
            marks = marks.filter { !known.contains($0.value.seq) }
        }

        /// Marks the file's patch; the returned id goes to `settle`.
        public mutating func set(_ key: String, viewed: Bool) -> Int {
            seq += 1
            marks[key] = Mark(viewed: viewed, seq: seq)
            return seq
        }

        /// The server answered mark `id` (`saved` false = it goes back).
        public mutating func settle(_ key: String, id: Int, saved: Bool) {
            guard marks[key]?.seq == id else { return }
            if saved {
                marks[key]?.settled = true
            } else {
                marks[key] = nil
            }
        }
    }
}
