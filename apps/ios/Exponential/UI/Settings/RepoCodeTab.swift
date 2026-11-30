import ExpCore
import ExpUI
import ExponentialUI
import GRDB
import QuickLook
import SwiftUI

// #EXP-2227 (fixtures/code-view.json): the repo page's Code and Commits tabs
// on iOS, web `components/repo/repo-code.tsx`. `CodeView` builds the genUI
// trees; this file loads their data (tRPC `repositories.*` code reads),
// keeps the route and maps the events. Phones drill down: a screen whose
// `tabs` is false (a folder, a file, Go to file) is a pushed page titled
// `screen.title` (`RepoCodeScreen`); mode, line and ref changes stay on
// the page. The iPad draws the wide trees inside the repo page.

/// Where a Code tab event goes. `replace` = the same page shows `route`
/// (a mode, a selection, another ref); else a drill-down.
enum RepoCodeNav {
    case open(CodeView.Route, replace: Bool)
    /// The Commits tab on `path` at `ref` (History).
    case history(ref: String, path: String)
    /// The Branches tab (`N branches`, `N tags`).
    case branches
}

/// The repository as the Code tab reads it.
struct RepoCodeRepo: Hashable {
    let id: String
    let fullName: String
    let provider: String

    var view: CodeView.Repo {
        CodeView.Repo(fullName: fullName, cloneUrl: SidebarTree.repositoryCloneUrl(provider: provider, fullName: fullName))
    }
}

/// A repo's refs, read once per repo and kept for the pushed pages.
@MainActor
enum RepoCodeRefs {
    private static var cache: [String: CodeRefs] = [:]

    static func cached(accountId: String, repositoryId: String) -> CodeRefs? {
        cache["\(accountId)/\(repositoryId)"]
    }

    /// The refs (a failed read = none + a toast, like web).
    static func load(deps: AppDependencies, accountId: String, repositoryId: String, toaster: Toaster) async -> CodeRefs {
        do {
            let refs = try await deps.repositoriesApi.codeRefs(accountId: accountId, repositoryId: repositoryId)
            cache["\(accountId)/\(repositoryId)"] = refs
            return refs
        } catch {
            if !(error is CancellationError) {
                toaster.error(FeedbackStates.Errors.title(verb: "load", thing: "the branches"), description: error.trpcUserMessage)
            }
            return CodeRefs(defaultBranch: nil, refs: [], branchCount: 0, tagCount: 0)
        }
    }

    /// The Code tab's root at the default branch.
    static func rootRoute(_ refs: CodeRefs?, fallback: String) -> CodeView.Route {
        CodeView.Route(kind: .tree, ref: refs?.defaultBranch ?? refs?.refs.first?.name ?? fallback)
    }
}

/// #EXP-2236: the ref picker's server search (`code-ref-search`): a blank
/// query = nil (the refs page), else the server's matches; only the latest
/// answer lands.
@MainActor
@Observable
final class RepoRefSearch {
    private(set) var matches: [CodeRef]?
    private var latest = 0

    func search(_ query: String, deps: AppDependencies, accountId: String, repositoryId: String, toaster: Toaster) {
        latest += 1
        let asked = latest
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            matches = nil
            return
        }
        Task {
            do {
                let answer = try await deps.repositoriesApi.codeRefs(accountId: accountId, repositoryId: repositoryId, query: trimmed)
                if asked == latest { matches = answer.refs }
            } catch {
                if asked == latest, !(error is CancellationError) {
                    toaster.error(FeedbackStates.Errors.title(verb: "search", thing: "the branches"), description: error.trpcUserMessage)
                }
            }
        }
    }
}

/// The Code tab's tree for `route`, its data loaded as the route needs it.
struct RepoCodeView: View {
    let repo: RepoCodeRepo
    let refs: CodeRefs?
    let route: CodeView.Route
    let phone: Bool
    var onNav: (RepoCodeNav) -> Void = { _ in }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster

    @State private var trees: [String: CodeTree?] = [:]
    @State private var lasts: [String: CodeLastCommits?] = [:]
    @State private var blobs: [String: CodeBlob?] = [:]
    @State private var blames: [String: CodeBlame?] = [:]
    @State private var fileLists: [String: CodeFiles?] = [:]
    @State private var expanded: [String] = []
    /// Go to file's query: the host ranks the paths (code-goto-search).
    @State private var query = ""
    /// Reads under way (a key re-asked meanwhile is not read twice).
    @State private var inflight: Set<String> = []
    @State private var preview: URL?
    @State private var now = Date()
    @State private var refSearch = RepoRefSearch()

    /// What the route reads, each keyed by ref and path (nil = not read).
    private struct Keys: Hashable {
        var folder: String?
        var lastCommits: String?
        var readme: String?
        var blob: String?
        var blame: String?
        var files: String?
    }

    private var at: String { "\(repo.id)@\(route.ref)" }
    private var isFile: Bool { route.kind == .blob || route.kind == .blame }
    private var folderPath: String { route.kind == .tree ? route.path : isFile ? CodeView.parentPath(route.path) : "" }
    /// #EXP-2236: the reads start once the ref is known, beside the refs
    /// page (not after it); an empty repo (no refs) reads nothing.
    private var refsReady: Bool { !route.ref.isEmpty && (refs.map { !$0.refs.isEmpty } ?? true) }

    private var readmePath: String? {
        guard let key = keys(readme: nil).folder, case let tree?? = trees[key] else { return nil }
        return tree.entries.first { $0.kind == "file" && $0.name.lowercased() == "readme.md" }?.path
    }

    private func keys(readme: String?) -> Keys {
        guard refsReady else { return Keys() }
        let wantsFiles = route.kind == .find || (!phone && !route.path.isEmpty)
        return Keys(
            folder: route.kind == .tree ? "\(at):\(route.path)" : nil,
            lastCommits: route.kind != .find ? "\(at):\(folderPath)" : nil,
            readme: readme.map { "\(at):\($0)" },
            blob: isFile ? "\(at):\(route.path)" : nil,
            blame: route.kind == .blame ? "\(at):\(route.path)" : nil,
            files: wantsFiles ? at : nil
        )
    }

    private var currentKeys: Keys { keys(readme: readmePath) }

    /// The loaded value of `key`: .some(value) once read, nil while loading.
    private func loaded<T>(_ map: [String: T?], _ key: String?) -> T?? {
        guard let key else { return .some(nil) }
        return map[key]
    }

    var screen: CodeView.Screen {
        let keys = currentKeys
        var pending: [String] = []
        if refs == nil || route.ref.isEmpty { pending.append("refs") }
        let folder = loaded(trees, keys.folder)
        let last = loaded(lasts, keys.lastCommits)
        let readme = loaded(blobs, keys.readme)
        let blob = loaded(blobs, keys.blob)
        let blame = loaded(blames, keys.blame)
        let files = loaded(fileLists, keys.files)
        if folder == nil { pending.append("folder") }
        if last == nil { pending.append("lastCommits") }
        if readme == nil { pending.append("readme") }
        if blob == nil { pending.append("blob") }
        if blame == nil { pending.append("blame") }
        if files == nil { pending.append("files") }
        return CodeView.screen(CodeView.Input(
            repo: repo.view,
            route: route,
            phone: phone,
            now: Self.iso(now),
            refs: refs,
            refMatches: refSearch.matches,
            folder: folder ?? nil,
            lastCommits: last ?? nil,
            readme: readme ?? nil,
            blob: blob ?? nil,
            blame: blame ?? nil,
            files: files ?? nil,
            expanded: expanded,
            query: route.kind == .find ? query : "",
            // #EXP-2233: the folder's count (`lastCommits.count`; nil = History).
            commitCount: (last ?? nil)?.count,
            pending: pending
        ))
    }

    var body: some View {
        let screen = screen
        CiSurface(
            surfaceId: "repo-code-\(repo.id)",
            tree: screen.tree,
            media: { mediaRequest($0) },
            mediaOptions: mediaOptions,
            focus: Self.gotoField(phone: phone),
            onAction: handle
        )
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("repo-code")
        .task(id: currentKeys) { await load(currentKeys) }
        .quickLookPreview($preview)
    }

    // MARK: - Data

    private func load(_ keys: Keys) async {
        let id = repo.id, ref = route.ref, path = route.path, folderPath = folderPath
        let api = deps.repositoriesApi, account = accountId
        if let key = keys.folder, trees[key] == nil, inflight.insert(key).inserted {
            Task {
                trees[key] = await read("the folder") { try await api.codeTree(accountId: account, repositoryId: id, ref: ref, path: path) }
                inflight.remove(key)
            }
        }
        if let key = keys.lastCommits, lasts[key] == nil, inflight.insert("last:\(key)").inserted {
            Task {
                lasts[key] = await read("the last commits") {
                    try await api.codeLastCommits(accountId: account, repositoryId: id, ref: ref, path: folderPath)
                }
                inflight.remove("last:\(key)")
            }
        }
        if let key = keys.readme, blobs[key] == nil, let readmePath, inflight.insert(key).inserted {
            Task {
                let value = await read("the README") { try await api.codeBlob(accountId: account, repositoryId: id, ref: ref, path: readmePath) }
                blobs[key] = value.map(absolute)
                inflight.remove(key)
            }
        }
        if let key = keys.blob, blobs[key] == nil, inflight.insert(key).inserted {
            Task {
                let value = await read("the file") { try await api.codeBlob(accountId: account, repositoryId: id, ref: ref, path: path) }
                blobs[key] = value.map(absolute)
                inflight.remove(key)
            }
        }
        if let key = keys.blame, blames[key] == nil, inflight.insert("blame:\(key)").inserted {
            Task {
                let value = await read("the blame") { try await api.codeBlame(accountId: account, repositoryId: id, ref: ref, path: path) }
                now = Date()
                blames[key] = value
                inflight.remove("blame:\(key)")
            }
        }
        if let key = keys.files, fileLists[key] == nil, inflight.insert("files:\(key)").inserted {
            Task {
                fileLists[key] = await read("the files") { try await api.codeFiles(accountId: account, repositoryId: id, ref: ref) }
                inflight.remove("files:\(key)")
            }
        }
    }

    /// One read: its value, nil when absent or failed (a failure toasts).
    private func read<T>(_ thing: String, _ load: () async throws -> T?) async -> T? {
        do {
            return try await load()
        } catch {
            if !(error is CancellationError) {
                toaster.error(FeedbackStates.Errors.title(verb: "load", thing: thing), description: error.trpcUserMessage)
            }
            return nil
        }
    }

    private var base: String? {
        deps.auth.instanceBaseURL(forAccountId: accountId).map {
            $0.absoluteString.hasSuffix("/") ? String($0.absoluteString.dropLast()) : $0.absoluteString
        }
    }

    /// `rawUrl` / `downloadUrl` on the instance (the natives make them absolute).
    private func absolute(_ blob: CodeBlob) -> CodeBlob {
        guard let base else { return blob }
        var out = blob
        if out.rawUrl.hasPrefix("/") { out.rawUrl = base + out.rawUrl }
        if out.downloadUrl.hasPrefix("/") { out.downloadUrl = base + out.downloadUrl }
        return out
    }

    /// The Image of `rawUrl`: the instance's own raw endpoint with the
    /// session's auth; nothing else loads.
    private func mediaRequest(_ src: String) -> URLRequest? {
        guard let base, src.hasPrefix("\(base)/api/repos/"), let url = URL(string: src) else { return nil }
        return deps.httpClient.request(url, accountId: accountId, contentType: nil)
    }

    private var mediaOptions: MediaOptions? {
        let url = deps.auth.instanceBaseURL(forAccountId: accountId)
        return MediaOptions(
            baseUrl: base,
            schemes: ["https"] + (url?.scheme == "http" ? ["http"] : []),
            allowPrivate: url?.host().map { [$0] }
        )
    }

    /// #EXP-2235: Go to file's field (the SearchList's `search` part: phones
    /// name the list `code-find`, wide layouts `code-find.list`, code-view.json)
    /// takes focus when it opens, so typing filters at once.
    static func gotoField(phone: Bool) -> String {
        phone ? "code-find.search" : "code-find.list.search"
    }

    static func iso(_ date: Date) -> String {
        let iso = ISO8601DateFormatter()
        iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return iso.string(from: date)
    }

    // MARK: - Events

    private func handle(_ name: String, _ context: [String: CardJSON]?, _ payload: [String: CardJSON]?) {
        func string(_ key: String, _ map: [String: CardJSON]?) -> String? {
            if case let .string(v)? = map?[key] { return v }
            return nil
        }
        let value = string("value", payload)
        let events = CodeView.Events.self
        switch name {
        case events.ref:
            if let value, value != route.ref {
                onNav(.open(CodeView.Route(kind: route.kind, ref: value, path: route.kind == .find ? "" : route.path), replace: true))
            }
        case events.open:
            guard let path = string("path", context) ?? value else { return }
            let kind = string("kind", context)
            if kind == "submodule" { return }
            let next = CodeView.Route(kind: kind == "dir" ? .tree : .blob, ref: route.ref, path: path)
            // Go to file hands over to the file (back = where it opened).
            onNav(.open(next, replace: route.kind == .find))
        case events.treeSelect:
            if let id = string("id", context) ?? string("id", payload) ?? value {
                onNav(.open(CodeView.Route(kind: .blob, ref: route.ref, path: id), replace: true))
            }
        case events.treeToggle:
            guard let id = string("id", context) ?? string("id", payload) else { return }
            let flag: CardJSON? = context?["open"] ?? payload?["open"]
            let open = flag != .bool(false)
            expanded = open ? Array(Set(expanded + [id])) : expanded.filter { $0 != id && !$0.hasPrefix("\(id)/") }
        case events.gotoSearch:
            if let q = string("query", payload) { query = q }
        case events.refSearch:
            if let q = string("query", payload) {
                refSearch.search(q, deps: deps, accountId: accountId, repositoryId: repo.id, toaster: toaster)
            }
        case events.goto:
            query = ""
            if route.kind != .find { onNav(.open(CodeView.Route(kind: .find, ref: route.ref), replace: false)) }
        case events.clone:
            copy(repo.view.cloneUrl, CodeView.Copy.copiedClone)
        case events.branches:
            onNav(.branches)
        case events.history:
            onNav(.history(ref: route.ref, path: string("path", context) ?? ""))
        case events.mode:
            switch value {
            case "blame": onNav(.open(CodeView.Route(kind: .blame, ref: route.ref, path: route.path, selection: route.selection), replace: true))
            case "preview": onNav(.open(CodeView.Route(kind: .blob, ref: route.ref, path: route.path, selection: route.selection), replace: true))
            case "code":
                onNav(.open(CodeView.Route(
                    kind: .blob, ref: route.ref, path: route.path, selection: route.selection, plain: CodeView.isMarkdownPath(route.path)
                ), replace: true))
            default: break
            }
        case events.file:
            fileAction(string("action", context) ?? value ?? "")
        case events.copyPath:
            copy(string("path", context) ?? route.path, CodeView.Copy.copiedPath)
        case events.select:
            if let anchor = string("anchor", payload) ?? string("anchor", context), anchor != route.selection {
                var next = route
                next.selection = anchor
                onNav(.open(next, replace: true))
            }
        default:
            break
        }
    }

    private func copy(_ text: String, _ done: String) {
        UIPasteboard.general.string = text
        toaster.success(done)
    }

    private func fileAction(_ action: String) {
        guard let key = currentKeys.blob, case let blob?? = blobs[key] else { return }
        switch action {
        case "raw": open(blob.rawUrl, name: CodeView.baseName(blob.path))
        case "download": open(blob.downloadUrl, name: CodeView.baseName(blob.path))
        case "copy":
            if let text = blob.text, blob.kind == "text" { copy(text, CodeView.Copy.copiedFile) }
        case "link": Task { await copyLink(blob) }
        case "history": onNav(.history(ref: route.ref, path: route.path))
        default: break
        }
    }

    /// Raw / Download: the bytes with the session's auth, shown by Quick
    /// Look (its share button saves them).
    private func open(_ url: String, name: String) {
        guard let target = URL(string: url) else { return }
        Task {
            do {
                let request = deps.httpClient.request(target, accountId: accountId, contentType: nil)
                let (data, response) = try await URLSession.shared.data(for: request)
                if let http = response as? HTTPURLResponse, !(200...299).contains(http.statusCode) {
                    throw URLError(.badServerResponse)
                }
                let directory = FileManager.default.temporaryDirectory
                    .appendingPathComponent("code", isDirectory: true)
                    .appendingPathComponent(UUID().uuidString, isDirectory: true)
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                let file = directory.appendingPathComponent(name.isEmpty ? "file" : name)
                try data.write(to: file, options: .atomic)
                preview = file
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "download", thing: "the file"), description: error.trpcUserMessage)
            }
        }
    }

    /// The web URL of this file at its commit, with the selection.
    private func copyLink(_ blob: CodeBlob) async {
        guard let base, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let id = repo.id
        let slugs = try? await pool.read { db -> (String, String)? in
            guard let repo = try RepositoryEntity.fetchOne(db, key: id),
                  let team = try TeamEntity.fetchOne(db, key: repo.teamId) else { return nil }
            return (team.slug, repo.slug)
        }
        guard let (team, slug) = slugs ?? nil else { return }
        let href = CodeView.href("blob", ref: blob.commit.isEmpty ? route.ref : blob.commit, path: route.path, selection: route.selection)
        copy("\(base)/t/\(team)/repos/\(slug)/\(href)", CodeView.Copy.copiedLink)
    }
}

/// The Commits tab (History of `path` at `ref`): pages of 30, Load more.
struct RepoCommitsView: View {
    let repo: RepoCodeRepo
    let refs: CodeRefs?
    let ref: String
    let path: String
    let phone: Bool
    /// The ref picker.
    var onRef: (String) -> Void = { _ in }
    /// A commit row: browse the tree at that sha.
    var onCommit: (String) -> Void = { _ in }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @State private var pages: (key: String, log: CodeLog)?
    @State private var loadingMore = false
    @State private var refSearch = RepoRefSearch()

    private var key: String { "\(repo.id)@\(ref):\(path)" }
    private var log: CodeLog? { pages.flatMap { $0.key == key ? $0.log : nil } }

    var body: some View {
        let tree = CodeView.commitsTree(CodeView.CommitsInput(
            repo: repo.view,
            ref: ref,
            path: path,
            phone: phone,
            utcOffsetMinutes: TimeZone.current.secondsFromGMT() / 60,
            refs: refs,
            refMatches: refSearch.matches,
            log: log,
            loadingMore: loadingMore,
            pending: (refs == nil ? ["refs"] : []) + (log == nil ? ["log"] : [])
        ))
        CiSurface(surfaceId: "repo-commits-\(repo.id)", tree: tree) { name, context, payload in
            switch name {
            case CodeView.Events.ref:
                if case let .string(value)? = payload?["value"], value != ref { onRef(value) }
            case CodeView.Events.commit:
                if case let .string(sha)? = context?["sha"] { onCommit(sha) }
            case CodeView.Events.refSearch:
                if case let .string(query)? = payload?["query"] {
                    refSearch.search(query, deps: deps, accountId: accountId, repositoryId: repo.id, toaster: toaster)
                }
            case CodeView.Events.more:
                more()
            default:
                break
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("repo-commits")
        .task(id: ref.isEmpty ? nil : key) {
            guard !ref.isEmpty, log == nil else { return }
            let key = key
            do {
                let next = try await deps.repositoriesApi.codeLog(accountId: accountId, repositoryId: repo.id, ref: ref, path: path)
                pages = (key, next)
            } catch {
                if error is CancellationError { return }
                pages = (key, CodeLog(commits: [], next: nil))
                toaster.error(FeedbackStates.Errors.title(verb: "load", thing: "the commits"), description: error.trpcUserMessage)
            }
        }
    }

    private func more() {
        guard let log, let cursor = log.next, !loadingMore else { return }
        let key = key
        loadingMore = true
        Task {
            defer { loadingMore = false }
            do {
                let next = try await deps.repositoriesApi.codeLog(
                    accountId: accountId, repositoryId: repo.id, ref: ref, path: path, cursor: cursor
                )
                if let now = pages, now.key == key {
                    pages = (key, CodeLog(commits: now.log.commits + next.commits, next: next.next))
                }
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "load", thing: "more commits"), description: error.trpcUserMessage)
            }
        }
    }
}

/// Phones: a pushed Code page (a folder, a file, Go to file), titled
/// `screen.title`; mode, line and ref changes stay here, a drill-down pushes
/// the next one.
struct RepoCodeScreen: View {
    let repo: RepoCodeRepo
    @State var route: CodeView.Route

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var refs: CodeRefs?

    var body: some View {
        let view = RepoCodeView(repo: repo, refs: refs, route: route, phone: sizeClass != .regular) { nav in
            switch nav {
            case let .open(next, replace):
                if replace { route = next } else { pushRoute(.repoCode(accountId: accountId, repo: repo, route: next)) }
            case let .history(ref, path):
                pushRoute(.repoCommits(accountId: accountId, repo: repo, ref: ref, path: path))
            case .branches:
                break
            }
        }
        ZStack {
            AppBackground()
            ScrollView {
                view
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .padding(.bottom, 24)
            }
        }
        .pageHeader(view.screen.title, pushed: true)
        .task(id: "\(accountId)/\(repo.id)") {
            refs = RepoCodeRefs.cached(accountId: accountId, repositoryId: repo.id)
            if refs == nil { refs = await RepoCodeRefs.load(deps: deps, accountId: accountId, repositoryId: repo.id, toaster: toaster) }
        }
    }
}

/// Phones: History of a file or folder opened from a pushed Code page.
struct RepoCommitsScreen: View {
    let repo: RepoCodeRepo
    @State var ref: String
    let path: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var refs: CodeRefs?

    var body: some View {
        ZStack {
            AppBackground()
            ScrollView {
                RepoCommitsView(
                    repo: repo, refs: refs, ref: ref, path: path, phone: sizeClass != .regular,
                    onRef: { ref = $0 },
                    onCommit: { sha in pushRoute(.repoCode(accountId: accountId, repo: repo, route: CodeView.Route(kind: .tree, ref: sha))) }
                )
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .padding(.bottom, 24)
            }
        }
        .pageHeader(CodeView.Copy.tabs["commits"] ?? "", pushed: true)
        .task(id: "\(accountId)/\(repo.id)") {
            refs = RepoCodeRefs.cached(accountId: accountId, repositoryId: repo.id)
            if refs == nil { refs = await RepoCodeRefs.load(deps: deps, accountId: accountId, repositoryId: repo.id, toaster: toaster) }
        }
    }
}
