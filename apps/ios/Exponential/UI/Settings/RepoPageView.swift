import ExpCore
import ExpUI
import GRDB
import SwiftUI

/// #EXP-1616 THE REPO PAGE (repo-page.json, view `repo`; web
/// `repo-page.tsx`): the AppBar (back + the repo's full name ONLY; the
/// provider lives in Settings and on the Repositories row) over the pill tabs
/// Code · Pull requests · Commits · Runs · Branches · Settings (#EXP-2227:
/// Code first and the default once a commit exists). The PRs are the synced
/// `pull_requests` rows; code, branches and settings load on demand.
struct RepoPageView: View {
    let teamId: String
    let repositoryId: String
    let isOwner: Bool

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.dismiss) private var dismiss
    @Environment(\.horizontalSizeClass) private var sizeClass
    /// The tab the person (or the route) picked; nil = `RepoPage.tab`'s default.
    @State private var picked: RepoPage.Tab?
    /// #EXP-2227: the repo's refs (nil while loading).
    @State private var refs: CodeRefs?
    /// The Code tab's route (nil = the root at the default branch).
    @State private var codeRoute: CodeView.Route?
    /// The Commits tab's ref (nil = the default branch) and path.
    @State private var commitsRef: String?
    @State private var commitsPath = ""

    /// #EXP-2742: the PR a link focuses (highlighted, scrolled into view).
    private let focusedPr: Int?

    init(teamId: String, repositoryId: String, isOwner: Bool, initialTab: RepoPage.Tab? = nil, focus: RepoPage.Focus? = nil) {
        self.teamId = teamId
        self.repositoryId = repositoryId
        self.isOwner = isOwner
        _picked = State(initialValue: focus?.tab ?? initialTab)
        switch focus {
        case let .pull(number):
            focusedPr = number
        case let .branch(ref):
            focusedPr = nil
            _codeRoute = State(initialValue: CodeView.Route(kind: .tree, ref: ref))
        case let .commit(sha):
            focusedPr = nil
            _commitsRef = State(initialValue: sha)
        case nil:
            focusedPr = nil
        }
    }

    private var tab: RepoPage.Tab { picked ?? RepoPage.tab(nil, hasCommits: CodeView.hasCommits(refs)) }
    private var phone: Bool { sizeClass != .regular }
    /// nil = the first load is in flight (skeletons).
    @State private var repo: TeamRepo?
    @State private var loaded = false
    @State private var prs: [PullRequestEntity] = []
    /// #EXP-1617 (repo-ci.json): the synced runs and `ci.repoSettings`.
    @State private var ci = RepoCiModel()

    var body: some View {
        ZStack {
            AppBackground()
            VStack(spacing: 0) {
                tabs
                ScrollViewReader { proxy in
                    ScrollView {
                        VStack(alignment: .leading, spacing: 24) {
                            content
                        }
                        .padding(16)
                    }
                    .onChange(of: loaded && prs.contains { $0.number == focusedPr }) { _, ready in
                        guard ready, let focusedPr else { return }
                        withAnimation { proxy.scrollTo(RepoPullsTab.rowId(focusedPr), anchor: .center) }
                    }
                }
                // Add secret and the switches clear the floating tab bar.
            }
        }
        // #EXP-2168: the pushed page header: THE round back, the title LEFT.
        .pageHeader(repo?.fullName ?? "", pushed: true)
        .accessibilityIdentifier(RepoPage.TestIds.page)
        .task(id: "\(accountId)/\(repositoryId)") { await loadRepo() }
        .task(id: "\(accountId)/\(repositoryId)/refs") {
            refs = await RepoCodeRefs.load(deps: deps, accountId: accountId, repositoryId: repositoryId, toaster: toaster)
        }
        .task(id: "\(accountId)/\(repositoryId)/prs") { await observePrs() }
        .task(id: "\(accountId)/\(repositoryId)/ci") {
            guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
            await ci.observe(pool: pool, repositoryId: repositoryId)
        }
    }

    // MARK: - Tabs

    private var tabs: some View {
        RepoTabStrip(tab: tab) { picked = $0 }
    }

    @ViewBuilder
    private var content: some View {
        if !loaded {
            SkeletonRows(rowHeight: ListItem.prRowPhone)
        } else if let repo {
            switch tab {
            case .code:
                let code = RepoCodeRepo(id: repo.id, fullName: repo.fullName, provider: repo.provider)
                RepoCodeView(
                    repo: code, refs: refs, route: codeRoute ?? RepoCodeRefs.rootRoute(refs, fallback: repo.defaultBranch), phone: phone
                ) { nav in
                    switch nav {
                    case let .open(next, replace):
                        // Phones drill down: a folder, a file, Go to file push.
                        if phone && !replace && CodeView.screen(CodeView.Input(
                            repo: code.view, route: next, phone: true, now: "", refs: refs
                        )).tabs == false {
                            pushRoute(.repoCode(accountId: accountId, repo: code, route: next))
                        } else {
                            codeRoute = next
                        }
                    case let .history(ref, path):
                        commitsRef = ref
                        commitsPath = path
                        picked = .commits
                    case .branches:
                        picked = .branches
                    }
                }
            case .commits:
                let code = RepoCodeRepo(id: repo.id, fullName: repo.fullName, provider: repo.provider)
                RepoCommitsView(
                    repo: code, refs: refs, ref: commitsRef ?? RepoCodeRefs.rootRoute(refs, fallback: repo.defaultBranch).ref,
                    path: commitsPath, phone: phone,
                    onRef: { commitsRef = $0 },
                    onCommit: { sha in
                        codeRoute = CodeView.Route(kind: .tree, ref: sha)
                        picked = .code
                    }
                )
            case .pulls:
                RepoPullsTab(prs: prs, focused: focusedPr)
            case .runs:
                // #EXP-2214: the CI page's Merge queue, Pull requests and
                // Releases of this repository; a row opens THE run page.
                RepoRunsLive(repositoryId: repo.id)
            case .branches:
                RepoBranchesTab(repo: repo, prs: prs)
            case .settings:
                RepoSettingsTab(repo: repo, isOwner: isOwner, ci: ci, ciManager: isManager(repo)) {
                    // #EXP-2171: removed: back to where it was opened from.
                    RepositoryDirectory.invalidate(accountId: accountId, teamId: teamId)
                    dismiss()
                }
            }
        } else {
            EmptyState(title: "Repository not found", icon: AppIcons.settingsRepositories, size: .list)
        }
    }

    /// repo-ci.json: the repo's managers (a team owner, or the member who
    /// shared it) change its CI settings; for others every control is off.
    private func isManager(_ repo: TeamRepo) -> Bool {
        if isOwner { return true }
        let me = deps.auth.accounts.first { $0.id == accountId }?.userId
        guard let me, let sharer = repo.sharedBy?.id else { return false }
        return sharer == me
    }

    // MARK: - Data

    private func loadRepo() async {
        do {
            let repos = try await deps.repositoriesApi.list(accountId: accountId, teamId: teamId)
            repo = repos.first { $0.id == repositoryId }
        } catch {
            toaster.error(FeedbackStates.Errors.title(verb: "load", thing: "the repository"), description: error.trpcUserMessage)
        }
        loaded = true
    }

    private func observePrs() async {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let id = repositoryId
        let observation = ValueObservation.tracking { db in
            try PullRequestEntity
                .filter(Column("repository_id") == id)
                .order(Column("number").asc)
                .fetchAll(db)
        }
        do {
            for try await rows in observation.removeDuplicates().values(in: pool) {
                prs = rows
            }
        } catch {}
    }
}

/// THE pill tabs over `copy.tabs` (the `SessionScreenTabs` pattern: each
/// segment hugs its label, the strip scrolls sideways past the width).
struct RepoTabStrip: View {
    let tab: RepoPage.Tab
    var onSelect: (RepoPage.Tab) -> Void = { _ in }

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            GlassSegmentedControl(
                options: RepoPage.tabs,
                selection: tab,
                label: \.label,
                identifier: { "repo-tab-\($0.rawValue)" },
                hugging: true,
                onSelect: onSelect
            )
            .padding(.horizontal, 16)
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.top, 8)
    }
}

// MARK: - Pills

/// The provider `Badge` (`copy.provider`).
struct RepoProviderPill: View {
    let provider: String

    var body: some View {
        GlassPill(RepoPage.Copy.Provider.label(provider))
            .fixedSize()
            .accessibilityIdentifier("repo-provider")
    }
}

/// A checks rollup's `Chip{dot}` (`copy.checks[state]`): its label and its
/// dot in the theme's semantic colour.
struct RepoChecksPill: View {
    let state: String
    /// Phones' PR rows: the dot alone, so titles get the width (the label
    /// stays the accessibility label).
    var dotOnly = false

    var body: some View {
        if let check = RepoPage.Copy.checks(state) {
            GlassPill(dotOnly ? "" : check.label, dot: Self.color(check.tone))
                .fixedSize()
                .accessibilityLabel(check.label)
        }
    }

    static func color(_ tone: RepoPage.Copy.Tone) -> Color {
        switch tone {
        case .green: DesignTokens.Semantic.green
        case .amber: DesignTokens.Semantic.yellow
        case .red: DesignTokens.Semantic.red
        }
    }
}

/// #EXP-2169 ("one look"): a PR row's checks mark on phones: THE status
/// dot alone (no pill around it), its label the accessibility label; the
/// merge-train pill is the row's one pill.
struct RepoChecksDot: View {
    let state: String

    var body: some View {
        if let check = RepoPage.Copy.checks(state) {
            Circle()
                .fill(RepoChecksPill.color(check.tone))
                .frame(width: GlassPillTokens.dotSize, height: GlassPillTokens.dotSize)
                .accessibilityLabel(check.label)
        }
    }
}

// MARK: - Pull requests

/// `Section{tree}` of `RepoPage.prTree` rows: THE PR row with its tree
/// guides, flat on the page (#EXP-2169: no card); trailing the checks dot,
/// then the merge-train status pill.
private struct RepoPullsTab: View {
    let prs: [PullRequestEntity]
    /// #EXP-2742: a link's PR, highlighted (merged and closed too).
    var focused: Int?

    static func rowId(_ number: Int) -> String { "repo-pr-\(number)" }

    var body: some View {
        // #EXP-2742 (repo-page.json `focusCases`): a link's PR active, a
        // merged or closed one shown last.
        let shown = RepoPage.prFocus(prs.map(RepoPage.Pr.init), focus: focused)
        let rows = shown.rows
        if rows.isEmpty {
            EmptyState(title: RepoPage.Copy.Pulls.empty, size: .list)
        } else {
            let byId = Dictionary(prs.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            let guides = TreeGuides.compute(depths: rows.map(\.depth))
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
                    PrRow(
                        identifier: row.identifier, title: row.title, subtitle: row.subtitle, guide: guides[index],
                        active: index == shown.focus
                    ) {
                        HStack(spacing: 6) {
                            if let checks = row.checks {
                                RepoChecksDot(state: checks)
                            }
                            if let pr = byId[row.id] {
                                MergeStatusPill(
                                    view: WorkMergePill.statusPill(pr, stack: false, checks: 0, batchSize: nil, canApprove: false),
                                    action: nil,
                                    identifier: "repo-pr-status"
                                )
                            }
                        }
                    }
                    .id(Self.rowId(row.number))
                    .accessibilityIdentifier("repo-pr-row")
                }
            }
            .accessibilityIdentifier("repo-pulls")
        }
    }
}

// MARK: - Branches

/// `Section` of `RepoPage.branches` rows: the name, the sha7, a Default
/// pill on the default branch and the live PR's `#n`.
private struct RepoBranchesTab: View {
    let repo: TeamRepo
    let prs: [PullRequestEntity]

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @State private var branches: [EcodeBranch]?

    var body: some View {
        Group {
            if let branches {
                let rows = RepoPage.branches(
                    branches.map { (name: $0.name, sha: $0.sha) },
                    defaultBranch: repo.defaultBranch,
                    prs: prs.map(RepoPage.Pr.init)
                )
                if rows.isEmpty {
                    EmptyState(title: RepoPage.Copy.Branches.empty, size: .list)
                } else {
                    VStack(spacing: 0) {
                        ForEach(rows, id: \.name) { row in
                            branchRow(row)
                        }
                    }
                    .accessibilityIdentifier("repo-branches")
                }
            } else {
                SkeletonRows(rowHeight: 52)
            }
        }
        .task(id: repo.id) { await load() }
    }

    private func branchRow(_ row: RepoPage.BranchRow) -> some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(row.name)
                    .font(.expMono(.subheadline))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if !row.sha.isEmpty {
                    Text(row.sha)
                        .font(.expMono(.caption))
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .lineLimit(1)
                }
            }
            Spacer(minLength: 8)
            if let number = row.prNumber {
                Text("#\(number)")
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .fixedSize()
            }
            if row.isDefault {
                GlassPill(RepoPage.Copy.Branches.default)
                    .fixedSize()
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .flatRow()
    }

    private func load() async {
        do {
            if repo.isEcode {
                branches = try await deps.repositoriesApi.branches(accountId: accountId, repositoryId: repo.id)
            } else {
                branches = try await deps.repositoriesApi.listBranches(accountId: accountId, repositoryId: repo.id)
                    .map { EcodeBranch(name: $0, sha: "") }
            }
        } catch {
            branches = []
            toaster.error(FeedbackStates.Errors.title(verb: "load", thing: "the branches"), description: error.trpcUserMessage)
        }
    }
}

// MARK: - Settings

/// `SettingsRow`s: provider, default branch (owners), the clone URL,
/// backups newest first with Restore… (owners), the sync (#EXP-2176, owners).
private struct RepoSettingsTab: View {
    let repo: TeamRepo
    let isOwner: Bool
    let ci: RepoCiModel
    /// A team owner or the repo's sharer: CI settings and Remove.
    let ciManager: Bool
    /// #EXP-2171: the repository was removed.
    var onRemoved: @MainActor () -> Void = {}

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @State private var settings: EcodeRepoSettings?
    @State private var branches: [String] = []
    @State private var busy = false
    @State private var restoreTarget: EcodeRepoSettings.Backup?
    @State private var confirmRemove = false

    var body: some View {
        Group {
            if repo.isEcode && settings == nil {
                SkeletonRows(rowHeight: 52)
                    .glassSection()
            } else {
                VStack(alignment: .leading, spacing: 24) {
                    generalSection
                    if repo.isEcode, let settings {
                        backupsSection(settings)
                        RepoSyncSection(
                            sync: settings.sync,
                            empty: branches.isEmpty,
                            isOwner: isOwner,
                            busy: busy,
                            onSave: saveSync
                        )
                    }
                    // #EXP-1617: the CI section, after the repo's own rows.
                    RepoCiLive(model: ci, repositoryId: repo.id, provider: repo.provider, manager: ciManager)
                    // #EXP-2171: removing it, behind prompts.json
                    // `remove-repository` (its boards keep no default).
                    if ciManager { removeSection }
                }
                .accessibilityIdentifier("repo-settings")
            }
        }
        .task(id: repo.id) { await load() }
        // The app's own alert card, on a zero-size node of its own (EXP-240).
        .background {
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .glassAlert(item: $restoreTarget) { backup in
                    GlassAlert(
                        title: RepoPage.Copy.Settings.restoreTitle,
                        message: nil,
                        actions: [
                            GlassAlertAction(RepoPage.Copy.Add.cancel, role: .outline, isDefault: true, isCancel: true, id: "cancel") {},
                            GlassAlertAction(RepoPage.Copy.Settings.restoreConfirm, role: .destructive, id: "restore") {
                                act(verb: "restore", thing: "the backup") {
                                    try await deps.repositoriesApi.restore(
                                        accountId: accountId, repositoryId: repo.id, backupId: backup.id
                                    )
                                }
                            },
                        ]
                    )
                }
        }
    }

    private var defaultBranch: String { settings?.defaultBranch ?? repo.defaultBranch }

    private var removeSection: some View {
        let copy = Prompts.RemoveRepository.copy(fullName: repo.fullName)
        // THE destructive button, under the page, left-aligned, on no card.
        return DestructiveButton(RepoPage.Copy.Settings.remove, enabled: !busy, loading: busy) { confirmRemove = true }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityIdentifier("repo-remove")
        .background {
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .glassAlert(isPresented: $confirmRemove) {
                    GlassAlert(prompt: copy, handlers: [
                        "remove": { remove() },
                    ])
                }
        }
    }

    private var generalSection: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Text(RepoPage.Copy.Settings.provider)
                    .foregroundStyle(.white)
                Spacer(minLength: 8)
                RepoProviderPill(provider: repo.provider)
            }
            .settingsRowPadding()
            GlassPickerRow(
                RepoPage.Copy.Settings.defaultBranch,
                selection: Binding(
                    get: { defaultBranch },
                    set: { branch in
                        guard branch != defaultBranch else { return }
                        act(verb: "set", thing: "the default branch") {
                            try await deps.repositoriesApi.setDefaultBranch(
                                accountId: accountId, repositoryId: repo.id, branch: branch
                            )
                        }
                    }
                ),
                options: branches.isEmpty ? [defaultBranch] : branches,
                label: { $0 },
                enabled: isOwner && repo.isEcode && !busy
            )
            .settingsRowPadding()
            if let remoteUrl = settings?.remoteUrl, !remoteUrl.isEmpty {
                HStack(spacing: 12) {
                    Text(RepoPage.Copy.Settings.cloneUrl)
                        .foregroundStyle(.white)
                        .fixedSize()
                    Spacer(minLength: 8)
                    Text(remoteUrl)
                        .font(.expMono(.caption))
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                }
                .settingsRowPadding()
            }
        }
        .glassSection()
    }

    private func backupsSection(_ settings: EcodeRepoSettings) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            GlassSectionBand(RepoPage.Copy.Settings.backups)
            Group {
                if settings.backups.isEmpty {
                    EmptyState(title: RepoPage.Copy.Settings.noBackups, size: .list)
                } else {
                    VStack(spacing: 0) {
                        ForEach(settings.backups) { backup in
                            HStack(spacing: 12) {
                                Text(Self.when(backup.createdAt))
                                    .foregroundStyle(.white)
                                    .lineLimit(1)
                                Spacer(minLength: 8)
                                Text(Self.bytes(backup.bytes))
                                    .font(.expCaption)
                                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                                    .fixedSize()
                                if isOwner {
                                    GlassPill(
                                        RepoPage.Copy.Settings.restore,
                                        mode: .action { restoreTarget = backup },
                                        enabled: !busy
                                    )
                                    .fixedSize()
                                    .accessibilityIdentifier("repo-backup-restore")
                                }
                            }
                            .settingsRowPadding()
                        }
                    }
                }
            }
            .glassSection()
            .accessibilityIdentifier("repo-backups")
        }
    }

    /// `repositories.setSync`; a failure toasts with Retry, a success reloads.
    private func saveSync(_ mode: RepoPage.SyncMode, _ url: String?, _ token: String?) {
        act(verb: "save", thing: "the sync") {
            try await deps.repositoriesApi.setSync(
                accountId: accountId, repositoryId: repo.id, mode: mode, url: url, token: token
            )
        }
    }

    // MARK: - Data

    private func load() async {
        guard repo.isEcode else { return }
        do {
            async let next = deps.repositoriesApi.settings(accountId: accountId, repositoryId: repo.id)
            async let list = deps.repositoriesApi.branches(accountId: accountId, repositoryId: repo.id)
            let (loadedSettings, loadedBranches) = try await (next, list)
            settings = loadedSettings
            branches = loadedBranches.map(\.name)
        } catch {
            toaster.error(
                FeedbackStates.Errors.title(verb: "load", thing: "the repository settings"),
                description: error.trpcUserMessage
            )
        }
    }

    /// The page goes with it; a failure = a toast with Retry.
    private func remove() {
        busy = true
        Task {
            defer { busy = false }
            do {
                try await deps.repositoriesApi.remove(accountId: accountId, repositoryId: repo.id)
                onRemoved()
            } catch {
                toaster.error(
                    FeedbackStates.Errors.title(verb: "remove", thing: "the repository"),
                    description: error.trpcUserMessage,
                    action: ToastAction(label: FeedbackStates.Errors.retry) { Task { @MainActor in remove() } }
                )
            }
        }
    }

    /// A failed action = a toast with Retry; a success reloads.
    private func act(verb: String, thing: String, _ operation: @escaping @MainActor () async throws -> Void) {
        busy = true
        Task {
            defer { busy = false }
            do {
                try await operation()
                await load()
            } catch {
                toaster.error(
                    FeedbackStates.Errors.title(verb: verb, thing: thing),
                    description: error.trpcUserMessage,
                    action: ToastAction(label: FeedbackStates.Errors.retry) {
                        Task { @MainActor in act(verb: verb, thing: thing, operation) }
                    }
                )
            }
        }
    }

    static func when(_ wire: String) -> String {
        guard let date = WireTimestamps.parse(wire) else { return wire }
        return date.formatted(date: .abbreviated, time: .shortened)
    }

    /// Web `formatBytes`.
    static func bytes(_ bytes: Int) -> String {
        if bytes < 1024 { return "\(bytes) B" }
        if bytes < 1024 * 1024 { return String(format: "%.1f KB", Double(bytes) / 1024) }
        return String(format: "%.1f MB", Double(bytes) / (1024 * 1024))
    }
}

/// #EXP-2176 SYNC (repo-page.json): a `Section` titled `copy.settings.sync`,
/// written by owners, read by members: the mode `Select` over
/// `syncModes` (a mode other than Off needs a URL), the URL (saved on
/// submit or focus loss; empty = Off), the deploy token when
/// `syncNeedsToken` (never read back; empty keeps it), Last synced while
/// the mode is not Off, and the error `Alert` of a failed sync. Also the
/// `sg_repo-ci` specimen's section.
struct RepoSyncSection: View {
    let sync: EcodeRepoSettings.Sync
    /// The repository has no branch (Import once is offered).
    let empty: Bool
    let isOwner: Bool
    let busy: Bool
    /// (mode, url, token): a nil token keeps the stored one.
    let onSave: (RepoPage.SyncMode, String?, String?) -> Void

    private enum Field: Hashable { case url, token }

    @State private var url = ""
    @State private var token = ""
    @FocusState private var focused: Field?

    private typealias C = RepoPage.Copy

    private var trimmedUrl: String { url.trimmingCharacters(in: .whitespaces) }
    private var enabled: Bool { isOwner && !busy }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            GlassSectionBand(C.Settings.sync)
            VStack(spacing: 0) {
                GlassPickerRow(
                    C.Settings.syncMode,
                    selection: Binding(
                        get: { sync.mode },
                        set: { mode in
                            guard mode != sync.mode, mode == .none || !trimmedUrl.isEmpty else { return }
                            onSave(mode, trimmedUrl.isEmpty ? nil : trimmedUrl, nil)
                        }
                    ),
                    options: RepoPage.syncModes(mode: sync.mode, empty: empty),
                    label: C.Sync.label,
                    enabled: enabled
                )
                .settingsRowPadding()
                .accessibilityIdentifier("repo-sync-mode")
                inputRow(
                    C.Settings.syncUrl, text: $url, placeholder: "https://github.com/owner/name",
                    field: .url, id: "repo-sync-url"
                )
                if RepoPage.syncNeedsToken(url) {
                    inputRow(
                        C.Settings.syncToken, text: $token, placeholder: sync.hasToken ? C.Sync.tokenSaved : "",
                        field: .token, id: "repo-sync-token", secure: true
                    )
                }
                if sync.mode != .none {
                    HStack(spacing: 12) {
                        Text(C.Settings.lastSynced)
                            .foregroundStyle(.white)
                        Spacer(minLength: 8)
                        Text(sync.lastSyncedAt.map { RelativeTime.compact(wire: $0) } ?? C.Sync.never)
                            .font(.expCaption)
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                            .fixedSize()
                    }
                    .settingsRowPadding()
                    .accessibilityIdentifier("repo-sync-last")
                }
            }
            .glassSection()
            if let error = sync.lastError, !error.isEmpty {
                // The genUI `Alert{type: error}` (web `Alert variant=destructive`).
                CiSurface(
                    surfaceId: "repo-sync-error",
                    tree: .object([
                        "id": .string("repo-sync-error"),
                        "component": .string("Alert"),
                        "props": .object([
                            "type": .string("error"), "title": .string(C.Sync.failed), "message": .string(error),
                        ]),
                    ])
                ) { _, _, _ in }
                .padding(.top, 8)
                .accessibilityIdentifier("repo-sync-error")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("repo-sync")
        .onAppear { url = sync.url ?? "" }
        .onChange(of: sync.url) { _, next in url = next ?? "" }
        .onChange(of: focused) { old, new in
            if old == .url, new != .url { commitUrl() }
            if old == .token, new != .token { commitToken() }
        }
    }

    private func inputRow(
        _ label: String, text: Binding<String>, placeholder: String, field: Field, id: String, secure: Bool = false
    ) -> some View {
        HStack(spacing: 12) {
            Text(label)
                .foregroundStyle(.white)
                .fixedSize()
            GlassTextField(
                placeholder, text: text, isSecure: secure, bordered: false, accessibilityIdentifier: id,
                foreground: .white.opacity(TextOpacity.secondary)
            )
            .multilineTextAlignment(.trailing)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(secure ? .default : .URL)
            .submitLabel(.done)
            .focused($focused, equals: field)
            .disabled(!enabled)
            .onSubmit { field == .url ? commitUrl() : commitToken() }
        }
        .settingsRowPadding()
    }

    /// An unchanged URL sends nothing; an empty one turns the sync Off.
    private func commitUrl() {
        guard trimmedUrl != (sync.url ?? "") else { return }
        onSave(trimmedUrl.isEmpty ? .none : sync.mode, trimmedUrl.isEmpty ? nil : trimmedUrl, nil)
    }

    /// Written, never read back; an empty field keeps the stored token.
    private func commitToken() {
        let value = token.trimmingCharacters(in: .whitespaces)
        guard !value.isEmpty else { return }
        token = ""
        onSave(sync.mode, trimmedUrl.isEmpty ? nil : trimmedUrl, value)
    }
}

private extension View {
    /// A settings row's inset (the repositories list rhythm).
    func settingsRowPadding() -> some View {
        padding(.horizontal, 12)
            .padding(.vertical, 10)
    }
}
