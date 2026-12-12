import Foundation

/// #EXP-1616 THE REPO PAGE ×4 (packages/domain-contract/fixtures/
/// repo-page.json: its `$comment` is the spec; TS reference
/// `src/repo-page.ts`). Pure folds every host replays: the PR tree
/// (`prTree`), the branch list (`branches`), a repo row's checks rollup on
/// Settings › Repositories (`checksRollup`) and the route's tab (`tab`).
/// Replayed by `RepoPageTests`.
public enum RepoPage {
    // MARK: - Copy and tabs (fixture `copy` / `tabs`)

    public enum Tab: String, CaseIterable, Sendable {
        case code, pulls, commits, runs, branches, settings

        public var label: String {
            switch self {
            case .code: "Code"
            case .pulls: "Pull requests"
            case .commits: "Commits"
            case .runs: "Runs"
            case .branches: "Branches"
            case .settings: "Settings"
            }
        }
    }

    /// `tabs`, in order.
    public static let tabs: [Tab] = [.code, .pulls, .commits, .runs, .branches, .settings]

    public enum Copy {
        public enum Provider {
            public static let github = "GitHub"
            public static let ecode = "Exponential"

            /// The provider `Badge` (any provider but `ecode` reads GitHub).
            public static func label(_ provider: String) -> String {
                provider == "ecode" ? ecode : github
            }
        }

        public enum Add {
            public static let title = "Add repository"
            public static let github = "GitHub"
            public static let ecode = "Exponential"
            public static let name = "Name"
            public static let defaultBranch = "Default branch"
            public static let mirror = "Mirror to GitHub"
            public static let mirrorUrl = "Mirror URL"
            public static let cancel = "Cancel"
            public static let create = "Create"
        }

        /// #EXP-2171 `copy.new`: New › Repository, the page.
        public enum New {
            public static let title = "New repository"
            public static let hosted = "Host on Exponential"
            public static let hostedHint = "Git hosted by Exponential. Nothing else to set up."
            public static let github = "Link from GitHub"
            public static let githubHint = "The code stays on GitHub."
            public static let description = "Description"
            public static let runCi = "Run CI"
            public static let create = "Create repository"
            public static let link = "Link repository"
            public static let connectGithub = "Connect GitHub"
            /// #EXP-2176: the hosted form's sync row (replaces the mirror switch).
            public static let sync = "Sync with GitHub"
        }

        public enum Pulls {
            public static let empty = "No open pull requests"
        }

        public enum Runs {
            public static let empty = "No runs yet"
        }

        public enum Branches {
            public static let empty = "No branches yet"
            public static let `default` = "Default"
        }

        public enum Settings {
            public static let provider = "Provider"
            public static let defaultBranch = "Default branch"
            public static let cloneUrl = "Clone URL"
            public static let backups = "Backups"
            public static let noBackups = "No backups yet"
            public static let restore = "Restore…"
            public static let restoreTitle = "Restore this backup?"
            public static let restoreConfirm = "Restore"
            /// #EXP-2176: the SYNC section (title + its rows).
            public static let sync = "Sync with GitHub"
            public static let syncMode = "Sync"
            public static let syncUrl = "URL"
            public static let syncToken = "Token"
            public static let lastSynced = "Last synced"
            /// #EXP-2171: the managers' last row (prompts.json `remove-repository`).
            public static let remove = "Remove repository"
        }

        /// #EXP-2176 `copy.sync`: the mode labels and the section's states.
        public enum Sync {
            public static let none = "Off"
            public static let mirror = "Mirror to GitHub"
            public static let `import` = "Import once"
            public static let never = "Never"
            public static let failed = "Sync failed"
            public static let tokenSaved = "Saved"

            public static func label(_ mode: SyncMode) -> String {
                switch mode {
                case .none: none
                case .mirror: mirror
                case .import: `import`
                }
            }
        }

        /// `copy.checks[state]`: the chip's label and its dot tone.
        public struct Check: Equatable, Sendable {
            public let label: String
            public let tone: Tone
        }

        public enum Tone: String, Sendable {
            case green, amber, red
        }

        public static func checks(_ state: String) -> Check? {
            switch state {
            case "success": Check(label: "Passing", tone: .green)
            case "pending": Check(label: "Running", tone: .amber)
            case "failure": Check(label: "Failing", tone: .red)
            default: nil
            }
        }
    }

    public enum TestIds {
        public static let page = "repo-page"
        public static let rowOpen = "repo-row-open"
    }

    /// The Exponential add form's default-branch choices (`main` first).
    public static let addBranches = ["main", "master", "develop"]

    /// A valid Exponential repo name: [A-Za-z0-9._-], not dot-led, no `.git`.
    public static func validName(_ name: String) -> Bool {
        guard !name.isEmpty, !name.hasPrefix("."), !name.hasSuffix(".git") else { return false }
        return name.unicodeScalars.allSatisfy { scalar in
            scalar.isASCII && (CharacterSet.alphanumerics.contains(scalar) || "._-".unicodeScalars.contains(scalar))
        }
    }

    // MARK: - Folds

    public struct Pr: Equatable, Sendable {
        public let id: String
        public let number: Int
        public let title: String?
        public let head: String
        public let base: String
        public let state: String
        public let checksState: String

        public init(id: String, number: Int, title: String?, head: String, base: String, state: String, checksState: String) {
            self.id = id
            self.number = number
            self.title = title
            self.head = head
            self.base = base
            self.state = state
            self.checksState = checksState
        }
    }

    public struct PrRow: Equatable, Sendable {
        public let id: String
        public let number: Int
        /// `#<number>`.
        public let identifier: String
        public let title: String
        public let depth: Int
        /// `<head> → <base>`.
        public let subtitle: String
        public let draft: Bool
        /// The rollup chip; nil = no checks (no chip).
        public let checks: String?

        public init(
            id: String, number: Int, identifier: String, title: String, depth: Int, subtitle: String, draft: Bool, checks: String?
        ) {
            self.id = id
            self.number = number
            self.identifier = identifier
            self.title = title
            self.depth = depth
            self.subtitle = subtitle
            self.draft = draft
            self.checks = checks
        }
    }

    public struct BranchRow: Equatable, Sendable {
        public let name: String
        /// The first 7 characters of the sha.
        public let sha: String
        public let isDefault: Bool
        /// The live PR whose head this branch is, nil = none.
        public let prNumber: Int?

        public init(name: String, sha: String, isDefault: Bool, prNumber: Int?) {
            self.name = name
            self.sha = sha
            self.isDefault = isDefault
            self.prNumber = prNumber
        }
    }

    private static func live(_ pr: Pr) -> Bool { pr.state == "open" || pr.state == "draft" }

    /// A stable sort by number (ties keep their input order, like JS).
    private static func byNumber(_ prs: [Pr], descending: Bool) -> [Pr] {
        prs.enumerated().sorted { a, b in
            if a.element.number != b.element.number {
                return descending ? a.element.number > b.element.number : a.element.number < b.element.number
            }
            return a.offset < b.offset
        }.map(\.element)
    }

    /// Code-point order (Rust's `str` order).
    static func codePointLess(_ a: String, _ b: String) -> Bool {
        a.unicodeScalars.map(\.value).lexicographicallyPrecedes(b.unicodeScalars.map(\.value))
    }

    /// The live PRs as a tree: a PR's parent is the live PR whose head is its
    /// base (lowest number when two share a head). Roots newest first;
    /// children oldest first, depth-first; a loop starts at its newest member.
    public static func prTree(_ prs: [Pr]) -> [PrRow] {
        let live = prs.filter(live)
        var byHead: [String: Pr] = [:]
        for pr in byNumber(live, descending: false) where byHead[pr.head] == nil {
            byHead[pr.head] = pr
        }
        var children: [String: [Pr]] = [:]
        var roots: [Pr] = []
        for pr in live {
            if let parent = byHead[pr.base], parent.id != pr.id {
                children[parent.id, default: []].append(pr)
            } else {
                roots.append(pr)
            }
        }
        var rows: [PrRow] = []
        var seen = Set<String>()
        func visit(_ pr: Pr, _ depth: Int) {
            guard seen.insert(pr.id).inserted else { return }
            rows.append(PrRow(
                id: pr.id,
                number: pr.number,
                identifier: "#\(pr.number)",
                title: pr.title ?? "",
                depth: depth,
                subtitle: "\(pr.head) → \(pr.base)",
                draft: pr.state == "draft",
                checks: pr.checksState == "none" ? nil : pr.checksState
            ))
            for child in byNumber(children[pr.id] ?? [], descending: false) {
                visit(child, depth + 1)
            }
        }
        for root in byNumber(roots, descending: true) { visit(root, 0) }
        // A loop of live PRs (no root): its newest member starts it at depth 0.
        for pr in byNumber(live, descending: true) { visit(pr, 0) }
        return rows
    }

    /// #EXP-2742 (`focusCases`): the Pull requests tab with a PR link's
    /// focus: the live tree, plus the focused PR's row last when it is
    /// merged or closed; `focus` = its row's index (nil = none).
    public static func prFocus(_ prs: [Pr], focus: Int?) -> (rows: [PrRow], focus: Int?) {
        var rows = prTree(prs)
        if let focus, let target = prs.first(where: { $0.number == focus }), !live(target) {
            rows.append(PrRow(
                id: target.id,
                number: target.number,
                identifier: "#\(target.number)",
                title: target.title ?? "",
                depth: 0,
                subtitle: "\(target.head) → \(target.base)",
                draft: false,
                checks: target.checksState == "none" ? nil : target.checksState
            ))
        }
        return (rows, focus.flatMap { focus in rows.firstIndex { $0.number == focus } })
    }

    /// The default branch first, then by name (code points).
    public static func branches(_ branches: [(name: String, sha: String)], defaultBranch: String, prs: [Pr]) -> [BranchRow] {
        let sorted = branches.enumerated().sorted { a, b in
            let x = a.element.name, y = b.element.name
            if x == defaultBranch || y == defaultBranch {
                if x == defaultBranch && y != defaultBranch { return true }
                if y == defaultBranch && x != defaultBranch { return false }
                return a.offset < b.offset
            }
            if x != y { return codePointLess(x, y) }
            return a.offset < b.offset
        }.map(\.element)
        return sorted.map { branch in
            BranchRow(
                name: branch.name,
                sha: String(branch.sha.prefix(7)),
                isDefault: branch.name == defaultBranch,
                prNumber: byNumber(prs.filter { live($0) && $0.head == branch.name }, descending: false).first?.number
            )
        }
    }

    /// A repo row's checks chip over its live PRs: failure (any) · pending
    /// (any) · success (all of the ones with checks) · nil = none has checks.
    public static func checksRollup(_ prs: [Pr]) -> String? {
        let states = prs.filter { live($0) && $0.checksState != "none" }.map(\.checksState)
        if states.isEmpty { return nil }
        if states.contains("failure") { return "failure" }
        if states.contains("pending") { return "pending" }
        return "success"
    }

    /// The tab a route's `tab` param opens: a known tab, else Code, except
    /// Pull requests when the repository has no commit (#EXP-2227;
    /// `hasCommits` nil = not known yet).
    public static func tab(_ param: String?, hasCommits: Bool? = nil) -> Tab {
        if let tab = param.flatMap(Tab.init(rawValue:)) { return tab }
        return hasCommits == false ? .pulls : .code
    }

    // MARK: - Links (#EXP-2738, #EXP-2742)

    /// #EXP-2742 (app-link.json): what a link opens the repo page on: a PR
    /// on Pull requests (scrolled into view, highlighted), the Code tab on a
    /// branch, the Commits tab from a commit.
    public enum Focus: Hashable, Sendable {
        case pull(Int)
        case branch(String)
        case commit(String)

        /// The tab it opens.
        public var tab: Tab {
            switch self {
            case .pull: .pulls
            case .branch: .code
            case .commit: .commits
            }
        }
    }

    /// A synced repository as a link names it.
    public struct LinkRepo: Equatable, Sendable {
        public let id: String?
        public let slug: String
        public let fullName: String
        public let provider: String

        public init(id: String? = nil, slug: String, fullName: String, provider: String) {
            self.id = id
            self.slug = slug
            self.fullName = fullName
            self.provider = provider
        }
    }

    /// #EXP-2738 (`pullLinkCases`): the repository a PR link
    /// (`/t/<team>/repos/<name>/pulls/<n>`, built from the hosted FULL NAME)
    /// names: the team's hosted repo whose full name is `<team>/<name>`, else
    /// its ONE hosted repo whose full name ends in `/<name>` (a renamed
    /// team), else the repo whose slug is `<name>`; nil = none.
    public static func pullLinkRepo(_ repos: [LinkRepo], teamSlug: String, name: String) -> LinkRepo? {
        let hosted = repos.filter { $0.provider == "ecode" }
        if let exact = hosted.first(where: { $0.fullName == "\(teamSlug)/\(name)" }) { return exact }
        let tail = hosted.filter { $0.fullName.split(separator: "/", omittingEmptySubsequences: false).last.map(String.init) == name }
        if tail.count == 1 { return tail[0] }
        return repos.first { $0.slug == name }
    }

    /// #EXP-2742 (inline-refs.json): the repository a repo, branch or commit
    /// link names: the slug first (the route key), else `pullLinkRepo`.
    public static func repoLinkRepo(_ repos: [LinkRepo], teamSlug: String, name: String) -> LinkRepo? {
        repos.first { $0.slug == name } ?? pullLinkRepo(repos, teamSlug: teamSlug, name: name)
    }

    // MARK: - Sync (#EXP-2176)

    /// `none` | `mirror` | `import` (RepositoriesApi's `RepoSyncMode`).
    public typealias SyncMode = RepoSyncMode

    /// The modes the Settings tab offers: Off and Mirror to GitHub always,
    /// Import once while the repository has no branch (or already imports).
    public static func syncModes(mode: SyncMode, empty: Bool) -> [SyncMode] {
        empty || mode == .import ? [.none, .mirror, .import] : [.none, .mirror]
    }

    /// A sync URL whose host is not github.com needs the deploy token (GitHub
    /// gets the team's App token per job); no URL, no token.
    public static func syncNeedsToken(_ url: String?) -> Bool {
        let text = (url ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { return false }
        let rest: Substring
        if let range = text.range(of: "://") {
            rest = text[range.upperBound...]
        } else {
            rest = Substring(text)
        }
        let authority = rest.split(separator: "/", maxSplits: 1, omittingEmptySubsequences: false).first ?? ""
        let host = (authority.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false).first ?? "").lowercased()
        return host != "github.com"
    }
}

extension RepoPage.Pr {
    public init(_ entity: PullRequestEntity) {
        self.init(
            id: entity.id,
            number: entity.number,
            title: entity.title,
            head: entity.head,
            base: entity.base,
            state: entity.state,
            checksState: entity.checksState
        )
    }
}
