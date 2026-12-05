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
        // #EXP-2453: paths and counts in, the tree out, each as ONE byte
        // payload (a filter keystroke rebuilds it; records cross per node).
        dc([]) { try Node.tree(compact: diffFileTreeCompact(files: Node.compact(files), query: query)) }
    }

    /// The byte-lock projection: one line per node, two spaces per depth, a
    /// directory as `name +a -d (files)` and a file as `name +a -d`.
    public static func render(_ nodes: [Node]) -> [String] {
        dc([]) { try diffRenderTree(nodes: nodes.map(\.dc)) }
    }
}

extension DiffTree.Node {
    /// `diff_file_tree_compact`'s input: u32 files, then per file str path,
    /// u32 additions, u32 deletions (little-endian; str = u32 length + UTF-8).
    static func compact(_ files: [Diff.File]) -> Data {
        var out = Data()
        out.reserveCapacity(4 + files.reduce(0) { $0 + 12 + $1.path.utf8.count })
        func u32(_ n: Int) { withUnsafeBytes(of: UInt32(clamping: max(0, n)).littleEndian) { out.append(contentsOf: $0) } }
        u32(files.count)
        for file in files {
            u32(file.path.utf8.count)
            out.append(contentsOf: file.path.utf8)
            u32(file.additions)
            u32(file.deletions)
        }
        return out
    }

    /// Its output: u32 roots, then per node in preorder u8 kind, str path,
    /// str name, u32 additions, u32 deletions, u32 files, i32 index (-1 = a
    /// directory), u32 children.
    static func tree(compact data: Data) throws -> [DiffTree.Node] {
        try data.withUnsafeBytes { (raw: UnsafeRawBufferPointer) throws -> [DiffTree.Node] in
            var at = 0
            func need(_ n: Int) throws {
                guard at + n <= raw.count else { throw DcError.Json(reason: "tree payload ends early") }
            }
            func u32() throws -> Int {
                try need(4)
                defer { at += 4 }
                return Int(UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: at, as: UInt32.self)))
            }
            func str() throws -> String {
                let n = try u32()
                try need(n)
                defer { at += n }
                return String(decoding: UnsafeRawBufferPointer(rebasing: raw[at..<(at + n)]), as: UTF8.self)
            }
            func nodes() throws -> [DiffTree.Node] {
                let count = try u32()
                var out: [DiffTree.Node] = []
                out.reserveCapacity(count)
                for _ in 0..<count {
                    try need(1)
                    let kind: DiffTree.Kind = raw[at] == 0 ? .dir : .file
                    at += 1
                    let path = try str()
                    let name = try str()
                    let additions = try u32()
                    let deletions = try u32()
                    let files = try u32()
                    try need(4)
                    let index = Int(Int32(littleEndian: raw.loadUnaligned(fromByteOffset: at, as: Int32.self)))
                    at += 4
                    out.append(DiffTree.Node(
                        kind: kind, path: path, name: name, additions: additions, deletions: deletions, files: files,
                        index: index, children: try nodes()
                    ))
                }
                return out
            }
            let roots = try nodes()
            guard at == raw.count else { throw DcError.Json(reason: "tree payload has trailing bytes") }
            return roots
        }
    }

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
