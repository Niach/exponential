import Foundation
import XCTest
@testable import ExpCore

// EXP-1280: THE plan / question card's model, locked ×4 against
// packages/domain-contract/fixtures/plan-card.json (TS `plan-card.test.ts`,
// desktop `domain::plan_card`, Android `PlanCardTest`). `resolveUploadCases`
// are the server's and the device's; the client replays the rest (#EXP-2324:
// `answerTextCases` too, for the answer's attachment block; #EXP-2296:
// `planMarkdownCases`) and pins its constants.
final class PlanCardTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/plan-card.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try fixture()[key] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty, key)
        return list
    }

    func testCopyTestIdsAndTilesMatchTheFixture() throws {
        let fixture = try fixture()
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        XCTAssertEqual(copy["answers"] as? String, PlanCard.Copy.answers)
        XCTAssertEqual(copy["feedback"] as? String, PlanCard.Copy.feedback)
        XCTAssertEqual(copy["chooseOne"] as? String, PlanCard.Copy.chooseOne)
        XCTAssertEqual(copy["chooseAny"] as? String, PlanCard.Copy.chooseAny)
        XCTAssertEqual(copy["custom"] as? String, PlanCard.Copy.custom)
        XCTAssertEqual(copy["surface"] as? String, PlanCard.Copy.surface)
        XCTAssertEqual(copy["surfaceWith"] as? String, PlanCard.Copy.surfaceWith)
        XCTAssertEqual(copy["answer"] as? String, PlanCard.Copy.answer)
        XCTAssertEqual(copy["answered"] as? String, PlanCard.Copy.answered)
        XCTAssertEqual(copy["answering"] as? String, PlanCard.Copy.answering)
        XCTAssertEqual(copy["feedbackLine"] as? String, PlanCard.Copy.feedbackLine)
        XCTAssertEqual(PlanCard.Copy.feedbackLine("Keep it short"), "Feedback: Keep it short")
        let specimen = try XCTUnwrap(copy["specimen"] as? [String: String])
        XCTAssertEqual(specimen, [
            "pending": PlanCard.Copy.Specimen.pending,
            "answered": PlanCard.Copy.Specimen.answered,
            "approved": PlanCard.Copy.Specimen.approved,
            "dismissed": PlanCard.Copy.Specimen.dismissed,
        ])
        let issues = try XCTUnwrap(copy["answerIssues"] as? [String: String])
        XCTAssertEqual(Set(issues.keys), Set(PlanCard.AnswerIssue.allCases.map(\.rawValue)))
        for issue in PlanCard.AnswerIssue.allCases {
            XCTAssertEqual(issues[issue.rawValue], PlanCard.Copy.issue(issue), issue.rawValue)
        }

        let testIds = try XCTUnwrap(fixture["testIds"] as? [String: String])
        XCTAssertEqual(testIds, [
            "card": PlanCard.TestIds.card,
            "question": PlanCard.TestIds.question,
            "option": PlanCard.TestIds.option,
            "tile": PlanCard.TestIds.tile,
            "custom": PlanCard.TestIds.custom,
            "surface": PlanCard.TestIds.surface,
            "feedback": PlanCard.TestIds.feedback,
            "issue": PlanCard.TestIds.issue,
            "step": PlanCard.TestIds.step,
            "stepBack": PlanCard.TestIds.stepBack,
            "stepNext": PlanCard.TestIds.stepNext,
            "decision": PlanCard.TestIds.decision,
        ])

        // Every key of `tiles` and `card`, both ways (a new fixture key
        // without a mirror fails here).
        let tiles = try XCTUnwrap(fixture["tiles"] as? [String: Double])
        let tileMirror: [String: Double] = [
            "columns": Double(PlanCard.Tiles.columns),
            "phoneColumns": Double(PlanCard.Tiles.phoneColumns),
            "gap": PlanCard.Tiles.gap,
            "pictureAspect": PlanCard.Tiles.pictureAspect,
            "radius": PlanCard.Tiles.radius,
            "selectedRing": PlanCard.Tiles.selectedRing,
            "padding": PlanCard.Tiles.padding,
            "pictureRadius": PlanCard.Tiles.pictureRadius,
            "stroke": PlanCard.Tiles.stroke,
            "placeholderGlyph": PlanCard.Tiles.placeholderGlyph,
            "labelGap": PlanCard.Tiles.labelGap,
            "inertOpacity": PlanCard.Tiles.inertOpacity,
        ]
        XCTAssertEqual(Set(tiles.keys), Set(tileMirror.keys))
        for (key, value) in tiles {
            XCTAssertEqual(tileMirror[key], value, "tiles.\(key)")
        }
        let card = try XCTUnwrap(fixture["card"] as? [String: Double])
        let cardMirror: [String: Double] = [
            "pictureRadius": PlanCard.Card.pictureRadius,
            "pictureStroke": PlanCard.Card.pictureStroke,
            "surfaceRadius": PlanCard.Card.surfaceRadius,
            "surfacePadding": PlanCard.Card.surfacePadding,
            "surfaceLabelGap": PlanCard.Card.surfaceLabelGap,
            "blockGap": PlanCard.Card.blockGap,
            "blockInnerGap": PlanCard.Card.blockInnerGap,
            "optionsGap": PlanCard.Card.optionsGap,
            "rowMinHeight": PlanCard.Card.rowMinHeight,
            "rowRadius": PlanCard.Card.rowRadius,
            "fieldMinHeight": PlanCard.Card.fieldMinHeight,
            "inertOpacity": PlanCard.Card.inertOpacity,
            "listIndent": PlanCard.Card.listIndent,
            "headingScale": PlanCard.Card.headingScale,
        ]
        XCTAssertEqual(Set(card.keys), Set(cardMirror.keys))
        for (key, value) in card {
            XCTAssertEqual(cardMirror[key], value, "card.\(key)")
        }
        XCTAssertEqual(fixture["uploadScheme"] as? String, PlanCard.uploadScheme)
    }

    // NEW-6 (N-1): the stepper's constants + copy, and when it applies.
    func testStepperMatchesTheFixture() throws {
        let fixture = try fixture()
        let stepper = try XCTUnwrap(fixture["stepper"] as? [String: Any])
        XCTAssertEqual(stepper["minQuestions"] as? Int, PlanCard.Stepper.minQuestions)
        XCTAssertEqual(stepper["buttonGap"] as? Double, PlanCard.Stepper.buttonGap)
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        XCTAssertEqual(copy["stepLabel"] as? String, PlanCard.Copy.stepLabel)
        XCTAssertEqual(copy["back"] as? String, PlanCard.Copy.back)
        XCTAssertEqual(copy["next"] as? String, PlanCard.Copy.next)
        XCTAssertEqual(copy["decide"] as? String, PlanCard.Copy.decide)
        XCTAssertEqual(copy["cancel"] as? String, PlanCard.Copy.cancel)
        XCTAssertEqual(PlanCard.Copy.stepLabel(step: 2, count: 3), "Question 2 of 3")

        XCTAssertTrue(PlanCard.stepperApplies(kind: "plan", decision: nil, questionCount: 2))
        XCTAssertFalse(PlanCard.stepperApplies(kind: "plan", decision: nil, questionCount: 1))
        XCTAssertFalse(PlanCard.stepperApplies(kind: "plan", decision: "approved", questionCount: 3))
        XCTAssertFalse(PlanCard.stepperApplies(kind: "plan", decision: "rejected", questionCount: 3))
        XCTAssertFalse(PlanCard.stepperApplies(kind: "question", decision: nil, questionCount: 3))
    }

    func testAnswerIssueCases() throws {
        for testCase in try cases("answerIssueCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let card = try XCTUnwrap(testCase["card"] as? [String: Any])
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let expected = testCase["expected"] as? String
            let decision = input["decision"] as? String
            let issue: PlanCard.AnswerIssue?
            switch card["kind"] as? String {
            case "plan":
                // #EXP-2296: the questions of the card's pages.
                let questions = PlanCard.questions(card)
                let answers = (input["answers"] as? [String: [String]])
                issue = PlanCard.answerIssue(
                    questions: questions,
                    input: PlanCard.AnswerInput(planAnswers: answers, decision: decision)
                )
            default:
                let parsed = TreeMessageCard(object: card)
                issue = PlanCard.answerIssue(
                    options: parsed.options.map(\.label),
                    multi: parsed.multi,
                    custom: parsed.custom,
                    input: PlanCard.AnswerInput(answer: input["answer"] as? String, labels: input["answers"] as? [String])
                )
            }
            XCTAssertEqual(issue?.rawValue, expected, name)
        }
    }

    func testPictureForCases() throws {
        for testCase in try cases("pictureForCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let pictures = testCase["pictures"] is NSNull ? nil : PlanCardPicture.list(testCase["pictures"])
            XCTAssertEqual(
                PlanCard.pictureFor(pictures, label: testCase["label"] as? String),
                testCase["expected"] as? String,
                name
            )
        }
    }

    /// #EXP-2294 + #EXP-2374: `planPagesCases`, the WHOLE page list (every
    /// expected page spells `surface` out).
    func testPlanPagesCases() throws {
        let fixture = try fixture()
        let spec = try XCTUnwrap(fixture["pages"] as? [String: Any])
        XCTAssertEqual(spec["questionId"] as? String, PlanCard.pageQuestionId)
        for testCase in try cases("planPagesCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let card = try XCTUnwrap(testCase["card"] as? [String: Any])
            let pictures = PlanCardPicture.list(card["pictures"])
            let expected = try XCTUnwrap(testCase["expected"] as? [[String: Any]]).map { page in
                PlanCardPage(
                    title: page["title"] as? String,
                    text: page["text"] as? String,
                    pictures: (page["pictures"] as? [String]) ?? [],
                    surface: CardSurface.parse(page["surface"]),
                    question: page["question"].flatMap { ChatPlanQuestion.list([$0], pictures: pictures).first }
                )
            }
            XCTAssertEqual(PlanCard.pages(card), expected, name)
        }
    }

    /// #EXP-2296 `planMarkdownCases`: the pages as ONE markdown (card →
    /// string; the sealed fallback's split rejoined, a question card = "").
    func testPlanMarkdownCases() throws {
        for testCase in try cases("planMarkdownCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let card = try XCTUnwrap(testCase["card"] as? [String: Any])
            XCTAssertEqual(PlanCard.markdown(card), try XCTUnwrap(testCase["expected"] as? String), name)
        }
    }

    /// web `planMarkdown round-trips through the sealed fallback`: a
    /// text-only page list joined, then split again, is the same pages.
    func testPlanMarkdownRoundTripsThroughTheSealedFallback() throws {
        let first = try XCTUnwrap(try cases("planPagesCases")[1]["expected"] as? [[String: Any]])
        let stored: [[String: Any]] = first.map { page in
            ["title": page["title"] ?? NSNull(), "text": page["text"] ?? NSNull(), "pictures": [], "question": NSNull()]
        }
        let plan = PlanCard.markdown(["kind": "plan", "pages": stored])
        XCTAssertEqual(PlanCard.pages(["kind": "plan", "plan": plan]), PlanCard.pages(["kind": "plan", "pages": stored]))
    }

    func testOptionRowsCases() throws {
        for testCase in try cases("optionRowsCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let options = try XCTUnwrap(testCase["options"] as? [[String: Any]])
            XCTAssertEqual(
                PlanCard.optionRows(options.map { $0["attachmentId"] as? String }).rawValue,
                try XCTUnwrap(testCase["expected"] as? String),
                name
            )
        }
    }

    func testSurfaceReadableMatchesTheFixture() throws {
        for testCase in try cases("surfaceReadableCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let surface = try XCTUnwrap(CardSurface.parse(testCase["surface"]), name)
            XCTAssertEqual(surface.readable, try XCTUnwrap(testCase["expected"] as? Bool), name)
        }
    }

    /// #EXP-2331 `designSystem.cases` + `captionCases` (TS `cardDesignSystem`, `surfaceCaption`).
    func testCardDesignSystemCases() throws {
        let block = try XCTUnwrap(try fixture()["designSystem"] as? [String: Any])
        let cases = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        func pin(_ raw: Any?) -> CardDesignSystem? {
            guard let object = raw as? [String: Any], let id = object["id"] as? String,
                  let version = object["version"] as? Int else { return nil }
            return CardDesignSystem(id: id, name: object["name"] as? String, version: version)
        }
        for testCase in cases {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let card = try XCTUnwrap(testCase["card"] as? [String: Any], name)
            XCTAssertEqual(PlanCard.cardDesignSystem(card), pin(testCase["expected"]), name)
        }
        let captionCases = try XCTUnwrap(block["captionCases"] as? [[String: Any]])
        XCTAssertFalse(captionCases.isEmpty)
        for testCase in captionCases {
            let name = try XCTUnwrap(testCase["name"] as? String)
            XCTAssertEqual(PlanCard.surfaceCaption(pin(testCase["pin"])), testCase["expected"] as? String, name)
        }
    }

    /// `designSystem.specimen`: the constants the phone specimen paints with.
    func testDesignSystemSpecimenMatchesTheFixture() throws {
        let block = try XCTUnwrap(try fixture()["designSystem"] as? [String: Any])
        let specimen = try XCTUnwrap(block["specimen"] as? [String: Any])
        XCTAssertEqual(PlanCard.cardDesignSystem(["designSystem": specimen["pin"] as Any]), PlanCard.DesignSystemSpecimen.pin)
        XCTAssertEqual(CardJSON(any: specimen["document"]), PlanCard.DesignSystemSpecimen.document)
        XCTAssertEqual(CardJSON(any: specimen["pageSurface"])?.compactString, PlanCard.DesignSystemSpecimen.pageSurfaceJSON)
        XCTAssertEqual(PlanCard.surfaceCaption(PlanCard.DesignSystemSpecimen.pin), "Preview · Acme v3")
    }

    /// Web `togglePick` (`plan-card.test.tsx`): a single choice picks /
    /// unpicks, a multi toggles and keeps OPTION order whatever the tap order.
    func testTogglePickKeepsOptionOrder() {
        let order = ["a", "b", "c"]
        XCTAssertEqual(PlanCard.togglePick([], label: "a", multi: false, order: order), ["a"])
        XCTAssertEqual(PlanCard.togglePick(["a"], label: "b", multi: false, order: order), ["b"])
        XCTAssertEqual(PlanCard.togglePick(["a"], label: "a", multi: false, order: order), [])
        XCTAssertEqual(PlanCard.togglePick(["b"], label: "a", multi: true, order: order), ["a", "b"])
        XCTAssertEqual(PlanCard.togglePick(["a", "b"], label: "a", multi: true, order: order), ["b"])
        XCTAssertEqual(PlanCard.togglePick(["c", "a"], label: "b", multi: true, order: order), ["a", "b", "c"])
        // A pick that is no option sorts last, in pick order.
        XCTAssertEqual(PlanCard.togglePick(["zz", "yy"], label: "b", multi: true, order: order), ["b", "zz", "yy"])
    }

    /// Web `closedPicks`: `answers` wins; a legacy bare `answer` is a pick
    /// only when it names an option, so an old joined multi answer "A, B" (or
    /// a free answer) highlights nothing and reads as the answer line.
    func testClosedPicksAndTheAnswerLine() {
        let options = [TreeQuestionOption(label: "A"), TreeQuestionOption(label: "B")]
        XCTAssertEqual(PlanCard.closedPicks(options: options, answer: "A, B", answers: ["A", "B"]), ["A", "B"])
        XCTAssertEqual(PlanCard.closedPicks(options: options, answer: "B", answers: nil), ["B"])
        XCTAssertEqual(PlanCard.closedPicks(options: options, answer: "A, B", answers: nil), [])
        XCTAssertEqual(PlanCard.closedPicks(options: options, answer: "free", answers: nil), [])
        XCTAssertEqual(PlanCard.closedPicks(options: options, answer: nil, answers: nil), [])

        let row = { (answer: String?, answers: [String]?) in
            ChatQuestionRow(
                id: "m1", sessionId: "s1", question: "Which?", options: options, multi: true,
                answer: answer, answers: answers, answered: true
            )
        }
        XCTAssertEqual(row("A, B", ["A", "B"]).picked, ["A", "B"])
        XCTAssertEqual(row("A, B", ["A", "B"]).closedAnswerLine, [])
        XCTAssertEqual(row("B", nil).picked, ["B"])
        XCTAssertEqual(row("B", nil).closedAnswerLine, [])
        XCTAssertEqual(row("A, B", nil).picked, [])
        XCTAssertEqual(row("A, B", nil).closedAnswerLine, ["A, B"])
        XCTAssertEqual(row("typed", ["A", "typed"]).picked, ["A", "typed"])
        XCTAssertEqual(row("typed", ["A", "typed"]).closedAnswerLine, ["typed"])
        XCTAssertEqual(row(nil, nil).closedAnswerLine, [])
    }

    func testLabelMaxIsTheServerCap() {
        XCTAssertEqual(PlanCard.labelMax, 500)
    }

    func testUnresolvedUploadsShowPlaceholder() {
        XCTAssertEqual(
            PlanCard.renderableMarkdown("Before\n\n![b](/api/attachments/a1)\n\n![a](upload:after)"),
            "Before\n\n![b](/api/attachments/a1)\n\n**Picture upload pending: a**"
        )
        XCTAssertEqual(PlanCard.renderableMarkdown("![](upload:x)"), "**Picture upload pending: unnamed**")
        XCTAssertEqual(PlanCard.renderableMarkdown("no pictures"), "no pictures")
    }

    func testSurfaceJsonSortsKeys() throws {
        let surface = try XCTUnwrap(CardSurface.parse([
            "root": ["id": "r", "component": "Text", "props": ["text": "x"]],
            "data": ["b": 1, "a": true],
        ]))
        XCTAssertEqual(
            surface.rootJSON,
            #"{"component":"Text","id":"r","props":{"text":"x"}}"#
        )
        XCTAssertEqual(surface.data?.compactString, #"{"a":true,"b":1}"#)
        XCTAssertNil(surface.version)
        XCTAssertEqual(CardSurface.parse(["version": "1.0", "root": ["id": "r"]])?.version, "1.0")
        XCTAssertNil(CardSurface.parse(["nope": true]))
        XCTAssertNil(CardSurface.parse(["root": "text"]))
    }

    // #EXP-2324 (plan-card.json ANSWER ATTACHMENTS): the WHOLE steered text.
    func testAnswerTextCases() throws {
        for entry in try cases("answerTextCases") {
            let name = entry["name"] as? String ?? "?"
            let card = try XCTUnwrap(entry["card"] as? [String: Any], name)
            XCTAssertEqual(PlanCard.answerText(card), entry["expected"] as? String, name)
        }
    }

    func testAnswerTextStringsCapsAndLimitMatchTheFixture() throws {
        let fixture = try fixture()
        let t = try XCTUnwrap(fixture["answerText"] as? [String: String])
        typealias A = PlanCard.AnswerText
        XCTAssertEqual(t, [
            "approved": A.approved, "approvedFresh": A.approvedFresh, "rejected": A.rejected,
            "answers": A.answers, "answerLine": A.answerLine, "feedback": A.feedback,
            "surfaceData": A.surfaceData, "question": A.question, "joiner": A.joiner,
            "dismissedQuestion": A.dismissedQuestion, "dismissedPlan": A.dismissedPlan,
            "attachmentImage": A.attachmentImage, "attachmentFile": A.attachmentFile,
        ])
        let caps = try XCTUnwrap(fixture["answerAttachmentsCaps"] as? [String: Any])
        XCTAssertEqual(caps["images"] as? Int, PlanCard.AnswerAttachmentsCaps.images)
        XCTAssertEqual(caps["files"] as? Int, PlanCard.AnswerAttachmentsCaps.files)
        // #EXP-2900: the answer keeps its own caps, under the composer's shared one.
        XCTAssertLessThanOrEqual(
            PlanCard.AnswerAttachmentsCaps.images + PlanCard.AnswerAttachmentsCaps.files,
            ComposerAttachments.maxAttachments
        )
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        XCTAssertEqual(copy["answerAttachmentsLimit"] as? String, PlanCard.Copy.answerAttachmentsLimit)
    }

    func testAnswerAttachmentsParseFromTheCard() throws {
        let card = try XCTUnwrap(TreeMessageCard.parse(
            #"{"kind":"question","question":"Q","answerAttachments":[{"id":"a","name":"x.png","image":true},{"name":"no id"},{"id":"b","name":"spec.pdf","image":false}]}"#
        ))
        XCTAssertEqual(card.answerAttachments, [
            PlanCard.AnswerAttachment(id: "a", name: "x.png", image: true),
            PlanCard.AnswerAttachment(id: "b", name: "spec.pdf", image: false),
        ])
    }
}
