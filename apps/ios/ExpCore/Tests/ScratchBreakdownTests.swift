import Foundation
import XCTest
@testable import ExpCore

final class ScratchBreakdownTests: XCTestCase {
    private func time(_ name: String, n: Int = 200, _ body: () -> Void) {
        for _ in 0..<5 { body() }
        var s: [Double] = []
        for _ in 0..<n { let t = DispatchTime.now().uptimeNanoseconds; body(); s.append(Double(DispatchTime.now().uptimeNanoseconds - t) / 1000) }
        s.sort(); print(String(format: "BRK %@ median %.1f", name, s[n / 2]))
    }
    func testBreakdown() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["EXP_DOMAIN_PERF"] == "1")
        let m = CiRunView.queueSpecimenModel
        let run = m.run.dc
        let jobs = m.jobs.map(\.dc)
        var ms: Int64 = 1_794_564_600_000
        time("ciRunPage raw") { ms += 1000; _ = try! ciRunPage(run: run, jobs: jobs, pullRequest: nil, author: nil, nowMs: ms, selected: "j87-b", selectedSteps: [], log: CiRunView.queueSpecimenLog) }
        time("jobRows raw") { ms += 1000; _ = try! ciRunJobRows(jobs: jobs, nowMs: ms) }
        time("chips raw") { ms += 1000; _ = try! ciRunChips(run: run, jobs: jobs, pullRequest: nil, author: nil, nowMs: ms) }
        time("actions raw") { _ = try! ciRunActions(run: run) }
        time("logView raw") { _ = try! ciRunLogView(text: CiRunView.queueSpecimenLog) }
        time("lineMax raw") { _ = try! diffLineMax() }
        time("mapping dc") { _ = m.jobs.map(\.dc); _ = m.run.dc }
        var text = ""
        for f in 0..<40 { text += "diff --git a/src/mod\(f)/file\(f).swift b/src/mod\(f)/file\(f).swift\n--- a/src/mod\(f)/file\(f).swift\n+++ b/src/mod\(f)/file\(f).swift\n@@ -1,2 +1,2 @@\n-a\n+b\n c\n" }
        let files = Diff.parse(text).files
        let heads = files.map(\.dcHeadOnly)
        time("tree heads map") { _ = files.map(\.dcHeadOnly) }
        time("tree raw") { _ = try! diffFileTree(files: heads, query: "") }
        let nodes = try! diffFileTree(files: heads, query: "")
        print("BRK tree nodes \(nodes.count)")
        time("tree map") { _ = nodes.map(DiffTree.Node.init) }
        time("tree total") { _ = DiffTree.fileTree(files) }
    }
}
