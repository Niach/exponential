import Foundation
import XCTest
@testable import ExpCore

// #EXP-2453: the CI page group's recompute cost as its screens pay it, the
// same data and calls on the Swift port (master; run with
// `-Xswiftc -DEXP_PERF_SWIFT_PORT` over the port's files) and on the domain
// core (this branch). Scenarios: `tick` = only the clock moves (the CI
// screens redraw each second while something runs), `sync` = one job row
// changes, `redraw` = the same data again (a body re-evaluation), `navigate`
// = the Code tab alternating a folder and a file, `open` = a diff screen's
// whole model (parse, totals, tree, every per-file and per-hunk label).
// Warm (5 discarded runs), n = 50; prints `PERF <name> median p95` in µs.
// Opt-in: EXP_DOMAIN_PERF=1 (on the simulator TEST_RUNNER_EXP_DOMAIN_PERF=1),
// a Release build.
final class DomainCorePerfTests: XCTestCase {
    override func setUpWithError() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["EXP_DOMAIN_PERF"] == "1", "EXP_DOMAIN_PERF=1 runs the perf table")
    }

    private func time(_ name: String, n: Int = 50, _ body: () -> Void) {
        for _ in 0..<5 { body() }
        var samples: [Double] = []
        for _ in 0..<n {
            let start = DispatchTime.now().uptimeNanoseconds
            body()
            samples.append(Double(DispatchTime.now().uptimeNanoseconds - start) / 1000)
        }
        samples.sort()
        let median = samples[n / 2]
        let p95 = samples[min(n - 1, Int((Double(n) * 0.95).rounded(.up)) - 1)]
        print(String(format: "PERF %@ median %.1f p95 %.1f", name, median, p95))
    }

    /// The CI page specimen fifteen times over (new ids, the same shape).
    private var bigInput: CiPage.Input {
        let base = CiPage.specimen
        var runs: [CiPage.Run] = []
        var jobs: [CiPage.Job] = []
        for k in 0..<15 {
            let suffix = k == 0 ? "" : "-\(k)"
            for r in base.runs {
                runs.append(CiPage.Run(
                    id: r.id + suffix, repositoryId: r.repositoryId, number: r.number + k * 1000, name: r.name, sha: r.sha,
                    ref: r.ref, trigger: r.trigger, state: r.state, pullRequestId: r.pullRequestId,
                    createdByUserId: r.createdByUserId, provider: r.provider, startedAt: r.startedAt,
                    completedAt: r.completedAt, createdAt: r.createdAt, title: r.title, mergeTrainId: r.mergeTrainId
                ))
            }
            for j in base.jobs {
                jobs.append(CiPage.Job(
                    id: j.id + suffix, runId: j.runId + suffix, check: j.check, status: j.status, conclusion: j.conclusion,
                    runsOn: j.runsOn, runnerDeviceId: j.runnerDeviceId, provider: j.provider
                ))
            }
        }
        var input = base
        input.runs = runs
        input.jobs = jobs
        return input
    }

    /// One CI page recompute as `CiPagePage` pays it: the tree and the tab counts.
    private final class CiPageHost {
        #if EXP_PERF_SWIFT_PORT
        func recompute(_ input: CiPage.Input, _ state: CiPageView.State) {
            _ = CiPageView.ciPageTree(input, state: state)
            _ = CiPage.tabCounts(input)
        }
        #else
        let index = CiPage.Index()
        func recompute(_ input: CiPage.Input, _ state: CiPageView.State) {
            let snapshot = CiPageView.snapshot(input, state: state, index: index)
            _ = CiPageView.ciPageTree(input, state: state, snapshot: snapshot)
            _ = snapshot.tabCounts
        }
        #endif
    }

    private func clock(_ base: CiPage.Input, _ step: Int) -> CiPage.Input {
        var input = base
        let start = ISO8601DateFormatter().date(from: "2026-11-27T10:30:00Z")!
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        input.now = formatter.string(from: start.addingTimeInterval(Double(step)))
        return input
    }

    func testCiPage() {
        let input = bigInput
        for tab in CiPage.Tab.allCases {
            let state = CiPageView.State(tab: tab, phone: true)
            let host = CiPageHost()
            var step = 0
            time("ci-page/\(tab.rawValue)/tick") {
                step += 1
                host.recompute(clock(input, step), state)
            }
            time("ci-page/\(tab.rawValue)/sync") {
                step += 1
                var next = clock(input, step)
                let j = next.jobs[step % next.jobs.count]
                next.jobs[step % next.jobs.count] = CiPage.Job(
                    id: j.id, runId: j.runId, check: j.check, status: step % 2 == 0 ? "completed" : "in_progress",
                    conclusion: j.conclusion, runsOn: j.runsOn, runnerDeviceId: j.runnerDeviceId, provider: j.provider
                )
                host.recompute(next, state)
            }
        }
    }

    func testCiRun() {
        let model = CiRunView.queueSpecimenModel
        let start = ISO8601DateFormatter().date(from: "2026-11-27T10:30:00Z")!
        var step = 0
        func draw(_ now: Date) {
            _ = CiRunView.ciRunTree(
                model, selected: CiRunView.queueSpecimenSelected, log: CiRunView.queueSpecimenLog, now: now, phone: true
            )
        }
        time("ci-run/tick") {
            step += 1
            draw(start.addingTimeInterval(Double(step)))
        }
        time("ci-run/redraw") { draw(start) }
    }

    private struct World: Decodable {
        var now: String
        var repo: RepoJSON
        var refs: CodeRefs
        var commitCount: Int?
        var folders: [String: CodeTree]
        var lastCommits: [String: CodeLastCommits]
        var blobs: [String: CodeBlob]
        var files: CodeFiles
    }

    private struct RepoJSON: Decodable {
        var fullName: String
        var cloneUrl: String
    }

    private func world() throws -> World {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/code-view.json")
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        return try JSONDecoder().decode(World.self, from: JSONSerialization.data(withJSONObject: try XCTUnwrap(object["world"])))
    }

    func testCodeView() throws {
        let world = try world()
        let repo = CodeView.Repo(fullName: world.repo.fullName, cloneUrl: world.repo.cloneUrl)
        let ref = world.refs.defaultBranch ?? "main"
        let folder = CodeView.Input(
            repo: repo, route: CodeView.Route(kind: .tree, ref: ref), phone: true, now: world.now, refs: world.refs,
            folder: world.folders[""], lastCommits: world.lastCommits[""],
            readme: world.folders[""]?.entries.first { $0.name.lowercased() == "readme.md" }.flatMap { world.blobs[$0.path] },
            files: world.files, commitCount: world.commitCount
        )
        time("code-view/folder/redraw") { _ = CodeView.screen(folder) }
        let path = try XCTUnwrap(world.blobs.keys.sorted().max { (world.blobs[$0]?.text?.count ?? 0) < (world.blobs[$1]?.text?.count ?? 0) })
        let file = CodeView.Input(
            repo: repo, route: CodeView.Route(kind: .blob, ref: ref, path: path), phone: true, now: world.now,
            refs: world.refs, lastCommits: world.lastCommits[CodeView.parentPath(path)], blob: world.blobs[path],
            files: world.files, commitCount: world.commitCount
        )
        time("code-view/file/redraw") { _ = CodeView.screen(file) }
        var flip = false
        time("code-view/navigate") {
            flip.toggle()
            _ = CodeView.screen(flip ? folder : file)
        }
    }

    /// 40 files × 6 hunks × 30 lines.
    private var bigDiff: String {
        var out = ""
        for f in 0..<40 {
            out += "diff --git a/src/mod\(f)/file\(f).swift b/src/mod\(f)/file\(f).swift\n"
            out += "index 1111111..2222222 100644\n--- a/src/mod\(f)/file\(f).swift\n+++ b/src/mod\(f)/file\(f).swift\n"
            for h in 0..<6 {
                let start = 1 + h * 60
                out += "@@ -\(start),24 +\(start),24 @@ func f\(h)() {\n"
                for l in 0..<30 {
                    switch l % 5 {
                    case 1: out += "-    let value\(l) = old(\(l))\n"
                    case 2: out += "+    let value\(l) = new(\(l))\n"
                    default: out += "     context line \(l) of hunk \(h)\n"
                    }
                }
            }
        }
        return out
    }

    func testDiff() {
        let text = bigDiff
        let files = Diff.parse(text).files
        time("diff/parse") { _ = Diff.parse(text) }
        time("diff/tree") { _ = DiffTree.fileTree(files) }
        time("diff/labels") {
            for file in files {
                _ = Diff.additionsLabel(file.additions)
                _ = Diff.deletionsLabel(file.deletions)
                for (index, hunk) in file.hunks.enumerated() {
                    let skipped = index == 0 ? Diff.unchangedBefore(hunk) : Diff.unchangedBetween(file.hunks[index - 1], hunk)
                    if skipped > 0 { _ = Diff.unchangedLabel(skipped) }
                }
            }
        }
        time("diff/open") {
            let parsed = Diff.parse(text)
            let totals = Diff.totals(parsed.files)
            _ = Diff.summaryLabel(files: totals.files, additions: totals.additions, deletions: totals.deletions)
            _ = DiffTree.fileTree(parsed.files)
            for file in parsed.files {
                _ = Diff.additionsLabel(file.additions)
                _ = Diff.deletionsLabel(file.deletions)
                for (index, hunk) in file.hunks.enumerated() {
                    let skipped = index == 0 ? Diff.unchangedBefore(hunk) : Diff.unchangedBetween(file.hunks[index - 1], hunk)
                    if skipped > 0 { _ = Diff.unchangedLabel(skipped) }
                }
            }
        }
    }
}
