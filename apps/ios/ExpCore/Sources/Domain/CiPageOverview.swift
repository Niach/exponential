import Foundation

/// #EXP-2247 (fixtures/ci-page.json `needsCases`, `runningCases`,
/// `badgeCases`; TS reference `src/ci-page.ts`): the overview's Needs you and
/// Running now, and the CI badge (= the Needs you rows). Pure, replayed by
/// `CiPageTests`.
extension CiPage {
    /// One Needs you row: a thing waiting on the viewer, with its one action.
    public struct NeedsRow: Equatable, Sendable {
        /// `pr.<id>` | `run.<id>`.
        public let id: String
        public let pullRequestId: String?
        /// The run a press opens; nil = the press opens the PR.
        public let runId: String?
        public let title: String
        /// Wide: `#n · repo · what happened`.
        public let subtitle: String
        /// Phones: `#n · what happened`.
        public let phoneSubtitle: String
        public let glyph: String
        /// neutral | info | success | danger | warning.
        public let tone: String
        /// Open log (a red job of ours or a forge's page) or Resume.
        public let action: QueueAction?
        public let jobId: String?
        public let url: String?
        /// When it happened (the order).
        public let at: String
    }

    /// One Running now row: a live merge queue run, or a live run of any
    /// other kind.
    public struct LiveRow: Equatable, Sendable {
        /// `train.<id>` | `run.<id>`.
        public let id: String
        public let title: String
        public let subtitle: String
        public let phoneSubtitle: String
        public let glyph: PrChecks.Glyph
        public let tone: String
        /// Wide trailing: the ETA, else the elapsed time (a train), the
        /// duration, else copy.waitingForRunner (a run).
        public let meta: String
        /// 0–99 against the typical run (a train with history), else nil.
        public let progress: Int?
        /// The run a press opens; nil = nothing to open yet.
        public let runId: String?
    }

    /// A run's red checks (its failing jobs, in job order).
    private static func failedJobs(_ run: Run, _ jobs: [Job]) -> [Job] {
        jobs.filter { $0.runId == run.id && PrChecks.isFailing(status: $0.status, conclusion: $0.conclusion) }
    }

    private static func shortRepo(_ repos: [Repo], _ id: String) -> String {
        let name = repoName(repos, id)
        return name.split(separator: "/", omittingEmptySubsequences: false).last.map(String.init) ?? name
    }

    /// NEEDS YOU (fixture `needsCases`; the TS `ciNeedsYou` doc comment is
    /// the rule): per open (or draft) PR of the viewer's, the first of
    /// conflict, held by the limits, failing in the queue, its checks red;
    /// then every release pipeline whose newest run failed. Newest first,
    /// ties by id.
    public static func needsYou(_ input: Input) -> [NeedsRow] {
        let copy = Copy.Queue.self
        var rows: [NeedsRow] = []
        let failedIn = { (checks: [String]) in copy.failedIn.replacingOccurrences(of: "{checks}", with: listOf(checks, 2)) }
        let line = { (parts: [String?]) in parts.compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ") }
        let runs = newestFirst(input.runs)
        for pr in input.pullRequests {
            guard pr.state == "open" || pr.state == "draft" else { continue }
            if pr.mergeState == "queued" || pr.mergeState == "testing" { continue }
            guard let root = pr.rootSessionId, input.sessions.contains(where: { $0.id == root && $0.userId == input.viewerId }) else { continue }
            let ident = "#\(pr.number)"
            let repo = shortRepo(input.repos, pr.repositoryId)
            let events = stableSorted(input.trainEvents.filter { $0.pullRequestId == pr.id }) { a, b in
                let (x, y) = (msOf(a.createdAt) ?? 0, msOf(b.createdAt) ?? 0)
                return x != y ? (y < x ? -1 : 1) : jsLess(a.id, b.id) ? -1 : 1
            }
            func push(_ what: String, runId: String?, glyph: String, tone: String, action: QueueAction?, jobId: String?, url: String?, at: String) {
                rows.append(NeedsRow(
                    id: "pr.\(pr.id)", pullRequestId: pr.id, runId: runId, title: pr.title,
                    subtitle: line([ident, repo, what]), phoneSubtitle: line([ident, what]),
                    glyph: glyph, tone: tone, action: action, jobId: jobId, url: url, at: at
                ))
            }
            if pr.mergeState == "conflict" {
                let event = events.first { $0.kind == "conflict" }
                let what = event.flatMap { e in
                    e.files.isEmpty ? nil : copy.conflictIn.replacingOccurrences(of: "{files}", with: listOf(e.files.map(fileName), 2))
                } ?? copy.waits["conflict"]!
                push(what, runId: nil, glyph: "pr-conflict", tone: "danger", action: nil, jobId: nil, url: nil, at: event?.createdAt ?? "")
                continue
            }
            if pr.mergeState == "held", let hold = pr.mergeHold, hold != "person" {
                let event = events.first { $0.kind == "held" }
                push(copy.holds[hold] ?? copy.holds["person"]!, runId: nil, glyph: "pr-hold", tone: "warning", action: .resume, jobId: nil, url: nil, at: event?.createdAt ?? "")
                continue
            }
            if pr.mergeState == "failing", let event = events.first(where: { $0.kind == "failing" }) {
                let job = present(event.ciJobId).flatMap { id in input.jobs.first { $0.id == id } }
                let log: QueueAction? = job != nil || present(event.jobUrl) != nil ? .openLog : nil
                push(
                    event.checks.isEmpty ? copy.waits["failing"]! : failedIn(event.checks),
                    runId: job?.runId, glyph: "ci-failed", tone: "danger", action: log, jobId: job?.id,
                    url: log != nil && job == nil ? event.jobUrl : nil, at: event.createdAt
                )
                continue
            }
            var names = Set<String>()
            var newestPerName: [Run] = []
            for run in runs where run.pullRequestId == pr.id && names.insert(run.name).inserted { newestPerName.append(run) }
            guard let red = newestPerName.first(where: { statusOf($0, input.jobs) == .failed }) else { continue }
            let jobs = failedJobs(red, input.jobs)
            push(
                jobs.isEmpty ? CiRun.statusLabel(.failed) : failedIn(jobs.map(\.check)),
                runId: red.id, glyph: "ci-failed", tone: "danger", action: jobs.isEmpty ? nil : .openLog,
                jobId: jobs.first?.id, url: nil, at: red.completedAt ?? red.startedAt ?? red.createdAt
            )
        }
        var seen = Set<String>()
        for run in runs where runKind(run, repos: input.repos) == .release {
            guard seen.insert("\(run.repositoryId)\u{0}\(run.name)").inserted, statusOf(run, input.jobs) == .failed else { continue }
            let jobs = failedJobs(run, input.jobs)
            let what = jobs.isEmpty ? CiRun.statusLabel(.failed) : failedIn(jobs.map(\.check))
            let repo = shortRepo(input.repos, run.repositoryId)
            rows.append(NeedsRow(
                id: "run.\(run.id)", pullRequestId: nil, runId: run.id,
                title: (run.trigger == "tag" ? present(run.ref) : nil) ?? run.title ?? run.name,
                subtitle: line([repo, Copy.kindWords["release"], what]), phoneSubtitle: line([repo, what]),
                glyph: "ci-failed", tone: "danger", action: jobs.isEmpty ? nil : .openLog,
                jobId: jobs.first?.id, url: nil, at: run.completedAt ?? run.startedAt ?? run.createdAt
            ))
        }
        return stableSorted(rows) { a, b in
            let (x, y) = (msOf(a.at) ?? 0, msOf(b.at) ?? 0)
            if x != y { return y < x ? -1 : 1 }
            return a.id == b.id ? 0 : jsLess(a.id, b.id) ? -1 : 1
        }
    }

    /// nav-badges.json destination `ci` (#EXP-2247): the Needs you rows,
    /// `attention`; none = no badge (live runs never badge).
    public static func ciBadge(_ input: Input) -> NavBadges.Value {
        NavBadges.Value(count: needsYou(input).count, tone: .attention)
    }

    /// RUNNING NOW (fixture `runningCases`): the live merge queue runs
    /// (`queue`'s Testing, per repository by name, oldest first), then the
    /// running and queued runs that are not the queue's, newest first.
    /// `repositoryId` limits both.
    public static func runningNow(_ input: Input, repositoryId: String? = nil) -> [LiveRow] {
        var rows: [LiveRow] = []
        for repo in queue(input) where repositoryId == nil || repo.repositoryId == repositoryId {
            let name = repo.title.split(separator: "/", omittingEmptySubsequences: false).last.map(String.init) ?? repo.title
            for now in repo.testing {
                let (glyph, tone) = statusTone(now.status)
                rows.append(LiveRow(
                    id: "train.\(now.trainId)",
                    title: now.title,
                    subtitle: [name, Copy.kindWords["train"] ?? "", now.subtitle].joined(separator: " · "),
                    phoneSubtitle: [name, now.eta ?? now.elapsed].joined(separator: " · "),
                    glyph: glyph, tone: tone,
                    meta: now.eta ?? now.elapsed,
                    progress: now.progress,
                    runId: now.runId
                ))
            }
        }
        let live = RunFilter(status: .running, repositoryId: repositoryId, source: nil)
        for row in runList(input, filter: live, kinds: [.pullRequest, .release, .branch]) {
            rows.append(LiveRow(
                id: "run.\(row.id)", title: row.title, subtitle: row.subtitle, phoneSubtitle: row.phoneSubtitle,
                glyph: row.glyph, tone: row.tone, meta: row.duration ?? Copy.waitingForRunner, progress: nil, runId: row.id
            ))
        }
        return rows
    }
}
