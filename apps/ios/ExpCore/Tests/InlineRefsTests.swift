import Foundation
import XCTest
@testable import ExpCore

// #EXP-2742: THE one tokenizer ×4 (web `inline-refs.test.ts`, desktop
// `domain::inline_refs`, Android `InlineRefsTest`), replayed against
// packages/domain-contract/fixtures/inline-refs.json: EVERY `cases`,
// `chipCases` and `proseCases` entry, comparing the WHOLE output.
final class InlineRefsTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/inline-refs.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    /// A case's own `team` wins (null = none); absent = the fixture's.
    private func team(_ object: [String: Any], _ root: [String: Any]) -> String? {
        object.keys.contains("team") ? object["team"] as? String : root["team"] as? String
    }

    private func token(_ raw: [String: Any]) throws -> InlineRefs.Token {
        let text = try XCTUnwrap(raw["text"] as? String)
        switch try XCTUnwrap(raw["kind"] as? String) {
        case "issue": return .issue(text: text, identifier: try XCTUnwrap(raw["identifier"] as? String))
        case "mention": return .mention(text: text, email: try XCTUnwrap(raw["email"] as? String))
        case "url": return .url(text: text)
        case "link": return .link(text: text, link: try AppLinkTests.expected(try XCTUnwrap(raw["link"] as? [String: Any])))
        case let other:
            XCTFail("unknown token kind \(other)")
            return .url(text: text)
        }
    }

    private func world(_ root: [String: Any]) throws -> InlineRefs.World {
        let raw = try XCTUnwrap(root["world"] as? [String: Any])
        let issues = raw["issues"] as? [String: String] ?? [:]
        let members = raw["members"] as? [String: String] ?? [:]
        let boards = raw["boards"] as? [String: String] ?? [:]
        let sessions = raw["sessions"] as? [String: String] ?? [:]
        let agents = raw["agents"] as? [String: String] ?? [:]
        let repos = try (raw["repos"] as? [[String: Any]] ?? []).map {
            RepoPage.LinkRepo(
                slug: try XCTUnwrap($0["slug"] as? String),
                fullName: try XCTUnwrap($0["fullName"] as? String),
                provider: try XCTUnwrap($0["provider"] as? String)
            )
        }
        let pulls = raw["pulls"] as? [[String: Any]] ?? []
        let runs = raw["ciRuns"] as? [String: [String: Any]] ?? [:]
        let jobs = raw["ciJobs"] as? [String: [String: Any]] ?? [:]
        var world = InlineRefs.World()
        world.issue = { id in issues[id].map { (identifier: id, title: $0) } }
        world.member = { members[$0] }
        world.board = { boards[$0] }
        world.session = { sessions[$0] }
        world.agent = { agents[$0] }
        world.repos = { repos }
        world.pull = { repo, number in
            pulls.first { $0["repo"] as? String == repo.slug && $0["number"] as? Int == number }.map {
                InlineRefs.Pull(title: $0["title"] as? String ?? "", state: $0["state"] as? String ?? "")
            }
        }
        world.ciRun = { id in
            runs[id].map {
                InlineRefs.CiRunRef(
                    name: $0["name"] as? String ?? "", number: $0["number"] as? Int ?? 0,
                    status: CiRun.Status(rawValue: $0["status"] as? String ?? "") ?? .queued
                )
            }
        }
        let prefixes = (raw["boardPrefixes"] as? [[String: Any]] ?? []).map {
            Renames.PrefixHolder(
                prefix: $0["prefix"] as? String ?? "", previousPrefixes: $0["previousPrefixes"] as? [String] ?? []
            )
        }
        world.boardPrefixes = { prefixes }
        world.ciJob = { id in
            jobs[id].map {
                InlineRefs.CiJobRef(
                    runId: $0["runId"] as? String ?? "", name: $0["name"] as? String ?? "",
                    status: CiRun.Status(rawValue: $0["status"] as? String ?? "") ?? .queued
                )
            }
        }
        return world
    }

    private func shown(_ raw: Any) throws -> InlineRefs.Shown {
        if let text = raw as? String { return .text(text) }
        let object = try XCTUnwrap(raw as? [String: Any])
        let text = try XCTUnwrap(object["text"] as? String)
        guard let chip = object["chip"] as? [String: Any] else {
            return .link(text: text, href: try XCTUnwrap(object["href"] as? String))
        }
        return .chip(text: text, href: object["href"] as? String, chip: InlineRefs.Chip(
            kind: try XCTUnwrap(InlineRefs.ChipKind(rawValue: try XCTUnwrap(chip["kind"] as? String))),
            label: try XCTUnwrap(chip["label"] as? String),
            icon: chip["icon"] as? String,
            ident: chip["ident"] as? String,
            tone: (chip["tone"] as? String).flatMap(InlineRefs.Tone.init(rawValue:))
        ))
    }

    func testEveryCaseTokenizesTheSame() throws {
        let root = try fixture()
        let cases = try XCTUnwrap(root["cases"] as? [[String: Any]])
        XCTAssertGreaterThanOrEqual(cases.count, 70)
        for object in cases {
            let name = try XCTUnwrap(object["name"] as? String)
            let text = try XCTUnwrap(object["text"] as? String)
            let origin = object["origin"] as? String ?? root["origin"] as? String ?? ""
            let bare = object["bare"] as? Bool ?? false
            let expected = try XCTUnwrap(object["tokens"] as? [[String: Any]]).map(token)
            let team = team(object, root)
            XCTAssertEqual(InlineRefs.tokens(text, origin: origin, team: team, bare: bare), expected, name)
            let joined = InlineRefs.segments(text, origin: origin, team: team, bare: bare).map { segment -> String in
                switch segment {
                case let .text(piece): piece
                case let .token(token): token.text
                }
            }.joined()
            XCTAssertEqual(joined, text, "\(name): the segments concatenate back")
        }
    }

    func testEveryChipCaseRendersTheSame() throws {
        let root = try fixture()
        let world = try world(root)
        let origin = try XCTUnwrap(root["origin"] as? String)
        let cases = try XCTUnwrap(root["chipCases"] as? [[String: Any]])
        XCTAssertGreaterThanOrEqual(cases.count, 30)
        for object in cases {
            let name = try XCTUnwrap(object["name"] as? String)
            let text = try XCTUnwrap(object["text"] as? String)
            let expected = try XCTUnwrap(object["segments"] as? [Any]).map(shown)
            let got = InlineRefs.chipSegments(
                text, origin: origin, team: team(object, root), bare: object["bare"] as? Bool ?? false, world: world
            )
            XCTAssertEqual(got, expected, name)
        }
    }

    func testEveryProseCaseRewritesTheSame() throws {
        let root = try fixture()
        let world = try world(root)
        let origin = try XCTUnwrap(root["origin"] as? String)
        let cases = try XCTUnwrap(root["proseCases"] as? [[String: Any]])
        XCTAssertGreaterThanOrEqual(cases.count, 20)
        for object in cases {
            let name = try XCTUnwrap(object["name"] as? String)
            let text = try XCTUnwrap(object["text"] as? String)
            let out = InlineRefs.appUrls(text, origin: origin, team: team(object, root), world: world)
            XCTAssertEqual(out, try XCTUnwrap(object["out"] as? String), name)
        }
    }

    func testKindsMatchTheFixture() throws {
        let kinds = try XCTUnwrap(try fixture()["kinds"] as? [String: Any])
        func icon(_ kind: String) -> String? { (kinds[kind] as? [String: Any])?["icon"] as? String }
        XCTAssertEqual(icon("issue"), InlineRefs.Kinds.issueIcon)
        XCTAssertEqual(icon("session"), InlineRefs.Kinds.sessionIcon)
        XCTAssertEqual((kinds["session"] as? [String: Any])?["blank"] as? String, InlineRefs.Kinds.sessionBlank)
        XCTAssertEqual(icon("board"), InlineRefs.Kinds.boardIcon)
        XCTAssertEqual(icon("agent"), InlineRefs.Kinds.agentIcon)
        XCTAssertEqual(icon("repo"), InlineRefs.Kinds.repoIcon)
        XCTAssertEqual(icon("branch"), InlineRefs.Kinds.branchIcon)
        XCTAssertEqual(icon("commit"), InlineRefs.Kinds.commitIcon)
        XCTAssertEqual((kinds["commit"] as? [String: Any])?["shaLength"] as? Int, InlineRefs.Kinds.shaLength)
        let states = try XCTUnwrap((kinds["pull"] as? [String: Any])?["states"] as? [String: [String: String]])
        XCTAssertEqual(Set(states.keys), Set(InlineRefs.Kinds.pullStates.keys))
        for (state, look) in states {
            XCTAssertEqual(look["icon"], InlineRefs.Kinds.pullStates[state]?.icon, state)
            XCTAssertEqual(look["tone"], InlineRefs.Kinds.pullStates[state]?.tone.rawValue, state)
        }
        let statuses = try XCTUnwrap((kinds["ci"] as? [String: Any])?["statuses"] as? [String: [String: String]])
        XCTAssertEqual(statuses.count, InlineRefs.Kinds.ciStatuses.count)
        for (status, look) in statuses {
            let mine = CiRun.Status(rawValue: status).flatMap { InlineRefs.Kinds.ciStatuses[$0] }
            XCTAssertEqual(look["icon"], mine?.icon, status)
            XCTAssertEqual(look["tone"], mine?.tone.rawValue, status)
        }
    }
}
