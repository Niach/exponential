import Foundation
import XCTest
@testable import ExpCore

// #EXP-2740: the annotation model, locked ×4 against
// packages/domain-contract/fixtures/annotation.json (TS `annotation.test.ts`,
// desktop `domain::annotation`, Android `AnnotationTest`). Every `*Cases`
// array but `issueCases` (the server's) replays here, the WHOLE expected value
// (within 0.01 where a case says `approx`), and the constants are pinned.
final class AnnotationTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/annotation.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try fixture()[key] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty, key)
        return list
    }

    private func point(_ raw: Any?) throws -> AnnotationPoint {
        let list = try XCTUnwrap(raw as? [Double])
        return AnnotationPoint(list[0], list[1])
    }

    private func mark(_ raw: Any?) throws -> AnnotationMark {
        try XCTUnwrap(Annotations.readMark(raw), "\(String(describing: raw))")
    }

    private func marks(_ raw: Any?) throws -> [AnnotationMark] {
        try (raw as? [Any] ?? []).map(mark)
    }

    /// The whole value, as JSON (numbers compare by value).
    private func assertJSON(_ got: Any, _ expected: Any?, _ name: String, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(NSArray(array: [got]), NSArray(array: [expected ?? NSNull()]), name, file: file, line: line)
    }

    func testEveryCaseFamilyIsReplayed() throws {
        let replayed: Set<String> = [
            "quantizeCases", "simplifyCases", "degenerateCases", "geometryCases", "flattenSizeCases",
            "arrowHeadCases", "labelRectCases", "noteCases", "markTextCases", "paragraphCases", "readCases",
        ]
        let families = Set(try fixture().keys.filter { $0.hasSuffix("Cases") })
        XCTAssertEqual(families.subtracting(["issueCases"]), replayed)
    }

    func testQuantizeCases() throws {
        for entry in try cases("quantizeCases") {
            let value = try XCTUnwrap(entry["value"] as? Double)
            XCTAssertEqual(Annotations.quantize(value), entry["expected"] as? Double, "\(value)")
        }
    }

    func testSimplifyCases() throws {
        for entry in try cases("simplifyCases") {
            let name = entry["name"] as? String ?? "?"
            let points = try (entry["points"] as? [Any] ?? []).map(point)
            let got = Annotations.simplifyPoints(
                points,
                tolerance: try XCTUnwrap(entry["tolerance"] as? Double),
                max: try XCTUnwrap(entry["max"] as? Int)
            )
            XCTAssertEqual(got, try (entry["expected"] as? [Any] ?? []).map(point), name)
        }
    }

    func testDegenerateCases() throws {
        for entry in try cases("degenerateCases") {
            let raw = entry["mark"]
            XCTAssertEqual(Annotations.isDegenerate(try mark(raw)), entry["expected"] as? Bool, "\(String(describing: raw))")
        }
    }

    func testGeometryCases() throws {
        for entry in try cases("geometryCases") {
            let width = try XCTUnwrap(entry["width"] as? Double)
            let height = try XCTUnwrap(entry["height"] as? Double)
            let g = Annotations.geometry(width: width, height: height)
            let got: [String: Double] = [
                "stroke": g.stroke, "head": g.head, "pin": g.pin, "font": g.font,
                "labelPad": g.labelPad, "labelGap": g.labelGap, "labelRadius": g.labelRadius,
            ]
            XCTAssertEqual(got, entry["expected"] as? [String: Double], "\(width)x\(height)")
        }
    }

    func testFlattenSizeCases() throws {
        for entry in try cases("flattenSizeCases") {
            let width = try XCTUnwrap(entry["width"] as? Double)
            let height = try XCTUnwrap(entry["height"] as? Double)
            let got = Annotations.flattenSize(width: width, height: height)
            XCTAssertEqual([got.width, got.height], entry["expected"] as? [Double], "\(width)x\(height)")
        }
    }

    func testArrowHeadCases() throws {
        for entry in try cases("arrowHeadCases") {
            let name = entry["name"] as? String ?? "?"
            let (a, b) = Annotations.arrowHead(
                from: try point(entry["from"]), to: try point(entry["to"]), head: try XCTUnwrap(entry["head"] as? Double)
            )
            let expected = try XCTUnwrap(entry["expected"] as? [[Double]])
            for (got, want) in zip([a, b], expected) {
                XCTAssertEqual(got.x, want[0], accuracy: 0.01, name)
                XCTAssertEqual(got.y, want[1], accuracy: 0.01, name)
            }
        }
    }

    func testLabelRectCases() throws {
        for entry in try cases("labelRectCases") {
            let name = entry["name"] as? String ?? "?"
            let text = try XCTUnwrap(entry["text"] as? [Double])
            let picture = try XCTUnwrap(entry["picture"] as? [Double])
            let g = try XCTUnwrap(entry["geometry"] as? [String: Double])
            let rect = Annotations.labelRect(
                pin: try point(entry["pin"]),
                text: (text[0], text[1]),
                picture: (picture[0], picture[1]),
                pinSize: try XCTUnwrap(g["pin"]), labelPad: try XCTUnwrap(g["labelPad"]), labelGap: try XCTUnwrap(g["labelGap"])
            )
            let got = ["x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height]
            XCTAssertEqual(got, entry["expected"] as? [String: Double], name)
        }
    }

    func testNoteCases() throws {
        for entry in try cases("noteCases") {
            let name = entry["name"] as? String ?? "?"
            let list = try marks(entry["marks"])
            switch entry["op"] as? String {
            case "next":
                XCTAssertEqual(Annotations.nextNote(list), entry["expected"] as? Int, name)
            case "remove":
                let n = try XCTUnwrap(entry["n"] as? Int)
                assertJSON(Annotations.removeNote(list, n: n).map(\.jsonObject), entry["expected"], name)
            case "at":
                let picture = try XCTUnwrap(entry["picture"] as? [Double])
                let got = Annotations.noteAt(
                    list, point: try point(entry["point"]), picture: (picture[0], picture[1]),
                    radius: try XCTUnwrap(entry["radius"] as? Double)
                )
                XCTAssertEqual(got, entry["expected"] as? Int, name)
            default:
                assertJSON(Annotations.finalMarks(list).map(\.jsonObject), entry["expected"], name)
            }
        }
    }

    func testMarkTextCases() throws {
        for entry in try cases("markTextCases") {
            let raw = entry["mark"]
            XCTAssertEqual(Annotations.markText(try mark(raw)), entry["expected"] as? String, "\(String(describing: raw))")
        }
    }

    func testParagraphCases() throws {
        for entry in try cases("paragraphCases") {
            let name = entry["name"] as? String ?? "?"
            let annotations = Annotations.read(entry["annotations"])
            XCTAssertEqual(annotations.count, (entry["annotations"] as? [Any])?.count, name)
            let attachments = PlanCard.AnswerAttachment.list(entry["attachments"])
            XCTAssertEqual(Annotations.paragraph(annotations, attachments: attachments), entry["expected"] as? String, name)
        }
    }

    func testReadCases() throws {
        for entry in try cases("readCases") {
            let name = entry["name"] as? String ?? "?"
            assertJSON(Annotations.read(entry["value"]).map(\.jsonObject), entry["expected"], name)
        }
    }

    func testConstantsMatchTheFixture() throws {
        let fixture = try fixture()
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        typealias C = Annotations.Copy
        XCTAssertEqual(copy.filter { $0.key != "tools" } as? [String: String], [
            "annotate": C.annotate, "addToAnswer": C.addToAnswer, "cancel": C.cancel, "notes": C.notes,
            "notePlaceholder": C.notePlaceholder, "deleteNote": C.deleteNote, "undo": C.undo, "redo": C.redo,
            "discardTitle": C.discardTitle, "discard": C.discard, "keep": C.keep, "flattenFailed": C.flattenFailed,
        ])
        let tools = try XCTUnwrap(copy["tools"] as? [String: String])
        XCTAssertEqual(tools, Dictionary(uniqueKeysWithValues: AnnotateTool.allCases.map { ($0.rawValue, C.tool($0)) }))
        XCTAssertEqual(fixture["tools"] as? [String], AnnotateTool.allCases.map(\.rawValue))

        typealias I = Annotations.Icons
        XCTAssertEqual(fixture["icons"] as? [String: String], [
            "annotate": I.annotate, "pen": I.pen, "arrow": I.arrow, "box": I.box, "note": I.note, "undo": I.undo, "redo": I.redo,
        ])
        typealias T = Annotations.TestIds
        XCTAssertEqual(fixture["testIds"] as? [String: String], [
            "annotate": T.annotate, "toolbar": T.toolbar, "tool": T.tool, "swatch": T.swatch, "undo": T.undo,
            "redo": T.redo, "done": T.done, "cancel": T.cancel, "notes": T.notes, "note": T.note, "badge": T.badge,
            "closed": T.closed,
        ])
        let swatches = try XCTUnwrap(fixture["swatches"] as? [[String: String]])
        XCTAssertEqual(swatches, Annotations.swatches.map { ["name": $0.name, "hex": $0.hex, "on": $0.on] })

        typealias L = Annotations.Limits
        XCTAssertEqual(fixture["limits"] as? [String: Double], [
            "maxAnnotations": Double(L.maxAnnotations), "maxMarks": Double(L.maxMarks), "maxPoints": Double(L.maxPoints),
            "maxNoteChars": Double(L.maxNoteChars), "maxLongSide": L.maxLongSide, "maxLabelFraction": L.maxLabelFraction,
            "simplifyTolerance": L.simplifyTolerance, "minExtent": L.minExtent, "decimals": Double(L.decimals),
        ])
        typealias G = Annotations.Geometry
        XCTAssertEqual(fixture["geometry"] as? [String: Double], [
            "strokeFraction": G.strokeFraction, "minStroke": G.minStroke, "headFraction": G.headFraction,
            "headStrokes": G.headStrokes, "headAngle": G.headAngle, "pinFraction": G.pinFraction, "minPin": G.minPin,
            "pinRing": G.pinRing, "fontScale": G.fontScale, "labelPadFraction": G.labelPadFraction,
            "labelGapFraction": G.labelGapFraction, "labelRadiusFraction": G.labelRadiusFraction,
        ])
        let layout = try XCTUnwrap(fixture["layout"] as? [String: Any])
        typealias B = Annotations.Layout.Toolbar
        XCTAssertEqual(layout["toolbar"] as? [String: Double], [
            "button": B.button, "gap": B.gap, "padding": B.padding, "radius": B.radius, "swatch": B.swatch,
            "swatchRing": B.swatchRing, "bottom": B.bottom,
        ])
        XCTAssertEqual(layout.filter { $0.key != "toolbar" } as? [String: Double], [
            "notesWidth": Annotations.Layout.notesWidth, "notesMinWidth": Annotations.Layout.notesMinWidth,
            "badge": Annotations.Layout.badge, "closedThumb": Annotations.Layout.closedThumb,
        ])
        typealias A = Annotations.AnswerText
        XCTAssertEqual(fixture["answerText"] as? [String: String], [
            "header": A.header, "pictureLabeled": A.pictureLabeled, "pictureUnlabeled": A.pictureUnlabeled,
            "markOne": A.markOne, "markMany": A.markMany, "markLine": A.markLine, "note": A.note, "pen": A.pen,
            "box": A.box, "arrow": A.arrow,
        ])
    }

    /// The specimen's marks read whole (the `annotate` view draws them).
    func testSpecimenMarksRead() throws {
        let specimen = try XCTUnwrap(try fixture()["specimen"] as? [String: Any])
        let raw = try XCTUnwrap(specimen["marks"] as? [Any])
        XCTAssertEqual(try marks(raw).count, raw.count)
    }

    /// The card's `answerAnnotations` ride on its question / plan row (TS
    /// `answerAnnotationsField`: read tolerantly, empty ones dropped).
    func testAnswerAnnotationsRideOnTheRows() throws {
        let annotations = #"[{"attachmentId":"a1","source":{"attachmentId":"s1","label":"x"},"width":100,"height":50,"marks":[{"kind":"box","color":"blue","from":[0.1,0.1],"to":[0.2,0.2]}]},{"attachmentId":"a2","source":{"attachmentId":"s2"},"width":10,"height":10,"marks":[]}]"#
        let question = try XCTUnwrap(TreeMessageCard.parse(
            #"{"kind":"question","question":"Q","answerAnnotations":"# + annotations + "}"
        ))
        XCTAssertEqual(question.answerAnnotations.map(\.attachmentId), ["a1"])
        XCTAssertEqual(question.answerAnnotations.first?.source, AnnotationSource(attachmentId: "s1", label: "x"))
        XCTAssertEqual(question.answerAnnotations.first?.marks, [
            .box(color: "blue", from: AnnotationPoint(0.1, 0.1), to: AnnotationPoint(0.2, 0.2)),
        ])
        let message = TreeMessage(
            id: "m", sessionId: "s", authorKind: "agent", authorId: nil, body: "", card: question,
            answeredAt: "2027-01-01T00:00:00.000Z", consumedAt: nil, createdAt: "2027-01-01T00:00:00.000Z",
            authorSessionId: "s"
        )
        guard case let .question(row)? = SessionChatRow.askCard(message) else { return XCTFail("no question row") }
        XCTAssertEqual(row.answerAnnotations.map(\.attachmentId), ["a1"])
        let plan = try XCTUnwrap(TreeMessageCard.parse(
            #"{"kind":"plan","pages":[{"title":null,"text":"x","pictures":[],"question":null}],"decision":"rejected","answerAnnotations":"# + annotations + "}"
        ))
        guard case let .plan(planRow)? = SessionChatRow.askCard(TreeMessage(
            id: "p", sessionId: "s", authorKind: "agent", authorId: nil, body: "", card: plan,
            answeredAt: nil, consumedAt: nil, createdAt: "2027-01-01T00:00:00.000Z", authorSessionId: "s"
        )) else { return XCTFail("no plan row") }
        XCTAssertEqual(planRow.answerAnnotations.map(\.attachmentId), ["a1"])
    }
}
