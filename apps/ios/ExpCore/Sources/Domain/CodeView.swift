import Foundation

/// #EXP-2227 (fixtures/code-view.json, #EXP-2173 Phase 3): THE CODE TAB, the
/// file view, blame, Go to file and the Commits tab as genUI trees, the same
/// on every platform. #EXP-2453: the rules and the trees are the shared domain
/// core's (`domain::code_view` through `domain-ffi`, which replays the
/// fixture); this file keeps ExpCore's value types and maps them across (the
/// server's answers as JSON text in, the tree as JSON text out). The platform
/// adds its page chrome (the repo title, its tab switcher, back) and maps the
/// events.
public enum CodeView {
    // MARK: - Copy and events

    /// The fixture's `copy`.
    public enum Copy {
        public static let ref = "Branch or tag"
        public static let clone = "Clone"
        public static let copyClone = "Copy {url}"
        public static let copyCloneUrl = "Copy clone URL"
        public static let branch = "branch"
        public static let branches = "branches"
        public static let tag = "tag"
        public static let tags = "tags"
        public static let goToFile = "Go to file"
        public static let commit = "commit"
        public static let commits = "commits"
        public static let history = "History"
        public static let historyFor = "History for {path}"
        public static let columns = ["name": "Name", "message": "Last commit message", "age": "Last commit date"]
        public static let files = "Files"
        public static let file = "file"
        public static let filesCount = "files"
        public static let notFound = "This path does not exist at this ref"
        public static let preview = "Preview"
        public static let code = "Code"
        public static let blame = "Blame"
        public static let raw = "Raw"
        public static let viewRaw = "View raw"
        public static let copy = "Copy"
        public static let download = "Download"
        public static let copyLink = "Copy link"
        public static let copyLinkTo = "Copy link to {lines}"
        public static let more = "More"
        public static let line = "line"
        public static let lines = "lines"
        public static let loc = "loc"
        public static let lfs = "Stored with Git LFS"
        public static let binary = "Binary file not shown"
        public static let tooLarge = "This file is too large to show"
        public static let empty = "No commits yet"
        public static let emptyHint = "Push to {url} and the code shows here."
        public static let unknownAuthor = "Unknown"
        public static let justNow = "now"
        public static let commitsOn = "Commits on {date}"
        public static let noCommits = "No commits"
        public static let loadMore = "Load more"
        public static let tabs = ["code": "Code", "commits": "Commits"]
        public static let copiedClone = "Clone URL copied"
        public static let copiedFile = "File copied"
        public static let copiedLink = "Link copied"
        public static let copiedPath = "Path copied"
    }

    /// Events the trees fire. Context keys: `path`, `kind` (dir | file),
    /// `action`; the pickers, segments and menus carry the control's
    /// `value`; the Tree carries `id` (+ `open`), the CodeBlock `anchor`.
    public enum Events {
        public static let ref = "code-ref"
        public static let open = "code-open"
        public static let goto = "code-goto"
        public static let clone = "code-clone"
        public static let branches = "code-branches"
        public static let history = "code-history"
        public static let mode = "code-mode"
        public static let file = "code-file"
        public static let copyPath = "code-copy-path"
        public static let select = "code-select"
        public static let treeSelect = "code-tree-select"
        public static let treeToggle = "code-tree-toggle"
        public static let commit = "code-commit"
        public static let more = "code-more"
        /// Go to file's field (`query` in the payload): rank again.
        public static let gotoSearch = "code-goto-search"
        /// #EXP-2236: the ref picker's field (`query` in the payload): the
        /// host asks the server (`repositories.refs {query}`) and rebuilds
        /// with `refMatches` (a blank query = nil).
        public static let refSearch = "code-ref-search"
    }

    // MARK: - Inputs

    public enum RouteKind: String, Sendable, CaseIterable {
        case tree, blob, blame, find
    }

    /// Where the Code tab is: a folder (`tree`), a file (`blob`, `blame`) or
    /// Go to file (`find`) at `ref`.
    public struct Route: Equatable, Hashable, Sendable {
        public var kind: RouteKind
        /// A branch, a tag or a commit sha.
        public var ref: String
        /// Repo-relative, no slash at either end ('' = the root).
        public var path: String
        /// `L16` / `L16-L22`, nil = none.
        public var selection: String?
        /// A Markdown file's Code view (GitHub's `?plain=1`); else Preview.
        public var plain: Bool

        public init(kind: RouteKind, ref: String, path: String = "", selection: String? = nil, plain: Bool = false) {
            self.kind = kind
            self.ref = ref
            self.path = path
            self.selection = selection
            self.plain = plain
        }
    }

    public struct Repo: Equatable, Sendable {
        /// `acme/engine`.
        public var fullName: String
        /// `exp://team/name` or the GitHub clone URL.
        public var cloneUrl: String

        public init(fullName: String, cloneUrl: String) {
            self.fullName = fullName
            self.cloneUrl = cloneUrl
        }
    }

    /// Everything one Code tab screen shows. A data field is nil when
    /// absent (no README, not found) or while its name is in `pending`.
    public struct Input: Equatable, Sendable {
        public var repo: Repo
        public var route: Route
        public var phone: Bool
        /// ISO now: blame ages.
        public var now: String
        /// The FIRST page of branches and tags, with the repo's counts
        /// (#EXP-2236: the page never waits for every ref).
        public var refs: CodeRefs?
        /// #EXP-2236: the server's answer to the ref picker's query (nil =
        /// no query): the picker's options instead of `refs`.
        public var refMatches: [CodeRef]?
        public var folder: CodeTree?
        /// The shown folder's last commits; a file's: its parent folder's.
        public var lastCommits: CodeLastCommits?
        public var readme: CodeBlob?
        public var blob: CodeBlob?
        public var blame: CodeBlame?
        public var files: CodeFiles?
        /// Open folders of the left Tree beyond the route's ancestors.
        public var expanded: [String]
        public var query: String
        /// Total commits at the ref (nil = unknown: the button reads History).
        public var commitCount: Int?
        /// Still loading: refs, folder, lastCommits, readme, blob, blame, files.
        public var pending: [String]

        public init(
            repo: Repo, route: Route, phone: Bool, now: String, refs: CodeRefs?, refMatches: [CodeRef]? = nil, folder: CodeTree? = nil,
            lastCommits: CodeLastCommits? = nil, readme: CodeBlob? = nil, blob: CodeBlob? = nil, blame: CodeBlame? = nil,
            files: CodeFiles? = nil, expanded: [String] = [], query: String = "", commitCount: Int? = nil, pending: [String] = []
        ) {
            self.repo = repo
            self.route = route
            self.phone = phone
            self.now = now
            self.refs = refs
            self.refMatches = refMatches
            self.folder = folder
            self.lastCommits = lastCommits
            self.readme = readme
            self.blob = blob
            self.blame = blame
            self.files = files
            self.expanded = expanded
            self.query = query
            self.commitCount = commitCount
            self.pending = pending
        }
    }

    /// The screen: its page title, whether the platform shows the repo tabs
    /// above it (false = a pushed phone page with back) and the tree.
    public struct Screen: Equatable, Sendable {
        public var title: String
        public var tabs: Bool
        public var tree: CardJSON

        public init(title: String, tabs: Bool, tree: CardJSON) {
            self.title = title
            self.tabs = tabs
            self.tree = tree
        }
    }

    // MARK: - Pure rules

    /// The last path segment ('' for the root).
    public static func baseName(_ path: String) -> String {
        dc(path) { try codeBaseName(path: path) }
    }

    /// The parent folder ('' for a top-level entry or the root).
    public static func parentPath(_ path: String) -> String {
        dc("") { try codeParentPath(path: path) }
    }

    /// The most candidates a splat yields (its 16 shortest prefixes).
    public static let splatMaxCandidates = dc(16) { Int(try codeSplatMaxCandidates()) }

    /// #EXP-2236: the ref names a URL splat may start with, LONGEST first,
    /// at most `splatMaxCandidates`; the server checks them.
    public static func splatCandidates(_ splat: String) -> [String] {
        dc([]) { try codeSplatCandidates(splat: splat) }
    }

    /// `ref` + `path` out of a URL splat: the LONGEST known ref name wins;
    /// else the first segment.
    public static func parseSplat(_ splat: String, refNames: [String]) -> (ref: String, path: String) {
        let out = dc(DcCodeSplat(refName: "", path: "")) { try codeParseSplat(splat: splat, refNames: refNames) }
        return (out.refName, out.path)
    }

    /// The URL tail after `/repos/<slug>/` (GitHub's shapes). `kind` = a
    /// route kind or `commits`.
    public static func href(_ kind: String, ref: String, path: String, selection: String? = nil) -> String {
        dc("") { try codeHref(kind: kind, refName: ref, path: path, selection: selection) }
    }

    /// `612 B`, `1.6 KB`, `2.3 MB`.
    public static func formatBytes(_ bytes: Int) -> String {
        dc("\(bytes) B") { try codeFormatBytes(bytes: Double(bytes)) }
    }

    /// `1,284`.
    public static func groupThousands(_ value: Int) -> String {
        dc("\(value)") { try codeGroupThousands(value: Int64(value)) }
    }

    /// Lines holding anything but whitespace.
    public static func loc(_ text: String) -> Int {
        dc(0) { Int(try codeLoc(text: text)) }
    }

    /// A blame block's short age: `now`, `5m`, `2h`, `3d`, `3w`, `4mo`, `2y`.
    public static func shortAge(_ at: String, now: String) -> String {
        dc("") { try codeShortAge(at: at, now: now) }
    }

    /// `.md`, `.markdown`, `.mdx` (any case) get Preview.
    public static func isMarkdownPath(_ path: String) -> Bool {
        dc(false) { try codeIsMarkdownPath(path: path) }
    }

    public static func shortSha(_ sha: String) -> String {
        dc(String(sha.prefix(7))) { try codeShortSha(sha: sha) }
    }

    /// Name, else login, else `copy.unknownAuthor`.
    public static func commitAuthor(_ commit: CodeCommit) -> String {
        dc(Copy.unknownAuthor) { try codeCommitAuthor(commitJson: dcJSON(commit)) }
    }

    /// The file bar's info: `42 lines (36 loc) · 1.6 KB`.
    public static func blobInfo(_ blob: CodeBlob) -> String {
        dc("") { try codeBlobInfo(blobJson: dcJSON(blob)) }
    }

    public struct CommitDay: Equatable, Sendable {
        public var id: String
        public var title: String
        public var commits: [CodeCommit]
    }

    /// Day groups of a log, newest first as given: `Commits on Nov 29, 2026`
    /// in the viewer's offset.
    public static func commitDays(_ commits: [CodeCommit], utcOffsetMinutes: Int) -> [CommitDay] {
        dc([]) {
            try codeCommitDays(commitsJson: dcJSON(commits), utcOffsetMinutes: Int64(utcOffsetMinutes)).map { day in
                CommitDay(id: day.id, title: day.title, commits: try day.commitsJson.map { try JSONDecoder().decode(CodeCommit.self, from: Data($0.utf8)) })
            }
        }
    }

    /// Go to file's order for `query`.
    public static func rankGotoPaths(_ paths: [String], query: String) -> [String] {
        dc(paths) { try codeRankGotoPaths(paths: paths, query: query) }
    }

    /// The default tab once refs are known: Code when a commit exists.
    public static func hasCommits(_ refs: CodeRefs?) -> Bool? {
        dc(refs.map { !$0.refs.isEmpty }) { try codeHasCommits(refsJson: refs.map(dcJSON)) }
    }

    /// The left Tree's items from `files` (genUI `TreeItem`s).
    public static func treeItems(_ paths: [String], open: Set<String>) -> [CardJSON] {
        let json = dc("[]") { try codeTreeItems(paths: paths, open: Array(open)) }
        guard case let .array(items)? = CardJSON(coreJSON: json) else { return [] }
        return items
    }

    /// The open folders: every ancestor of `path` (the folder itself on a
    /// `tree` route) plus `expanded`, sorted.
    public static func treeOpen(_ route: Route, expanded: [String]) -> [String] {
        dc(expanded) { try codeTreeOpen(route: route.dc, expanded: expanded) }
    }

    /// The modes of a file: Code | Blame, Markdown Preview | Code | Blame.
    public static func fileModes(_ input: Input) -> (items: [(label: String, value: String)], value: String) {
        let modes = dc(DcCodeFileModes(items: [], value: "code")) { try codeFileModes(route: input.route.dc) }
        return (modes.items.map { ($0.label, $0.value) }, modes.value)
    }

    // MARK: - Screens

    /// THE Code tab screen for a route (fixtures/code-view.json `cases`).
    public static func screen(_ input: Input) -> Screen {
        lastScreen(input) { makeScreen(input) }
    }

    /// #EXP-2453: a body re-evaluation with the same data answers from here.
    private static let lastScreen = LastCall<Input, Screen>()
    private static let lastCommits = LastCall<CommitsInput, CardJSON>()

    private static func makeScreen(_ input: Input) -> Screen {
        let fallback = DcCodeViewScreen(title: input.repo.fullName, tabs: true, treeJson: "null")
        let out = dc(fallback) {
            try codeViewScreen(input: DcCodeViewInput(
                repo: input.repo.dc,
                route: input.route.dc,
                phone: input.phone,
                now: input.now,
                refsJson: input.refs.map(dcJSON),
                refMatchesJson: input.refMatches?.map(dcJSON),
                folderJson: input.folder.map(dcJSON),
                lastCommitsJson: input.lastCommits.map(dcJSON),
                readmeJson: input.readme.map(dcJSON),
                blobJson: input.blob.map(dcJSON),
                blameJson: input.blame.map(dcJSON),
                filesJson: input.files.map(dcJSON),
                expanded: input.expanded,
                query: input.query,
                commitCount: input.commitCount.map(Int64.init),
                pending: input.pending
            ))
        }
        return Screen(title: out.title, tabs: out.tabs, tree: CardJSON(coreJSON: out.treeJson) ?? .null)
    }

    // MARK: - Commits tab

    public struct CommitsInput: Equatable, Sendable {
        public var repo: Repo
        public var ref: String
        /// History of a path ('' = the whole ref).
        public var path: String
        public var phone: Bool
        public var utcOffsetMinutes: Int
        public var refs: CodeRefs?
        /// The ref picker's server matches (nil = no query).
        public var refMatches: [CodeRef]?
        public var log: CodeLog?
        public var loadingMore: Bool
        public var pending: [String]

        public init(
            repo: Repo, ref: String, path: String, phone: Bool, utcOffsetMinutes: Int, refs: CodeRefs?, refMatches: [CodeRef]? = nil,
            log: CodeLog?, loadingMore: Bool = false, pending: [String] = []
        ) {
            self.repo = repo
            self.ref = ref
            self.path = path
            self.phone = phone
            self.utcOffsetMinutes = utcOffsetMinutes
            self.refs = refs
            self.refMatches = refMatches
            self.log = log
            self.loadingMore = loadingMore
            self.pending = pending
        }
    }

    /// The Commits tab (History): the ref picker (and the path), then the
    /// commits as day Sections; `Load more` while `next`.
    public static func commitsTree(_ input: CommitsInput) -> CardJSON {
        lastCommits(input) { makeCommitsTree(input) }
    }

    private static func makeCommitsTree(_ input: CommitsInput) -> CardJSON {
        let json = dc("null") {
            try codeCommitsTree(input: DcCodeCommitsInput(
                repo: input.repo.dc,
                refName: input.ref,
                path: input.path,
                phone: input.phone,
                utcOffsetMinutes: Int64(input.utcOffsetMinutes),
                refsJson: input.refs.map(dcJSON),
                refMatchesJson: input.refMatches?.map(dcJSON),
                logJson: input.log.map(dcJSON),
                loadingMore: input.loadingMore,
                pending: input.pending
            ))
        }
        return CardJSON(coreJSON: json) ?? .null
    }
}

private extension CodeView.Route {
    var dc: DcCodeRoute {
        let kind: DcCodeRouteKind = switch self.kind {
        case .tree: .tree
        case .blob: .blob
        case .blame: .blame
        case .find: .find
        }
        return DcCodeRoute(kind: kind, refName: ref, path: path, selection: selection, plain: plain)
    }
}

private extension CodeView.Repo {
    var dc: DcCodeRepo { DcCodeRepo(fullName: fullName, cloneUrl: cloneUrl) }
}
