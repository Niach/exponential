import Foundation

// #EXP-2225 / #EXP-2226 (#EXP-2173 Phase 3): THE CODE READS' shared types,
// web `apps/web/src/lib/ecode/code-types.ts`: what tRPC `repositories.refs /
// tree / blob / readme / lastCommits / log / blame / files` answer, both
// forges alike. Decoded straight from the wire (and from code-view.json's
// `world` in the tests).

/// One branch or tag (`refs`).
public struct CodeRef: Codable, Equatable, Sendable {
    public var name: String
    /// `branch` | `tag`.
    public var kind: String
    public var sha: String

    public init(name: String, kind: String, sha: String) {
        self.name = name
        self.kind = kind
        self.sha = sha
    }
}

/// A repo's branches and tags: #EXP-2236 ONE page (the first, or the
/// matches of a `query`), never the whole list; branches first (the default
/// at the top), then tags. The counts are the repo's (GitHub `totalCount`).
public struct CodeRefs: Codable, Equatable, Sendable {
    public var defaultBranch: String?
    public var refs: [CodeRef]
    /// Every branch of the repo (a query: every matching one).
    public var branchCount: Int
    /// Every tag of the repo (a query: every matching one).
    public var tagCount: Int

    public init(defaultBranch: String?, refs: [CodeRef], branchCount: Int? = nil, tagCount: Int? = nil) {
        self.defaultBranch = defaultBranch
        self.refs = refs
        self.branchCount = branchCount ?? refs.filter { $0.kind == "branch" }.count
        self.tagCount = tagCount ?? refs.filter { $0.kind == "tag" }.count
    }

    private enum CodingKeys: String, CodingKey { case defaultBranch, refs, branchCount, tagCount }

    /// Old servers send no counts: the list's own.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init(
            defaultBranch: try c.decodeIfPresent(String.self, forKey: .defaultBranch),
            refs: try c.decode([CodeRef].self, forKey: .refs),
            branchCount: try c.decodeIfPresent(Int.self, forKey: .branchCount),
            tagCount: try c.decodeIfPresent(Int.self, forKey: .tagCount)
        )
    }
}

/// One entry directly in a folder: `kind` file | dir | symlink | submodule.
public struct CodeTreeEntry: Codable, Equatable, Sendable {
    public var name: String
    public var path: String
    public var kind: String
    public var sha: String
    public var size: Int?
    public var mode: String

    public init(name: String, path: String, kind: String, sha: String, size: Int?, mode: String) {
        self.name = name
        self.path = path
        self.kind = kind
        self.sha = sha
        self.size = size
        self.mode = mode
    }
}

/// One folder at a commit: folders first, then code-point order.
public struct CodeTree: Codable, Equatable, Sendable {
    public var commit: String
    public var path: String
    public var sha: String
    public var entries: [CodeTreeEntry]

    public init(commit: String, path: String, sha: String, entries: [CodeTreeEntry]) {
        self.commit = commit
        self.path = path
        self.sha = sha
        self.entries = entries
    }
}

/// A commit as the Code tab shows it (last commit, History, blame).
public struct CodeCommit: Codable, Equatable, Sendable {
    public var sha: String
    /// The first line of the message.
    public var message: String
    public var authorName: String?
    public var authorEmail: String?
    public var authorLogin: String?
    public var authorAvatarUrl: String?
    /// ISO time the commit was authored.
    public var authoredAt: String

    public init(
        sha: String, message: String, authorName: String?, authorEmail: String?,
        authorLogin: String?, authorAvatarUrl: String?, authoredAt: String
    ) {
        self.sha = sha
        self.message = message
        self.authorName = authorName
        self.authorEmail = authorEmail
        self.authorLogin = authorLogin
        self.authorAvatarUrl = authorAvatarUrl
        self.authoredAt = authoredAt
    }
}

/// The last commit touching each entry of one folder (`lastCommits`).
public struct CodeLastCommits: Codable, Equatable, Sendable {
    public var commit: String
    public var path: String
    public var folder: CodeCommit?
    /// Entry name → its last commit (nil = unknown).
    public var entries: [String: CodeCommit?]
    /// #EXP-2233: the commits reachable from `commit` touching `path` (the
    /// root's `N commits`); nil = unknown (an older server).
    public var count: Int?

    public init(commit: String, path: String, folder: CodeCommit?, entries: [String: CodeCommit?], count: Int? = nil) {
        self.commit = commit
        self.path = path
        self.folder = folder
        self.entries = entries
        self.count = count
    }
}

/// One page of a path's history (`log`); `next` = the next page's cursor,
/// `count` the path's whole history length (#EXP-2233).
public struct CodeLog: Codable, Equatable, Sendable {
    public var commits: [CodeCommit]
    public var next: String?
    public var count: Int?

    public init(commits: [CodeCommit], next: String?, count: Int? = nil) {
        self.commits = commits
        self.next = next
        self.count = count
    }
}

/// Consecutive lines (1-based, inclusive) last changed by one commit.
public struct CodeBlameRange: Codable, Equatable, Sendable {
    public var startLine: Int
    public var endLine: Int
    public var commit: CodeCommit

    public init(startLine: Int, endLine: Int, commit: CodeCommit) {
        self.startLine = startLine
        self.endLine = endLine
        self.commit = commit
    }
}

/// A file's blame at a commit (`blame`).
public struct CodeBlame: Codable, Equatable, Sendable {
    public var commit: String
    public var path: String
    public var ranges: [CodeBlameRange]

    public init(commit: String, path: String, ranges: [CodeBlameRange]) {
        self.commit = commit
        self.path = path
        self.ranges = ranges
    }
}

/// Every file path at a commit (`files`, Go to file).
public struct CodeFiles: Codable, Equatable, Sendable {
    public var commit: String
    public var paths: [String]
    public var truncated: Bool

    public init(commit: String, paths: [String], truncated: Bool) {
        self.commit = commit
        self.paths = paths
        self.truncated = truncated
    }
}

/// A file as the file view shows it (`blob`, `readme`). `kind` text |
/// image | binary | lfs | too_large; the kind's own fields are set for it
/// (`text` + `lines` for text, `lines` maybe nil for too_large, `mime`,
/// `oid` + `lfsSize`). `rawUrl` = `/api/repos/:id/raw/:ref/*path`,
/// `downloadUrl` the same with `?download=1` (hosts make them absolute).
public struct CodeBlob: Codable, Equatable, Sendable {
    public var commit: String
    public var path: String
    public var sha: String
    public var size: Int
    public var rawUrl: String
    public var downloadUrl: String
    public var kind: String
    public var text: String?
    public var lines: Int?
    public var mime: String?
    public var oid: String?
    public var lfsSize: Int?

    public init(
        commit: String, path: String, sha: String, size: Int, rawUrl: String, downloadUrl: String, kind: String,
        text: String? = nil, lines: Int? = nil, mime: String? = nil, oid: String? = nil, lfsSize: Int? = nil
    ) {
        self.commit = commit
        self.path = path
        self.sha = sha
        self.size = size
        self.rawUrl = rawUrl
        self.downloadUrl = downloadUrl
        self.kind = kind
        self.text = text
        self.lines = lines
        self.mime = mime
        self.oid = oid
        self.lfsSize = lfsSize
    }
}
