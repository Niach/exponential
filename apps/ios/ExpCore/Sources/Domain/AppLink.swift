import Foundation

/// EXP-1188 — what a tapped markdown link in agent prose (narration, Guide,
/// chat) opens. Locked ×4 against `packages/domain-contract/fixtures/app-link.json`
/// (web `lib/app-link.ts`, desktop `domain::app_link`, Android `domain/AppLink.kt`);
/// the fixture's description is the rule. Hand-parsed on purpose: `URL` and
/// `URLComponents` normalise, reject and percent-encode differently from the
/// other three clients, and the point is ONE answer.
public enum AppLink: Equatable, Sendable {
    case issue(teamSlug: String, boardSlug: String, identifier: String)
    /// #EXP-1674: an issue by identifier alone (`/t/<team>/issues/<identifier>`).
    case issueRef(teamSlug: String, identifier: String)
    case board(teamSlug: String, boardSlug: String)
    case session(teamSlug: String, sessionId: String)
    case plan(teamSlug: String, sessionId: String, messageId: String)
    /// The chats list.
    case chats(teamSlug: String)
    case agent(teamSlug: String, agentId: String)
    /// The team's agent page (`/t/<team>/agent`).
    case agentHome(teamSlug: String)
    case inbox(teamSlug: String)
    case devices(teamSlug: String)
    /// `section` = the segment, "" for the Settings root.
    case settings(teamSlug: String, section: String)
    /// The app's first screen in THE RUN VIEW (apps.json).
    case appHome(teamSlug: String, appSlug: String)
    /// VAPP-218: one screen of a team app (`/t/<team>/apps/<app>/<screen>`),
    /// its query = the screen's params: THE RUN VIEW showing that screen.
    case appScreen(teamSlug: String, appSlug: String, screen: String, params: [String: String])
    /// #EXP-2742: THE repo page (`/t/<team>/repos/<repo>`), `tab` = the
    /// query's `tab` (nil = absent or empty). `repo` = the segment as
    /// written (a slug or a hosted full-name segment, `RepoPage.repoLinkRepo`).
    case repo(teamSlug: String, repo: String, tab: String?)
    /// #EXP-2742: a PR on the repo page's Pull requests tab.
    case pull(teamSlug: String, repo: String, number: Int)
    /// #EXP-2742: the Code tab on a branch (`tree/<ref…>`).
    case branch(teamSlug: String, repo: String, ref: String)
    /// #EXP-2742: the Commits tab from a commit (7 to 64 hex characters).
    case commit(teamSlug: String, repo: String, sha: String)
    /// #EXP-2742: THE CI run page, `jobId` = the query's `job`.
    case ciRun(teamSlug: String, runId: String, jobId: String?)
    /// #EXP-3001: the team's design systems (`/t/<team>/design-systems`).
    case designSystems(teamSlug: String)
    /// #EXP-3001: one design system (`/t/<team>/design-systems/<id>`).
    case designSystem(teamSlug: String, designSystemId: String)
    /// Another page on this instance, the path as written (query + hash kept).
    case app(path: String)
    /// Open as given (another origin, `mailto:`).
    case external(url: String)
    /// Nothing to open: placeholder hosts, `javascript:`, `//x`, `#x`, words.
    case ignore

    /// `copy.noAccess` of the fixture: the toast of a link that cannot open.
    public static let noAccessCopy = "Not found or no access"

    /// `team` = the SURFACE'S team slug (of the message, issue or app holding
    /// the link); nil = none, so the `~/` shorthand opens nothing.
    public static func classify(_ href: String, origin: String, team: String? = nil) -> AppLink {
        let trimmed = href.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return .ignore }
        if trimmed.hasPrefix("~") {
            guard let expanded = expandTeamLink(trimmed, team: team) else { return .ignore }
            return inApp(path: expanded)
        }
        if trimmed.hasPrefix("/") {
            if trimmed.hasPrefix("//") { return .ignore }
            return inApp(path: trimmed)
        }
        let lower = trimmed.lowercased()
        if lower.hasPrefix("mailto:") { return .external(url: trimmed) }
        let scheme: String
        if lower.hasPrefix("https://") {
            scheme = "https://"
        } else if lower.hasPrefix("http://") {
            scheme = "http://"
        } else {
            return .ignore
        }
        let rest = trimmed.dropFirst(scheme.count)
        let authorityEnd = rest.firstIndex(where: { $0 == "/" || $0 == "?" || $0 == "#" }) ?? rest.endIndex
        let authority = String(rest[rest.startIndex..<authorityEnd])
        guard isValidAuthority(authority) else { return .ignore }
        let normalizedOrigin = normalized(origin)
        if !normalizedOrigin.isEmpty, (scheme + authority).lowercased() == normalizedOrigin {
            return inApp(path: String(rest[authorityEnd...]))
        }
        return .external(url: trimmed)
    }

    /// #EXP-1674: `~/x` = `/t/<team>/x`, or nil when it cannot be expanded (no
    /// team, not `~/`, `~//`, a `.` or `..` segment even percent-encoded).
    public static func expandTeamLink(_ href: String, team: String?) -> String? {
        guard let team, !team.isEmpty, href.hasPrefix("~/"), !href.hasPrefix("~//") else { return nil }
        let rest = String(href.dropFirst(2))
        let pathOnly = rest.prefix(while: { $0 != "?" && $0 != "#" })
        let hasDotSegment = pathOnly.split(separator: "/", omittingEmptySubsequences: false).contains { segment in
            let value = decoded(String(segment))
            return value == "." || value == ".."
        }
        if hasDotSegment { return nil }
        let encoded = team.addingPercentEncoding(withAllowedCharacters: uriComponentAllowed) ?? team
        return "/t/\(encoded)/\(rest)"
    }

    /// The characters `encodeURIComponent` leaves alone.
    private static let uriComponentAllowed = CharacterSet(
        charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.!~*'()"
    )

    /// #EXP-1674: what a chat card's link may open (plan-card.json
    /// `linkCases`): in-app, or https out.
    public static func cardLinkOpens(_ href: String, origin: String, team: String?) -> Bool {
        switch classify(href, origin: origin, team: team) {
        case .ignore: return false
        case let .external(url): return url.lowercased().hasPrefix("https://")
        default: return true
        }
    }

    /// #EXP-1674: what opening a resolved in-app link does, the ONE rule ×4
    /// (`openCases`). Unreadable looks exactly like missing. #EXP-2782: no
    /// active team or account: a readable link opens wherever it lives.
    public static func linkOpenOutcome(member: Bool, found: Bool, webOnly: Bool) -> LinkOpenOutcome {
        if !member { return .noAccess }
        if webOnly { return .browser }
        if !found { return .notFound }
        return .open
    }

    /// #EXP-2282 (app-link.json `sessionTeamCases`): the team a `session` or
    /// `plan` link lands in. A session id is global; the link's team is only
    /// the surface's guess (`~/` = an Assistant chat's first team). `rowTeam`
    /// / `mine` describe the synced row (`rowFound` false = none). Nil = not
    /// found.
    public static func sessionLinkTeam(
        linkTeam: String, rowFound: Bool, rowTeam: String?, mine: Bool, synced: [String]
    ) -> String? {
        guard rowFound else { return nil }
        if rowTeam == linkTeam { return linkTeam }
        if let rowTeam, synced.contains(rowTeam) { return rowTeam }
        return mine ? linkTeam : nil
    }

    /// #EXP-2516 (app-link.json `teamSlugCases`): one team as
    /// `linkTeamId` reads it (Foundation-only, so no `TeamEntity` here).
    public struct SlugTeam: Equatable, Sendable {
        public let id: String
        public let slug: String
        public let previousSlugs: [String]

        public init(id: String, slug: String, previousSlugs: [String] = []) {
            self.id = id
            self.slug = slug
            self.previousSlugs = previousSlugs
        }
    }

    /// #EXP-2516 (app-link.json `teamSlugCases`): the team a link's slug
    /// names. The team holding it now wins; else the first in `teams`' order
    /// that held it before (`previousSlugs`); exact match. Nil = no team.
    public static func linkTeamId(slug: String, teams: [SlugTeam]) -> String? {
        if let current = teams.first(where: { $0.slug == slug }) { return current.id }
        return teams.first(where: { $0.previousSlugs.contains(slug) })?.id
    }

    /// The team an in-app link lands in: its route's, or for an `app` path
    /// the `/t/<team>/…` it is written under. Nil = no team (`/admin`, the
    /// root) or not an in-app link.
    public var teamSlug: String? {
        switch self {
        case let .issue(team, _, _), let .issueRef(team, _), let .board(team, _),
             let .session(team, _), let .plan(team, _, _),
             let .chats(team), let .agent(team, _), let .agentHome(team),
             let .inbox(team), let .devices(team), let .settings(team, _),
             let .appHome(team, _), let .appScreen(team, _, _, _),
             let .repo(team, _, _), let .pull(team, _, _), let .branch(team, _, _),
             let .commit(team, _, _), let .ciRun(team, _, _),
             let .designSystems(team), let .designSystem(team, _):
            return team
        case let .app(path):
            let parts = Self.segments(path)
            return parts.count >= 2 && parts[0] == "t" ? parts[1] : nil
        case .external, .ignore:
            return nil
        }
    }

    /// `[A-Za-z0-9-]` labels joined by `.` (two or more, or `localhost`), an
    /// optional `:port`, no userinfo.
    private static func isValidAuthority(_ authority: String) -> Bool {
        var host = Substring(authority)
        if let colon = authority.firstIndex(of: ":") {
            let port = authority[authority.index(after: colon)...]
            guard !port.isEmpty, port.allSatisfy({ $0.isASCII && $0.isNumber }) else { return false }
            host = authority[authority.startIndex..<colon]
        }
        guard !host.isEmpty else { return false }
        let labels = host.split(separator: ".", omittingEmptySubsequences: false)
        // Two labels at least (or `localhost`): a browser punycodes the
        // placeholder `https://…` into the one-label host `xn--rvg`.
        guard labels.count >= 2 || host.lowercased() == "localhost" else { return false }
        return labels.allSatisfy { label in
            !label.isEmpty && label.unicodeScalars.allSatisfy { scalar in
                (scalar >= "a" && scalar <= "z") || (scalar >= "A" && scalar <= "Z")
                    || (scalar >= "0" && scalar <= "9") || scalar == "-"
            }
        }
    }

    private static func normalized(_ origin: String) -> String {
        var value = origin.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        while value.hasSuffix("/") { value.removeLast() }
        return value
    }

    /// A path's segments: query + hash dropped, empty ones dropped, each
    /// percent-decoded.
    private static func segments(_ path: String) -> [String] {
        path.prefix(while: { $0 != "?" && $0 != "#" })
            .split(separator: "/")
            .map { decoded(String($0)) }
    }

    /// THE ROUTES (`routes`, exact segment counts; anything else stays `app`).
    /// `path` = everything after the authority (may be empty or start at `?`/`#`).
    private static func inApp(path: String) -> AppLink {
        let written = path.hasPrefix("/") ? path : "/" + path
        let parts = segments(written)
        guard parts.count >= 3, parts[0] == "t" else { return .app(path: written) }
        let team = parts[1]
        let count = parts.count
        switch parts[2] {
        case "issues" where count == 4:
            return .issueRef(teamSlug: team, identifier: parts[3])
        case "boards" where count == 6 && parts[4] == "issues":
            return .issue(teamSlug: team, boardSlug: parts[3], identifier: parts[5])
        case "boards" where count == 4:
            return .board(teamSlug: team, boardSlug: parts[3])
        case "sessions" where count == 6 && parts[4] == "plan":
            return .plan(teamSlug: team, sessionId: parts[3], messageId: parts[5])
        case "sessions" where count == 4:
            return .session(teamSlug: team, sessionId: parts[3])
        case "chats" where count == 3:
            return .chats(teamSlug: team)
        case "agents" where count == 4:
            return .agent(teamSlug: team, agentId: parts[3])
        case "agent" where count == 3:
            return .agentHome(teamSlug: team)
        case "inbox" where count == 3:
            return .inbox(teamSlug: team)
        case "devices" where count == 3:
            return .devices(teamSlug: team)
        case "settings" where count == 4 && parts[3] == "devices":
            return .devices(teamSlug: team)
        // #EXP-3001: the design systems' own pages, their old settings links too.
        case "design-systems" where count == 3:
            return .designSystems(teamSlug: team)
        case "design-systems" where count == 4:
            return .designSystem(teamSlug: team, designSystemId: parts[3])
        case "settings" where count == 4 && parts[3] == "design-systems":
            return .designSystems(teamSlug: team)
        case "settings" where count == 5 && parts[3] == "design-systems":
            return .designSystem(teamSlug: team, designSystemId: parts[4])
        case "settings" where count == 4:
            return .settings(teamSlug: team, section: parts[3])
        case "settings" where count == 3:
            return .settings(teamSlug: team, section: "")
        case "apps" where count == 5:
            return .appScreen(teamSlug: team, appSlug: parts[3], screen: parts[4], params: screenQueryParams(written))
        case "apps" where count == 4:
            return .appHome(teamSlug: team, appSlug: parts[3])
        // #EXP-2742 (inline-refs.json): the repo page, its PRs, branches and
        // commits, and the CI run page.
        case "repos" where count == 4:
            return .repo(teamSlug: team, repo: parts[3], tab: queryValue(written, "tab"))
        case "repos" where count == 6 && parts[4] == "pulls" && isPrNumber(parts[5]):
            guard let number = Int(parts[5]) else { return .app(path: written) }
            return .pull(teamSlug: team, repo: parts[3], number: number)
        case "repos" where count >= 6 && parts[4] == "tree":
            return .branch(teamSlug: team, repo: parts[3], ref: parts[5...].joined(separator: "/"))
        case "repos" where count == 6 && parts[4] == "commits" && isSha(parts[5]):
            return .commit(teamSlug: team, repo: parts[3], sha: parts[5])
        case "ci" where count == 4:
            return .ciRun(teamSlug: team, runId: parts[3], jobId: queryValue(written, "job"))
        default:
            return .app(path: written)
        }
    }

    /// VAPP-218: the editor's own query keys, never a screen param
    /// (`Apps.ScreenSpec.reserved` reads this; kept here so AppLink compiles
    /// without `Apps` in the Share Extension).
    public static let reservedScreenKeys = ["tab", "frame"]

    /// VAPP-218: a path's query as screen params (the TS `screenQueryParams`):
    /// from the first `?` to the next `#`, `k=v` pairs split on `&` then the
    /// first `=` (none = the value ''), each side percent-decoded (a bad
    /// escape kept as written, no '+' rewriting), empty keys and the
    /// editor's own (`reservedScreenKeys`) dropped, the last repeat
    /// winning. Split on the UTF-8 bytes: the separators are ASCII, so every
    /// cut falls on a scalar boundary.
    static func screenQueryParams(_ path: String) -> [String: String] {
        let bytes = Array(path.utf8)
        guard let question = bytes.firstIndex(of: UInt8(ascii: "?")) else { return [:] }
        let start = question + 1
        let end = bytes[start...].firstIndex(of: UInt8(ascii: "#")) ?? bytes.endIndex
        var found: [String: String] = [:]
        for pair in bytes[start..<end].split(separator: UInt8(ascii: "&"), omittingEmptySubsequences: false) {
            let equals = pair.firstIndex(of: UInt8(ascii: "="))
            let rawKey = equals.map { pair[pair.startIndex..<$0] } ?? pair
            let key = decoded(String(decoding: rawKey, as: UTF8.self))
            if key.isEmpty || reservedScreenKeys.contains(key) { continue }
            found[key] = equals.map { decoded(String(decoding: pair[pair.index(after: $0)...], as: UTF8.self)) } ?? ""
        }
        return found
    }

    /// ASCII digits not starting with 0.
    private static func isPrNumber(_ text: String) -> Bool {
        guard let first = text.unicodeScalars.first, first != "0" else { return false }
        return text.unicodeScalars.allSatisfy { $0 >= "0" && $0 <= "9" }
    }

    /// 7 to 64 ASCII hex characters.
    private static func isSha(_ text: String) -> Bool {
        let scalars = text.unicodeScalars
        return (7...64).contains(scalars.count) && scalars.allSatisfy {
            ($0 >= "0" && $0 <= "9") || ($0 >= "a" && $0 <= "f") || ($0 >= "A" && $0 <= "F")
        }
    }

    /// #EXP-2742: one query value (`tab`, `job`) read as `screenQueryParams`
    /// reads its pairs, the last repeat winning; nil when absent or empty.
    static func queryValue(_ path: String, _ key: String) -> String? {
        let bytes = Array(path.utf8)
        guard let question = bytes.firstIndex(of: UInt8(ascii: "?")) else { return nil }
        let start = question + 1
        let end = bytes[start...].firstIndex(of: UInt8(ascii: "#")) ?? bytes.endIndex
        var found: String?
        for pair in bytes[start..<end].split(separator: UInt8(ascii: "&"), omittingEmptySubsequences: false) {
            let equals = pair.firstIndex(of: UInt8(ascii: "="))
            let rawKey = equals.map { pair[pair.startIndex..<$0] } ?? pair
            guard decoded(String(decoding: rawKey, as: UTF8.self)) == key else { continue }
            found = equals.map { decoded(String(decoding: pair[pair.index(after: $0)...], as: UTF8.self)) } ?? ""
        }
        return found?.isEmpty == false ? found : nil
    }

    /// `decodeURIComponent`, a bad escape kept as written.
    private static func decoded(_ text: String) -> String {
        text.removingPercentEncoding ?? text
    }
}

/// #EXP-1674: what opening a resolved in-app link does (`AppLink.linkOpenOutcome`).
public enum LinkOpenOutcome: String, Equatable, Sendable {
    case open, noAccess, browser, notFound
}
