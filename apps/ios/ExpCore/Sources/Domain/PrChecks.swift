import Foundation

/// #EXP-1611: CI on a pull request, the UI ×4 (packages/domain-contract
/// fixtures/pr-checks.json CHECKS LIST is the spec; TS reference
/// `src/pr-checks.ts`, desktop `domain::pr_checks`, Android `PrChecks`). Pure:
/// reads the synced `pull_request_checks` rows + `pull_requests.checks_state`,
/// replayed by `PrChecksTests`.
public enum PrChecks {
    // MARK: - Copy (fixture `copy` / `testIds`)

    public enum Copy {
        public static let checks = "Checks"
        /// #EXP-2973: exactly one failing check, by name.
        public static let summaryFailed = "{name} failed"
        public static let summaryFailing = "{count} failing"
        public static let summaryRunning = "{count} running"
        public static let summaryPassed = "{count} passed"
        public static let first = "First"
        public static let firstBy = "First · {name}"
    }

    public enum TestIds {
        public static let checksMenu = "pr-checks-menu"
        public static let checkRow = "pr-check-row"
        public static let first = "pr-checks-first"
    }

    /// #EXP-2994 (FIRST): the PR's checks go first; `by` = the name (on the
    /// CI page's rows the user id) of who chose it.
    public struct First: Equatable, Sendable {
        public let by: String?

        public init(by: String?) { self.by = by }
    }

    /// `First · Ann`, the name when known: the Checks submenu's leading line,
    /// the run page's chip, a waiting run's list meta.
    public static func firstText(_ by: String?) -> String {
        guard let by, !by.isEmpty else { return Copy.first }
        return Copy.firstBy.replacingOccurrences(of: "{name}", with: by)
    }

    // MARK: - Rows

    /// The fields the UI reads off one check row.
    public struct Check: Equatable, Sendable {
        public let name: String
        public let status: String
        public let conclusion: String?
        public let startedAt: String?
        public let completedAt: String?
        public let detailsUrl: String?

        public init(
            name: String,
            status: String,
            conclusion: String? = nil,
            startedAt: String? = nil,
            completedAt: String? = nil,
            detailsUrl: String? = nil
        ) {
            self.name = name
            self.status = status
            self.conclusion = conclusion
            self.startedAt = startedAt
            self.completedAt = completedAt
            self.detailsUrl = detailsUrl
        }

        public init(_ entity: PullRequestCheckEntity) {
            self.init(
                name: entity.name, status: entity.status, conclusion: entity.conclusion,
                startedAt: entity.startedAt, completedAt: entity.completedAt, detailsUrl: entity.detailsUrl
            )
        }
    }

    public enum Glyph: String, Sendable, Equatable {
        case queued = "ci-queued"
        case running = "ci-running"
        case passed = "ci-passed"
        case failed = "ci-failed"
        case skipped = "ci-skipped"

        /// GLYPH ORDER: failed, running, queued, passed, skipped.
        var rank: Int {
            switch self {
            case .failed: return 0
            case .running: return 1
            case .queued: return 2
            case .passed: return 3
            case .skipped: return 4
            }
        }
    }

    public enum Tone: String, Sendable, Equatable {
        case muted, green, red
    }

    public struct ListRow: Equatable, Sendable {
        public let name: String
        public let glyph: Glyph
        public let tone: Tone
        /// nil = no value.
        public let duration: String?
        /// The logs (details_url); nil = the row is disabled.
        public let url: String?
    }

    public struct Summary: Equatable, Sendable {
        public let glyph: Glyph
        public let tone: Tone
        public let value: String
    }

    private static let failing = Set(DomainContract.prChecksFailingConclusions)

    public static func isFailing(status: String, conclusion: String?) -> Bool {
        guard status == DomainContract.prCheckStatusCompleted, let conclusion else { return false }
        return failing.contains(conclusion)
    }

    public static func isFailing(_ check: Check) -> Bool {
        isFailing(status: check.status, conclusion: check.conclusion)
    }

    /// #FEED-315: not settled = not completed, or `cancelled` (a push or a
    /// person stopped it; its re-run decides, never red).
    public static func isPending(_ check: Check) -> Bool {
        check.status != DomainContract.prCheckStatusCompleted || check.conclusion == DomainContract.prCheckConclusionCancelled
    }

    /// none (no rows) · failure (wins over pending) · pending (or cancelled) · success.
    public static func aggregate(_ checks: [Check]) -> String {
        if checks.isEmpty { return DomainContract.prChecksStateNone }
        if checks.contains(where: isFailing) { return DomainContract.prChecksStateFailure }
        if checks.contains(where: isPending) {
            return DomainContract.prChecksStatePending
        }
        return DomainContract.prChecksStateSuccess
    }

    // MARK: - Duration

    /// `42s` · `3m 5s` · `1h 2m` (floored; negative = 0s).
    public static func formatDuration(ms: Double) -> String {
        let seconds = max(0, Int((ms / 1000).rounded(.down)))
        if seconds < 60 { return "\(seconds)s" }
        let minutes = seconds / 60
        if minutes < 60 { return "\(minutes)m \(seconds % 60)s" }
        return "\(minutes / 60)h \(minutes % 60)m"
    }

    private static func ms(_ value: String?) -> Double? {
        guard let value, !value.isEmpty, let date = WireTimestamps.parse(value) else { return nil }
        return date.timeIntervalSince1970 * 1000
    }

    /// completed = completedAt - startedAt; in_progress = now - startedAt;
    /// else nil (queued, or no start).
    public static func checkDuration(_ check: Check, now: Date) -> String? {
        guard let started = ms(check.startedAt) else { return nil }
        if check.status == DomainContract.prCheckStatusCompleted {
            guard let completed = ms(check.completedAt) else { return nil }
            return formatDuration(ms: completed - started)
        }
        if check.status == DomainContract.prCheckStatusInProgress {
            return formatDuration(ms: now.timeIntervalSince1970 * 1000 - started)
        }
        return nil
    }

    // MARK: - Glyphs, list, summary

    public static func checkGlyph(status: String, conclusion: String?) -> (glyph: Glyph, tone: Tone) {
        if status == DomainContract.prCheckStatusQueued { return (.queued, .muted) }
        if status != DomainContract.prCheckStatusCompleted { return (.running, .muted) }
        if isFailing(status: status, conclusion: conclusion) { return (.failed, .red) }
        if conclusion == DomainContract.prCheckConclusionSuccess { return (.passed, .green) }
        return (.skipped, .muted)
    }

    /// The `…` menu's Checks rows: failed, running, queued, passed, skipped;
    /// ties by name (code-point order).
    public static func checksList(_ checks: [Check], now: Date) -> [ListRow] {
        checks
            .map { check -> ListRow in
                let (glyph, tone) = checkGlyph(status: check.status, conclusion: check.conclusion)
                let url = check.detailsUrl.flatMap { $0.isEmpty ? nil : $0 }
                return ListRow(
                    name: check.name, glyph: glyph, tone: tone,
                    duration: checkDuration(check, now: now), url: url
                )
            }
            .sorted { a, b in
                if a.glyph.rank != b.glyph.rank { return a.glyph.rank < b.glyph.rank }
                return Array(a.name.unicodeScalars.map(\.value))
                    .lexicographicallyPrecedes(b.name.unicodeScalars.map(\.value))
            }
    }

    /// The Checks entry's glyph + value; nil = no rows (no entry).
    public static func checksSummary(_ checks: [Check]) -> Summary? {
        func fill(_ template: String, _ count: Int) -> String {
            template.replacingOccurrences(of: "{count}", with: "\(count)")
        }
        switch aggregate(checks) {
        case DomainContract.prChecksStateFailure:
            // #EXP-2973: the ONE failing check by name, several as a count.
            let failing = checks.filter(isFailing)
            let value = failing.count == 1
                ? Copy.summaryFailed.replacingOccurrences(of: "{name}", with: failing[0].name)
                : fill(Copy.summaryFailing, failing.count)
            return Summary(glyph: .failed, tone: .red, value: value)
        case DomainContract.prChecksStatePending:
            let running = checks.filter(isPending).count
            return Summary(glyph: .running, tone: .muted, value: fill(Copy.summaryRunning, running))
        case DomainContract.prChecksStateSuccess:
            return Summary(glyph: .passed, tone: .green, value: fill(Copy.summaryPassed, checks.count))
        default:
            return nil
        }
    }

    // MARK: - #EXP-2512 HELD (fixture `copy.held`, `ciHeldText`, `prHeld`)

    /// Why a queued job waits: the declining runner's label (nil = unknown)
    /// and the reason kind (game | fullscreen | update | other).
    public struct Held: Equatable, Sendable {
        public let runner: String?
        public let reason: String

        public init(runner: String?, reason: String) {
            self.runner = runner
            self.reason = reason
        }
    }

    public enum HeldCopy {
        public static let runner = "Waiting for {runner}'s runner ({why})"
        public static let anyRunner = "Waiting for a paused runner ({why})"
        /// #EXP-2942: no runner is online or switched on (reason `offline`).
        public static let offline = "Waiting for a CI runner"
        /// #EXP-2866: only a team owner's runner may take it (reason `owner`).
        public static let owner = "Waiting for an owner's computer"
        public static let why: [String: String] = [
            "game": "paused: game",
            "fullscreen": "paused: full screen",
            "update": "paused: update",
            "other": "paused",
        ]
    }

    /// `Waiting for mint's runner (paused: game)`.
    public static func heldText(_ held: Held) -> String {
        if held.reason == "offline" { return HeldCopy.offline }
        if held.reason == "owner" { return HeldCopy.owner }
        let why = HeldCopy.why[held.reason] ?? HeldCopy.why["other"]!
        let runner = held.runner?.trimmingCharacters(in: .whitespaces) ?? ""
        let template = runner.isEmpty ? HeldCopy.anyRunner : HeldCopy.runner.replacingOccurrences(of: "{runner}", with: runner)
        return template.replacingOccurrences(of: "{why}", with: why)
    }

    /// A synced `ci_runs` row as `prHeld` reads it.
    public struct HeldRun: Equatable, Sendable {
        public let id: String
        public let pullRequestId: String?
        public let mergeTrainId: String?
        public let state: String

        public init(id: String, pullRequestId: String?, mergeTrainId: String?, state: String) {
            self.id = id
            self.pullRequestId = pullRequestId
            self.mergeTrainId = mergeTrainId
            self.state = state
        }
    }

    /// A synced `ci_jobs` row as `prHeld` reads it.
    public struct HeldJob: Equatable, Sendable {
        public let runId: String
        public let status: String
        public let position: Int
        public let heldBy: String?
        public let heldReason: String?

        public init(runId: String, status: String, position: Int, heldBy: String?, heldReason: String?) {
            self.runId = runId
            self.status = status
            self.position = position
            self.heldBy = heldBy
            self.heldReason = heldReason
        }
    }

    /// The PR's held wait: merge state `testing` = the jobs of its train's
    /// runs, `checks` = the jobs of its own pending runs, else none; the
    /// first queued job (run order, then position) carrying a held reason.
    public static func prHeld(
        state: String, pullRequestId: String, mergeTrainId: String?, runs: [HeldRun], jobs: [HeldJob]
    ) -> Held? {
        let mine: [HeldRun]
        switch state {
        case "testing":
            guard let mergeTrainId else { return nil }
            mine = runs.filter { $0.mergeTrainId == mergeTrainId }
        case "checks":
            mine = runs.filter { $0.pullRequestId == pullRequestId && $0.state == "pending" }
        default:
            return nil
        }
        for run in mine {
            let held = jobs
                .filter { $0.runId == run.id && $0.status == "queued" && !($0.heldReason ?? "").isEmpty }
                .min { $0.position < $1.position }
            if let held, let reason = held.heldReason {
                return Held(runner: held.heldBy, reason: ["game", "fullscreen", "update", "offline", "owner"].contains(reason) ? reason : "other")
            }
        }
        return nil
    }
}
