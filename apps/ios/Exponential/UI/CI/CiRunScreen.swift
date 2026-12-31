import ExpCore
import ExpUI
import GRDB
import SwiftUI

// #EXP-1617 / #EXP-1804 (fixtures/ci-run.json, view `ci-run`), redesigned by
// #EXP-2172: THE run page of our CI as the genUI tree web builds
// (`CiRunView.ciRunTree`) painted by the core catalog; the phone layout on a
// compact width (`name #n` / repository in the page header, the job rows
// DRILL into the job's log, THE round back returns), the wide one on the
// iPad (#EXP-2665: the JobGraph over the jobs and the selected job's
// LogView). The run, its jobs, its PR and its author are synced rows; the
// selected job's LOG is read on demand (`ci.log`): once from 0, then from
// `nextOffset` every `liveTailMs` while it is not complete. #EXP-2724: the
// ci-jobs shape keeps only open jobs + the last 24–30 h, so a FINISHED run
// also reads `ci.runJobs` once and shows the union by id (a synced row wins);
// the read jobs stay in memory.

/// The route's screen: the synced run + jobs, the tailed log.
struct CiRunScreen: View {
    let runId: String
    var requestedJob: String?

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.openURL) private var openURL
    @Environment(\.horizontalSizeClass) private var sizeClass

    private struct Rows: Equatable {
        var run: CiRunEntity?
        var jobs: [CiJobEntity] = []
        /// devices row id → label (the runner chip).
        var labels: [String: String] = [:]
        /// #EXP-2172: the run's pull request (number, base), when synced.
        var pullRequest: CiRun.PullRequest?
        /// The author's name (the users row of createdByUserId).
        var author: String?
        /// #EXP-2214 (ci-page.json `runContext`): its kind, a merge queue
        /// run's batch and What happened.
        var context: CiPage.RunContext?
        /// #EXP-2994: its pull request goes first, and who chose it; an owner
        /// may change that while the checks are not done.
        var first: PrChecks.First?
        var mayFirst = false
    }

    @State private var rows = Rows()
    @State private var resolved = false
    /// The person's pick (`?job=`, then opening a job); nil = the rule's pick.
    @State private var picked: String?
    @State private var tail = CiRun.LogTail()
    @State private var busy: CiRunView.Busy?
    @State private var now = Date()
    /// The run's repository full name (`repositories.list` of its team).
    @State private var repository: String?
    /// Phones: drilled into the selected job (its Card alone).
    @State private var jobOpen = false
    /// #EXP-2997: the log line asked for, of one job.
    @State private var asked: (job: String, anchor: String)?
    private var anchor: String? { asked.flatMap { $0.job == selected ? $0.anchor : nil } }
    /// #EXP-2724: a finished run's jobs from `ci.runJobs` (never in GRDB) and
    /// their runner devices' labels.
    @State private var readJobs: [CiJobEntity] = []
    @State private var readLabels: [String: String] = [:]

    private var phone: Bool { sizeClass != .regular }

    private var model: CiRunView.Model? {
        rows.run.map {
            CiRunView.Model(
                run: $0.run, repository: repository, pullRequest: rows.pullRequest, author: rows.author, jobs: jobs,
                context: rows.context, first: rows.first, mayFirst: rows.mayFirst
            )
        }
    }

    private var shownLog: String? { tail.jobId == selected && tail.loaded ? tail.text : nil }

    /// #EXP-2724: the synced jobs plus the read ones they lack (by id), in
    /// planner order.
    private var allJobs: [CiJobEntity] {
        guard !readJobs.isEmpty else { return rows.jobs }
        let synced = Set(rows.jobs.map(\.id))
        return (rows.jobs + readJobs.filter { !synced.contains($0.id) }).sorted { $0.position < $1.position }
    }

    private var jobs: [CiRun.Job] {
        allJobs.map { $0.job(runnerLabel: $0.runnerDeviceId.flatMap { rows.labels[$0] ?? readLabels[$0] }) }
    }

    /// #EXP-2724: the run once it finished (nil while pending or unsynced).
    private var finishedRun: String? {
        rows.run.flatMap { $0.state == "pending" ? nil : $0.id }
    }

    private var selected: String? { CiRun.defaultJob(jobs, requested: picked ?? requestedJob) }

    private var running: Bool {
        rows.run?.state == "pending" || rows.jobs.contains { $0.status == "in_progress" }
    }

    var body: some View {
        ZStack {
            AppBackground()
            if let model {
                page(model, jobOpen: false)
            } else if resolved {
                EmptyState(title: "Not found", description: "It may still be syncing, or it was deleted.", icon: AppIcons.uiDocs)
                    .frame(maxHeight: .infinity)
            } else {
                SkeletonRows(rows: 4)
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
        }
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.ultraThinMaterial, for: .navigationBar)
        .modifier(CiRunHeader(model: phone ? model : nil))
        // Phones: a job row drills into the job; THE round back returns.
        .navigationDestination(isPresented: $jobOpen) {
            ZStack {
                AppBackground()
                if let model { page(model, jobOpen: true) }
            }
            .navigationTitle("")
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(.ultraThinMaterial, for: .navigationBar)
            .modifier(CiRunHeader(model: model))
            .environment(\.accountId, accountId)
            .environment(\.detailColumnRoot, false)
            .bareBackButton()
        }
        .onChange(of: phone) { _, isPhone in
            if !isPhone { jobOpen = false }
        }
        .task { await observe() }
        .task(id: rows.run?.teamId) { await loadRepository() }
        .task(id: finishedRun) { await readFinishedJobs(finishedRun) }
        .task(id: selected) { await tailLog(selected) }
        .task(id: running) {
            // The durations of what still runs tick.
            while running, !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                now = Date()
            }
        }
    }

    private func page(_ model: CiRunView.Model, jobOpen open: Bool) -> some View {
        CiRunPage(
            model: model, selected: selected, log: shownLog, now: now, busy: busy, phone: phone, jobOpen: open,
            onSelect: { job in
                asked = nil
                picked = job
                if phone { jobOpen = true }
            },
            onRerun: { rerun(failedOnly: true) },
            onRerunAll: { rerun(failedOnly: false) },
            onCancel: cancel,
            onFirst: runFirst,
            onOpenExternal: {
                if let url = rows.run?.externalUrl.flatMap(URL.init(string:)) { openURL(url) }
            },
            onOpenPr: openPullRequest,
            anchor: anchor,
            onGoToLine: { job, line in
                asked = (job, CiRun.lineAnchor(line, current: anchor))
                picked = job
                if phone { jobOpen = true }
            }
        )
    }

    private func observe() async {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else {
            resolved = true
            return
        }
        let id = runId
        let userId = deps.auth.userId(forAccountId: accountId)
        let values = ValueObservation.tracking { db -> Rows in
            let run = try CiRunEntity.fetchOne(db, key: id)
            let jobs = try CiJobEntity.filter(Column("run_id") == id).order(Column("position")).fetchAll(db)
            let deviceIds = Set(jobs.compactMap(\.runnerDeviceId))
            var labels: [String: String] = [:]
            if !deviceIds.isEmpty {
                for device in try DeviceEntity.filter(keys: Array(deviceIds)).fetchAll(db) {
                    labels[device.id] = device.label.isEmpty ? device.deviceId : device.label
                }
            }
            let pull = try run?.pullRequestId.flatMap { try PullRequestEntity.fetchOne(db, key: $0) }
            let pullRequest = pull.map { CiRun.PullRequest(number: $0.number, base: $0.base) }
            // #EXP-2994: only our own runners' order can be changed.
            let live = pull.flatMap { run?.provider == "exponential" && ($0.isOpen || $0.state == "draft") ? $0 : nil }
            let first = try live.flatMap { try ChatRows.checksFirst(db: db, pullRequest: $0) }
            let owner = try run.flatMap { run in
                try TeamMemberEntity.filter(Column("team_id") == run.teamId && Column("user_id") == userId).fetchOne(db)
            }?.role == "owner"
            let mayFirst = owner && live != nil && (first != nil || run?.state == "pending")
            let author = try run?.createdByUserId.flatMap { try UserEntity.fetchOne(db, key: $0) }?.name
            // A merge queue run reads its train, the train's history and the
            // repository's PRs; any run its kind (the repository's branch).
            let context = try run.map { run -> CiPage.RunContext in
                let trainId = run.mergeTrainId
                let trains = try trainId.map { try MergeTrainEntity.filter(key: $0).fetchAll(db) } ?? []
                let events = try trainId.map { try MergeTrainEventEntity.filter(Column("merge_train_id") == $0).fetchAll(db) } ?? []
                let prs = trainId == nil
                    ? try run.pullRequestId.map { try PullRequestEntity.filter(key: $0).fetchAll(db) } ?? []
                    : try PullRequestEntity.filter(Column("repository_id") == run.repositoryId).fetchAll(db)
                let repos = try RepositoryEntity.filter(key: run.repositoryId).fetchAll(db)
                let input = CiPage.Input(
                    runs: [], jobs: jobs.map(\.pageJob), repos: repos.map(\.pageRepo), pullRequests: prs.map(\.pagePr),
                    trains: trains.map(\.pageTrain), trainEvents: events.map(\.pageEvent), now: ""
                )
                return CiPage.runContext(run.pageRun, input)
            }
            return Rows(run: run, jobs: jobs, labels: labels, pullRequest: pullRequest, author: author, context: context, first: first, mayFirst: mayFirst)
        }
        do {
            for try await next in values.values(in: pool) {
                rows = next
                resolved = true
            }
        } catch {
            resolved = true
        }
    }

    /// #EXP-2724 (ci-run.json DATA): a finished run reads `ci.runJobs` ONCE;
    /// a failure leaves the synced jobs alone.
    private func readFinishedJobs(_ id: String?) async {
        guard let id else { return }
        guard let fetched = try? await deps.ciApi.runJobs(accountId: accountId, runId: id), !Task.isCancelled else { return }
        let known = Set(rows.labels.keys)
        let missing = Set(fetched.compactMap(\.runnerDeviceId)).subtracting(known)
        var labels: [String: String] = [:]
        if !missing.isEmpty, let pool = try? deps.db.pool(forAccountId: accountId),
           let devices = try? await pool.read({ db in try DeviceEntity.filter(keys: Array(missing)).fetchAll(db) }) {
            for device in devices { labels[device.id] = device.label.isEmpty ? device.deviceId : device.label }
        }
        readLabels = labels
        readJobs = fetched
    }

    /// `ci.log` from 0, then from `nextOffset` every `liveTailMs` until whole.
    private func tailLog(_ jobId: String?) async {
        tail = CiRun.LogTail(jobId: jobId)
        guard let jobId else { return }
        while !Task.isCancelled {
            let from = tail.offset
            if let chunk = try? await deps.ciApi.log(accountId: accountId, jobId: jobId, offset: from) {
                tail = tail.appending(jobId: jobId, readFrom: from, text: chunk.text, nextOffset: chunk.nextOffset, complete: chunk.complete)
                if chunk.complete { return }
            }
            try? await Task.sleep(for: .milliseconds(CiRun.liveTailMs))
        }
    }

    /// #EXP-2214 (web: the PR's page): a What happened row opens the pull
    /// request's page on the forge.
    private func openPullRequest(_ id: String) {
        Task {
            guard let pool = try? deps.db.pool(forAccountId: accountId),
                  let pr = try? await pool.read({ db in try PullRequestEntity.fetchOne(db, key: id) }),
                  let url = URL(string: pr.url)
            else { return }
            openURL(url)
        }
    }

    private func loadRepository() async {
        guard let run = rows.run else { return }
        let repos = (try? await deps.repositoriesApi.list(accountId: accountId, teamId: run.teamId)) ?? []
        repository = repos.first { $0.id == run.repositoryId }?.fullName
    }

    /// Ours: a new run opens; GitHub: the same run, a new attempt.
    private func rerun(failedOnly: Bool) {
        guard busy == nil else { return }
        busy = failedOnly ? .rerun : .rerunAll
        Task {
            do {
                let next = try await deps.ciApi.rerun(accountId: accountId, runId: runId, failedOnly: failedOnly)
                busy = nil
                if next != runId { pushRoute(.ciRun(accountId: accountId, runId: next)) }
            } catch {
                busy = nil
                toaster.error(
                    FeedbackStates.Errors.title(verb: "re-run", thing: failedOnly ? "the failed jobs" : "the run"),
                    description: error.userFacingMessage
                )
            }
        }
    }

    /// #EXP-2994: Run checks first | Stop running first.
    private func runFirst(_ first: Bool) {
        guard let pullRequestId = rows.run?.pullRequestId else { return }
        MergeTrainActions(deps: deps, accountId: accountId, toaster: toaster).runFirst(pullRequestId: pullRequestId, first: first)
    }

    private func cancel() {
        guard busy == nil else { return }
        busy = .cancel
        Task {
            do {
                try await deps.ciApi.cancel(accountId: accountId, runId: runId)
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "cancel", thing: "the run"), description: error.userFacingMessage)
            }
            busy = nil
        }
    }
}

/// Phones: `name #n` over the repository in the page header (`ciRunHeader`).
struct CiRunHeader: ViewModifier {
    let model: CiRunView.Model?

    func body(content: Content) -> some View {
        if let model {
            let header = CiRunView.ciRunHeader(model)
            content.detailHeaderTitle("\(header.title)|\(header.subtitle ?? "")", trailing: 0) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(header.title)
                        .font(.expHeadline)
                        .foregroundStyle(.ink)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    if let subtitle = header.subtitle, !subtitle.isEmpty {
                        Text(subtitle)
                            .font(.expCaption)
                            .foregroundStyle(.ink(TextOpacity.secondary))
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }
            }
        } else {
            content
        }
    }
}

/// The stateless page (also the `ci-run` specimen). `log` = the selected
/// job's log as read so far (nil = none yet); `phone` = the compact layout,
/// `jobOpen` = drilled into the selected job.
struct CiRunPage: View {
    let model: CiRunView.Model
    let selected: String?
    let log: String?
    let now: Date
    var busy: CiRunView.Busy?
    var phone = true
    var jobOpen = false
    var onSelect: (String) -> Void = { _ in }
    var onRerun: () -> Void = {}
    var onRerunAll: () -> Void = {}
    var onCancel: () -> Void = {}
    /// #EXP-2994: its pull request goes first, or stops that.
    var onFirst: (Bool) -> Void = { _ in }
    var onOpenExternal: () -> Void = {}
    /// #EXP-2214: a What happened row opens its pull request.
    var onOpenPr: (String) -> Void = { _ in }
    /// #EXP-2439: the jobs filter field's text.
    @State private var filter = ""
    /// #EXP-2997: the selected job's log line asked for.
    var anchor: String?
    var onGoToLine: (_ job: String, _ line: Int) -> Void = { _, _ in }

    var body: some View {
        let tree = CiRunView.ciRunTree(
            model, selected: selected, log: log, now: now, phone: phone, busy: busy, jobOpen: phone && jobOpen, filter: filter, anchor: anchor
        )
        ScrollView {
            CiSurface(surfaceId: "ci-run-\(model.run.id)\(jobOpen ? "-job" : "")", tree: tree) { name, context, payload in
                switch name {
                case CiRunView.Events.filter:
                    if case let .string(text)? = payload?["value"] { filter = text } else { filter = "" }
                case CiRunView.Events.select:
                    guard case let .string(job)? = context?["job"] else { return }
                    // Phones drill in on every press; wide, a new pick only.
                    if phone || job != selected { onSelect(job) }
                case CiRunView.Events.goToLine:
                    guard case let .string(job)? = context?["job"], case let .number(line)? = context?["line"] else { return }
                    onGoToLine(job, Int(line))
                case CiRunView.Events.graph:
                    // #EXP-2665: a JobGraph node picks its job (wide only).
                    guard case let .string(job)? = payload?["id"] ?? payload?["value"] else { return }
                    if job != selected { onSelect(job) }
                case CiRunView.Events.menu:
                    guard case let .string(value)? = payload?["value"] else { return }
                    switch CiRun.Actions.MenuItem(rawValue: value) {
                    case .runFirst?: onFirst(true)
                    case .stopFirst?: onFirst(false)
                    case .rerunAll?: onRerunAll()
                    case .openExternal?: onOpenExternal()
                    case nil: break
                    }
                case CiRunView.Events.rerun: onRerun()
                case CiRunView.Events.rerunAll: onRerunAll()
                case CiRunView.Events.cancel: onCancel()
                case CiRunView.Events.openExternal: onOpenExternal()
                case CiRunView.Events.openPr:
                    if case let .string(pr)? = context?["pr"] { onOpenPr(pr) }
                default: break
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 24)
        }
        .accessibilityIdentifier(CiRun.TestIds.page)
    }
}
