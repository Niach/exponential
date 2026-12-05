import Foundation

/// EXP-916 — the file TREE a Changes surface lists beside its file cards: the
/// sidebar on web (≥md) and the desktop, the file SHEET on a phone
/// (`DiffFileTree`). One pure builder over the shared `Diff.File` model: the
/// shared domain core's `domain::diff_tree` (#EXP-2453, through `domain-ffi`),
/// byte-locked by `packages/domain-contract/fixtures/diff/tree.json`.
///
/// Rules:
/// - a path splits on `/`; every segment but the last is a directory;
/// - per level, directories come before files, each group sorted by the
///   lower-cased name compared by UTF-16 CODE UNIT (never a locale compare, and
///   never Swift's default `String` ordering — neither is the JS `<` the
///   fixture was written against), ties broken by the raw name the same way;
/// - a directory with exactly ONE child, a directory, and no files of its own
///   compacts into that child — `apps/web/src` is one node (VS Code's compact
///   folders), and the compaction repeats down the chain;
/// - a directory's `additions`/`deletions`/`files` are its subtree sums;
/// - a non-blank `query` returns a FLAT list of the FILE nodes whose path
///   contains it, case-insensitively, in INPUT order — the filter is a search
///   result, not a pruned tree.
public enum DiffTree {
    public enum Kind: String, Equatable, Sendable {
        case dir
        case file
    }

    public struct Node: Equatable, Sendable, Identifiable {
        public let kind: Kind
        /// The full path from the root (`apps/web/src` for a compacted dir).
        public let path: String
        /// The label: the last segment, or the compacted chain `a/b/c`.
        public let name: String
        public let additions: Int
        public let deletions: Int
        /// Files in the subtree (1 for a file).
        public let files: Int
        /// The index into the input `files`; -1 for a directory.
        public let index: Int
        public let children: [Node]

        /// A directory and a file can share a path only across levels, so the
        /// kind is part of the identity the list renders by.
        public var id: String { "\(kind.rawValue):\(path)" }

        public init(
            kind: Kind,
            path: String,
            name: String,
            additions: Int,
            deletions: Int,
            files: Int,
            index: Int,
            children: [Node]
        ) {
            self.kind = kind
            self.path = path
            self.name = name
            self.additions = additions
            self.deletions = deletions
            self.files = files
            self.index = index
            self.children = children
        }
    }

    /// The tree (or, with a `query`, the flat match list) for one file set.
    public static func fileTree(_ files: [Diff.File], query: String = "") -> [Node] {
        // #EXP-2453: the tree reads paths, statuses and counts, never hunks,
        // so the lines stay on this side.
        dc([]) { try diffFileTree(files: files.map(\.dcHeadOnly), query: query).map(Node.init) }
    }

    /// The byte-lock projection: one line per node, two spaces per depth, a
    /// directory as `name +a -d (files)` and a file as `name +a -d`.
    public static func render(_ nodes: [Node]) -> [String] {
        dc([]) { try diffRenderTree(nodes: nodes.map(\.dc)) }
    }
}

extension DiffTree.Node {
    init(_ dc: DcDiffTreeNode) {
        self.init(
            kind: dc.kind == .dir ? .dir : .file,
            path: dc.path,
            name: dc.name,
            additions: Int(dc.additions),
            deletions: Int(dc.deletions),
            files: Int(dc.files),
            index: dc.index.map { Int($0) } ?? -1,
            children: dc.children.map(DiffTree.Node.init)
        )
    }

    var dc: DcDiffTreeNode {
        DcDiffTreeNode(
            kind: kind == .dir ? .dir : .file,
            path: path,
            name: name,
            additions: Int32(clamping: additions),
            deletions: Int32(clamping: deletions),
            files: Int64(files),
            index: index < 0 ? nil : Int64(index),
            children: children.map(\.dc)
        )
    }
}
