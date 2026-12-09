@testable import ExpCore
import Foundation
import XCTest

// #EXP-2444 (P4a of #EXP-2408): every export of the domain core's facade
// (`domain-ffi`, module `ExponentialDomainFFI`, compiled into ExpCore; since
// #EXP-2453 in every build, the SwiftPM package's too) called once THROUGH the Swift
// binding. This catches what the Rust replays cannot: names, optionals,
// enums, nested lists and Unicode crossing the C ABI. The behaviour itself is
// the fixtures' (replayed in `domain` and through the exports in
// `domain-ffi`); a case here asserts one representative answer.
// `testEveryExportHasASmokeCase` fails when `exports.json` names an export
// this table does not exercise (or the table names one that is gone).
// Mirrors Android's DomainFfiSmokeTest case for case.

final class DomainFfiSmokeTests: XCTestCase {
    let now = "2026-11-27T10:30:00.000Z"
    let jobNowMs: Int64 = 1_794_564_600_000 // 2026-11-13T10:10:00Z

    lazy var scenario: DcCiPageInput = try! ciPageScenario()
    func run(_ id: String) -> DcCiPageRun { scenario.runs.first { $0.id == id }! }
    let anyFilter = DcCiRunFilter(status: nil, repositoryId: nil, source: nil)

    let job = DcCiJob(
        id: "j1", check: "test (linux)", position: 0, status: "completed", conclusion: "failure", reason: nil,
        runnerLabel: "mint", startedAt: "2026-11-13T10:00:00.000Z", completedAt: "2026-11-13T10:08:25.000Z"
    )
    var passed: DcCiJob {
        var job = self.job
        job.id = "j0"
        job.check = "build"
        job.conclusion = "success"
        job.position = 1
        return job
    }
    let ciRun = DcCiRun(
        id: "r12", number: 12, name: "ci", state: "failure", error: nil, sha: "8f3c2a9d1e7b4c6a5f0e9d8c7b6a5f4e3d2c1b0a",
        startedAt: "2026-11-13T10:00:00.000Z", completedAt: "2026-11-13T10:12:40.000Z", refName: "exp/APP-33",
        provider: "exponential", externalUrl: nil, externalAccess: nil, title: nil, createdAt: nil
    )

    let route = DcCodeRoute(kind: .blob, refName: "main", path: "docs/README.md", selection: nil, plain: false)
    let repo = DcCodeRepo(fullName: "acme/engine", cloneUrl: "exp://acme/engine")
    let commit = #"{"sha":"8f3c2a9d1e7b","message":"Fix the café","authorName":"Mara Lind","authorLogin":"mara","authoredAt":"2026-11-29T09:00:00.000Z"}"#

    let patch = "@@ -1,2 +1,3 @@\n a\n-b\n+c\n+d"
    var unified: String { "diff --git a/src/café.rs b/src/café.rs\n--- a/src/café.rs\n+++ b/src/café.rs\n\(patch)\n" }
    lazy var file: DcDiffFile = try! diffParsePatch(path: "src/café.rs", status: .modified, patch: patch)

    func json(_ text: String) -> Any { try! JSONSerialization.jsonObject(with: Data(text.utf8), options: [.fragmentsAllowed]) }

    // #EXP-2452: the index (rows patched in, one call per recompute) answers what the one-shot snapshot
    // answers over the same rows.
    func query(_ tab: DcCiTab, _ input: DcCiPageInput) -> DcCiPageQuery {
        DcCiPageQuery(tab: tab, filter: anyFilter, kinds: nil, repositoryId: nil, now: input.now, utcOffsetMinutes: input.utcOffsetMinutes)
    }

    func whole(_ i: DcCiPageInput) -> DcCiPagePatch {
        DcCiPagePatch(
            viewerId: i.viewerId,
            runs: DcCiRunsPatch(order: i.runs.map(\.id), removed: [], rows: i.runs, at: []),
            jobs: DcCiJobsPatch(order: i.jobs.map(\.id), removed: [], rows: i.jobs, at: []),
            repos: DcCiReposPatch(order: i.repos.map(\.id), removed: [], rows: i.repos, at: []),
            pullRequests: DcCiPullRequestsPatch(order: i.pullRequests.map(\.id), removed: [], rows: i.pullRequests, at: []),
            sessions: DcCiSessionsPatch(order: i.sessions.map(\.id), removed: [], rows: i.sessions, at: []),
            runners: DcCiRunnersPatch(order: i.runners.map(\.id), removed: [], rows: i.runners, at: []),
            users: DcCiUsersPatch(order: i.users.map(\.id), removed: [], rows: i.users, at: []),
            trains: DcCiTrainsPatch(order: i.trains.map(\.id), removed: [], rows: i.trains, at: []),
            trainEvents: DcCiTrainEventsPatch(order: i.trainEvents.map(\.id), removed: [], rows: i.trainEvents, at: [])
        )
    }

    let allRuns = DcCiRunsFilter(status: .all, repositoryId: nil, branch: nil, event: nil)

    let noPatch = DcCiPagePatch(
        viewerId: nil, runs: nil, jobs: nil, repos: nil, pullRequests: nil, sessions: nil, runners: nil, users: nil, trains: nil, trainEvents: nil
    )

    // #EXP-2493 (P5a): the settings group.
    let schedule = DcAgentTrigger(id: "t1", enabled: true, kind: .schedule, cron: "0 9 * * *", tz: nil, name: nil, record: nil, op: nil, preset: nil, run: nil)
    var checkInTrigger: DcAgentTrigger {
        var trigger = schedule
        trigger.id = "t0"
        trigger.cron = "0 * * * *"
        trigger.preset = "1h"
        return trigger
    }
    let agents = [
        DcAgentRef(id: "b", teamId: "t-a", name: "Triage", role: "agent", ownerId: "u-x", sortOrder: 1),
        DcAgentRef(id: "me", teamId: "t-a", name: "Assistant", role: "assistant", ownerId: "u-me", sortOrder: 5),
        DcAgentRef(id: "a", teamId: "t-a", name: "Ärzte", role: "agent", ownerId: "u-x", sortOrder: 1),
    ]
    let member = DcMemberVoice(language: "en", voiceFile: "", voiceTranscript: "", wakePhrase: "")
    func voice(wakePhrase: String? = nil, clipId: String? = nil, clipName: String? = nil) -> DcAgentVoice {
        DcAgentVoice(language: nil, clipId: clipId, clipName: clipName, transcript: nil, wakePhrase: wakePhrase)
    }
    var wake: DcWakeInput {
        DcWakeInput(
            voiceDeviceId: "d-mac", agentId: "a-bro", wakeWord: true, wakeAgentIds: ["a-tri"], member: member,
            agents: [
                DcWakeAgent(id: "a-bro", role: "assistant", name: "Bro", voice: voice(wakePhrase: "Hey Brother")),
                DcWakeAgent(id: "a-tri", role: "agent", name: "Triage", voice: voice(wakePhrase: "Hey Triage")),
                DcWakeAgent(id: "a-ops", role: "agent", name: "Ops", voice: voice()),
            ]
        )
    }

    // swiftlint:disable:next function_body_length
    func smokes() -> [String: () throws -> Void] {
        [
            // ── ci_page ──
            "ci_page_copy": { XCTAssertEqual(try ciPageCopy(path: "title"), "CI") },
            "ci_page_test_id": { XCTAssertEqual(try ciPageTestId(key: "page"), "ci-page") },
            "ci_page_tab_label": { XCTAssertEqual(try ciPageTabLabel(tab: .train, phone: true), "Queue") },
            "ci_page_kind_filter_label": {
                XCTAssertEqual(try ciPageKindFilterLabel(kind: nil), "All kinds")
                XCTAssertEqual(try ciPageKindFilterLabel(kind: .pullRequest), "Pull requests")
            },
            "ci_page_source": { XCTAssertEqual(try ciPageSource(provider: "github"), .github) },
            "ci_page_status_tone": { XCTAssertEqual(try ciPageStatusTone(status: .running), DcCiStatusTone(glyph: "ci-running", tone: "info")) },
            "ci_page_is_mine": {
                XCTAssertFalse(try ciPageIsMine(run: self.run("r483"), viewerId: "nobody", pullRequests: self.scenario.pullRequests, sessions: self.scenario.sessions))
            },
            "ci_page_run_kind": { XCTAssertEqual(try ciPageRunKind(run: self.run("r483"), repos: self.scenario.repos), .pullRequest) },
            "ci_page_repo_name": { XCTAssertEqual(try ciPageRepoName(repos: self.scenario.repos, id: "repo-engine"), "acme/engine") },
            "ci_page_run_row": {
                let row = try ciPageRunRow(run: self.run("r483"), input: self.scenario)
                XCTAssertEqual(row.id, "r483")
                XCTAssertEqual(row.refName, "exp/APP-32")
                XCTAssertEqual(row.kind, .pullRequest)
            },
            "ci_page_run_list": {
                XCTAssertEqual(try ciPageRunList(input: self.scenario, filter: self.anyFilter, kinds: nil).count, self.scenario.runs.count)
                let failed = try ciPageRunList(input: self.scenario, filter: DcCiRunFilter(status: .failed, repositoryId: nil, source: nil), kinds: nil)
                XCTAssertTrue(!failed.isEmpty && failed.allSatisfy { $0.status == "failed" })
            },
            "ci_page_day_title": { XCTAssertEqual(try ciPageDayTitle(day: "2026-11-27", now: self.now, utcOffsetMinutes: 60), "Today") },
            "ci_page_run_groups": {
                let groups = try ciPageRunGroups(input: self.scenario, filter: self.anyFilter, kinds: [.release])
                XCTAssertTrue(!groups.isEmpty && groups.allSatisfy { $0.rows.allSatisfy { $0.kind == .release } })
            },
            "ci_page_repo_options": { XCTAssertEqual(try ciPageRepoOptions(input: self.scenario).first, DcOption(label: "All repositories", value: "all")) },
            "ci_page_runner_chip": { XCTAssertEqual(try ciPageRunnerChip(input: self.scenario), DcCiRunnerChip(label: "2 of 3 runners", online: true)) },
            "ci_page_runner_labels": { XCTAssertTrue(try ciPageRunnerLabels(runner: self.scenario.runners[0]).contains("linux")) },
            "ci_page_runner_rows": { XCTAssertEqual(try ciPageRunnerRows(input: self.scenario).count, self.scenario.runners.count) },
            "ci_page_tab_counts": { XCTAssertEqual(try ciPageTabCounts(input: self.scenario), DcCiTabCounts(overview: 2, train: 5, runners: 3)) },
            "ci_page_needs_you": { XCTAssertEqual(try ciPageNeedsYou(input: self.scenario).count, 2) },
            "ci_page_badge": { XCTAssertEqual(try ciPageBadge(input: self.scenario), DcCountBadge(count: 2, tone: "attention")) },
            "ci_page_running_now": { XCTAssertEqual(try ciPageRunningNow(input: self.scenario, repositoryId: nil).first?.id, "train.train-91") },
            "ci_page_typical_train_ms": {
                XCTAssertEqual(try ciPageTypicalTrainMs(input: self.scenario, repositoryId: "repo-engine"), 420_000)
                XCTAssertNil(try ciPageTypicalTrainMs(input: self.scenario, repositoryId: "repo-mobile"))
            },
            "ci_page_train_eta": { XCTAssertEqual(try ciPageTrainEta(typicalMs: 420_000, elapsedMs: 100_000), DcCiTrainEta(eta: "about 6 min left", progress: 23)) },
            "ci_page_queue": { XCTAssertTrue(try ciPageQueue(input: self.scenario).contains { $0.repositoryId == "repo-engine" }) },
            "ci_page_run_context": {
                let context = try ciPageRunContext(run: self.run("r91"), input: self.scenario)
                XCTAssertEqual(context.kind, .train)
                XCTAssertEqual(context.title, "Testing #211, #212, #213 together")
            },
            "ci_page_scenario": { XCTAssertEqual(self.scenario.viewerId, "u-me") },
            "ci_page_snapshot": {
                let snap = try ciPageSnapshot(input: self.scenario, tab: .runners, filter: DcCiRunFilter(status: nil, repositoryId: nil, source: nil), kinds: nil, repositoryId: nil)
                XCTAssertEqual(snap.runnerRows.count, self.scenario.runners.count)
                XCTAssertEqual(snap.tabCounts, try ciPageTabCounts(input: self.scenario))
                XCTAssertTrue(snap.queue.isEmpty && snap.needsYou.isEmpty)
            },
            // #EXP-2665: THE runs list, its pickers, the running-jobs badge.
            "ci_page_runs": {
                let rows = try ciPageRuns(input: self.scenario, filter: self.allRuns)
                XCTAssertEqual(rows.prefix(2).map(\.row.id), ["r91", "r483"])
                XCTAssertEqual(rows.first?.phoneDetail, "engine · main")
            },
            "ci_page_runs_repo_options": { XCTAssertEqual(try ciPageRunsRepoOptions(input: self.scenario).first, DcOption(label: "All repositories", value: "all")) },
            "ci_page_runs_branch_options": {
                XCTAssertEqual(try ciPageRunsBranchOptions(input: self.scenario, repositoryId: nil).map(\.value), ["all", "main", "exp/APP-32", "exp/APP-33", "exp/spike"])
            },
            "ci_page_runs_snapshot": {
                let snap = try ciPageRunsSnapshot(input: self.scenario, filter: self.allRuns, repositoryId: "repo-engine")
                XCTAssertTrue(snap.repoOptions.isEmpty && snap.rows.allSatisfy { $0.row.repositoryId == "repo-engine" })
            },
            "ci_page_running_jobs": {
                XCTAssertEqual(try ciPageRunningJobs(runs: self.scenario.runs, jobs: self.scenario.jobs), DcCountBadge(count: 2, tone: "muted"))
            },
            "DcCiPageIndex.runs": {
                XCTAssertEqual(
                    try DcCiPageIndex().runs(query: DcCiRunsQuery(filter: self.allRuns, repositoryId: nil, now: self.scenario.now), patch: self.whole(self.scenario)),
                    try ciPageRunsSnapshot(input: self.scenario, filter: self.allRuns, repositoryId: nil)
                )
            },
            "DcCiPageIndex.new": {
                XCTAssertEqual(try DcCiPageIndex().snapshot(query: self.query(.runners, self.scenario), patch: self.noPatch).tabCounts.runners, 0)
            },
            "DcCiPageIndex.snapshot": {
                let index = DcCiPageIndex()
                // Whole, then a clock tick with no rows, then one run changed in place.
                for tab in [DcCiTab.overview, .train, .runners] {
                    XCTAssertEqual(
                        try index.snapshot(query: self.query(tab, self.scenario), patch: tab == .overview ? self.whole(self.scenario) : self.noPatch),
                        try ciPageSnapshot(input: self.scenario, tab: tab, filter: self.anyFilter, kinds: nil, repositoryId: nil)
                    )
                }
                var later = self.scenario
                later.now = "2026-11-27T10:31:00.000Z"
                later.runs[0].state = "failure"
                var flip = self.noPatch
                flip.runs = DcCiRunsPatch(order: nil, removed: [], rows: [later.runs[0]], at: [-1])
                XCTAssertEqual(
                    try index.snapshot(query: self.query(.overview, later), patch: flip),
                    try ciPageSnapshot(input: later, tab: .overview, filter: self.anyFilter, kinds: nil, repositoryId: nil)
                )
                // A row it does not hold: Stale, nothing applied.
                var stale = self.noPatch
                stale.runs = DcCiRunsPatch(order: nil, removed: ["nope"], rows: [], at: [])
                XCTAssertThrowsError(try index.snapshot(query: self.query(.overview, later), patch: stale)) { error in
                    guard let error = error as? DcError, case .Stale = error else { return XCTFail("not stale") }
                }
            },
            // ── ci_run ──
            "ci_run_copy": { XCTAssertEqual(try ciRunCopy(path: "title"), "Run #{number}") },
            "ci_run_test_id": { XCTAssertEqual(try ciRunTestId(key: "page"), "ci-run") },
            "ci_run_limits": {
                XCTAssertEqual(try ciRunLimits().logMaxLinesPhone, 20)
                XCTAssertEqual(try ciRunLimits().jobFilterAbove, 8)
            },
            "ci_run_title": { XCTAssertEqual(try ciRunTitle(number: 482), "Run #482") },
            "ci_run_status": { XCTAssertEqual(try ciRunStatus(state: "failure", jobs: [self.job, self.passed]), .failed) },
            "ci_run_status_tone": { XCTAssertEqual(try ciRunStatusTone(status: .running), .info) },
            "ci_run_job_status": { XCTAssertEqual(try ciRunJobStatus(status: "queued", conclusion: nil), .queued) },
            "ci_run_job_rows": {
                let rows = try ciRunJobRows(jobs: [self.job, self.passed], nowMs: self.jobNowMs)
                XCTAssertEqual(rows.map(\.id), ["j1", "j0"])
                XCTAssertEqual(rows.first?.glyph, .failed)
            },
            "ci_run_jobs_caption": { XCTAssertEqual(try ciRunJobsCaption(jobs: [self.job, self.passed]), "1 failed · 1 passed") },
            "ci_run_job_summary": { XCTAssertEqual(try ciRunJobSummary(job: self.job, nowMs: self.jobNowMs), "Failed after 8m 25s on mint") },
            "ci_run_chips": {
                let chips = try ciRunChips(run: self.ciRun, jobs: [self.job], pullRequest: DcCiPullRequest(number: 213, base: "main"), author: "Mara Lind", nowMs: self.jobNowMs)
                XCTAssertEqual(chips.first { $0.id == "ref" }?.label, "exp/APP-33 → main")
                XCTAssertEqual(chips.first { $0.id == "runner" }?.label, "mint")
            },
            "ci_run_failure_summary": {
                XCTAssertEqual(try ciRunFailureSummary(check: "build", log: "ok\n##[error]Error: boom\n"), DcCiFailureSummary(title: "Failed in build", message: "Error: boom"))
            },
            "ci_run_default_job": { XCTAssertEqual(try ciRunDefaultJob(jobs: [self.passed, self.job], requested: nil), "j1") },
            "ci_run_steps_of": {
                let steps = try ciRunStepsOf(stepsJson: #"[{"name":"Checkout","status":"completed","conclusion":"success","startedAt":1,"completedAt":4001},{"bad":1}]"#)
                XCTAssertEqual(steps, [DcCiStep(name: "Checkout", status: "completed", conclusion: "success", startedAt: 1, completedAt: 4001)])
            },
            "ci_run_steps": {
                let items = try ciRunSteps(steps: [DcCiStep(name: "Checkout", status: "completed", conclusion: "success", startedAt: 0, completedAt: 4000)], nowMs: 5000)
                XCTAssertEqual(items, [DcCiTraceItem(title: "Checkout", status: .done, description: "4s")])
            },
            // #EXP-2665: the JobGraph and the LogView's sections.
            "ci_run_job_graph": {
                let graph = try ciRunJobGraph(
                    jobs: [DcCiGraphJobInput(job: self.passed, key: "build", needs: []), DcCiGraphJobInput(job: self.job, key: "test", needs: ["build"])],
                    nowMs: self.jobNowMs
                )
                XCTAssertEqual(graph.first { $0.id == "j1" }?.needs, ["j0"])
                XCTAssertEqual(graph.first { $0.id == "j1" }?.status, "failed")
            },
            "ci_run_log_lines": { XCTAssertEqual(try ciRunLogLines(text: "a\nb\n"), ["a", "b"]) },
            "ci_run_log_sections": {
                let steps = [DcCiStep(name: "Checkout", status: "completed", conclusion: "success", startedAt: 0, completedAt: 4000)]
                XCTAssertEqual(
                    try ciRunLogSections(text: "##[group]Checkout abc\n##[endgroup]\n##[group]Build\n##[error]boom\n", steps: steps, jobRunning: false, nowMs: 5000),
                    [DcCiLogSection(status: "passed", duration: "4s"), DcCiLogSection(status: "failed", duration: nil)]
                )
            },
            "ci_run_log_view": { XCTAssertEqual(try ciRunLogView(text: "ok\n##[error]boom\n").highlight, [2]) },
            // #EXP-2453: the run page's reads in one call.
            "ci_run_page": {
                let page = try ciRunPage(
                    run: self.ciRun, jobs: [self.passed, self.job], pullRequest: nil, author: "Mara Lind", nowMs: self.jobNowMs,
                    selected: nil, selectedSteps: [], log: "ok\n##[error]Error: boom\n"
                )
                XCTAssertEqual(page.selected, "j1")
                XCTAssertEqual(page.jobStatuses, [.passed, .failed])
                XCTAssertEqual(page.selectedSummary, "Failed after 8m 25s on mint")
                XCTAssertEqual(page.failureSummary, DcCiFailureSummary(title: "Failed in test (linux)", message: "Error: boom"))
            },
            "ci_run_actions": { XCTAssertEqual(try ciRunActions(run: self.ciRun), DcCiRunActions(primary: .rerunFailed, fix: true, menu: ["rerunAll"])) },
            "ci_run_fix_prompt": {
                XCTAssertTrue(try ciRunFixPrompt(run: self.ciRun, repository: "acme/engine", job: "test (linux)", log: "boom").hasPrefix("CI run #12 (ci) failed on acme/engine"))
            },
            "ci_run_link": {
                XCTAssertEqual(try ciRunLink(path: "/t/acme/ci/r1?job=j2"), DcCiRunLink(teamSlug: "acme", runId: "r1", jobId: "j2"))
                XCTAssertNil(try ciRunLink(path: "/t/acme/issues"))
            },
            "runner_copy": { XCTAssertFalse(try runnerCopy(path: "section").isEmpty) },
            "runner_test_id": { XCTAssertEqual(try runnerTestId(key: "section"), "runner-settings") },
            "runner_settings": {
                let settings = try runnerSettings(runnerJson: #"{"enabled":true,"labels":["gpu"]}"#)
                XCTAssertTrue(settings.enabled)
                XCTAssertEqual(settings.labels, ["gpu"])
                XCTAssertFalse(try runnerSettings(runnerJson: nil).enabled)
            },
            "runner_limits": { XCTAssertEqual(try runnerLimits().labels, 16) },
            "runner_timeout_options": { XCTAssertFalse(try runnerTimeoutOptions().isEmpty) },
            "runner_memory_options": { XCTAssertFalse(try runnerMemoryOptions().isEmpty) },
            "runner_normalize_label": {
                XCTAssertEqual(try runnerNormalizeLabel(input: "  Big-Disk "), "big-disk")
                XCTAssertNil(try runnerNormalizeLabel(input: "-no"))
            },
            "runner_unsupported": { XCTAssertTrue(try runnerUnsupported(kind: "desktop", platform: "macos")) },
            "runner_notice": { XCTAssertEqual(try runnerNotice(client: "ios", caps: ["ci-runner"], kind: "desktop", platform: "linux"), .phone) },
            "runner_onboarding_label": { XCTAssertFalse(try runnerOnboardingLabel().isEmpty) },
            "runner_onboarding_rows": {
                let rows = try runnerOnboardingRows(devices: [
                    DcRunnerDevice(id: "d1", label: "mint", kind: "desktop", platform: "linux", caps: ["ci-runner"], runnerJson: #"{"enabled":true}"#),
                    DcRunnerDevice(id: "d2", label: "phone", kind: "phone", platform: "ios", caps: [], runnerJson: nil),
                ])
                XCTAssertEqual(rows, [DcRunnerOnboardingRow(deviceId: "d1", title: "mint", notice: nil, checked: true, disabled: false)])
            },
            "runner_os_label": { XCTAssertEqual(try runnerOsLabel(platform: "darwin"), "mac") },
            // ── code_view ──
            "code_view_copy": { XCTAssertEqual(try codeViewCopy(path: "ref"), "Branch or tag") },
            "code_view_events": { XCTAssertTrue(try codeViewEvents().contains("code-open")) },
            "code_view_screen": {
                var root = self.route
                root.kind = .tree
                root.path = ""
                let screen = try codeViewScreen(input: DcCodeViewInput(
                    repo: self.repo, route: root, phone: true, now: self.now, refsJson: nil, refMatchesJson: nil, folderJson: nil,
                    lastCommitsJson: nil, readmeJson: nil, blobJson: nil, blameJson: nil, filesJson: nil, expanded: [], query: "",
                    commitCount: nil, pending: ["refs"]
                ))
                XCTAssertEqual(screen.title, "acme/engine")
                XCTAssertTrue(screen.tabs)
                XCTAssertNotNil((self.json(screen.treeJson) as? [String: Any])?["component"])
            },
            "code_commits_tree": {
                let tree = try codeCommitsTree(input: DcCodeCommitsInput(
                    repo: self.repo, refName: "main", path: "", phone: false, utcOffsetMinutes: 60, refsJson: nil, refMatchesJson: nil,
                    logJson: #"{"commits":[\#(self.commit)],"next":null}"#, loadingMore: false, pending: []
                ))
                XCTAssertEqual((self.json(tree) as? [String: Any])?["id"] as? String, "commits")
            },
            "code_rank_goto_paths": { XCTAssertEqual(try codeRankGotoPaths(paths: ["docs/main.md", "src/main.rs"], query: "main.rs"), ["src/main.rs"]) },
            "code_base_name": { XCTAssertEqual(try codeBaseName(path: "docs/README.md"), "README.md") },
            "code_parent_path": { XCTAssertEqual(try codeParentPath(path: "docs/README.md"), "docs") },
            "code_splat_candidates": { XCTAssertEqual(try codeSplatCandidates(splat: "a/b"), ["a/b", "a"]) },
            "code_parse_splat": { XCTAssertEqual(try codeParseSplat(splat: "release/0.4/src", refNames: ["release/0.4"]), DcCodeSplat(refName: "release/0.4", path: "src")) },
            "code_href": { XCTAssertEqual(try codeHref(kind: "tree", refName: "main", path: "src/pack", selection: nil), "tree/main/src/pack") },
            "code_format_bytes": { XCTAssertEqual(try codeFormatBytes(bytes: 612), "612 B") },
            "code_group_thousands": { XCTAssertEqual(try codeGroupThousands(value: 12345), "12,345") },
            "code_loc": { XCTAssertEqual(try codeLoc(text: "a\n\n b\n"), 2) },
            "code_short_age": { XCTAssertFalse(try codeShortAge(at: "2026-11-26T10:30:00.000Z", now: self.now).isEmpty) },
            "code_is_markdown_path": { XCTAssertTrue(try codeIsMarkdownPath(path: "docs/README.md")) },
            "code_short_sha": { XCTAssertEqual(try codeShortSha(sha: "8f3c2a9d1e7b"), "8f3c2a9") },
            "code_commit_author": { XCTAssertEqual(try codeCommitAuthor(commitJson: self.commit), "Mara Lind") },
            "code_blob_info": {
                let blob = #"{"commit":"c","path":"README.md","sha":"s","size":467,"rawUrl":"","downloadUrl":"","kind":"text","text":"a\n","lines":1}"#
                XCTAssertTrue(try codeBlobInfo(blobJson: blob).contains("467 B"))
            },
            "code_commit_days": {
                let days = try codeCommitDays(commitsJson: "[\(self.commit)]", utcOffsetMinutes: 60)
                XCTAssertEqual(days.count, 1)
                XCTAssertEqual((self.json(days[0].commitsJson[0]) as? [String: Any])?["message"] as? String, "Fix the café")
            },
            "code_has_commits": {
                XCTAssertEqual(try codeHasCommits(refsJson: #"{"refs":[]}"#), false)
                XCTAssertNil(try codeHasCommits(refsJson: nil))
            },
            "code_tree_items": {
                let items = self.json(try codeTreeItems(paths: ["src/a.rs", "README.md"], open: ["src"])) as? [[String: Any]]
                XCTAssertEqual(items?.first?["id"] as? String, "src")
            },
            "code_tree_open": { XCTAssertEqual(try codeTreeOpen(route: self.route, expanded: ["x"]), ["docs", "x"]) },
            "code_file_modes": {
                let modes = try codeFileModes(route: self.route)
                XCTAssertEqual(modes.items.map(\.value), ["preview", "code", "blame"])
                XCTAssertEqual(modes.value, "preview")
            },
            "code_splat_max_candidates": { XCTAssertEqual(try codeSplatMaxCandidates(), 16) },
            // ── diff ──
            "diff_line_max": { XCTAssertEqual(try diffLineMax(), Int32.max) },
            "diff_parse": {
                let parsed = try diffParse(text: self.unified)
                XCTAssertEqual(parsed.files.map(\.path), ["src/café.rs"])
                XCTAssertEqual(parsed.files.first?.additions, 2)
            },
            // #EXP-2453: the same parse as one byte payload (the diff screen).
            "diff_parse_compact": {
                let bytes = [UInt8](try diffParseCompact(text: self.unified))
                let path = Array("src/café.rs".utf8)
                XCTAssertEqual(Array(bytes[0..<12]), [0xFF, 0xFF, 0xFF, 0xFF, 1, 0, 0, 0, UInt8(path.count), 0, 0, 0])
                XCTAssertEqual(Array(bytes[12..<(12 + path.count)]), path)
                XCTAssertEqual(Diff.parse(self.unified), Diff.Parsed(try diffParse(text: self.unified)))
            },
            "diff_parse_patch": { XCTAssertEqual(self.file.hunks.first?.lines.map(\.kind), [.context, .del, .add, .add]) },
            "diff_from_pull_file": {
                let pulled = try diffFromPullFile(filename: "b.rs", previousFilename: "a.rs", status: "renamed", additions: 3, deletions: 1, patch: nil)
                XCTAssertEqual(pulled.status, .renamed)
                XCTAssertEqual(pulled.previousPath, "a.rs")
                XCTAssertEqual(pulled.additions, 3)
            },
            "diff_totals": { XCTAssertEqual(try diffTotals(files: [self.file, self.file]), DcDiffTotals(files: 2, additions: 4, deletions: 2)) },
            "diff_merge_files_by_path": { XCTAssertEqual(try diffMergeFilesByPath(files: [self.file, self.file]).first?.hunks.count, 2) },
            "diff_unchanged_before": { XCTAssertEqual(try diffUnchangedBefore(first: self.file.hunks[0]), 0) },
            "diff_unchanged_between": {
                var later = self.file.hunks[0]
                later.newStart = 10
                XCTAssertEqual(try diffUnchangedBetween(prev: self.file.hunks[0], next: later), 6)
            },
            "diff_unchanged_label": { XCTAssertEqual(try diffUnchangedLabel(n: 1), "1 unchanged line") },
            "diff_additions_label": { XCTAssertEqual(try diffAdditionsLabel(n: 12), "+12") },
            "diff_deletions_label": { XCTAssertEqual(try diffDeletionsLabel(n: 3), "−3") },
            "diff_summary_label": { XCTAssertEqual(try diffSummaryLabel(files: 1, additions: 2, deletions: 1), "1 file +2 −1") },
            "diff_render": { XCTAssertFalse(try diffRender(parsed: diffParse(text: self.unified)).isEmpty) },
            // #EXP-2453: the same tree over bytes (`DiffTree.fileTree`).
            "diff_file_tree_compact": {
                let files = Diff.parse(self.unified).files + [Diff.File(path: "src/b.rs", additions: 1), Diff.File(path: "README.md")]
                let compact = try DiffTree.Node.tree(compact: diffFileTreeCompact(files: DiffTree.Node.compact(files), query: ""))
                XCTAssertEqual(compact, try diffFileTree(files: files.map(\.dc), query: "").map(DiffTree.Node.init))
                XCTAssertEqual(compact.first?.kind, .dir)
            },
            "diff_file_tree": {
                let tree = try diffFileTree(files: [self.file], query: "")
                XCTAssertEqual(tree.first?.kind, .dir)
                XCTAssertEqual(tree.first?.children.first?.index, 0)
            },
            "diff_render_tree": { XCTAssertFalse(try diffRenderTree(nodes: diffFileTree(files: [self.file], query: "")).isEmpty) },
            // ── agent_settings ──
            "agent_settings_spec": {
                let spec = try agentSettingsSpec()
                XCTAssertEqual(spec.copy.title, "Agents")
                XCTAssertEqual(spec.copy.eventTexts[spec.copy.eventNames.firstIndex(of: "issue.created")!], "When an issue is created")
                XCTAssertEqual(spec.assistant.defaultSchedule, "1h")
                XCTAssertEqual(spec.voice.wakeWord, "Wake word")
            },
            "agent_trigger_texts": {
                var paused = self.schedule
                paused.enabled = false
                paused.run = DcTriggerRun(agent: nil, records: true, recordsOp: "create", recordsKind: "lead", action: nil, upstream: nil, tool: nil)
                let texts = try agentTriggerTexts(triggers: [self.schedule, paused])
                XCTAssertEqual(texts[0].summary, "Every day at 09:00")
                XCTAssertNil(texts[0].detail)
                XCTAssertEqual(texts[1].summary, "Every day at 09:00 · Paused")
                XCTAssertEqual(texts[1].detail, "Runs records.create lead")
            },
            "agent_check_in": {
                let checkIn = try agentCheckIn(triggers: [self.checkInTrigger, self.schedule])
                XCTAssertEqual(checkIn.value, "1h")
                XCTAssertEqual(checkIn.listed, [1])
            },
            "agent_with_check_in": {
                var zoned = self.checkInTrigger
                zoned.tz = "Europe/Vienna"
                let edit = try agentWithCheckIn(triggers: [self.schedule, zoned], id: "daily", tz: "UTC")
                XCTAssertEqual(edit.front?.id, "t0")
                XCTAssertEqual(edit.front?.tz, "Europe/Vienna")
                XCTAssertEqual(edit.front?.cron, "0 9 * * *")
                XCTAssertEqual(edit.kept, [0])
                XCTAssertNil(try agentWithCheckIn(triggers: [self.checkInTrigger], id: "off", tz: nil).front)
            },
            "agent_validate_form": {
                XCTAssertEqual(try agentValidateForm(name: "  ", deviceId: nil, instructions: "").map(\.field), ["identity", "device"])
                XCTAssertTrue(try agentValidateForm(name: "Triage", deviceId: "dev-1", instructions: "").isEmpty)
            },
            "agent_account_value": {
                let options = [
                    DcAccountOption(id: "p-1", agent: "claude", email: "a@x", isLastUsed: true),
                    DcAccountOption(id: "p-2", agent: "codex", email: "b@x", isLastUsed: false),
                ]
                XCTAssertEqual(try agentAccountValue(options: options, account: "p-2", cli: nil), 1)
                XCTAssertEqual(try agentAccountValue(options: options, account: nil, cli: nil), 0)
                XCTAssertNil(try agentAccountValue(options: [], account: nil, cli: nil))
            },
            "agent_runs_on_rows": {
                let rows = try agentRunsOnRows(
                    devices: [DcRunsOnDevice(deviceId: "d-1", kind: "desktop", online: false), DcRunsOnDevice(deviceId: "d-2", kind: "server", online: true)],
                    boundId: "gone", assistant: true
                )
                XCTAssertEqual(rows.map(\.id), ["gone", "d-1"])
                XCTAssertEqual(rows[1].description, "Offline")
                XCTAssertTrue(rows[1].disabled)
            },
            "agent_model_value": { XCTAssertEqual(try agentModelValue(model: "opus", cli: "claude"), "opus") },
            "agent_mcp_servers_value": { XCTAssertEqual(try agentMcpServersValue(names: ["a", "b", "c"]), "a, b +1") },
            "agent_ordered": { XCTAssertEqual(try agentOrdered(agents: self.agents, me: "u-me"), [1, 0, 2]) },
            "agent_in_team": { XCTAssertEqual(try agentInTeam(agents: self.agents, teamId: "t-a", teamIds: ["t-a"], me: "u-me"), [0, 1, 2]) },
            "agent_pick": {
                XCTAssertEqual(try agentPick(agents: self.agents, teamId: "t-a", teamIds: ["t-a"], me: "u-me", pageAgentId: "page"), "me")
                XCTAssertEqual(try agentPick(agents: self.agents, teamId: "t-b", teamIds: ["t-a", "t-b"], me: "u-me", pageAgentId: "page"), "page")
            },
            "agent_assignee_order": { XCTAssertEqual(try agentAssigneeOrder(agents: self.agents), [0, 2, 1]) },
            "agent_lead_order": {
                let members = [DcMemberRef(id: "u3", name: "Zoe", email: nil), DcMemberRef(id: "u2", name: "Ann", email: nil), DcMemberRef(id: "u1", name: "Ann", email: nil)]
                XCTAssertEqual(try agentLeadOrder(members: members), [2, 1, 0])
            },
            "agent_chat_member_order": {
                let members = [DcMemberRef(id: "u-z", name: nil, email: "zed@x"), DcMemberRef(id: "u-a", name: "Alex", email: "alex@x")]
                XCTAssertEqual(try agentChatMemberOrder(members: members), [1, 0])
            },
            "agent_chat_teams": {
                XCTAssertEqual(try agentChatTeams(ownTeamId: "t-a", syncedTeamIds: ["t-a", "t-b"], pickedTeamIds: ["t-b"]), ["t-a"])
                XCTAssertEqual(try agentChatTeams(ownTeamId: "t-p", syncedTeamIds: ["t-a", "t-b"], pickedTeamIds: ["t-b"]), ["t-b"])
            },
            "agent_voice_of": {
                let resolved = try agentVoiceOf(role: "agent", name: "Sloppy", voice: self.voice(clipId: "c-1", clipName: "sloppy.wav"), member: self.member)
                XCTAssertEqual(resolved.clip, .attachment(attachmentId: "c-1"))
                XCTAssertEqual(resolved.clipLabel, "sloppy.wav")
                XCTAssertEqual(resolved.language, "en")
            },
            "agent_wake_listeners": { XCTAssertEqual(try agentWakeListeners(input: self.wake).map(\.agentId), ["a-bro", "a-tri"]) },
            "agent_wake_row": {
                let row = try agentWakeRow(input: self.wake, agentId: "a-tri")
                XCTAssertTrue(row.on)
                XCTAssertTrue(row.listening)
                XCTAssertNil(row.error)
                XCTAssertFalse(try agentWakeRow(input: self.wake, agentId: "a-ops").on)
            },
            "agent_wake_toggle": {
                XCTAssertEqual(try agentWakeToggle(input: self.wake, agentId: "a-ops", on: true).wakeAgentIds, ["a-tri", "a-ops"])
                let gone = try agentWakeToggle(input: self.wake, agentId: "a-gone", on: true)
                XCTAssertEqual(gone.wakeAgentIds, ["a-tri"])
                XCTAssertNil(gone.error)
            },
            // ── dock ──
            "dock_spec": {
                let spec = try dockSpec()
                XCTAssertEqual(spec.queuedMany, "{count} queued")
                XCTAssertEqual(spec.stackVisible, 3)
                XCTAssertEqual(spec.stackScaleStep, 0.05)
                XCTAssertEqual(spec.autoOpenGraceMs, 1500)
            },
            "dock_rows": {
                let rows = try dockRows(sources: [
                    .ask(id: "p1", plan: true, text: "# Fold the **café** [menu](u)", sessionName: "Ask dock", questions: 2, createdAt: 20),
                    .queued(messages: [DcDockEntry(id: "m1", text: "hi"), DcDockEntry(id: "m2", text: "yo")]),
                    .tasks(queue: DcDockQueue(todoTitle: "3 to do", items: [DcDockQueueItem(label: "Measure", description: "2m")], completedTitle: "1 done"), sessionName: "Child"),
                ])
                XCTAssertEqual(rows.map(\.id), ["queued", "tasks", "p1"])
                XCTAssertEqual(rows[0].label, "2 queued")
                XCTAssertEqual(rows[1].caption, "Child · 1 done")
                XCTAssertEqual(rows[2].title, "Fold the café menu")
                XCTAssertEqual(rows[2].meta, "2 questions")
                XCTAssertEqual(rows[2].tint, .plan)
            },
            "dock_layout": {
                let cards = ["a", "b", "c", "d"].map { DcDockCard(id: $0, expandable: $0 != "d") }
                let pile = try dockLayout(cards: cards, expanded: false, openId: "d")
                XCTAssertEqual(pile.mode, .pile)
                XCTAssertEqual(pile.frontId, "d")
                XCTAssertNil(pile.openId)
                XCTAssertEqual(pile.hidden, 1)
                XCTAssertEqual(try dockLayout(cards: cards, expanded: true, openId: "a").mode, .fanned)
            },
            "dock_auto_open": {
                let cards = [DcDockKindCard(id: "p", kind: .plan), DcDockKindCard(id: "q", kind: .question)]
                XCTAssertEqual(try dockAutoOpen(previous: ["p"], cards: cards), "q")
            },
            "dock_suggestion_sources": {
                let rows = [DcDockSuggestionsRow(id: "m4", header: "3 suggested tasks · 1 started", items: [DcDockEntry(id: "started", text: "a"), DcDockEntry(id: "open", text: "b")])]
                XCTAssertEqual(try dockSuggestionSources(rows: rows), [.suggestions(id: "m4", label: "3 suggested tasks", caption: "1 started", title: "b", open: 1)])
            },
            "dock_chat_dock_queue": {
                let candidates = [
                    DcChatQueueCandidate(sessionId: "a", name: "A", root: false, ended: false, activeAt: 50, open: true),
                    DcChatQueueCandidate(sessionId: "b", name: "B", root: false, ended: false, activeAt: 70, open: true),
                ]
                XCTAssertEqual(try dockChatDockQueue(candidates: candidates), DcChatDockQueue(sessionId: "b", sessionName: "B"))
            },
            "dock_chat_queue_probe": {
                let children = [DcChatQueueProbe(sessionId: "a", activeAt: 100, state: .closed), DcChatQueueProbe(sessionId: "b", activeAt: 50, state: .unknown)]
                XCTAssertEqual(try dockChatQueueProbe(rootOpen: false, children: children), "b")
                XCTAssertNil(try dockChatQueueProbe(rootOpen: true, children: children))
            },
            "dock_chat_queue_child_state": {
                XCTAssertEqual(try dockChatQueueChildState(open: false, remembered: false, stream: DcChildStream(phase: .live, replayed: false, attachedMs: 15000)), .closed)
                XCTAssertEqual(try dockChatQueueChildState(open: false, remembered: false, stream: nil), .unknown)
            },
            // ── prompts ──
            "prompts_render": {
                let prompt = try promptsRender(request: .deleteIssues(count: 3))
                XCTAssertEqual(prompt.title, "Move 3 issues to trash?")
                XCTAssertEqual(prompt.actions.last?.role, .destructive)
                XCTAssertEqual(prompt.focus, "cancel")
                XCTAssertEqual(try promptsRender(request: .removePasskey(name: nil)).title, "Remove the passkey \"Passkey\"?")
                XCTAssertEqual(try promptsRender(request: .stopRun).actions.first?.role, .cancel)
            },
            "prompts_specs": {
                let specs = try promptsSpecs()
                XCTAssertEqual(specs.first?.id, "delete-issue")
                XCTAssertTrue(specs.first { $0.id == "delete-issues" }!.copyKeys.contains("titleMany"))
            },
            "prompts_destructive_tool": {
                XCTAssertTrue(try promptsDestructiveTool(tool: "exponential_issues", op: "delete"))
                XCTAssertFalse(try promptsDestructiveTool(tool: "exponential_sessions_send", op: "endless"))
            },
            // ── issue_index (#EXP-2562) ──
            "issue_index_new": { try self.withIssueIndex { XCTAssertNotEqual($0, 0) } },
            "issue_index_drop": {
                let handle = try issueIndexNew()
                XCTAssertTrue(try issueIndexDrop(handle: handle))
                XCTAssertFalse(try issueIndexDrop(handle: handle))
            },
            "issue_index_apply": { try self.withIssueIndex { XCTAssertEqual(try issueIndexApply(handle: $0, patch: self.issuesPatch), 2) } },
            "issue_index_rank": {
                try self.withIssueIndex { handle in
                    _ = try issueIndexApply(handle: handle, patch: self.issuesPatch)
                    XCTAssertEqual(try issueIndexRank(handle: handle, query: DcIssueRankQuery(query: "café", limit: 0, exclude: [], nowMs: self.chatNowMs)), [7, 3])
                    XCTAssertEqual(try issueIndexRank(handle: handle, query: DcIssueRankQuery(query: "by:ann", limit: 30, exclude: [], nowMs: self.chatNowMs)), [3])
                    XCTAssertEqual(try issueIndexRank(handle: handle, query: DcIssueRankQuery(query: "", limit: 30, exclude: ["i1"], nowMs: self.chatNowMs)), [7])
                }
            },
            // ── session_index (#EXP-2547) ──
            "session_index_new": { try self.withIndex { XCTAssertNotEqual($0, 0) } },
            "session_index_drop": {
                let handle = try sessionIndexNew()
                XCTAssertTrue(try sessionIndexDrop(handle: handle))
                XCTAssertFalse(try sessionIndexDrop(handle: handle))
            },
            "session_index_apply": { try self.withIndex { XCTAssertEqual(try sessionIndexApply(handle: $0, patch: self.chatsPatch), 1) } },
            "session_index_chats": {
                try self.withIndex { handle in
                    _ = try sessionIndexApply(handle: handle, patch: self.chatsPatch)
                    let list = try sessionIndexChats(handle: handle, query: DcChatsQuery(view: .list, nowMs: self.chatNowMs, utcOffsetMinutes: 0, base: 0))
                    XCTAssertEqual(list.keep, [-1])
                    XCTAssertEqual(list.fresh.first?.title, "Fix the café")
                    XCTAssertEqual(list.fresh.first?.previewKind, .agent)
                    XCTAssertEqual(list.fresh.first?.previewText, "Done ü ✓")
                    XCTAssertEqual(list.fresh.first?.time, "10:00")
                    XCTAssertEqual(list.fresh.first?.unreadCount, 1)
                    // The same minute again: the row is kept, nothing crosses.
                    let again = try sessionIndexChats(handle: handle, query: DcChatsQuery(view: .list, nowMs: self.chatNowMs, utcOffsetMinutes: 0, base: list.generation))
                    XCTAssertEqual(again.keep, [0])
                    XCTAssertTrue(again.fresh.isEmpty)
                }
            },
            "session_index_badges": {
                try self.withIndex { handle in
                    _ = try sessionIndexApply(handle: handle, patch: self.chatsPatch)
                    let badges = try sessionIndexBadges(handle: handle, nowMs: self.chatNowMs)
                    XCTAssertEqual(badges.chats.count, 1)
                    XCTAssertEqual(badges.rows, [DcRowBadge(sessionId: "s1", count: 1, attention: false)])
                }
            },
        ]
    }

    // #EXP-2547: the session index (one root, its digest, the viewer's read).
    let chatNowMs: Int64 = 1_795_861_800_000 // 2026-11-28T10:30:00Z
    var chatsPatch: DcSessionIndexPatch {
        let root = DcChatSession(
            id: "s1", teamId: "t1", parentId: nil, rootId: "s1", userId: "u1", status: "idle", busy: false, needsInput: false,
            blocked: nil, title: "Fix the café", deviceId: "dev-1", agentId: nil, appId: nil,
            createdAt: "2026-11-28T09:00:00.000Z", updatedAt: "2026-11-28T10:00:00.000Z", watching: []
        )
        let digest = #"{"preview":{"id":"m1","authorKind":"agent","body":"Done **ü** ✓","createdAt":"2026-11-28T10:00:00.000Z"},"agentTimes":["2026-11-28T10:00:00.000Z"]}"#
        return DcSessionIndexPatch(
            viewer: DcViewer(id: "u1"),
            sessions: DcChatSessionsPatch(reset: true, rows: [root], removed: []),
            links: nil,
            issues: nil,
            reads: DcSessionReadsPatch(reset: true, rows: [DcSessionRead(sessionId: "s1", readAt: "2026-11-28T09:30:00.000Z", archivedAt: nil)], removed: []),
            pullRequests: nil,
            digests: DcChatDigestsPatch(reset: true, rows: [DcChatDigest(sessionId: "s1", digest: digest)], removed: []),
            members: nil,
            devices: nil
        )
    }

    /// #EXP-2562: the issue index (two issues; tags 3 and 7).
    var issuesPatch: DcSearchIssuesPatch {
        DcSearchIssuesPatch(reset: true, rows: [
            DcSearchIssue(tag: 3, id: "i1", identifier: "EXP-1", title: "Theme", description: "The café menu ü", createdAt: "2026-11-01T10:00:00.000Z", updatedAt: nil, status: "done", statusName: "Done", creatorName: "Ann Lee", creatorEmail: "ann@x.at", creatorAgentName: nil),
            DcSearchIssue(tag: 7, id: "i2", identifier: "EXP-2", title: "Café thumbnails", description: nil, createdAt: "2026-11-02T10:00:00.000Z", updatedAt: nil, status: "backlog", statusName: "Backlog", creatorName: nil, creatorEmail: nil, creatorAgentName: "Coder"),
        ], removed: [])
    }

    func withIssueIndex<T>(_ body: (Int64) throws -> T) throws -> T {
        let handle = try issueIndexNew()
        defer { _ = try? issueIndexDrop(handle: handle) }
        return try body(handle)
    }

    func withIndex<T>(_ body: (Int64) throws -> T) throws -> T {
        let handle = try sessionIndexNew()
        defer { _ = try? sessionIndexDrop(handle: handle) }
        return try body(handle)
    }

    func exports() throws -> [String] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("../../../desktop/crates/domain-ffi/exports.json")
            .standardizedFileURL
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        return object?["functions"] as? [String] ?? []
    }

    func testEveryExportHasASmokeCase() throws {
        let exports = try exports()
        let smokes = smokes()
        XCTAssertFalse(exports.isEmpty)
        XCTAssertEqual(exports.filter { smokes[$0] == nil }, [], "exports without a smoke case")
        XCTAssertEqual(smokes.keys.filter { !exports.contains($0) }.sorted(), [], "smoke cases for no export")
    }

    func testEveryExportAnswersThroughTheBinding() {
        for (name, smoke) in smokes().sorted(by: { $0.key < $1.key }) {
            XCTAssertNoThrow(try smoke(), name)
        }
    }

    func testAMalformedArgumentIsAnErrorNotACrash() {
        XCTAssertThrowsError(try codeCommitAuthor(commitJson: "{")) { error in
            guard case DcError.Json = error else { return XCTFail("\(error)") }
        }
    }
}
