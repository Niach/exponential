import Foundation

/// #EXP-2742: THE one tokenizer of inline references (`fixtures/inline-refs.json`,
/// whose `$comment` is the rule): `#IDENT`, `@email`, `~/…` and app URLs, and
/// the chip each one draws. Web `lib/inline-refs.ts`, desktop
/// `domain::inline_refs` and Android `domain/InlineRefs.kt` replay the same
/// cases. Scans UTF-16 units, the web's indices, so a range is an `NSRange`.
/// Display only: nothing here ever serializes.
public enum InlineRefs {
    public enum Token: Equatable, Sendable {
        case issue(text: String, identifier: String)
        case mention(text: String, email: String)
        /// An in-app link (a route or an `app` path).
        case link(text: String, link: AppLink)
        /// An http(s) link to another origin: a plain link.
        case url(text: String)

        public var text: String {
            switch self {
            case let .issue(text, _), let .mention(text, _), let .link(text, _), let .url(text): text
            }
        }
    }

    public enum Segment: Equatable, Sendable {
        case text(String)
        case token(Token)
    }

    /// A token and its range in the text (UTF-16 units).
    public struct Hit: Equatable, Sendable {
        public let range: NSRange
        public let token: Token
    }

    // MARK: - Tokenize

    private static func unit(_ c: Unicode.Scalar) -> UInt16 { UInt16(c.value) }
    private static let stops = Set(" \t\r\n<>()[]`\"'".utf16)
    private static let trailing = Set(".,;:!?*_~".utf16)
    private static let hash = unit("#"), at = unit("@"), dash = unit("-"), dot = unit(".")
    private static let slash = unit("/"), tilde = unit("~"), open = unit("["), angle = unit("<")
    private static let paren = unit("("), close = unit("]"), backtick = unit("`")

    private static func isDigit(_ u: UInt16) -> Bool { (48...57).contains(u) }
    private static func isUpper(_ u: UInt16) -> Bool { (65...90).contains(u) }
    private static func isLetter(_ u: UInt16) -> Bool { isUpper(u) || (97...122).contains(u) }
    private static func isAlnum(_ u: UInt16) -> Bool { isLetter(u) || isDigit(u) }
    private static func isWord(_ u: UInt16?) -> Bool { u.map { isAlnum($0) || $0 == 95 } ?? false }
    private static func isMentionLocal(_ u: UInt16) -> Bool { isAlnum(u) || "._%+-".utf16.contains(u) }
    private static func isMentionDomain(_ u: UInt16) -> Bool { isAlnum(u) || u == dot || u == dash }

    private static func string(_ units: ArraySlice<UInt16>) -> String { String(decoding: units, as: UTF16.self) }

    private static func linkAt(_ u: [UInt16], _ i: Int, origin: String, team: String?) -> Token? {
        let head = string(u[i..<min(i + 8, u.count)]).lowercased()
        let shorthand = head.hasPrefix("~/")
        guard shorthand || head.hasPrefix("http://") || head.hasPrefix("https://") else { return nil }
        let prev: UInt16? = i > 0 ? u[i - 1] : nil
        if isWord(prev) || prev == open || prev == angle || (prev == paren && i > 1 && u[i - 2] == close) { return nil }
        if shorthand, let prev, prev == slash || prev == dot || prev == dash || prev == tilde { return nil }
        var end = i
        while end < u.count, !stops.contains(u[end]) { end += 1 }
        while end > i, trailing.contains(u[end - 1]) { end -= 1 }
        let candidate = string(u[i..<end])
        let link = AppLink.classify(candidate, origin: origin, team: team)
        switch link {
        case .ignore: return nil
        case .external: return shorthand ? nil : .url(text: candidate)
        case .app: return shorthand ? nil : .link(text: candidate, link: link)
        default: return .link(text: candidate, link: link)
        }
    }

    private static func mentionAt(_ u: [UInt16], _ i: Int) -> Token? {
        guard u[i] == at else { return nil }
        var j = i + 1
        while j < u.count, isMentionLocal(u[j]) { j += 1 }
        guard j > i + 1, j < u.count, u[j] == at else { return nil }
        let domainStart = j + 1
        var runEnd = domainStart
        while runEnd < u.count, isMentionDomain(u[runEnd]) { runEnd += 1 }
        // The longest prefix `X.L` of the run: X non-empty, L two or more letters.
        var end = runEnd
        while end > domainStart {
            var letters = end
            while letters > domainStart, isLetter(u[letters - 1]) { letters -= 1 }
            if end - letters >= 2, letters - 1 > domainStart, u[letters - 1] == dot {
                let text = string(u[i..<end])
                return .mention(text: text, email: String(text.dropFirst()))
            }
            end -= 1
        }
        return nil
    }

    private static func issueAt(_ u: [UInt16], _ i: Int, bare: Bool) -> Token? {
        let prev: UInt16? = i > 0 ? u[i - 1] : nil
        var j = i
        if u[i] == hash {
            if isWord(prev) || prev == hash { return nil }
            j += 1
            guard j < u.count, isLetter(u[j]) else { return nil }
            j += 1
            while j < u.count, isAlnum(u[j]) { j += 1 }
        } else if bare {
            if isWord(prev) || prev == hash || prev == dash { return nil }
            guard isUpper(u[i]) else { return nil }
            j += 1
            while j < u.count, isUpper(u[j]) || isDigit(u[j]) { j += 1 }
        } else {
            return nil
        }
        guard j < u.count, u[j] == dash else { return nil }
        j += 1
        let digits = j
        while j < u.count, isDigit(u[j]) { j += 1 }
        guard j > digits else { return nil }
        if j < u.count, isWord(u[j]) || u[j] == dash { return nil }
        let text = string(u[i..<j])
        return .issue(text: text, identifier: u[i] == hash ? String(text.dropFirst()) : text)
    }

    /// Every token of `text` with its range, in order (`cases`). `team` = the
    /// surface's team slug (`~/` expands against it); `bare` = bare
    /// `EXP-12` identifiers too (agent narration only).
    public static func hits(_ text: String, origin: String, team: String?, bare: Bool = false) -> [Hit] {
        let u = Array(text.utf16)
        var out: [Hit] = []
        var i = 0
        while i < u.count {
            guard let token = linkAt(u, i, origin: origin, team: team) ?? mentionAt(u, i) ?? issueAt(u, i, bare: bare) else {
                i += 1
                continue
            }
            let length = token.text.utf16.count
            out.append(Hit(range: NSRange(location: i, length: length), token: token))
            i += length
        }
        return out
    }

    /// The text as plain segments and tokens that concatenate back to it.
    public static func segments(_ text: String, origin: String, team: String?, bare: Bool = false) -> [Segment] {
        let u = Array(text.utf16)
        var out: [Segment] = []
        var from = 0
        for hit in hits(text, origin: origin, team: team, bare: bare) {
            if hit.range.location > from { out.append(.text(string(u[from..<hit.range.location]))) }
            out.append(.token(hit.token))
            from = hit.range.location + hit.range.length
        }
        if from < u.count { out.append(.text(string(u[from...]))) }
        return out
    }

    /// The tokens alone, in order.
    public static func tokens(_ text: String, origin: String, team: String?, bare: Bool = false) -> [Token] {
        hits(text, origin: origin, team: team, bare: bare).map(\.token)
    }

    // MARK: - Chips

    public enum ChipKind: String, Sendable {
        case issue, mention, session, board, agent, repo, pull, branch, commit, ci
    }

    public enum Tone: String, Sendable {
        case green, violet, red, blue, muted
    }

    /// THE genUI inline Chip: `icon` = a concept (`status` = the issue's own
    /// status glyph), `ident` painted mono before the label, `tone` colours
    /// the icon.
    public struct Chip: Equatable, Sendable {
        public let kind: ChipKind
        public let label: String
        public let icon: String?
        public let ident: String?
        public let tone: Tone?

        public init(kind: ChipKind, label: String, icon: String? = nil, ident: String? = nil, tone: Tone? = nil) {
            self.kind = kind
            self.label = label
            self.icon = icon
            self.ident = ident
            self.tone = tone
        }
    }

    /// A text run's render: plain text, a plain link or a chip.
    public enum Shown: Equatable, Sendable {
        case text(String)
        case link(text: String, href: String)
        case chip(text: String, href: String?, chip: Chip)
    }

    public struct Pull: Equatable, Sendable {
        public let title: String
        /// open | draft | merged | closed.
        public let state: String

        public init(title: String, state: String) {
            self.title = title
            self.state = state
        }
    }

    public struct CiRunRef: Equatable, Sendable {
        public let name: String
        public let number: Int
        public let status: CiRun.Status

        public init(name: String, number: Int, status: CiRun.Status) {
            self.name = name
            self.number = number
            self.status = status
        }
    }

    public struct CiJobRef: Equatable, Sendable {
        public let runId: String
        public let name: String
        public let status: CiRun.Status

        public init(runId: String, name: String, status: CiRun.Status) {
            self.runId = runId
            self.name = name
            self.status = status
        }
    }

    /// What the viewer has SYNCED, each answer nil when it does not.
    public struct World {
        /// By the UPPERCASED identifier.
        public var issue: (String) -> (identifier: String, title: String)? = { _ in nil }
        /// By the lowercased email: the member's name.
        public var member: (String) -> String? = { _ in nil }
        /// The session's title ("" = none).
        public var session: (String) -> String? = { _ in nil }
        /// By slug: the board's name.
        public var board: (String) -> String? = { _ in nil }
        public var agent: (String) -> String? = { _ in nil }
        public var repos: () -> [RepoPage.LinkRepo] = { [] }
        public var pull: (RepoPage.LinkRepo, Int) -> Pull? = { _, _ in nil }
        public var ciRun: (String) -> CiRunRef? = { _ in nil }
        public var ciJob: (String) -> CiJobRef? = { _ in nil }
        /// #EXP-2767: the team's boards' prefixes, current and previous
        /// (renames.json `currentIdentifier`); nil = no aliases.
        public var boardPrefixes: (() -> [Renames.PrefixHolder])?

        public init() {}
    }

    /// The fixture's `kinds`.
    public enum Kinds {
        public static let issueIcon = "status"
        public static let sessionIcon = "coding-running"
        public static let sessionBlank = "Session"
        public static let boardIcon = "nav-boards"
        public static let agentIcon = "settings-agents"
        public static let repoIcon = "ui-repository"
        public static let branchIcon = "ui-branch"
        public static let commitIcon = "ui-commit"
        public static let shaLength = 7
        public static let pullStates: [String: (icon: String, tone: Tone)] = [
            "open": ("pr-open", .green),
            "merged": ("pr-merged", .violet),
            "closed": ("pr-closed", .red),
            "draft": ("pr-draft", .muted),
        ]
        public static let ciStatuses: [CiRun.Status: (icon: String, tone: Tone)] = [
            .queued: ("ci-queued", .muted),
            .running: ("ci-running", .blue),
            .passed: ("ci-passed", .green),
            .failed: ("ci-failed", .red),
            .cancelled: ("ci-skipped", .muted),
        ]
    }

    private static func trimmed(_ s: String) -> String { s.trimmingCharacters(in: .whitespacesAndNewlines) }

    private static func issueChip(_ world: World, _ identifier: String) -> Chip? {
        let upper = identifier.uppercased()
        var found = world.issue(upper)
        if found == nil, let prefixes = world.boardPrefixes {
            let current = Renames.currentIdentifier(upper, boards: prefixes())
            if current != upper { found = world.issue(current) }
        }
        guard let issue = found else { return nil }
        let title = trimmed(issue.title)
        return title.isEmpty
            ? Chip(kind: .issue, label: issue.identifier, icon: Kinds.issueIcon)
            : Chip(kind: .issue, label: title, icon: Kinds.issueIcon, ident: issue.identifier)
    }

    /// The chip a route link draws, nil = a plain link.
    public static func linkChip(_ link: AppLink, team: String?, world: World) -> Chip? {
        guard let team, !team.isEmpty, let slug = link.teamSlug, slug.lowercased() == team.lowercased() else { return nil }
        let repoOf = { (name: String) in RepoPage.repoLinkRepo(world.repos(), teamSlug: team, name: name) }
        switch link {
        case let .issue(_, _, identifier), let .issueRef(_, identifier):
            return issueChip(world, identifier)
        case let .session(_, id):
            guard let title = world.session(id) else { return nil }
            let shown = trimmed(title)
            return Chip(kind: .session, label: shown.isEmpty ? Kinds.sessionBlank : shown, icon: Kinds.sessionIcon)
        case let .board(_, boardSlug):
            return world.board(boardSlug).map { Chip(kind: .board, label: $0, icon: Kinds.boardIcon) }
        case let .agent(_, id):
            return world.agent(id).map { Chip(kind: .agent, label: $0, icon: Kinds.agentIcon) }
        case let .repo(_, name, _):
            return repoOf(name).map { Chip(kind: .repo, label: $0.fullName, icon: Kinds.repoIcon) }
        case let .pull(_, name, number):
            guard let repo = RepoPage.pullLinkRepo(world.repos(), teamSlug: team, name: name),
                  let pr = world.pull(repo, number), let look = Kinds.pullStates[pr.state] else { return nil }
            let title = trimmed(pr.title)
            let ident = "#\(number)"
            return title.isEmpty
                ? Chip(kind: .pull, label: ident, icon: look.icon, tone: look.tone)
                : Chip(kind: .pull, label: title, icon: look.icon, ident: ident, tone: look.tone)
        case let .branch(_, name, ref):
            return repoOf(name) == nil ? nil : Chip(kind: .branch, label: ref, icon: Kinds.branchIcon)
        case let .commit(_, name, sha):
            return repoOf(name) == nil ? nil : Chip(kind: .commit, label: String(sha.prefix(Kinds.shaLength)).lowercased(), icon: Kinds.commitIcon)
        case let .ciRun(_, runId, jobId):
            guard let run = world.ciRun(runId) else { return nil }
            var label = "\(run.name) #\(run.number)"
            var status = run.status
            if let jobId, let job = world.ciJob(jobId), job.runId == runId {
                label = job.name
                status = job.status
            }
            let look: (icon: String, tone: Tone) = Kinds.ciStatuses[status] ?? (icon: "ci-queued", tone: .muted)
            return Chip(kind: .ci, label: label, icon: look.icon, tone: look.tone)
        default:
            return nil
        }
    }

    /// One token's render: a chip, a plain link, or nil = text.
    public static func tokenChip(_ token: Token, team: String?, world: World) -> Shown? {
        switch token {
        case let .issue(text, identifier):
            guard let chip = issueChip(world, identifier) else { return nil }
            return .chip(text: text, href: "~/issues/\(chip.ident ?? chip.label)", chip: chip)
        case let .mention(text, email):
            guard let name = world.member(email.lowercased()) else { return nil }
            let shown = trimmed(name)
            return .chip(text: text, href: nil, chip: Chip(kind: .mention, label: "@\(shown.isEmpty ? email : shown)"))
        case let .url(text):
            return .link(text: text, href: text)
        case let .link(text, link):
            guard let chip = linkChip(link, team: team, world: world) else { return .link(text: text, href: text) }
            return .chip(text: text, href: text, chip: chip)
        }
    }

    /// The render of a text run (`chipCases`): plain text (merged), plain
    /// links and chips.
    public static func chipSegments(_ text: String, origin: String, team: String?, bare: Bool = false, world: World) -> [Shown] {
        var out: [Shown] = []
        func push(_ piece: String) {
            guard !piece.isEmpty else { return }
            if case let .text(last)? = out.last {
                out[out.count - 1] = .text(last + piece)
            } else {
                out.append(.text(piece))
            }
        }
        for segment in segments(text, origin: origin, team: team, bare: bare) {
            switch segment {
            case let .text(piece):
                push(piece)
            case let .token(token):
                if let shown = tokenChip(token, team: team, world: world) { out.append(shown) } else { push(token.text) }
            }
        }
        return out
    }

    /// #EXP-1674: a `hostLinks` Text's links (an app surface's Row subtitle):
    /// every token as a plain link, `#IDENT` through its issue's team
    /// (`teamOf`, nil = unresolved = text, #EXP-2664); nil = no link.
    public static func textLinks(
        _ text: String, origin: String, team: String?, teamOf: (String) -> String?
    ) -> [(text: String, href: String?)]? {
        var linked = false
        let out = segments(text, origin: origin, team: team).map { segment -> (text: String, href: String?) in
            let token: Token
            switch segment {
            case let .text(piece): return (piece, nil)
            case let .token(found): token = found
            }
            let href: String?
            switch token {
            case .mention: href = nil
            case let .issue(_, identifier): href = AppLink.expandTeamLink("~/issues/\(identifier)", team: teamOf(identifier))
            case .link, .url: href = token.text
            }
            if href != nil { linked = true }
            return (token.text, href)
        }
        return linked ? out : nil
    }

    // MARK: - Bare app URLs in markdown

    private static func isFenceLine(_ line: String) -> Bool {
        let rest = line.drop(while: { $0 == " " })
        guard line.count - rest.count <= 3 else { return false }
        return rest.hasPrefix("```") || rest.hasPrefix("~~~")
    }

    /// A bare app URL that chips, as its team shorthand; nil = as written.
    private static func shorthand(_ token: Token, team: String, world: World) -> String? {
        guard case let .link(text, link) = token, let scheme = text.range(of: "://"),
              linkChip(link, team: team, world: world) != nil else { return nil }
        let rest = text[scheme.upperBound...]
        let path = rest.firstIndex(where: { $0 == "/" || $0 == "?" || $0 == "#" }).map { rest[$0...] } ?? ""
        let plain = path.firstIndex(of: "#").map { path[..<$0] } ?? path
        guard plain.hasPrefix("/t/") else { return nil }
        let afterT = plain.dropFirst(3)
        guard let end = afterT.firstIndex(where: { $0 == "/" || $0 == "?" }), end > afterT.startIndex,
              afterT[end] == "/" else { return nil }
        return "~/" + afterT[afterT.index(after: end)...]
    }

    private static func urlsOfLine(_ line: String, origin: String, team: String, world: World) -> String {
        let u = Array(line.utf16)
        var out: [UInt16] = []
        var i = 0
        while i < u.count {
            let ch = u[i]
            if ch == backtick {
                var run = i
                while run < u.count, u[run] == backtick { run += 1 }
                let width = run - i
                var closeAt = run
                var end: Int?
                while closeAt < u.count {
                    guard u[closeAt] == backtick else {
                        closeAt += 1
                        continue
                    }
                    var closeRun = closeAt
                    while closeRun < u.count, u[closeRun] == backtick { closeRun += 1 }
                    if closeRun - closeAt == width {
                        end = closeRun
                        break
                    }
                    closeAt = closeRun
                }
                let stop = end ?? run
                out += u[i..<stop]
                i = stop
                continue
            }
            if ch == unit("h") || ch == unit("H"), let token = linkAt(u, i, origin: origin, team: team) {
                out += (shorthand(token, team: team, world: world) ?? token.text).utf16
                i += token.text.utf16.count
                continue
            }
            out.append(ch)
            i += 1
        }
        return string(out[...])
    }

    /// Markdown with every bare app URL that chips rewritten to its `~/`
    /// form, outside fences and code spans (`proseCases`). Display only.
    public static func appUrls(_ markdown: String, origin: String, team: String?, world: World) -> String {
        guard let team, !team.isEmpty, markdown.contains("://") else { return markdown }
        var fence: String?
        return markdown.components(separatedBy: "\n").map { line -> String in
            if isFenceLine(line) {
                let mark = String(line.drop(while: { $0.isWhitespace }).prefix(3))
                if fence == nil { fence = mark } else if fence == mark { fence = nil }
                return line
            }
            return fence == nil ? urlsOfLine(line, origin: origin, team: team, world: world) : line
        }.joined(separator: "\n")
    }
}
