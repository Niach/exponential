import XCTest
@testable import ExponentialUIPrimitives

/// #EDE-358: fixtures/diff.json and fixtures/graph.json replay through
/// `DiffModel` and `GraphLayout` (the SDK's src/diff.ts + src/graph.ts).
final class DiffGraphTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("exponential-ui/fixtures")

    private func fixture(_ name: String) throws -> [String: Any] {
        try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: Self.fixtures.appendingPathComponent(name)), options: [.fragmentsAllowed]) as? [String: Any])
    }

    private func num(_ v: Any?) -> Double? { (v as? NSNumber)?.doubleValue }

    private func nullable(_ v: Any?) -> Any? { v is NSNull ? nil : v }

    private func rowJSON(_ r: DiffModel.Row) -> NSDictionary {
        ["kind": r.kind, "old": r.old.map { $0 as Any } ?? NSNull(), "new": r.new.map { $0 as Any } ?? NSNull(), "text": r.text, "count": r.count]
    }

    func testDiff() throws {
        let f = try fixture("diff.json")
        let g = try XCTUnwrap(f["geometry"] as? [String: Any])
        let geo = DiffModel.geometry
        XCTAssertEqual([geo.headerHeight, geo.lineHeight, geo.gutterWidth, geo.signWidth, geo.paddingX],
                       ["headerHeight", "lineHeight", "gutterWidth", "signWidth", "paddingX"].map { num(g[$0])! })
        let cases = try XCTUnwrap(f["cases"] as? [[String: Any]])
        XCTAssertGreaterThan(cases.count, 10)
        for c in cases {
            let name = c["name"] as? String ?? "?"
            let model = DiffModel.model(nullable(c["patch"]))
            let want = try XCTUnwrap(c["model"] as? [String: Any])
            XCTAssertEqual(model.additions, want["additions"] as? Int, name)
            XCTAssertEqual(model.deletions, want["deletions"] as? Int, name)
            XCTAssertEqual(model.binary, want["binary"] as? Bool, name)
            XCTAssertEqual(model.rows.map(rowJSON) as NSArray, want["rows"] as? NSArray, name)
            XCTAssertEqual(DiffModel.note(model, status: nullable(c["status"])), c["note"] as? String, name)
            let parts = DiffModel.pathParts(nullable(c["pathInput"]))
            XCTAssertEqual(["dir": parts.dir, "base": parts.base] as NSDictionary, c["path"] as? NSDictionary, name)
            let labels = DiffModel.countLabels(model)
            XCTAssertEqual(["additions": labels.additions, "deletions": labels.deletions] as NSDictionary, c["labels"] as? NSDictionary, name)
        }
    }

    func testDiffStatusAndLetters() {
        XCTAssertEqual(DiffModel.status("renamed"), "renamed")
        XCTAssertEqual(DiffModel.status("bogus"), "modified")
        XCTAssertEqual(DiffModel.status(nil), "modified")
        XCTAssertEqual(DiffModel.statuses.map { DiffModel.statusLetter[$0]! }, ["A", "D", "M", "R", "C"])
    }

    private func layoutJSON(_ l: GraphLayout.Layout) -> NSDictionary {
        let p = { (pt: CGPoint) -> NSArray in [Double(pt.x), Double(pt.y)] }
        let o = { (s: String?) -> Any in s ?? NSNull() }
        return [
            "orientation": l.orientation, "width": l.width, "height": l.height,
            "nodes": l.nodes.map { n -> NSDictionary in
                ["id": n.id, "title": n.title, "identifier": o(n.identifier), "icon": o(n.icon), "iconColor": o(n.iconColor), "ring": o(n.ring),
                 "wave": n.wave, "lane": n.lane, "x": n.x, "y": n.y, "width": n.width, "height": n.height]
            },
            "edges": l.edges.map { ["from": $0.from, "to": $0.to, "tone": $0.tone, "dashed": $0.dashed, "start": p($0.start), "c1": p($0.c1), "c2": p($0.c2), "end": p($0.end)] as NSDictionary },
        ]
    }

    func testGraph() throws {
        let f = try fixture("graph.json")
        let g = try XCTUnwrap(f["geometry"] as? [String: Any])
        let geo = GraphLayout.geometry
        XCTAssertEqual([geo.nodeWidth, geo.compactNodeWidth, geo.nodeHeight, geo.waveGap, geo.laneGap, geo.inset, geo.edgeWidth, geo.ringWidth],
                       ["nodeWidth", "compactNodeWidth", "nodeHeight", "waveGap", "laneGap", "inset", "edgeWidth", "ringWidth"].map { num(g[$0])! })
        let cases = try XCTUnwrap(f["cases"] as? [[String: Any]])
        XCTAssertGreaterThan(cases.count, 5)
        for c in cases {
            let name = c["name"] as? String ?? "?"
            let nodes = nullable(c["nodes"]), edges = nullable(c["edges"])
            XCTAssertEqual(layoutJSON(GraphLayout.layout(nodes, edges, orientation: "vertical")), c["vertical"] as? NSDictionary, "\(name) vertical")
            XCTAssertEqual(layoutJSON(GraphLayout.layout(nodes, edges, orientation: "horizontal")), c["horizontal"] as? NSDictionary, "\(name) horizontal")
            XCTAssertEqual(layoutJSON(GraphLayout.layout(nodes, edges, compact: true)), c["compact"] as? NSDictionary, "\(name) compact")
        }
    }
}
