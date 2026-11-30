import Foundation

/// #EXP-2227 (fixtures/code-view.json, #EXP-2173 Phase 3): THE CODE TAB, the
/// file view, blame, Go to file and the Commits tab as genUI trees, the same
/// on every platform. A node-for-node port of web
/// `apps/web/src/lib/code-view.ts`: the same node ids, props and child order
/// (`CodeViewTests` replays every case of the fixture). The platform adds
/// its page chrome (the repo title, its tab switcher, back) and maps the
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
        guard let at = path.lastIndex(of: "/") else { return path }
        return String(path[path.index(after: at)...])
    }

    /// The parent folder ('' for a top-level entry or the root).
    public static func parentPath(_ path: String) -> String {
        guard let at = path.lastIndex(of: "/") else { return "" }
        return String(path[..<at])
    }

    /// The most candidates a splat yields (its 16 shortest prefixes).
    public static let splatMaxCandidates = 16

    /// #EXP-2236: the ref names a URL splat may start with: every prefix
    /// ending at a segment end, LONGEST first (`a/b/c` → `a/b/c`, `a/b`,
    /// `a`), at most the 16 shortest. Empty segments drop. The server checks
    /// them (`repositories.resolveSplat`) and `parseSplat` picks among the
    /// real ones: no full ref list needed.
    public static func splatCandidates(_ splat: String) -> [String] {
        let parts = splat.split(separator: "/", omittingEmptySubsequences: true)
        return stride(from: min(parts.count, splatMaxCandidates), to: 0, by: -1).map { parts[0..<$0].joined(separator: "/") }
    }

    /// `ref` + `path` out of a URL splat: the LONGEST known ref name that is
    /// the splat or its prefix up to a `/` wins; else the first segment.
    /// `refNames` = the candidates the server found real (#EXP-2236), or any
    /// list of known names.
    public static func parseSplat(_ splat: String, refNames: [String]) -> (ref: String, path: String) {
        let clean = splat.split(separator: "/", omittingEmptySubsequences: true).joined(separator: "/")
        var best = ""
        for name in refNames where name.count > best.count && (clean == name || clean.hasPrefix("\(name)/")) {
            best = name
        }
        if !best.isEmpty {
            let rest = clean == best ? "" : String(clean.dropFirst(best.count + 1))
            return (best, rest)
        }
        guard let at = clean.firstIndex(of: "/") else { return (clean, "") }
        return (String(clean[..<at]), String(clean[clean.index(after: at)...]))
    }

    /// JS `encodeURIComponent`'s unreserved set.
    private static let uriComponent: CharacterSet = {
        var set = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789")
        set.insert(charactersIn: "-_.!~*'()")
        return set
    }()

    /// The URL tail after `/repos/<slug>/` (GitHub's shapes), ref and path
    /// segments percent-encoded one by one. `kind` = a route kind or `commits`.
    public static func href(_ kind: String, ref: String, path: String, selection: String? = nil) -> String {
        func enc(_ value: String) -> String {
            value.split(separator: "/", omittingEmptySubsequences: false)
                .map { $0.addingPercentEncoding(withAllowedCharacters: uriComponent) ?? String($0) }
                .joined(separator: "/")
        }
        let tail = !path.isEmpty && kind != "find" ? "/\(enc(path))" : ""
        let hash = selection.flatMap { !$0.isEmpty && (kind == "blob" || kind == "blame") ? "#\($0)" : nil } ?? ""
        return "\(kind)/\(enc(ref))\(tail)\(hash)"
    }

    /// `612 B`, `1.6 KB`, `2.3 MB`: 1024-based, one decimal, `.0` dropped.
    public static func formatBytes(_ bytes: Int) -> String {
        if bytes < 1024 { return "\(bytes) B" }
        let units = ["KB", "MB", "GB", "TB"]
        var value = Double(bytes) / 1024
        var unit = 0
        while value >= 1024 && unit < units.count - 1 {
            value /= 1024
            unit += 1
        }
        var tenths = Int((value * 10).rounded(.toNearestOrAwayFromZero))
        if tenths >= 10240 && unit < units.count - 1 {
            unit += 1
            tenths = 10
        }
        let whole = tenths / 10
        let rest = tenths % 10
        return "\(rest == 0 ? "\(whole)" : "\(whole).\(rest)") \(units[unit])"
    }

    /// `1,284`.
    public static func groupThousands(_ value: Int) -> String {
        let digits = Array(String(abs(value)))
        var out = ""
        for (i, ch) in digits.enumerated() {
            if i > 0 && (digits.count - i) % 3 == 0 { out += "," }
            out.append(ch)
        }
        return value < 0 ? "-\(out)" : out
    }

    /// Lines holding anything but spaces, tabs and CRs; a trailing newline
    /// starts no line. (Split on scalars: `\r\n` is one Swift Character.)
    public static func loc(_ text: String) -> Int {
        var lines: [[Unicode.Scalar]] = [[]]
        for scalar in text.unicodeScalars {
            if scalar == "\n" { lines.append([]) } else { lines[lines.count - 1].append(scalar) }
        }
        if lines.last?.isEmpty == true { lines.removeLast() }
        return lines.filter { line in line.contains { $0 != " " && $0 != "\t" && $0 != "\r" } }.count
    }

    static func parseDate(_ iso: String) -> Date? {
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let date = fractional.date(from: iso) { return date }
        let plain = ISO8601DateFormatter()
        plain.formatOptions = [.withInternetDateTime]
        return plain.date(from: iso)
    }

    /// A blame block's short age: `now`, `5m`, `2h`, `3d`, `3w`, `4mo`, `2y`.
    public static func shortAge(_ at: String, now: String) -> String {
        let delta = (parseDate(now)?.timeIntervalSince1970 ?? 0) - (parseDate(at)?.timeIntervalSince1970 ?? 0)
        let seconds = max(0, Int(delta.rounded(.down)))
        if seconds < 60 { return Copy.justNow }
        let minutes = seconds / 60
        if minutes < 60 { return "\(minutes)m" }
        let hours = minutes / 60
        if hours < 24 { return "\(hours)h" }
        let days = hours / 24
        if days < 7 { return "\(days)d" }
        if days < 30 { return "\(days / 7)w" }
        if days < 365 { return "\(days / 30)mo" }
        return "\(days / 365)y"
    }

    /// `.md`, `.markdown`, `.mdx` (any case) get Preview.
    public static func isMarkdownPath(_ path: String) -> Bool {
        let name = baseName(path).lowercased()
        return name.hasSuffix(".md") || name.hasSuffix(".markdown") || name.hasSuffix(".mdx")
    }

    public static func shortSha(_ sha: String) -> String { String(sha.prefix(7)) }

    /// Name, else login, else `copy.unknownAuthor`.
    public static func commitAuthor(_ commit: CodeCommit) -> String {
        if let name = commit.authorName, !name.isEmpty { return name }
        if let login = commit.authorLogin, !login.isEmpty { return login }
        return Copy.unknownAuthor
    }

    /// The file bar's info: `42 lines (36 loc) · 1.6 KB`, too large
    /// `20,001 lines · 3.4 MB`, LFS `Stored with Git LFS · <size>`, else the size.
    public static func blobInfo(_ blob: CodeBlob) -> String {
        let size = formatBytes(blob.size)
        func lines(_ n: Int) -> String { "\(groupThousands(n)) \(n == 1 ? Copy.line : Copy.lines)" }
        switch blob.kind {
        case "text":
            return "\(lines(blob.lines ?? 0)) (\(groupThousands(loc(blob.text ?? ""))) \(Copy.loc)) · \(size)"
        case "too_large":
            guard let n = blob.lines else { return size }
            return "\(lines(n)) · \(size)"
        case "lfs":
            return "\(Copy.lfs) · \(formatBytes(blob.lfsSize ?? 0))"
        default:
            return size
        }
    }

    public struct CommitDay: Equatable, Sendable {
        public var id: String
        public var title: String
        public var commits: [CodeCommit]
    }

    /// Day groups of a log, newest first as given: `Commits on Nov 29, 2026`
    /// in the viewer's offset.
    public static func commitDays(_ commits: [CodeCommit], utcOffsetMinutes: Int) -> [CommitDay] {
        let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        var groups: [CommitDay] = []
        for commit in commits {
            let local = (parseDate(commit.authoredAt) ?? Date(timeIntervalSince1970: 0)).addingTimeInterval(Double(utcOffsetMinutes * 60))
            let parts = calendar.dateComponents([.year, .month, .day], from: local)
            let y = parts.year ?? 1970, m = parts.month ?? 1, d = parts.day ?? 1
            let id = String(format: "%04d-%02d-%02d", y, m, d)
            if let last = groups.last, last.id == id {
                groups[groups.count - 1].commits.append(commit)
            } else {
                let title = Copy.commitsOn.replacingOccurrences(of: "{date}", with: "\(months[m - 1]) \(d), \(y)")
                groups.append(CommitDay(id: id, title: title, commits: [commit]))
            }
        }
        return groups
    }

    /// Go to file's order for `query` (whitespace dropped, ASCII letters
    /// lower-cased): a path matches when the query's characters appear in it in
    /// order; ranked by tier (0 the file name starts with the query, 1 the name
    /// contains it, 2 the path contains it, 3 only in order), then the shorter
    /// path (UTF-16 code units), then code-unit order. An empty query keeps
    /// `paths` as given.
    public static func rankGotoPaths(_ paths: [String], query: String) -> [String] {
        func asciiLower(_ units: [UInt16]) -> [UInt16] { units.map { $0 >= 65 && $0 <= 90 ? $0 + 32 : $0 } }
        func contains(_ hay: ArraySlice<UInt16>, _ needle: [UInt16]) -> Bool {
            guard needle.count <= hay.count else { return false }
            var i = hay.startIndex
            while i + needle.count <= hay.endIndex {
                if hay[i..<(i + needle.count)].elementsEqual(needle) { return true }
                i += 1
            }
            return false
        }
        let q = asciiLower(Array(query.utf16).filter { $0 != 32 && $0 != 9 && $0 != 10 && $0 != 13 })
        if q.isEmpty { return paths }
        let slash = UInt16(UInt8(ascii: "/"))
        var ranked: [(path: String, units: [UInt16], tier: Int)] = []
        for path in paths {
            let units = Array(path.utf16)
            let lower = asciiLower(units)
            let name = lower[((lower.lastIndex(of: slash) ?? -1) + 1)...]
            var tier = -1
            if name.starts(with: q) { tier = 0 }
            else if contains(name, q) { tier = 1 }
            else if contains(lower[...], q) { tier = 2 }
            else {
                var k = 0
                for unit in lower where k < q.count { if unit == q[k] { k += 1 } }
                if k == q.count { tier = 3 }
            }
            if tier >= 0 { ranked.append((path, units, tier)) }
        }
        ranked.sort { a, b in
            if a.tier != b.tier { return a.tier < b.tier }
            if a.units.count != b.units.count { return a.units.count < b.units.count }
            return a.units.lexicographicallyPrecedes(b.units)
        }
        return ranked.map(\.path)
    }

    /// The default tab once refs are known: Code when a commit exists.
    public static func hasCommits(_ refs: CodeRefs?) -> Bool? {
        refs.map { !$0.refs.isEmpty }
    }

    // MARK: - Nodes

    private static func node(
        _ id: String, _ component: String, props: [String: CardJSON]? = nil, style: [String: CardJSON]? = nil,
        children: [CardJSON]? = nil, slots: [String: CardJSON]? = nil, on: [String: CardJSON]? = nil
    ) -> CardJSON {
        var out: [String: CardJSON] = ["id": .string(id), "component": .string(component)]
        if let props { out["props"] = .object(props) }
        if let style { out["style"] = .object(style) }
        if let children { out["children"] = .array(children) }
        if let slots { out["slots"] = .object(slots) }
        if let on { out["on"] = .object(on) }
        return .object(out)
    }

    /// Replaces one key of a node object (TS `{ ...node, id }`).
    private static func with(_ base: CardJSON, _ key: String, _ value: CardJSON) -> CardJSON {
        guard case var .object(map) = base else { return base }
        map[key] = value
        return .object(map)
    }

    private static func vstack(_ id: String, _ children: [CardJSON], gap: String = "md", style: [String: CardJSON]? = nil) -> CardJSON {
        node(id, "Stack", props: ["direction": .string("vertical"), "gap": .string(gap), "align": .string("stretch")], style: style, children: children)
    }

    private static func hstack(_ id: String, _ children: [CardJSON], gap: String = "sm") -> CardJSON {
        node(id, "Stack", props: ["direction": .string("horizontal"), "gap": .string(gap), "align": .string("center")], children: children)
    }

    private static func relative(_ value: String) -> CardJSON {
        .object(["@call": .string("formatRelativeTime"), "args": .object(["value": .string(value)])])
    }

    private static func event(_ name: String, _ context: [String: CardJSON]? = nil) -> CardJSON {
        var inner: [String: CardJSON] = ["name": .string(name)]
        if let context { inner["context"] = .object(context) }
        return .object(["event": .object(inner)])
    }

    private static func bound(_ path: String) -> CardJSON { .object(["@path": .string(path)]) }

    private static func num(_ value: Int) -> CardJSON { .number(Double(value)) }

    private static func skeleton(_ id: String, rows: Int = 6) -> CardJSON {
        node(id, "Skeleton", props: ["rows": num(rows)])
    }

    private static func isPending(_ input: Input, _ key: String) -> Bool { input.pending.contains(key) }

    private static func option(_ label: String, _ value: String, _ icon: String) -> CardJSON {
        .object(["label": .string(label), "value": .string(value), "icon": .string(icon)])
    }

    private static func subtitle(_ commit: CodeCommit) -> CardJSON {
        .object([
            "@call": .string("fill"),
            "args": .object([
                "template": .string("{author} · {age}"),
                "params": .object(["author": .string(commitAuthor(commit)), "age": relative(commit.authoredAt)]),
            ]),
        ])
    }

    private static func avatar(_ id: String, _ commit: CodeCommit) -> CardJSON {
        let author = commitAuthor(commit)
        var props: [String: CardJSON] = ["name": .string(author), "seed": .string(commit.authorEmail ?? author), "size": .string("sm")]
        if let src = commit.authorAvatarUrl, !src.isEmpty { props["src"] = .string(src) }
        return node(id, "Avatar", props: props)
    }

    /// A full or abbreviated commit sha (7 to 64 hex digits).
    private static func isShaLike(_ ref: String) -> Bool {
        (7...64).contains(ref.utf8.count) && ref.unicodeScalars.allSatisfy { CharacterSet(charactersIn: "0123456789abcdefABCDEF").contains($0) }
    }

    /// The ref picker: the first page of branches, then tags (`refs` order),
    /// or the server's matches while a query is typed (`refMatches`); the
    /// current ref added first when not among them (its kind when known, a
    /// sha short with `hash`, else a branch). Typing fires `code-ref-search`.
    private static func refSelect(_ input: Input, _ variant: String) -> CardJSON {
        let known = input.refs?.refs ?? []
        let shown = input.refMatches ?? known
        func refOption(_ ref: CodeRef) -> CardJSON { option(ref.name, ref.name, ref.kind == "tag" ? "tag" : "git-branch") }
        var options = shown.map(refOption)
        let current = input.route.ref
        if !shown.contains(where: { $0.name == current }) {
            if let named = known.first(where: { $0.name == current }) ?? input.refMatches?.first(where: { $0.name == current }) {
                options.insert(refOption(named), at: 0)
            } else if isShaLike(current) {
                options.insert(option(shortSha(current), current, "hash"), at: 0)
            } else {
                options.insert(option(current, current, "git-branch"), at: 0)
            }
        }
        return node("code-ref", "Select", props: [
            "name": .string("ref"),
            "options": .array(options),
            "value": .string(current),
            "triggerVariant": .string(variant),
            "triggerIcon": .bool(true),
            "searchable": .bool(true),
        ], on: ["change": event(Events.ref), "search": event(Events.refSearch)])
    }

    private static func cloneMenu(_ input: Input, phone: Bool) -> CardJSON {
        let props: [String: CardJSON] = ["label": .string(Copy.clone), "icon": .string("code"), "size": .string("sm")]
        if phone { return node("code-clone", "Button", props: props, on: ["press": event(Events.clone)]) }
        let button = node("code-clone.button", "Button", props: props)
        return node("code-clone", "Menu", props: [
            "label": .string(Copy.clone),
            "icon": .string("code"),
            "items": .array([option(Copy.copyClone.replacingOccurrences(of: "{url}", with: input.repo.cloneUrl), "copy", "copy")]),
        ], children: [button], on: ["select": event(Events.clone)])
    }

    /// Wide root and Go to file: ref picker, branch and tag counts; Go to
    /// file and Clone at the end. Phones: the picker, then search and Clone.
    private static func repoToolbar(_ input: Input) -> CardJSON {
        if input.phone {
            let search = node("code-goto", "Button", props: [
                "icon": .string("search"), "variant": .string("outline"), "size": .string("icon"),
            ], on: ["press": event(Events.goto)])
            return node("code-toolbar", "Toolbar", children: [refSelect(input, "pill")], slots: [
                "trailing": hstack("code-toolbar.end", [search, cloneMenu(input, phone: true)], gap: "xs"),
            ])
        }
        // #EXP-2236: the repo's counts (GraphQL `totalCount`), never the page's.
        let branches = input.refs?.branchCount ?? 0
        let tags = input.refs?.tagCount ?? 0
        func count(_ id: String, _ n: Int, _ one: String, _ many: String, _ icon: String, _ kind: String) -> CardJSON {
            node(id, "Button", props: [
                "label": .string("\(groupThousands(n)) \(n == 1 ? one : many)"),
                "icon": .string(icon), "variant": .string("ghost"), "size": .string("sm"),
            ], on: ["press": event(Events.branches, ["kind": .string(kind)])])
        }
        let goto = node("code-goto", "Button", props: [
            "label": .string(Copy.goToFile), "icon": .string("search"), "variant": .string("outline"), "size": .string("sm"),
        ], on: ["press": event(Events.goto)])
        return node("code-toolbar", "Toolbar", children: [
            refSelect(input, "button"),
            count("code-branches", branches, Copy.branch, Copy.branches, "git-branch", "branch"),
            count("code-tags", tags, Copy.tag, Copy.tags, "tag", "tag"),
        ], slots: ["trailing": hstack("code-toolbar.end", [goto, cloneMenu(input, phone: false)])])
    }

    /// The commit Row card: avatar, message, `author · age`; wide trails the
    /// short sha and History (`N commits` on the root when known); phones an
    /// icon History button.
    private static func commitRow(_ input: Input, _ commit: CodeCommit?, path: String, countLabel: Bool) -> CardJSON? {
        let id = "code-commit"
        guard let commit else { return isPending(input, "lastCommits") ? skeleton(id, rows: 1) : nil }
        let label: String
        if countLabel, let count = input.commitCount {
            label = "\(groupThousands(count)) \(count == 1 ? Copy.commit : Copy.commits)"
        } else {
            label = Copy.history
        }
        let press = ["press": event(Events.history, ["path": .string(path)])]
        let history = input.phone
            ? node("\(id).history", "Button", props: ["icon": .string("history"), "variant": .string("ghost"), "size": .string("icon")], on: press)
            : node("\(id).history", "Button", props: [
                "label": .string(label), "icon": .string("history"), "variant": .string("ghost"), "size": .string("sm"),
            ], on: press)
        let trailing = input.phone
            ? history
            : hstack("\(id).trailing", [node("\(id).sha", "Text", props: ["text": .string(shortSha(commit.sha)), "variant": .string("code")]), history])
        return node(id, "Row", props: [
            "title": .string(commit.message),
            "subtitle": subtitle(commit),
            "surface": .string("card"),
        ], slots: ["leading": avatar("\(id).avatar", commit), "trailing": trailing])
    }

    private struct EntryRow {
        var id: String
        var name: String
        var kind: String
        var icon: String
        var message: String
        var age: String?

        var json: CardJSON {
            .object([
                "id": .string(id), "name": .string(name), "kind": .string(kind), "icon": .string(icon),
                "message": .string(message), "age": age.map(CardJSON.string) ?? .null,
            ])
        }
    }

    /// The folder's entries (folders first, code-point order, as `tree` gives them).
    private static func entryRows(_ input: Input, _ folder: CodeTree) -> [EntryRow] {
        let last = input.lastCommits.flatMap { $0.path == folder.path ? $0.entries : nil }
        return folder.entries.map { entry in
            let commit = last.flatMap { $0[entry.name] ?? nil }
            let icon: String
            switch entry.kind {
            case "dir": icon = "folder"
            case "submodule": icon = "package"
            case "symlink": icon = "link"
            default: icon = "file"
            }
            return EntryRow(
                id: entry.path,
                name: entry.name,
                kind: entry.kind == "dir" || entry.kind == "submodule" ? entry.kind : "file",
                icon: icon,
                message: commit?.message ?? "",
                age: commit?.authoredAt
            )
        }
    }

    /// Wide: the file Table (no header, plain names, whole rows pressable).
    private static func fileTable(_ input: Input, _ folder: CodeTree) -> CardJSON {
        var rows = entryRows(input, folder).map(\.json)
        if !folder.path.isEmpty {
            rows.insert(EntryRow(id: parentPath(folder.path), name: "..", kind: "dir", icon: "folder", message: "", age: nil).json, at: 0)
        }
        let columns: [CardJSON] = [
            .object(["key": .string("name"), "label": .string(Copy.columns["name"] ?? ""), "type": .string("slot"), "slot": .string("name")]),
            .object(["key": .string("message"), "label": .string(Copy.columns["message"] ?? ""), "truncate": .bool(true)]),
            .object([
                "key": .string("age"), "label": .string(Copy.columns["age"] ?? ""), "type": .string("relativeTime"),
                "align": .string("end"), "width": num(140),
            ]),
        ]
        return node("code-files", "Table", props: [
            "columns": .array(columns),
            "rows": .array(rows),
            "header": .bool(false),
            "density": .string("compact"),
        ], slots: [
            "name": hstack("code-files.name", [
                node("code-files.icon", "Icon", props: ["name": bound("icon"), "size": .string("sm"), "tone": .string("neutral")]),
                node("code-files.label", "Text", props: ["text": bound("name")]),
            ]),
        ], on: ["rowPress": event(Events.open, ["path": bound("id"), "kind": bound("kind")])])
    }

    /// Phones: Rows that drill down (folders chevron).
    private static func fileList(_ input: Input, _ folder: CodeTree) -> CardJSON {
        node("code-files", "List", props: ["divided": .bool(true)], children: entryRows(input, folder).map { row in
            var props: [String: CardJSON] = [
                "title": .string(row.name),
                "icon": .string(row.icon),
                "chevron": .string(row.kind == "dir" ? "right" : "none"),
                "pressable": .bool(true),
            ]
            if let age = row.age, !age.isEmpty { props["meta"] = relative(age) }
            return node("code-files.\(row.id)", "Row", props: props, on: [
                "press": event(Events.open, ["path": .string(row.id), "kind": .string(row.kind)]),
            ])
        })
    }

    /// README of a folder: a Card titled with its name over the Markdown.
    private static func readmeCard(_ input: Input) -> CardJSON? {
        if isPending(input, "readme") { return skeleton("code-readme", rows: 4) }
        guard let readme = input.readme, readme.kind == "text" else { return nil }
        return node("code-readme", "Card", props: ["title": .string(baseName(readme.path))], children: [
            node("code-readme.text", "Markdown", props: ["text": .string(readme.text ?? "")]),
        ])
    }

    /// JS `<` on strings: UTF-16 code units.
    private static func jsLess(_ a: String, _ b: String) -> Bool {
        a.utf16.lexicographicallyPrecedes(b.utf16)
    }

    /// The left Tree's items from `files`: the root's entries, an open
    /// folder's children nested, a closed one `hasChildren`. Folders first,
    /// then files, each in code-point order.
    public static func treeItems(_ paths: [String], open: Set<String>) -> [CardJSON] {
        final class Dir {
            var dirs: [String: Dir] = [:]
            var files: [String] = []
        }
        let root = Dir()
        for path in paths {
            let parts = path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
            var dir = root
            for part in parts.dropLast() {
                if let next = dir.dirs[part] {
                    dir = next
                } else {
                    let next = Dir()
                    dir.dirs[part] = next
                    dir = next
                }
            }
            dir.files.append(parts.last ?? "")
        }
        func build(_ dir: Dir, _ prefix: String) -> [CardJSON] {
            var out: [CardJSON] = []
            for name in dir.dirs.keys.sorted(by: jsLess) {
                let id = prefix.isEmpty ? name : "\(prefix)/\(name)"
                var item: [String: CardJSON] = ["id": .string(id), "title": .string(name), "icon": .string("folder")]
                if open.contains(id), let child = dir.dirs[name] {
                    item["children"] = .array(build(child, id))
                } else {
                    item["hasChildren"] = .bool(true)
                }
                out.append(.object(item))
            }
            for name in dir.files.sorted(by: jsLess) {
                let id = prefix.isEmpty ? name : "\(prefix)/\(name)"
                out.append(.object(["id": .string(id), "title": .string(name), "icon": .string("file")]))
            }
            return out
        }
        return build(root, "")
    }

    /// The open folders: every ancestor of `path` (the folder itself on a
    /// `tree` route) plus `expanded`, sorted.
    public static func treeOpen(_ route: Route, expanded: [String]) -> [String] {
        var open = Set(expanded)
        let parts = route.path.isEmpty ? [] : route.path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        let upTo = route.kind == .tree ? parts.count : parts.count - 1
        if upTo >= 1 {
            for i in 1...upTo { open.insert(parts[0..<i].joined(separator: "/")) }
        }
        return open.sorted(by: jsLess)
    }

    /// Wide folder and file: the left pane (ref, Go to file, Tree).
    private static func leftPane(_ input: Input) -> CardJSON {
        let id = "code-pane"
        let open = treeOpen(input.route, expanded: input.expanded)
        let tree: CardJSON
        if isPending(input, "files") || input.files == nil {
            tree = skeleton("\(id).tree", rows: 8)
        } else {
            tree = node("\(id).tree", "Tree", props: [
                "label": .string(Copy.files),
                "items": .array(treeItems(input.files?.paths ?? [], open: Set(open))),
                "expanded": .array(open.map(CardJSON.string)),
                "value": .string(input.route.path),
            ], on: [
                "select": event(Events.treeSelect),
                "toggle": event(Events.treeToggle),
                "load": event(Events.treeToggle),
            ])
        }
        return vstack(id, [
            hstack("\(id).head", [
                node("\(id).ref", "Box", style: ["flexGrow": num(1), "minWidth": num(0)], children: [refSelect(input, "field")]),
                node("\(id).search", "Button", props: [
                    "icon": .string("search"), "variant": .string("outline"), "size": .string("icon"),
                ], on: ["press": event(Events.goto)]),
            ]),
            node("\(id).goto", "Input", props: [
                "label": .string(Copy.goToFile), "name": .string("goto"), "placeholder": .string(Copy.goToFile),
                "variant": .string("box"), "size": .string("sm"),
            ], on: ["focus": event(Events.goto)]),
            tree,
        ], gap: "sm", style: ["width": num(260), "flexShrink": num(0)])
    }

    private static func split(_ left: CardJSON, _ right: [CardJSON]) -> CardJSON {
        node("code-split", "Stack", props: [
            "direction": .string("horizontal"), "gap": .string("lg"), "align": .string("start"),
        ], children: [left, vstack("code-main", right, gap: "md", style: ["flexGrow": num(1), "minWidth": num(0)])])
    }

    /// Wide: Breadcrumb (repo name, then each segment) + copy path.
    private static func crumbs(_ input: Input) -> CardJSON {
        let parts = input.route.path.isEmpty ? [] : input.route.path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        var items: [CardJSON] = [.object(["label": .string(baseName(input.repo.fullName)), "value": .string("")])]
        for (i, label) in parts.enumerated() {
            items.append(.object(["label": .string(label), "value": .string(parts[0...i].joined(separator: "/"))]))
        }
        return hstack("code-crumbs", [
            node("code-crumbs.path", "Breadcrumb", props: ["items": .array(items)], on: ["select": event(Events.open, ["kind": .string("dir")])]),
            node("code-crumbs.copy", "Button", props: [
                "icon": .string("copy"), "variant": .string("ghost"), "size": .string("icon-xs"),
            ], on: ["press": event(Events.copyPath, ["path": .string(input.route.path)])]),
        ], gap: "xs")
    }

    /// Phones: the muted location line.
    private static func phoneCaption(_ text: String) -> CardJSON {
        node("code-caption", "Text", props: ["text": .string(text), "variant": .string("muted")])
    }

    private static func notFound() -> CardJSON {
        node("code-missing", "EmptyState", props: [
            "icon": .string("file"), "title": .string(Copy.notFound), "size": .string("list"),
        ])
    }

    private static func folderCommit(_ input: Input, _ path: String) -> CodeCommit? {
        guard let last = input.lastCommits, last.path == path else { return nil }
        return last.folder
    }

    private static func fileCommit(_ input: Input) -> CodeCommit? {
        let parent = parentPath(input.route.path)
        guard let last = input.lastCommits, last.path == parent else { return nil }
        return last.entries[baseName(input.route.path)] ?? nil
    }

    /// The modes of a file: Code | Blame, Markdown Preview | Code | Blame.
    public static func fileModes(_ input: Input) -> (items: [(label: String, value: String)], value: String) {
        let markdown = isMarkdownPath(input.route.path)
        var items: [(label: String, value: String)] = markdown ? [(Copy.preview, "preview")] : []
        items.append((Copy.code, "code"))
        items.append((Copy.blame, "blame"))
        let value = input.route.kind == .blame ? "blame" : markdown && !input.route.plain ? "preview" : "code"
        return (items, value)
    }

    private static func modeSegments(_ input: Input) -> CardJSON {
        let modes = fileModes(input)
        return node("code-mode", "Segmented", props: [
            "items": .array(modes.items.map { .object(["label": .string($0.label), "value": .string($0.value)]) }),
            "value": .string(modes.value),
            "size": .string("sm"),
        ], on: ["change": event(Events.mode)])
    }

    private static func modeSegmentsFor(_ input: Input, _ blob: CodeBlob) -> [CardJSON] {
        blob.kind == "text" ? [modeSegments(input)] : []
    }

    /// The file's content node by blob kind and mode.
    private static func fileContent(_ input: Input, _ blob: CodeBlob) -> CardJSON {
        let id = "code-content"
        func box(icon: String, title: String, description: String, action: String, act: String) -> CardJSON {
            node(id, "Card", children: [
                node("\(id).state", "EmptyState", props: [
                    "icon": .string(icon), "title": .string(title), "description": .string(description),
                    "actionLabel": .string(action), "size": .string("page"),
                ], on: ["press": event(Events.file, ["action": .string(act)])]),
            ])
        }
        switch blob.kind {
        case "image":
            return node(id, "Card", children: [
                node("\(id).image", "Image", props: [
                    "src": .string(blob.rawUrl), "alt": .string(baseName(blob.path)), "fit": .string("contain"),
                ], style: ["maxHeight": num(640)]),
            ])
        case "binary":
            return box(icon: "file", title: Copy.binary, description: formatBytes(blob.size), action: Copy.download, act: "download")
        case "lfs":
            return box(icon: "file", title: Copy.lfs, description: formatBytes(blob.lfsSize ?? 0), action: Copy.download, act: "download")
        case "too_large":
            return box(icon: "file", title: Copy.tooLarge, description: formatBytes(blob.size), action: Copy.viewRaw, act: "raw")
        default:
            let mode = fileModes(input).value
            if mode == "preview" {
                let markdown = node("\(id).markdown", "Markdown", props: ["text": .string(blob.text ?? "")])
                return input.phone ? with(markdown, "id", .string(id)) : node(id, "Card", children: [markdown])
            }
            var props: [String: CardJSON] = [
                "code": .string(blob.text ?? ""), "title": .string(blob.path), "header": .bool(false),
                "lineNumbers": .bool(true), "anchors": .bool(true), "copyable": .bool(false),
            ]
            if mode == "blame" {
                if isPending(input, "blame") { return skeleton(id, rows: 12) }
                if let blame = input.blame {
                    props["gutter"] = .string("blame")
                    props["blame"] = .array(blame.ranges.map { range in
                        .object([
                            "start": num(range.startLine),
                            "author": .string(commitAuthor(range.commit)),
                            "age": .string(shortAge(range.commit.authoredAt, now: input.now)),
                            "message": .string(range.commit.message),
                            "commit": .string(shortSha(range.commit.sha)),
                            "seed": .string(range.commit.authorEmail ?? commitAuthor(range.commit)),
                        ])
                    })
                }
            }
            if let selection = input.route.selection, !selection.isEmpty { props["selection"] = .string(selection) }
            return node(id, "CodeBlock", props: props, on: ["select": event(Events.select)])
        }
    }

    /// Wide file bar: modes, info; Raw, Copy (text), Download.
    private static func fileBar(_ input: Input, _ blob: CodeBlob) -> CardJSON {
        func action(_ id: String, _ act: String, _ props: [String: CardJSON]) -> CardJSON {
            node(id, "Button", props: props, on: ["press": event(Events.file, ["action": .string(act)])])
        }
        var end = [action("code-bar.raw", "raw", ["label": .string(Copy.raw), "variant": .string("outline"), "size": .string("sm")])]
        if blob.kind == "text" {
            end.append(action("code-bar.copy", "copy", ["icon": .string("copy"), "variant": .string("ghost"), "size": .string("icon")]))
        }
        end.append(action("code-bar.download", "download", ["icon": .string("download"), "variant": .string("ghost"), "size": .string("icon")]))
        return node("code-bar", "Toolbar", children: modeSegmentsFor(input, blob) + [
            node("code-bar.info", "Text", props: ["text": .string(blobInfo(blob)), "variant": .string("muted")]),
        ], slots: ["trailing": hstack("code-bar.end", end, gap: "xs")])
    }

    /// Phones: the ⋯ menu (Raw, Copy, Download, Copy link to lines, History).
    private static func phoneMenu(_ input: Input, _ blob: CodeBlob) -> CardJSON {
        var items = [option(Copy.raw, "raw", "file-text")]
        if blob.kind == "text" { items.append(option(Copy.copy, "copy", "copy")) }
        items.append(option(Copy.download, "download", "download"))
        let link = input.route.selection.flatMap { $0.isEmpty ? nil : Copy.copyLinkTo.replacingOccurrences(of: "{lines}", with: $0) } ?? Copy.copyLink
        items.append(option(link, "link", "link"))
        items.append(option(Copy.history, "history", "history"))
        return node("code-menu", "Menu", props: [
            "label": .string(Copy.more), "icon": .string("ellipsis"), "items": .array(items),
        ], children: [
            node("code-menu.button", "Button", props: ["icon": .string("ellipsis"), "variant": .string("ghost"), "size": .string("icon")]),
        ], on: ["select": event(Events.file)])
    }

    // MARK: - Screens

    private static func emptyRepo(_ input: Input) -> Screen {
        Screen(title: input.repo.fullName, tabs: true, tree: node("code-empty", "EmptyState", props: [
            "icon": .string("code"),
            "title": .string(Copy.empty),
            "description": .string(Copy.emptyHint.replacingOccurrences(of: "{url}", with: input.repo.cloneUrl)),
            "actionLabel": .string(Copy.copyCloneUrl),
            "size": .string("page"),
        ], on: ["press": event(Events.clone, ["value": .string("copy")])]))
    }

    private static func folderScreen(_ input: Input) -> Screen {
        let path = input.route.path
        let root = path.isEmpty
        let folder = input.folder
        var body: [CardJSON] = []
        if isPending(input, "folder") {
            body.append(skeleton("code-files", rows: 8))
        } else if folder == nil {
            body.append(notFound())
        }
        if input.phone {
            if root {
                body.insert(repoToolbar(input), at: 0)
            } else {
                let caption = ([baseName(input.repo.fullName)] + path.split(separator: "/", omittingEmptySubsequences: false).map(String.init))
                    .joined(separator: " / ")
                body.insert(phoneCaption(caption), at: 0)
            }
            if let folder {
                if let commit = commitRow(input, folderCommit(input, path), path: path, countLabel: root) { body.append(commit) }
                body.append(fileList(input, folder))
                if let readme = readmeCard(input) { body.append(readme) }
            }
            return Screen(title: root ? input.repo.fullName : baseName(path), tabs: root, tree: vstack("code", body))
        }
        if let folder {
            let commit = commitRow(input, folderCommit(input, path), path: path, countLabel: root)
            body.append(vstack("code-listing", (commit.map { [$0] } ?? []) + [fileTable(input, folder)], gap: "none"))
            if let readme = readmeCard(input) { body.append(readme) }
        }
        if root { return Screen(title: input.repo.fullName, tabs: true, tree: vstack("code", [repoToolbar(input)] + body)) }
        return Screen(title: input.repo.fullName, tabs: true, tree: vstack("code", [split(leftPane(input), [crumbs(input)] + body)]))
    }

    private static func fileScreen(_ input: Input) -> Screen {
        let path = input.route.path
        let blob = input.blob
        let commit = blob != nil || isPending(input, "blob")
            ? commitRow(input, isPending(input, "lastCommits") ? nil : fileCommit(input), path: path, countLabel: false)
            : nil
        if input.phone {
            var body: [CardJSON] = []
            let parent = parentPath(path)
            let whereText = parent.isEmpty ? baseName(input.repo.fullName) : parent
            if isPending(input, "blob") {
                body.append(phoneCaption(whereText))
                body.append(skeleton("code-content", rows: 12))
            } else if let blob {
                body.append(phoneCaption("\(whereText) · \(blobInfo(blob))"))
                body.append(node("code-bar", "Toolbar", children: modeSegmentsFor(input, blob), slots: ["trailing": phoneMenu(input, blob)]))
                body.append(fileContent(input, blob))
            } else {
                body.append(notFound())
            }
            return Screen(title: baseName(path), tabs: false, tree: vstack("code", body))
        }
        var right = [crumbs(input)] + (commit.map { [$0] } ?? [])
        if isPending(input, "blob") {
            right.append(skeleton("code-content", rows: 12))
        } else if let blob {
            right.append(vstack("code-file", [fileBar(input, blob), fileContent(input, blob)], gap: "sm"))
        } else {
            right.append(notFound())
        }
        return Screen(title: input.repo.fullName, tabs: true, tree: vstack("code", [split(leftPane(input), right)]))
    }

    private static func findScreen(_ input: Input) -> Screen {
        let list: CardJSON
        if isPending(input, "files") || input.files == nil {
            list = skeleton("code-find.list", rows: 8)
        } else {
            // The host ranks (`on.search`): the best match first and picked.
            let ranked = rankGotoPaths(input.files?.paths ?? [], query: input.query)
            var props: [String: CardJSON] = [
                "items": .array(ranked.map { .object(["label": .string($0), "value": .string($0), "icon": .string("file")]) }),
                "placeholder": .string(Copy.goToFile),
                "maxRows": num(12),
                "showCount": .bool(true),
            ]
            if let first = ranked.first, !input.query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { props["value"] = .string(first) }
            list = node("code-find.list", "SearchList", props: props, on: [
                "select": event(Events.open, ["kind": .string("file")]),
                "search": event(Events.gotoSearch),
            ])
        }
        if input.phone {
            return Screen(title: Copy.goToFile, tabs: false, tree: vstack("code", [with(list, "id", .string("code-find"))]))
        }
        let count = input.files.map { "\(groupThousands($0.paths.count)) \($0.paths.count == 1 ? Copy.file : Copy.filesCount)" } ?? ""
        return Screen(title: input.repo.fullName, tabs: true, tree: vstack("code", [
            repoToolbar(input),
            node("code-find", "Card", props: [
                "title": .string(Copy.goToFile),
                "description": .string(count.isEmpty ? input.route.ref : "\(input.route.ref) · \(count)"),
            ], children: [list]),
        ]))
    }

    /// THE Code tab screen for a route (fixtures/code-view.json `cases`).
    public static func screen(_ input: Input) -> Screen {
        if isPending(input, "refs") { return Screen(title: input.repo.fullName, tabs: true, tree: skeleton("code", rows: 8)) }
        if let refs = input.refs, refs.refs.isEmpty { return emptyRepo(input) }
        switch input.route.kind {
        case .find: return findScreen(input)
        case .blob, .blame: return fileScreen(input)
        case .tree: return folderScreen(input)
        }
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
        let asView = Input(
            repo: input.repo, route: Route(kind: .tree, ref: input.ref, path: input.path), phone: input.phone, now: "", refs: input.refs,
            refMatches: input.refMatches
        )
        var head = [refSelect(asView, input.phone ? "pill" : "button")]
        if !input.path.isEmpty {
            head.append(node("commits-path", "Text", props: [
                "text": .string(Copy.historyFor.replacingOccurrences(of: "{path}", with: input.path)), "variant": .string("muted"),
            ]))
        }
        let toolbar = node("commits-toolbar", "Toolbar", children: head)
        guard !input.pending.contains("refs"), !input.pending.contains("log"), let log = input.log else {
            return vstack("commits", [toolbar, skeleton("commits-list", rows: 8)])
        }
        if log.commits.isEmpty {
            return vstack("commits", [toolbar, node("commits-list", "EmptyState", props: [
                "icon": .string("history"), "title": .string(Copy.noCommits), "size": .string("list"),
            ])])
        }
        let sections = commitDays(log.commits, utcOffsetMinutes: input.utcOffsetMinutes).map { day in
            node("commits-day.\(day.id)", "Section", props: ["title": .string(day.title)], children: day.commits.map { commit in
                let id = "commits-row.\(commit.sha)"
                var props: [String: CardJSON] = ["title": .string(commit.message), "subtitle": subtitle(commit), "pressable": .bool(true)]
                if !input.phone { props["meta"] = .string(shortSha(commit.sha)) }
                return node(id, "Row", props: props, slots: ["leading": avatar("\(id).avatar", commit)], on: [
                    "press": event(Events.commit, ["sha": .string(commit.sha)]),
                ])
            })
        }
        var children = [toolbar, vstack("commits-list", sections, gap: "lg")]
        if let next = log.next, !next.isEmpty {
            children.append(node("commits-more", "Button", props: [
                "label": .string(Copy.loadMore), "variant": .string("outline"), "loading": .bool(input.loadingMore),
            ], on: ["press": event(Events.more)]))
        }
        return vstack("commits", children)
    }
}
