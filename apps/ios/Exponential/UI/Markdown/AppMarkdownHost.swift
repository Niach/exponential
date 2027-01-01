#if canImport(ExponentialUI)
import ExpCore
import ExpUI
@preconcurrency import ExponentialUI
internal import ExponentialUIPrimitives
import Foundation
import GRDB
import SwiftUI

/// #VAPP-258: the read-only Markdown's host (catalog/host.json `markdown`):
/// one genUI context surface per account × team × chip vocabulary, whose
/// `HostPlugin` answers the painter's hooks:
/// - `textLinks`: THE tokenizer (#EXP-2742, inline-refs.json): `#IDENT`
///   refs that resolve (an issue chip: identifier + title, the status glyph),
///   the known `@email` mentions, and `~/…` / app links to synced sessions,
///   boards, agents, repos, PRs, branches, commits and CI runs (an entity
///   chip, its icon in its tone); any other link plain, the rest text;
/// - `imageSize` / `attachment`: the synced attachment rows (a picture's
///   size, a one-link paragraph's video / audio / file);
/// - `mediaRequest`: an attachment on the account's own instance with its
///   bearer (`AttachmentMediaAuth`), anything else anonymous;
/// - `onImagePress`: the pressed picture's text opens THE picture viewer;
/// - `openUrl`: an issue chip opens the issue, a mention is inert, the rest
///   goes to THE link opener (#EXP-1674);
/// - `icon`: the app's registry (a status glyph in its colour).
@MainActor
final class AppMarkdownHost: HostPlugin {
    let model: SurfaceModel
    private let baseURL: URL?
    private let accountId: String
    private let teamId: String?
    /// #EXP-2079: the chat's teams (`AgentIssueRefContext.scope`); `teamId`
    /// = the first, a team-less link's team.
    private let scope: IssueRefLookup.Scope?
    private let bareRefs: Bool
    private let origin: String?
    private weak var deps: AppDependencies?
    /// The latest context's (a screen rebuilds its context every pass).
    private var onOpenIssue: ((String) -> Void)?
    private var members: [String: String] = [:]
    /// #EXP-2742 styleguide capture only (`AgentMarkdownContext.specimenWorld`).
    private var specimen: (team: String, world: InlineRefs.World)?
    /// What the chips baked into a parse depend on (the members).
    private(set) var revision = ""

    /// EXP-1280 (plan-card.json `card`): the plan card's inline picture =
    /// `pictureRadius` corners + a `pictureStroke` hairline in the theme's
    /// border colour, as the `Markdown/image` part of a theme over the app's.
    static let planCardThemeJSON = """
    {"$schema": "https://ui.exponential.at/schemas/theme/v1.json", "id": "exponential-plan-card", "name": "Plan card", "extends": "exponential",
     "recipes": {"Markdown": {"image": [{"style": {"borderRadius": \(PlanCard.Card.pictureRadius), "borderWidth": \(PlanCard.Card.pictureStroke), "borderColor": "$color.border"}}]}}}
    """

    private static func theme(planCard: Bool) -> ThemeHandle? {
        let json = planCard ? planCardThemeJSON : nil
        guard let json else { return ThemeHandle.builtin("exponential") }
        return ThemeHandle.loadOrDefault(json: json) { issues in
            assertionFailure("markdown theme: \(issues.map { "\($0.path) \($0.message)" })")
        }
    }

    private init(context: AgentMarkdownContext?, deps: AppDependencies?, planCard: Bool) throws {
        baseURL = context?.baseURL
        accountId = context?.accountId ?? ""
        teamId = context?.issueRefs?.teamId
        scope = context?.issueRefs?.scope
        bareRefs = context?.issueRefs?.bareRefs ?? false
        self.deps = deps
        let base = baseURL?.absoluteString
        origin = base.map { $0.hasSuffix("/") ? String($0.dropLast()) : $0 }
        model = try SurfaceModel(
            id: "app-markdown-\(Self.hosts.count)",
            options: SurfaceOptions(theme: Self.theme(planCard: planCard), mode: .app),
            host: nil
        )
        model.host = self
    }

    // MARK: - The shared hosts

    private static var hosts: [String: AppMarkdownHost] = [:]

    /// The host of `context` (nil = none could be made: no theme core).
    static func host(
        _ context: AgentMarkdownContext?, deps: AppDependencies?, planCard: Bool = false
    ) -> AppMarkdownHost? {
        let refs = context?.issueRefs
        let key = [
            context?.accountId ?? "", context?.baseURL?.absoluteString ?? "",
            refs?.scope.cacheKey ?? "-", refs.map { $0.bareRefs ? "bare" : "hash" } ?? "-", planCard ? "plan" : "-",
            context?.specimenWorld?.team ?? "-",
        ].joined(separator: "|")
        let host: AppMarkdownHost
        if let hit = hosts[key] {
            host = hit
        } else {
            guard let made = try? AppMarkdownHost(context: context, deps: deps, planCard: planCard) else { return nil }
            if hosts.count > 32 { hosts.removeAll(keepingCapacity: true) }
            hosts[key] = made
            host = made
        }
        host.adopt(context, deps: deps)
        return host
    }

    /// The hosts outlive the texts that draw them: a light/dark switch
    /// (`AppNavigator`) reaches each one.
    static func setMode(_ mode: Mode) {
        for host in hosts.values where host.model.mode != mode { host.model.setMode(mode) }
    }

    private func adopt(_ context: AgentMarkdownContext?, deps: AppDependencies?) {
        if let deps { self.deps = deps }
        onOpenIssue = context?.issueRefs?.onOpen
        specimen = context?.specimenWorld
        let key = ChatMentionMembers.fingerprint((context?.issueRefs?.mentionMembers ?? []).sorted { $0.email < $1.email })
        if key != revision {
            revision = key
            var map: [String: String] = [:]
            for m in context?.issueRefs?.mentionMembers ?? [] { map[m.email.lowercased()] = m.name }
            members = map
        }
    }

    // MARK: - The source

    /// Each link's label by destination (an attachment's name).
    private var labels: [String: String] = [:]
    private var prepared: [String: String] = [:]
    private var preparedTick = 0
    /// The pictures' press handlers by raw src (the latest text showing it).
    private var pictureHandlers: [String: (String) -> Void] = [:]

    private static let link = try! NSRegularExpression(pattern: #"(?<!!)\[((?:\\.|[^\\\]])*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)"#)
    private static let image = try! NSRegularExpression(pattern: #"!\[[^\]]*\]\(([^)\s]+)"#)
    private static let urlStops = Set(" \t<>()[]`\"'")
    private static let urlTrailing = Set(".,;:!?*_~")

    /// The text handed to the painter: #EXP-2742 (inline-refs.json
    /// `proseCases`) every bare app URL that chips as its `~/` shorthand (the
    /// text links then chip it) and, with `autolink`, every other bare
    /// `http(s)://` url outside code written as a link.
    func prepare(_ raw: String, autolink: Bool) -> String {
        // A store answer landed: the chips baked into a text may differ.
        if preparedTick != StoreMemoLoads.shared.tick {
            preparedTick = StoreMemoLoads.shared.tick
            prepared.removeAll(keepingCapacity: true)
        }
        let memoKey = "\(autolink ? 1 : 0)\(raw)"
        if let hit = prepared[memoKey] { return hit }
        // A plan may still reference an upload:<label> if the agent skipped
        // its curl. Keep that failure visible in card markdown.
        let marked = raw.contains("](upload:") ? PlanCard.renderableMarkdown(raw) : raw
        let markdown = origin.map { InlineRefs.appUrls(marked, origin: $0, team: teamSlug, world: world) } ?? marked
        let ns = markdown as NSString
        for m in Self.link.matches(in: markdown, range: NSRange(location: 0, length: ns.length)) {
            let href = ns.substring(with: m.range(at: 2))
            if labels[href] == nil { labels[href] = Self.unescape(ns.substring(with: m.range(at: 1))) }
        }
        let lowered = markdown.lowercased()
        var out = markdown
        if autolink && (lowered.contains("http://") || lowered.contains("https://")) {
            var fence: String?
            out = markdown.components(separatedBy: "\n").map { line -> String in
                if let mark = Self.fenceMark(line) {
                    if fence == nil { fence = mark } else if fence == mark { fence = nil }
                    return line
                }
                return fence == nil ? Self.linkUrls(line) : line
            }.joined(separator: "\n")
        }
        if prepared.count > 400 { prepared.removeAll(keepingCapacity: true) }
        prepared[memoKey] = out
        return out
    }

    private static func fenceMark(_ line: String) -> String? {
        let rest = line.drop { $0 == " " }
        guard line.count - rest.count <= 3 else { return nil }
        return rest.hasPrefix("```") || rest.hasPrefix("~~~") ? String(rest.prefix(3)) : nil
    }

    /// One line outside a fence: code spans and links kept, bare urls linked.
    private static func linkUrls(_ line: String) -> String {
        let chars = Array(line)
        var out = ""
        var at = 0
        while at < chars.count {
            let ch = chars[at]
            if ch == "`" {
                var run = at
                while run < chars.count, chars[run] == "`" { run += 1 }
                let fence = String(chars[at..<run])
                let rest = String(chars[run...])
                let end: Int
                if let close = rest.range(of: fence) {
                    end = run + rest.distance(from: rest.startIndex, to: close.lowerBound) + fence.count
                } else {
                    end = run
                }
                out += String(chars[at..<end])
                at = end
                continue
            }
            if ch == "[", at == 0 || chars[at - 1] != "!" {
                let rest = String(chars[at...])
                let ns = rest as NSString
                if let m = link.firstMatch(in: rest, options: .anchored, range: NSRange(location: 0, length: ns.length)) {
                    let whole = ns.substring(with: m.range)
                    out += whole
                    at += whole.count
                    continue
                }
            }
            if startsURL(chars, at) {
                let prev: Character? = at > 0 ? chars[at - 1] : nil
                let glued = prev.map { $0.isLetter || $0.isNumber || $0 == "_" || $0 == "[" || $0 == "<" || $0 == "(" } ?? false
                if !glued {
                    var end = at
                    while end < chars.count, !urlStops.contains(chars[end]) { end += 1 }
                    while end > at, urlTrailing.contains(chars[end - 1]) { end -= 1 }
                    let url = String(chars[at..<end])
                    if url.count > "https://".count {
                        let label = url.replacingOccurrences(of: "[", with: "\\[").replacingOccurrences(of: "]", with: "\\]")
                        out += "[\(label)](\(url))"
                        at = end
                        continue
                    }
                }
            }
            out.append(ch)
            at += 1
        }
        return out
    }

    private static func startsURL(_ chars: [Character], _ at: Int) -> Bool {
        for scheme in ["http://", "https://"] where at + scheme.count <= chars.count {
            if String(chars[at..<(at + scheme.count)]).lowercased() == scheme { return true }
        }
        return false
    }

    private static func unescape(_ label: String) -> String {
        guard label.contains("\\") else { return label }
        var out = ""
        var escaped = false
        for c in label {
            if escaped { out.append(c); escaped = false } else if c == "\\" { escaped = true } else { out.append(c) }
        }
        return out
    }

    // MARK: - The world (#EXP-2742)

    /// The surface's team slug (`~/` expands against it). #PERF-5: memory
    /// only, a miss loads off main and re-renders.
    private var teamSlug: String? {
        if let specimen { return specimen.team }
        return deps.flatMap { LinkOpener.teamSlug(teamId: teamId, accountId: accountId, deps: $0) }
    }

    /// The rows of one read, every column as text (NULL = ""), for the
    /// chips (#PERF-5: never a blocking read; nil = not loaded or none).
    private func rows(_ sql: String, _ arguments: [String]) -> [[String]]? {
        guard let deps else { return nil }
        let db = deps.db
        let accountId = accountId
        let rows = Self.reads.peek(Read(accountId: accountId, sql: sql, arguments: arguments)) {
            guard let pool = try? db.pool(forAccountId: accountId) else { return nil }
            return (try? await pool.read { db in
                try Row.fetchAll(db, sql: sql, arguments: StatementArguments(arguments)).map { row in
                    (0..<row.count).map { String.fromDatabaseValue(row[$0] as DatabaseValue) ?? "" }
                }
            }) ?? nil
        }
        return rows.flatMap { $0.isEmpty ? nil : $0 }
    }

    private func cell(_ sql: String, _ arguments: [String]) -> String? { rows(sql, arguments)?.first?.first }

    private struct Read: Hashable, Sendable {
        let accountId: String
        let sql: String
        let arguments: [String]
    }

    private static let reads = StoreMemo<Read, [[String]]>()

    /// What the viewer has SYNCED (inline-refs.json `world`): issues in the
    /// chat's scope, the members, and the surface team's sessions, boards,
    /// agents, repositories, PRs and CI runs.
    private var world: InlineRefs.World {
        if let specimen { return specimen.world }
        var world = InlineRefs.World()
        let members = members
        world.member = { members[$0] }
        guard let deps else { return world }
        let db = deps.db
        let accountId = accountId
        if let scope {
            world.issue = { identifier in
                IssueRefChipCache.chip(identifier, scope: scope, db: db, accountId: accountId).map { (identifier: $0.identifier, title: $0.title) }
            }
        }
        guard let teamId else { return world }
        world.session = { [unowned self] id in
            cell(#"SELECT COALESCE("title", '') FROM "sessions" WHERE "team_id" = ? AND "id" = ? LIMIT 1"#, [teamId, id])
        }
        world.board = { [unowned self] slug in
            cell(#"SELECT "name" FROM "boards" WHERE "team_id" = ? AND "slug" = ? LIMIT 1"#, [teamId, slug])
        }
        world.agent = { [unowned self] id in
            cell(#"SELECT "name" FROM "agents" WHERE "team_id" = ? AND "id" = ? LIMIT 1"#, [teamId, id])
        }
        world.repos = { [unowned self] in
            (rows(#"SELECT "id", "slug", "full_name", "provider" FROM "repositories" WHERE "team_id" = ?"#, [teamId]) ?? []).compactMap { row in
                row.count == 4 ? RepoPage.LinkRepo(id: row[0], slug: row[1], fullName: row[2], provider: row[3]) : nil
            }
        }
        world.pull = { [unowned self] repo, number in
            guard let id = repo.id, let row = rows(
                #"SELECT COALESCE("title", ''), "state" FROM "pull_requests" WHERE "repository_id" = ? AND "number" = ? LIMIT 1"#,
                [id, String(number)]
            )?.first, row.count == 2 else { return nil }
            return InlineRefs.Pull(title: row[0], state: row[1])
        }
        world.ciRun = { [unowned self] id in
            guard let row = rows(
                #"SELECT "name", CAST("number" AS TEXT), "state", COALESCE("conclusion", '') FROM "ci_runs" WHERE "team_id" = ? AND "id" = ? LIMIT 1"#,
                [teamId, id]
            )?.first, row.count == 4 else { return nil }
            let jobs = (rows(#"SELECT "status", COALESCE("conclusion", '') FROM "ci_jobs" WHERE "run_id" = ?"#, [id]) ?? [])
                .compactMap { $0.count == 2 ? (status: $0[0], conclusion: $0[1].isEmpty ? nil : $0[1]) : nil }
            let status = CiRun.runStatus(state: row[2], jobs: jobs, conclusion: row[3].isEmpty ? nil : row[3]).status
            return InlineRefs.CiRunRef(name: row[0], number: Int(row[1]) ?? 0, status: status)
        }
        world.ciJob = { [unowned self] id in
            guard let row = rows(
                #"SELECT "run_id", "check", "status", COALESCE("conclusion", '') FROM "ci_jobs" WHERE "team_id" = ? AND "id" = ? LIMIT 1"#,
                [teamId, id]
            )?.first, row.count == 4 else { return nil }
            return InlineRefs.CiJobRef(
                runId: row[0], name: row[1], status: CiRun.jobStatus(status: row[2], conclusion: row[3].isEmpty ? nil : row[3])
            )
        }
        return world
    }

    /// The pictures of `source` open through `open` (the raw src).
    func registerPictures(in source: String, open: @escaping (String) -> Void) {
        let ns = source as NSString
        for m in Self.image.matches(in: source, range: NSRange(location: 0, length: ns.length)) {
            pictureHandlers[ns.substring(with: m.range(at: 1))] = open
        }
    }

    // MARK: - HostPlugin

    private static let issueScheme = "exp-issue:"
    private static let mentionScheme = "exp-mention:"
    private static let statusIcon = "issue-status:"


    /// A chip icon in its tone (inline-refs.json `kinds.tones`).
    private static let toneIcon = "tone:"

    /// #EXP-2742: THE tokenizer's render of a text run (inline-refs.json
    /// `chipCases`): an issue chip opens its issue, a mention is inert, every
    /// other chip and plain link opens through THE link opener.
    func textLinks(_ piece: String) -> [TextLinkSegment]? {
        let shown = InlineRefs.chipSegments(piece, origin: origin ?? "", team: teamSlug, bare: bareRefs, world: world)
        guard shown.contains(where: { if case .text = $0 { false } else { true } }) else { return nil }
        return shown.map { segment in
            switch segment {
            case let .text(text):
                return TextLinkSegment(text: text)
            case let .link(text, href):
                return TextLinkSegment(text: text, href: href)
            case let .chip(text, href, chip):
                switch chip.kind {
                case .issue:
                    let identifier = chip.ident ?? chip.label
                    let label = chip.ident == nil ? chip.label : IssueRefs.chipTitle(chip.label)
                    return TextLinkSegment(text: text, href: Self.issueScheme + identifier, chip: TextLinkChip(
                        kind: "issue", label: label, icon: Self.statusIcon + identifier, ident: chip.ident
                    ))
                case .mention:
                    return TextLinkSegment(text: text, href: Self.mentionScheme + text.dropFirst(), chip: TextLinkChip(kind: "mention", label: chip.label))
                default:
                    let icon = chip.icon.map { icon in chip.tone.map { "\(Self.toneIcon)\($0.rawValue):\(icon)" } ?? icon }
                    return TextLinkSegment(text: text, href: href, chip: TextLinkChip(kind: "entity", label: chip.label, icon: icon, ident: chip.ident))
                }
            }
        }
    }

    private static func toneColor(_ tone: InlineRefs.Tone) -> Color {
        switch tone {
        case .green: DesignTokens.Semantic.green
        case .violet: DesignTokens.Avatar.violet
        case .red: DesignTokens.Semantic.red
        case .blue: DesignTokens.Semantic.blue
        case .muted: .ink(TextOpacity.tertiary)
        }
    }

    func icon(_ name: String, size: CGFloat) -> AnyView? {
        if name.hasPrefix(Self.statusIcon), specimen != nil {
            return AnyView(AppIcon(AppIcons.conceptOrName("status-in-progress") ?? "circle-dot", size: size).foregroundStyle(DesignTokens.Semantic.yellow))
        }
        if name.hasPrefix(Self.statusIcon) {
            guard let scope, let deps,
                  let status = IssueRefChipCache.chip(String(name.dropFirst(Self.statusIcon.count)), scope: scope, db: deps.db, accountId: accountId)?.status
            else { return nil }
            return AnyView(AppIcon(status.iconName, size: size).foregroundStyle(status.color))
        }
        if name.hasPrefix(Self.toneIcon) {
            let rest = name.dropFirst(Self.toneIcon.count)
            guard let colon = rest.firstIndex(of: ":"), let tone = InlineRefs.Tone(rawValue: String(rest[..<colon])),
                  let resolved = AppIcons.conceptOrName(String(rest[rest.index(after: colon)...])) else { return nil }
            return AnyView(AppIcon(resolved, size: size).foregroundStyle(Self.toneColor(tone)))
        }
        guard let resolved = AppIcons.conceptOrName(name) else { return nil }
        return AnyView(AppIcon(resolved, size: size))
    }

    private func attachmentInfo(_ src: String) -> AttachmentMediaInfo? {
        guard let deps, let id = AttachmentLinks.attachmentId(fromUrl: src, baseURL: baseURL) else { return nil }
        return AttachmentInfoCache.peek(id, db: deps.db, accountId: accountId)
    }

    func imageSize(_ src: String) -> CGSize? {
        guard let info = attachmentInfo(src), let w = info.width, let h = info.height, w > 0, h > 0 else {
            return SealedPictures.size(src, baseURL: baseURL)
        }
        return CGSize(width: w, height: h)
    }

    func attachment(_ href: String) -> MarkdownAttachmentInfo? {
        // #EXP-2969: an encrypted file is THE file row; `openUrl` opens it.
        let info = SealedFileRef.of(href, baseURL: baseURL) == nil ? attachmentInfo(href) : nil
        guard info != nil || SealedFileRef.of(href, baseURL: baseURL) != nil else { return nil }
        let kind = info?.isVideo == true ? "video" : info?.isAudio == true ? "audio" : "file"
        let label = labels[href]?.trimmingCharacters(in: .whitespaces) ?? ""
        let name = label.isEmpty ? (href.split(separator: "/").last.map(String.init) ?? href) : label
        return MarkdownAttachmentInfo(kind: kind, name: name)
    }

    var onImagePress: (@MainActor (String) -> Void)? {
        { [weak self] src in self?.pictureHandlers[src]?(src) }
    }

    var urlPolicy: UrlPolicy? {
        let linkBase = specimen.map { AppLink.expandTeamLink("~/", team: $0.team) }
            ?? deps.flatMap { LinkOpener.linkBase(teamId: teamId, accountId: accountId, deps: $0) }
        return UrlPolicy(
            schemes: ["https", "http", "mailto", "tel", "exp-issue", "exp-mention"],
            allowPrivate: baseURL?.host.map { [$0] }, baseUrl: origin, linkBase: linkBase
        )
    }

    var mediaOptions: MediaOptions? {
        let schemes = ["https"] + (baseURL?.scheme == "http" ? ["http"] : []) + ["data", SealedPictures.scheme]
        return MediaOptions(baseUrl: origin, schemes: schemes, allowPrivate: baseURL?.host.map { [$0] })
    }

    /// Styleguide captures only: a specimen attachment paints its sample
    /// (`SpecimenPicture`) as a data url, never fetching.
    private static var specimens: [String: URLRequest] = [:]

    private static func specimen(_ src: String) -> URLRequest? {
        guard UITestingStyleguide.requested != nil else { return nil }
        if let hit = specimens[src] { return hit }
        guard let png = SpecimenPicture.image(src)?.pngData(),
              let url = URL(string: "data:image/png;base64,\(png.base64EncodedString())") else { return nil }
        let request = URLRequest(url: url)
        specimens[src] = request
        return request
    }

    /// #EXP-1949 (image-actions.json `imageSource`): another website's
    /// picture is a link, never fetched; any other refused source its alt.
    func imageSource(_ src: String, alt: String) -> ImageSource? {
        if Self.specimen(src) != nil { return .load }
        return ImageSource(ImageActions.imageSource(src, alt: alt, origin: origin ?? ""))
    }

    /// #EXP-1949: Copy image + Share on every rendered picture.
    var hasImageMenu: Bool { true }

    func imageMenu(_ target: ImageTarget, onTap: (() -> Void)?, content: AnyView) -> AnyView {
        let sealed = SealedFileRef.of(target.src, baseURL: baseURL) != nil
        return AnyView(content.imageActionsMenu(onTap: onTap, original: { ImageOriginal(data: try await target.bytes(), sealed: sealed) }))
    }

    /// image-actions.json `unavailableCases`: THE picture tile in its box.
    func imageFailed(_ src: String, alt: String) -> AnyView? {
        AnyView(PictureTile(text: ImageActions.unavailableText(alt)))
    }

    func mediaRequest(_ src: String) -> URLRequest? {
        if let specimen = Self.specimen(src) { return specimen }
        // #EXP-1949: only our attachments, data images and local sources load.
        guard ImageActions.imageSourceAllowed(src, origin: origin ?? "") else { return nil }
        // #EXP-2969: an encrypted picture comes from `appFile`.
        if SealedFileRef.of(src, baseURL: baseURL) != nil {
            return SealedPictures.request(src, baseURL: baseURL, accountId: accountId)
        }
        guard AttachmentLinks.attachmentId(fromUrl: src, baseURL: baseURL) != nil else {
            return policyMediaRequest(src, options: mediaOptions)
        }
        let token = deps?.auth.accounts.first(where: { $0.id == accountId })?.token
        guard let resolved = AttachmentMediaAuth.request(for: src, instanceBaseURL: baseURL, token: token) else { return nil }
        var request = URLRequest(url: resolved.url)
        for (k, v) in resolved.headers { request.setValue(v, forHTTPHeaderField: k) }
        return request
    }

    var appFile: AppFileLoader? { SealedPictures.loader(accountId: accountId) }

    func openUrl(_ url: String) {
        if url.hasPrefix(Self.issueScheme) {
            let identifier = String(url.dropFirst(Self.issueScheme.count))
            guard let onOpenIssue, let scope, let deps,
                  let chip = IssueRefChipCache.chip(identifier, scope: scope, db: deps.db, accountId: accountId)
            else { return }
            onOpenIssue(chip.issueId)
            return
        }
        if url.hasPrefix(Self.mentionScheme) { return }
        guard let tapped = URL(string: url) else { return }
        guard let deps else {
            UIApplication.shared.open(tapped)
            return
        }
        let handler = LinkOpener.surfaceHandler(accountId: accountId.isEmpty ? nil : accountId, baseURL: baseURL, teamId: teamId, deps: deps)
        if let action = handler(tapped) { action() } else { UIApplication.shared.open(tapped) }
    }
}
extension ImageSource {
    /// #EXP-1949: ExpCore's answer (`ImageActions.Source`) as the SDK's.
    init(_ source: ImageActions.Source) {
        switch source {
        case .load: self = .load
        case let .link(href, text): self = .link(href: href, text: text)
        case let .text(text): self = .text(text)
        }
    }
}
#endif
