import Foundation
import XCTest
@testable import ExpCore

// #EXP-2227: the Code tab against packages/domain-contract/fixtures/
// code-view.json. #EXP-2453: the rules are the domain core's (Rust replays
// every case group); these replay the screens and the Commits tab THROUGH
// `CodeView`'s wrappers (ExpCore's Codable values encoded to the core's JSON)
// and pin the Swift-side copy and Codable reads. Inputs are built from
// `world` the way web's `code-view-replay.ts` builds them.

private struct World: Decodable {
    var now: String
    var repo: RepoJSON
    var refs: CodeRefs
    var commitCount: Int?
    var folders: [String: CodeTree]
    var lastCommits: [String: CodeLastCommits]
    var blobs: [String: CodeBlob]
    var blame: [String: CodeBlame]
    var files: CodeFiles
    var log: CodeLog
}

private struct RepoJSON: Decodable {
    var fullName: String
    var cloneUrl: String
}

final class CodeViewTests: XCTestCase {
    private func raw() throws -> [String: Any] { try ciFixture("code-view.json") }

    private func world(_ name: Any?) throws -> World {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/code-view.json")
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let data = try JSONSerialization.data(withJSONObject: try XCTUnwrap(object["world"]))
        var base = try JSONDecoder().decode(World.self, from: data)
        switch name as? String {
        case "empty":
            base.refs = CodeRefs(defaultBranch: nil, refs: [], branchCount: 0, tagCount: 0)
            base.commitCount = nil
            base.folders = [:]
            base.lastCommits = [:]
            base.blobs = [:]
            base.blame = [:]
            base.files = CodeFiles(commit: "", paths: [], truncated: false)
            base.log = CodeLog(commits: [], next: nil)
        case "github":
            base.repo = RepoJSON(fullName: "acme/engine", cloneUrl: "https://github.com/acme/engine.git")
            base.commitCount = nil
        default: break
        }
        return base
    }

    private func route(_ value: Any?) throws -> CodeView.Route {
        let r = try XCTUnwrap(value as? [String: Any])
        return CodeView.Route(
            kind: try XCTUnwrap(CodeView.RouteKind(rawValue: try XCTUnwrap(r["kind"] as? String))),
            ref: try XCTUnwrap(r["ref"] as? String),
            path: r["path"] as? String ?? "",
            selection: r["selection"] as? String,
            plain: r["plain"] as? Bool ?? false
        )
    }

    /// A case's own `refMatches` (absent = nil).
    private func refMatches(_ c: [String: Any]) throws -> [CodeRef]? {
        guard let list = c["refMatches"] else { return nil }
        return try JSONDecoder().decode([CodeRef].self, from: JSONSerialization.data(withJSONObject: list))
    }

    /// web `codeCaseInput`: the world's data at the route; every `pending` name nil.
    private func caseInput(_ c: [String: Any]) throws -> CodeView.Input {
        let world = try world(c["world"])
        let route = try route(c["route"])
        let pending = c["pending"] as? [String] ?? []
        let file = route.kind == .blob || route.kind == .blame
        let folder = route.kind == .tree ? world.folders[route.path] : nil
        let readmeEntry = folder?.entries.first { $0.kind == "file" && $0.name.lowercased() == "readme.md" }
        var input = CodeView.Input(
            repo: CodeView.Repo(fullName: world.repo.fullName, cloneUrl: world.repo.cloneUrl),
            route: route,
            phone: c["phone"] as? Bool == true,
            now: world.now,
            refs: world.refs,
            refMatches: try refMatches(c),
            folder: folder,
            lastCommits: route.kind == .tree ? world.lastCommits[route.path] : file ? world.lastCommits[CodeView.parentPath(route.path)] : nil,
            readme: readmeEntry.flatMap { world.blobs[$0.path] },
            blob: file ? world.blobs[route.path] : nil,
            blame: route.kind == .blame ? world.blame[route.path] : nil,
            files: world.files,
            expanded: c["expanded"] as? [String] ?? [],
            query: c["query"] as? String ?? "",
            commitCount: world.commitCount,
            pending: pending
        )
        for key in pending {
            switch key {
            case "refs": input.refs = nil
            case "folder": input.folder = nil
            case "lastCommits": input.lastCommits = nil
            case "readme": input.readme = nil
            case "blob": input.blob = nil
            case "blame": input.blame = nil
            case "files": input.files = nil
            default: XCTFail("unknown pending \(key)")
            }
        }
        return input
    }

    private func screenJSON(_ screen: CodeView.Screen) -> CardJSON {
        .object(["title": .string(screen.title), "tabs": .bool(screen.tabs), "tree": screen.tree])
    }

    func testCases() throws {
        let cases = try XCTUnwrap(try raw()["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"] as? String ?? ""
            let got = screenJSON(CodeView.screen(try caseInput(c)))
            let expected = try XCTUnwrap(CardJSON(any: c["screen"]))
            XCTAssertEqual(expected, got, name)
            if expected != got { XCTFail("\(name): \(got.compactString)") }
        }
    }

    func testCommitsCases() throws {
        let cases = try XCTUnwrap(try raw()["commitsCases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"] as? String ?? ""
            let world = try world(c["world"])
            let pending = c["pending"] as? [String] ?? []
            let log: CodeLog? = pending.contains("log") ? nil : c["lastPage"] as? Bool == true ? CodeLog(commits: world.log.commits, next: nil) : world.log
            let got = CodeView.commitsTree(CodeView.CommitsInput(
                repo: CodeView.Repo(fullName: world.repo.fullName, cloneUrl: world.repo.cloneUrl),
                ref: try XCTUnwrap(c["ref"] as? String),
                path: c["path"] as? String ?? "",
                phone: c["phone"] as? Bool == true,
                utcOffsetMinutes: c["utcOffsetMinutes"] as? Int ?? 60,
                refs: world.refs,
                refMatches: try refMatches(c),
                log: log,
                loadingMore: false,
                pending: pending
            ))
            let expected = try XCTUnwrap(CardJSON(any: c["tree"]))
            XCTAssertEqual(expected, got, name)
            if expected != got { XCTFail("\(name): \(got.compactString)") }
        }
    }

    func testCopy() throws {
        let copy = try XCTUnwrap(try raw()["copy"] as? [String: Any])
        let c = CodeView.Copy.self
        let mine: [String: Any] = [
            "ref": c.ref, "clone": c.clone, "copyClone": c.copyClone, "copyCloneUrl": c.copyCloneUrl, "branch": c.branch,
            "branches": c.branches, "tag": c.tag, "tags": c.tags, "goToFile": c.goToFile, "commit": c.commit, "commits": c.commits,
            "history": c.history, "historyFor": c.historyFor, "columns": c.columns, "files": c.files, "file": c.file,
            "filesCount": c.filesCount, "notFound": c.notFound, "preview": c.preview, "code": c.code, "blame": c.blame,
            "raw": c.raw, "viewRaw": c.viewRaw, "copy": c.copy, "download": c.download, "copyLink": c.copyLink,
            "copyLinkTo": c.copyLinkTo, "more": c.more, "line": c.line, "lines": c.lines, "loc": c.loc, "lfs": c.lfs,
            "binary": c.binary, "tooLarge": c.tooLarge, "empty": c.empty, "emptyHint": c.emptyHint,
            "unknownAuthor": c.unknownAuthor, "justNow": c.justNow, "commitsOn": c.commitsOn, "noCommits": c.noCommits,
            "loadMore": c.loadMore, "tabs": c.tabs, "copiedClone": c.copiedClone, "copiedFile": c.copiedFile,
            "copiedLink": c.copiedLink, "copiedPath": c.copiedPath,
        ]
        XCTAssertEqual(CardJSON(any: mine), CardJSON(any: copy))
    }

    /// #EXP-2233: `lastCommits` / `log` carry the path's commit count
    /// (absent on an older server = nil).
    func testTheReadsCarryTheCommitCount() throws {
        let decode = { (text: String) in try JSONDecoder().decode(CodeLastCommits.self, from: Data(text.utf8)) }
        XCTAssertEqual(try decode(#"{"commit":"c","path":"","folder":null,"entries":{},"count":1284}"#).count, 1284)
        XCTAssertNil(try decode(#"{"commit":"c","path":"","entries":{}}"#).count)
        XCTAssertEqual(try JSONDecoder().decode(CodeLog.self, from: Data(#"{"commits":[],"next":null,"count":7}"#.utf8)).count, 7)
    }
}
