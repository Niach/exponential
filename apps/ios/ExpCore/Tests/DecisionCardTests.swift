import Foundation
import XCTest
@testable import ExpCore

// #EXP-2293 THE decision card, locked ×4 against
// `packages/domain-contract/fixtures/decision-card.json`: every `*Cases`
// array, the WHOLE expected value. Read through `#filePath`.
final class DecisionCardTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/decision-card.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let cases = try XCTUnwrap(try fixture()[key] as? [[String: Any]], key)
        XCTAssertFalse(cases.isEmpty, key)
        return cases
    }

    private func same(_ actual: Any, _ expected: Any?, _ name: String) {
        XCTAssertTrue(
            NSArray(array: [actual]).isEqual(to: [expected ?? NSNull()]),
            "\(name)\nactual: \(actual)\nexpected: \(expected ?? "nil")"
        )
    }

    private func pages(_ raw: Any?) -> [DecisionCard.Page] {
        ((raw as? [[String: Any]]) ?? []).map { page in
            let question = (page["question"] as? [String: Any]).map {
                ChatPlanQuestion(id: $0["id"] as? String ?? "", prompt: $0["prompt"] as? String ?? "", options: [])
            }
            return DecisionCard.Page(title: page["title"] as? String, text: page["text"] as? String, question: question)
        }
    }

    private func kind(_ raw: Any?) -> DecisionCard.Kind { DecisionCard.Kind(rawValue: raw as? String ?? "") ?? .plan }

    private func orNull(_ value: Any?) -> Any { value ?? NSNull() }

    func testConstantsMatchTheFixture() throws {
        let f = try fixture()
        let copy = try XCTUnwrap(f["copy"] as? [String: Any])
        let ours: [String: Any] = [
            "needsYou": DecisionCard.Copy.needsYou, "plan": DecisionCard.Copy.plan,
            "question": DecisionCard.Copy.question, "separator": DecisionCard.Copy.separator,
            "counter": DecisionCard.Copy.counter, "stepCompact": DecisionCard.Copy.stepCompact, "pageN": DecisionCard.Copy.pageN,
            "review": DecisionCard.Copy.review, "notAnswered": DecisionCard.Copy.notAnswered,
            "notes": DecisionCard.Copy.notes, "notesPlaceholder": DecisionCard.Copy.notesPlaceholder,
            "back": DecisionCard.Copy.back, "next": DecisionCard.Copy.next, "approve": DecisionCard.Copy.approve,
            "approveFresh": DecisionCard.Copy.approveFresh, "requestChanges": DecisionCard.Copy.requestChanges,
            "answer": DecisionCard.Copy.answer, "dismiss": DecisionCard.Copy.dismiss,
            "fold": DecisionCard.Copy.fold, "openFull": DecisionCard.Copy.openFull,
            "openChat": DecisionCard.Copy.openChat,
            "attach": DecisionCard.Copy.attach,
            "counts": ["pages": DecisionCard.Copy.pages, "questions": DecisionCard.Copy.questions, "plans": DecisionCard.Copy.plans],
        ]
        same(ours, copy, "copy")
        same([
            "fold": DecisionCard.Icons.fold, "openFull": DecisionCard.Icons.openFull,
            "answered": DecisionCard.Icons.answered, "unanswered": DecisionCard.Icons.unanswered,
            "approveMenu": DecisionCard.Icons.approveMenu, "attach": DecisionCard.Icons.attach,
            "edit": DecisionCard.Icons.edit, "openChat": DecisionCard.Icons.openChat,
        ], f["icons"], "icons")
        typealias L = DecisionCard.Layout
        same([
            "radius": L.radius, "padding": L.padding, "gap": L.gap, "statusDot": L.statusDot,
            "headerGap": L.headerGap, "optionRowRadius": L.optionRowRadius,
            "optionRowPadding": [L.optionRowPaddingVertical, L.optionRowPaddingHorizontal],
            "optionGap": L.optionGap, "radio": L.radio, "radioDot": L.radioDot, "pageDot": L.pageDot,
            "pageDotCurrent": L.pageDotCurrent, "pageDotGap": L.pageDotGap, "maxBodyFraction": L.maxBodyFraction,
            "maxTitleHeight": L.maxTitleHeight, "fieldMinLines": L.fieldMinLines,
            "fieldMaxLines": L.fieldMaxLines, "fieldExpandMs": L.fieldExpandMs,
        ], f["layout"], "layout")
        typealias T = DecisionCard.TestIds
        same([
            "card": T.card, "step": T.step, "counter": T.counter, "dots": T.dots, "fold": T.fold,
            "openFull": T.openFull, "back": T.back, "next": T.next, "approve": T.approve,
            "requestChanges": T.requestChanges, "answer": T.answer, "dismiss": T.dismiss, "notes": T.notes,
            "reviewRow": T.reviewRow, "option": T.option, "attach": T.attach, "attachments": T.attachments,
            "answerField": T.answerField, "openChat": T.openChat, "collected": T.collected,
        ], f["testIds"], "testIds")
    }

    func testSteps() throws {
        for c in try cases("stepsCases") {
            let actual = DecisionCard.steps(kind: kind(c["kind"]), pages: pages(c["pages"])).map {
                ["kind": $0.kind.rawValue, "index": $0.index, "label": $0.label, "questionId": orNull($0.questionId)]
                    as [String: Any]
            }
            same(actual, c["expected"], c["name"] as? String ?? "")
        }
    }

    func testCounts() throws {
        for c in try cases("countsCases") {
            same(DecisionCard.countsLine(pages(c["pages"])), c["expected"], c["name"] as? String ?? "")
        }
    }

    func testCounter() throws {
        for c in try cases("counterCases") {
            let step = (c["step"] as? NSNumber)?.intValue ?? 0
            let steps = (c["steps"] as? NSNumber)?.intValue ?? 0
            same(orNull(DecisionCard.counter(step: step, steps: steps)), c["expected"], "\(step)/\(steps)")
        }
    }

    func testFooter() throws {
        for (key, list) in [("footerCases", false), ("listFooterCases", true)] {
            let all = try cases(key)
            XCTAssertFalse(all.isEmpty, key)
            for c in all {
                let footer = DecisionCard.footer(
                    kind: kind(c["kind"]),
                    step: (c["step"] as? NSNumber)?.intValue ?? 0,
                    steps: (c["steps"] as? NSNumber)?.intValue ?? 0,
                    list: list
                )
                let actual: [String: Any] = [
                    "back": footer.back, "secondary": orNull(footer.secondary?.rawValue), "primary": footer.primary.rawValue,
                ]
                same(actual, c["expected"], "\(key): \(c["name"] as? String ?? "")")
            }
        }
    }

    func testReview() throws {
        for c in try cases("reviewCases") {
            let answers = (c["answers"] as? [String: [String]]) ?? [:]
            let actual = DecisionCard.reviewRows(pages(c["pages"]), answers: answers).map {
                ["questionId": $0.questionId, "step": $0.step, "prompt": $0.prompt, "answer": orNull($0.answer)]
                    as [String: Any]
            }
            same(actual, c["expected"], c["name"] as? String ?? "")
        }
    }

    func testTitle() throws {
        for c in try cases("titleCases") {
            same(DecisionCard.planTitle(pages(c["pages"])), c["expected"], c["name"] as? String ?? "")
        }
    }

    /// #EXP-2327 + #EXP-2296 `cardTitleCases`: the card's own title, else
    /// `planTitle` over the pages.
    func testCardTitle() throws {
        for c in try cases("cardTitleCases") {
            same(
                DecisionCard.planCardTitle(c["title"] as? String, pages: pages(c["pages"])),
                c["expected"], c["name"] as? String ?? ""
            )
        }
    }

    /// #EXP-2296 SEALED FALLBACK: a sealed card from before pages (only
    /// `plan` + `questions`) reads through the row path: its `plan` split at
    /// its `## ` headings, then one page per question; nothing splits the
    /// row's `plan` afterwards.
    func testSealedLegacyCardSplitsAtSectionHeadings() throws {
        let card = TreeMessageCard(object: [
            "kind": "plan",
            "plan": "# Plan\n\nIntro.\n\n## One\nA.\n\n## Two\nB.",
            "questions": [["id": "q1", "prompt": "Ship it?", "options": []]],
        ])
        let message = TreeMessage(
            id: "m", sessionId: "s", authorKind: "agent", authorId: nil, body: "", card: card,
            answeredAt: nil, consumedAt: nil, createdAt: "2026-12-01T00:00:00Z"
        )
        guard case let .plan(row) = try XCTUnwrap(SessionChatRow.askCard(message)) else { return XCTFail("not a plan") }
        let pages = DecisionCard.pages(row)
        XCTAssertEqual(pages.map(\.title), ["Plan", "One", "Two", nil])
        XCTAssertEqual(pages.map(\.text), ["Intro.", "A.", "B.", nil])
        XCTAssertEqual(pages.last?.question?.id, "q1")
        XCTAssertEqual(DecisionCard.title(row, pages: pages), "Plan")
    }

    /// A paged card reads its stored pages: resolved and pending pictures
    /// from the card's `pictures`, the question by id, the stored title.
    func testPagedCardReadsItsStoredPages() throws {
        let card = TreeMessageCard(object: [
            "kind": "plan",
            "title": " Cold start ",
            "pages": [
                ["title": "Where we are", "text": "740 ms.", "pictures": ["shot", "late"], "question": NSNull()],
                ["title": NSNull(), "text": NSNull(), "pictures": [],
                 "question": ["id": "q1", "prompt": "Lazy-load it?", "options": [["label": "Yes"]]]],
            ],
            "pictures": [["label": "shot", "attachmentId": "att-1"], ["label": "late", "attachmentId": NSNull()]],
        ])
        let message = TreeMessage(
            id: "m", sessionId: "s", authorKind: "agent", authorId: nil, body: "", card: card,
            answeredAt: nil, consumedAt: nil, createdAt: "2026-12-01T00:00:00Z"
        )
        guard case let .plan(row) = try XCTUnwrap(SessionChatRow.askCard(message)) else { return XCTFail("not a plan") }
        let pages = DecisionCard.pages(row)
        XCTAssertEqual(pages.map(\.title), ["Where we are", nil])
        XCTAssertEqual(pages.first?.text, "740 ms.\n\n![shot](/api/attachments/att-1)\n\n![late](upload:late)")
        XCTAssertEqual(pages.first?.pictures, ["shot", "late"])
        XCTAssertEqual(pages.last?.question?.id, "q1")
        XCTAssertEqual(DecisionCard.title(row, pages: pages), "Cold start")
        XCTAssertEqual(DecisionCard.countsLine(pages), "2 pages · 1 question")
    }

    /// The canonical specimen: an h1-only intro stays a titled page with no
    /// text, so 5 pages + Review.
    func testH1OnlyIntroIsATitledPage() {
        let questions = ["q-lazy", "q-devices"].map { ChatPlanQuestion(id: $0, prompt: $0, options: []) }
        let stored = [
            ChatPlanPage(title: nil, text: "# Lazy-load the markdown editor"),
            ChatPlanPage(title: "Where we are", text: "Cold start."),
            ChatPlanPage(title: "The markdown editor", text: "Eager."),
        ] + questions.map { ChatPlanPage(title: nil, text: nil, questionId: $0.id) }
        let row = ChatPlanRow(
            id: "m", sessionId: "s", plan: PlanCard.markdown(pages: stored, title: nil), questions: questions, pages: stored
        )
        let pages = DecisionCard.pages(row)
        XCTAssertEqual(pages.map(\.title), ["Lazy-load the markdown editor", "Where we are", "The markdown editor", nil, nil])
        XCTAssertEqual(pages.first?.text, nil)
        let steps = DecisionCard.steps(kind: .plan, pages: pages)
        XCTAssertEqual(DecisionCard.counter(step: steps.count - 1, steps: steps.count), "6 / 6")
    }

    func testPagedH1TitlesTheFirstPage() {
        let row = ChatPlanRow(
            id: "m", sessionId: "s", plan: "", pages: [ChatPlanPage(title: nil, text: "# Ship it\n\nIntro.")]
        )
        let pages = DecisionCard.pages(row)
        XCTAssertEqual(pages.map(\.title), ["Ship it"])
        XCTAssertEqual(pages.map(\.text), ["Intro."])
    }

    func testCountsFromTheDigest() {
        XCTAssertEqual(DecisionCard.countsLine(pageCount: 4, questionCount: 2), "4 pages · 2 questions")
        XCTAssertEqual(DecisionCard.countsLine(pageCount: 3, questionCount: 0), "3 pages")
        XCTAssertEqual(DecisionCard.countsLine(pageCount: 1, questionCount: 1), "1 question")
        XCTAssertEqual(DecisionCard.countsLine(pageCount: 1, questionCount: 0), "")
        XCTAssertEqual(DecisionCard.countsLine(pageCount: nil, questionCount: 2), "2 questions")
        XCTAssertEqual(DecisionCard.countsLine(pageCount: nil, questionCount: 0), "")
        let digest = TreeMessageCard(object: ["kind": "plan", "pageCount": 3, "questionCount": 1])
        XCTAssertEqual(digest.pageCount, 3)
        XCTAssertEqual(digest.questionCount, 1)
    }

    func testHeadlineCases() throws {
        for c in try cases("headlineCases") {
            let name = c["name"] as? String ?? "?"
            let h = DecisionCard.headline(
                kind: kind(c["kind"]), title: c["title"] as? String ?? "", folded: c["folded"] as? Bool ?? false
            )
            same([
                "text": h.text, "lines": orNull(h.lines), "markdown": h.markdown, "maxHeight": orNull(h.maxHeight),
            ], c["expected"], name)
        }
    }

    /// #EXP-2974 `arrivalCases`: what an ask arriving does, live and while reading.
    func testArrivals() throws {
        for c in try cases("arrivalCases") {
            let name = c["name"] as? String ?? "?"
            let input = try XCTUnwrap(c["input"] as? [String: Any], name)
            let asks = try XCTUnwrap(input["asks"] as? [[String: Any]], name).map { ask in
                DecisionCard.WaitingAsk(
                    id: try XCTUnwrap(ask["id"] as? String, name),
                    createdAt: try XCTUnwrap(ask["createdAt"] as? NSNumber, name).doubleValue
                )
            }
            let next = DecisionCard.arrivals(
                asks: asks,
                openedAt: try XCTUnwrap(input["openedAt"] as? NSNumber, name).doubleValue,
                previous: try XCTUnwrap(input["previous"] as? [String], name),
                current: .init(
                    collected: try XCTUnwrap(input["collected"] as? [String], name), front: input["front"] as? String
                ),
                following: try XCTUnwrap(input["following"] as? Bool, name),
                editing: try XCTUnwrap(input["editing"] as? Bool, name),
                open: input["open"] as? String,
                review: try XCTUnwrap(input["review"] as? Bool, name)
            )
            same(["collected": next.collected, "front": orNull(next.front)] as [String: Any], c["expected"], name)
        }
    }

    /// #EXP-2974 `collectedCases`: the collected row's words.
    func testCollectedRow() throws {
        for c in try cases("collectedCases") {
            let name = c["name"] as? String ?? "?"
            let asks = try XCTUnwrap(c["asks"] as? [[String: Any]], name).map {
                DecisionCard.CollectedAsk(kind: kind($0["kind"]), title: $0["title"] as? String ?? "")
            }
            let row = DecisionCard.collectedRow(asks)
            same(
                orNull(row.map { ["icon": $0.icon, "label": $0.label, "title": $0.title] }), c["expected"], name
            )
            let dock = DecisionCard.collectedDockRow(asks)
            XCTAssertEqual(dock?.label, row?.label, name)
            XCTAssertEqual(dock?.action, row == nil ? nil : DecisionCard.Copy.review, name)
        }
    }
}
