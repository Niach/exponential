import Foundation
import XCTest
@testable import ExpCore

// #EXP-2767 + FEED-390: renames ×4 (web `renames.test.ts`), replayed against
// packages/domain-contract/fixtures/renames.json: EVERY case list.
final class RenamesTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/renames.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try fixture()[key] as? [[String: Any]], key)
        XCTAssertFalse(list.isEmpty, key)
        return list
    }

    func testCopyAndLimitsMatchTheFixture() throws {
        let root = try fixture()
        let copy = try XCTUnwrap(root["copy"] as? [String: String])
        XCTAssertEqual(copy["slugLabel"], Renames.Copy.slugLabel)
        XCTAssertEqual(copy["prefixLabel"], Renames.Copy.prefixLabel)
        XCTAssertEqual(copy["slugInvalid"], Renames.Copy.slugInvalid)
        XCTAssertEqual(copy["slugTaken"], Renames.Copy.slugTaken)
        XCTAssertEqual(copy["prefixInvalid"], Renames.Copy.prefixInvalid)
        XCTAssertEqual(copy["prefixTaken"], Renames.Copy.prefixTaken)
        XCTAssertEqual(root["slugMax"] as? Int, Renames.slugMax)
        XCTAssertEqual(Set(try XCTUnwrap(root["reservedSlugs"] as? [String])), Renames.reservedSlugs)
    }

    func testEverySuggestCase() throws {
        for object in try cases("suggestCases") {
            let name = try XCTUnwrap(object["name"] as? String)
            XCTAssertEqual(Renames.slugSuggestion(try XCTUnwrap(object["input"] as? String)), object["slug"] as? String, name)
        }
    }

    func testEveryDraftCase() throws {
        for object in try cases("draftCases") {
            let name = try XCTUnwrap(object["name"] as? String)
            let input = try XCTUnwrap(object["input"] as? [String: Any])
            let draft = Renames.slugDraft(
                savedName: try XCTUnwrap(input["savedName"] as? String),
                savedSlug: try XCTUnwrap(input["savedSlug"] as? String),
                name: try XCTUnwrap(input["name"] as? String),
                slug: try XCTUnwrap(input["slug"] as? String),
                edited: try XCTUnwrap(input["edited"] as? Bool)
            )
            XCTAssertEqual(draft, object["draft"] as? String, name)
        }
    }

    func testEverySlugCase() throws {
        for object in try cases("slugCases") {
            let name = try XCTUnwrap(object["name"] as? String)
            XCTAssertEqual(Renames.validSlug(try XCTUnwrap(object["input"] as? String)), object["valid"] as? Bool, name)
        }
    }

    func testEveryPrefixCase() throws {
        for object in try cases("prefixCases") {
            let name = try XCTUnwrap(object["name"] as? String)
            XCTAssertEqual(Renames.normalizePrefix(try XCTUnwrap(object["input"] as? String)), object["prefix"] as? String, name)
        }
    }

    func testEveryBoardSlugCase() throws {
        for object in try cases("boardSlugCases") {
            let name = try XCTUnwrap(object["name"] as? String)
            let boards = try XCTUnwrap(object["boards"] as? [[String: Any]]).map { board in
                Renames.SlugHolder(
                    id: try XCTUnwrap(board["id"] as? String),
                    slug: try XCTUnwrap(board["slug"] as? String),
                    previousSlugs: board["previousSlugs"] as? [String] ?? []
                )
            }
            let board = Renames.boardForSlug(try XCTUnwrap(object["slug"] as? String), boards: boards)
            XCTAssertEqual(board, object["board"] as? String, name)
        }
    }

    func testEveryIdentifierCase() throws {
        for object in try cases("identifierCases") {
            let name = try XCTUnwrap(object["name"] as? String)
            let boards = try XCTUnwrap(object["boards"] as? [[String: Any]]).map { board in
                Renames.PrefixHolder(
                    prefix: try XCTUnwrap(board["prefix"] as? String),
                    previousPrefixes: board["previousPrefixes"] as? [String] ?? []
                )
            }
            let current = Renames.currentIdentifier(try XCTUnwrap(object["identifier"] as? String), boards: boards)
            XCTAssertEqual(current, object["current"] as? String, name)
        }
    }
}
