import Foundation

/// EXP-1280 custom plan mode: THE plan / question card's behaviour ×4
/// (`packages/domain-contract/fixtures/plan-card.json`, TS reference
/// `src/plan-card.ts`; desktop `domain::plan_card`, Android
/// `domain/PlanCard.kt`). The render rules live in the fixture's `$comment`;
/// `PlanCardTests` replays `answerIssueCases`, `pictureForCases`,
/// `optionRowsCases`, `planPagesCases` and `planMarkdownCases` and pins the
/// constants below to the fixture. #EXP-2296: a plan is its `pages` only
/// (`pages`, `questions`, `markdown`); the one read of a card's `plan` /
/// `questions` is `pages`' permanent sealed fallback.
/// (`resolveUpload` is the server's and the device's; `answerText` is
/// mirrored for #EXP-2324's attachment block.)
public enum PlanCard {
    // MARK: - Fixture constants

    public enum Copy {
        public static let answers = "Answers"
        public static let feedback = "Feedback"
        public static let chooseOne = "Choose one"
        public static let chooseAny = "Choose any"
        public static let custom = "Other…"
        public static let surface = "Preview"
        /// #EXP-2331 `copy.surfaceWith`: the caption over a pinned card's surface.
        public static let surfaceWith = "Preview · {name} v{version}"
        public static let answer = "Answer"
        /// A closed card's caption / an in-flight answer's (ONE string ×4).
        public static let answered = "Answered"
        public static let answering = "Answering…"
        /// `copy.feedbackLine`: an answered plan's feedback on ONE line.
        public static let feedbackLine = "Feedback: {feedback}"

        public static func feedbackLine(_ text: String) -> String {
            feedbackLine.replacingOccurrences(of: "{feedback}", with: text)
        }

        /// NEW-6 (N-1) `copy.stepLabel`: the stepper's line, `{n}` 1-based of
        /// `{m}`.
        public static let stepLabel = "Question {n} of {m}"
        public static let back = "Back"
        public static let next = "Next"
        /// `copy.decide`: THE decision block's heading (`xs` semibold).
        public static let decide = "Your decision"
        /// N-12 `copy.cancel`: takes the reject's feedback field back.
        public static let cancel = "Cancel"
        /// #EXP-2324: the server's refusal over the answer strip's caps.
        public static let answerAttachmentsLimit = "Attach at most four pictures and four files"

        public static func stepLabel(step: Int, count: Int) -> String {
            stepLabel
                .replacingOccurrences(of: "{n}", with: String(step))
                .replacingOccurrences(of: "{m}", with: String(count))
        }

        /// `copy.specimen`: the styleguide entry's three captions ×4.
        public enum Specimen {
            public static let pending = "A plan waiting on you: pictures, a surface, two questions"
            public static let answered = "A question answered with several picks"
            public static let approved = "An approved plan"
            /// #EXP-1561: a question and a plan dismissed.
            public static let dismissed = "A question and a plan dismissed"
        }

        /// `copy.answerIssues`, keyed by `AnswerIssue`.
        public static func issue(_ issue: AnswerIssue) -> String {
            switch issue {
            case .decision: "Pick a decision"
            case .missing: "Answer every question to approve"
            case .multi: "This question takes one answer"
            case .unknown: "Pick one of the options"
            }
        }
    }

    public enum TestIds {
        public static let card = "plan-card"
        public static let question = "plan-card-question"
        public static let option = "plan-card-option"
        public static let tile = "plan-card-tile"
        public static let custom = "plan-card-custom"
        public static let surface = "plan-card-surface"
        public static let feedback = "plan-card-feedback"
        public static let issue = "plan-card-issue"
        /// NEW-6 (N-1): the stepper's line, its Back / Next, the decision block.
        public static let step = "plan-card-step"
        public static let stepBack = "plan-card-step-back"
        public static let stepNext = "plan-card-step-next"
        public static let decision = "plan-card-decision"
    }

    /// NEW-6 (N-1) `stepper`: a PENDING plan with `minQuestions` or more
    /// questions shows them one at a time; Back / Next sit `buttonGap` apart.
    public enum Stepper {
        public static let minQuestions = 2
        public static let buttonGap: Double = 8
    }

    /// Whether a plan card steps through its questions (web
    /// `stepperApplies`): pending (no decision) with `Stepper.minQuestions`+
    /// questions. A question card and a decided plan never do.
    public static func stepperApplies(kind: String, decision: String?, questionCount: Int) -> Bool {
        guard kind == "plan" else { return false }
        if decision == "approved" || decision == "rejected" { return false }
        return questionCount >= Stepper.minQuestions
    }

    /// The picture tiles' geometry (pt).
    public enum Tiles {
        public static let columns = 2
        public static let phoneColumns = 2
        public static let gap: Double = 8
        public static let pictureAspect: Double = 1.6
        public static let radius: Double = 10
        public static let selectedRing: Double = 2
        public static let padding: Double = 8
        public static let pictureRadius: Double = 6
        /// The tile's border width.
        public static let stroke: Double = 1
        /// The `editor-image` placeholder glyph (at 0.6).
        public static let placeholderGlyph: Double = 20
        /// Picture → label and label → description.
        public static let labelGap: Double = 4
        /// A closed card's unpicked tiles.
        public static let inertOpacity: Double = 0.5
    }

    /// The rest of the card's geometry (pt; plan-card.json `card`).
    public enum Card {
        /// The body's inline picture: radius + stroke, full content width at
        /// the probed aspect, no max height.
        public static let pictureRadius: Double = 12
        public static let pictureStroke: Double = 1
        /// The inline surface's frame under its `copy.surface` label.
        public static let surfaceRadius: Double = 12
        public static let surfacePadding: Double = 12
        public static let surfaceLabelGap: Double = 6
        /// Question blocks apart; prompt → caption; caption → options.
        public static let blockGap: Double = 12
        public static let blockInnerGap: Double = 2
        public static let optionsGap: Double = 6
        /// THE option row (and the `custom` field's height).
        public static let rowMinHeight: Double = 32
        public static let rowRadius: Double = 10
        /// The plan's feedback field.
        public static let fieldMinHeight: Double = 36
        /// A closed card's unpicked rows.
        public static let inertOpacity: Double = 0.5
        /// The chat markdown: list text indent, h1 = `headingScale` × body.
        public static let listIndent: Double = 24
        public static let headingScale: Double = 1.2
    }

    /// An embed whose upload has not landed yet (`![alt](upload:<label>)`)
    /// renders nothing.
    public static let uploadScheme = "upload:"

    /// The longest label an answer may carry (the server's
    /// `PLAN_CARD_LABEL_MAX`, `packages/db-schema/src/domain.ts`): a typed
    /// `custom` answer is capped here so it never fails the wire schema.
    public static let labelMax = 500

    /// A press on `label` (web `togglePick`): a single choice picks it (again
    /// = unpicks), a multiple one toggles it, the picks kept in OPTION order
    /// (`order` = the labels as the card lists them; an unknown pick sorts
    /// last, in pick order).
    public static func togglePick(_ picked: [String], label: String, multi: Bool, order: [String]) -> [String] {
        if !multi { return picked.contains(label) ? [] : [label] }
        let next = picked.contains(label) ? picked.filter { $0 != label } : picked + [label]
        let rank = { (pick: String) -> Int in order.firstIndex(of: pick) ?? Int.max }
        return next.enumerated()
            .sorted { a, b in
                let ra = rank(a.element), rb = rank(b.element)
                return ra != rb ? ra < rb : a.offset < b.offset
            }
            .map(\.element)
    }

    /// A closed question card's picks (web `closedPicks`): `answers`, else a
    /// legacy bare `answer` that names an option (a free answer, or an old
    /// joined multi answer "A, B", is no pick — it reads as the answer line).
    public static func closedPicks(options: [TreeQuestionOption], answer: String?, answers: [String]?) -> [String] {
        if let answers { return answers }
        if let answer, options.contains(where: { $0.label == answer }) { return [answer] }
        return []
    }

    /// Why an answer cannot be sent (nil = fine).
    public enum AnswerIssue: String, Equatable, Sendable, CaseIterable {
        case decision, missing, multi, unknown
    }

    public enum OptionRows: String, Equatable, Sendable {
        case list, tiles
    }

    /// The person's answer as it would be sent.
    public struct AnswerInput: Equatable, Sendable {
        public var answer: String?
        /// A plan: question id → labels.
        public var planAnswers: [String: [String]]?
        /// A question card: the picked labels.
        public var labels: [String]?
        public var decision: String?

        public init(answer: String? = nil, planAnswers: [String: [String]]? = nil, labels: [String]? = nil, decision: String? = nil) {
            self.answer = answer
            self.planAnswers = planAnswers
            self.labels = labels
            self.decision = decision
        }
    }

    // MARK: - Model

    /// A plan needs a decision; approving needs every question answered; a
    /// single-choice question takes one answer; without `custom` every
    /// answer must be an option's label.
    public static func answerIssue(questions: [ChatPlanQuestion], input: AnswerInput) -> AnswerIssue? {
        guard input.decision == "approved" || input.decision == "rejected" else { return .decision }
        let answers = input.planAnswers ?? [:]
        for id in answers.keys.sorted() where !questions.contains(where: { $0.id == id }) {
            return .unknown
        }
        for question in questions {
            let picked = trimmed(answers[question.id] ?? [])
            if picked.isEmpty {
                if input.decision == "approved" { return .missing }
                continue
            }
            if let issue = optionIssue(
                labels: question.options.map(\.label), multi: question.multi, custom: question.custom, picked: picked
            ) {
                return issue
            }
        }
        return nil
    }

    /// A question card needs one answer (`labels`, else `answer`).
    public static func answerIssue(options: [String], multi: Bool, custom: Bool, input: AnswerInput) -> AnswerIssue? {
        let picked: [String]
        if let labels = input.labels {
            picked = trimmed(labels)
        } else if let answer = input.answer?.trimmingCharacters(in: .whitespacesAndNewlines), !answer.isEmpty {
            picked = [answer]
        } else {
            picked = []
        }
        if picked.isEmpty { return .missing }
        return optionIssue(labels: options, multi: multi, custom: custom, picked: picked)
    }

    private static func trimmed(_ labels: [String]) -> [String] {
        labels.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
    }

    private static func optionIssue(labels: [String], multi: Bool, custom: Bool, picked: [String]) -> AnswerIssue? {
        if !multi && picked.count > 1 { return .multi }
        if !custom && picked.contains(where: { label in
            !labels.contains { $0.trimmingCharacters(in: .whitespacesAndNewlines) == label }
        }) {
            return .unknown
        }
        return nil
    }

    /// The attachment a picture label resolved to (nil = none / not yet).
    public static func pictureFor(_ pictures: [PlanCardPicture]?, label: String?) -> String? {
        guard let label, let pictures else { return nil }
        return pictures.first { $0.label == label }?.attachmentId
    }

    /// Text-only options = THE option list; any option with a picture = tiles.
    public static func optionRows(_ attachmentIds: [String?]) -> OptionRows {
        attachmentIds.contains { ($0 ?? "").isEmpty == false } ? .tiles : .list
    }

    public static func optionRows(_ options: [TreeQuestionOption]) -> OptionRows {
        optionRows(options.map(\.attachmentId))
    }

    // MARK: - #EXP-2331 A CARD'S DESIGN SYSTEM

    /// plan-card.json `designSystem.cases`: the card's pin (id non-empty,
    /// name non-empty else nil, version an integer >= 1), nil = the default
    /// theme.
    public static func cardDesignSystem(_ card: [String: Any]) -> CardDesignSystem? {
        CardDesignSystem.parse(card["designSystem"])
    }

    /// `designSystem.specimen`: the decision card specimen's pinned plan
    /// (`ask-dock`): the pin, the canned document the theme cache is filled
    /// with (no network) and the page surface of the open card's page.
    public enum DesignSystemSpecimen {
        public static let pin = CardDesignSystem(id: "sg-design-system", name: "Acme", version: 3)
        public static let documentJSON = ##"{"density":"comfortable","format":1,"theme":{"extends":"neutral","modes":{"dark":{"color":{"primary":"#ea580c"}}}}}"##
        public static let pageSurfaceJSON = #"{"root":{"children":[{"component":"Row","id":"draft-row","props":{"meta":"lazy","subtitle":"Paints before the editor loads","title":"Board"}},{"component":"Button","id":"draft-button","props":{"label":"Open the PR"}}],"component":"Stack","id":"draft","props":{"gap":"sm"}},"version":"1.0"}"#

        public static var document: CardJSON { CardJSON(any: json(documentJSON)) ?? .null }
        public static var pageSurface: CardSurface? { CardSurface.parse(json(pageSurfaceJSON)) }
        /// The pin as the card's raw `designSystem` field.
        public static var pinObject: [String: Any] { ["id": pin.id, "name": pin.name ?? "", "version": pin.version] }

        private static func json(_ text: String) -> Any? {
            try? JSONSerialization.jsonObject(with: Data(text.utf8))
        }
    }

    /// `designSystem.captionCases`: the caption above a card's surface.
    public static func surfaceCaption(_ pin: CardDesignSystem?) -> String {
        guard let pin, let name = pin.name else { return Copy.surface }
        return Copy.surfaceWith
            .replacingOccurrences(of: "{name}", with: name)
            .replacingOccurrences(of: "{version}", with: String(pin.version))
    }

    /// The question card's compat `answer` string for a list of picks.
    public static func joinAnswers(_ answers: [String]) -> String {
        answers.joined(separator: ", ")
    }

    // MARK: - #EXP-2324 ANSWER ATTACHMENTS

    /// One picture or file an answer carries (server-stamped in the card as
    /// `answerAttachments`; `image` = an inline image type).
    public struct AnswerAttachment: Equatable, Sendable, Identifiable {
        public let id: String
        public let name: String
        public let image: Bool

        public init(id: String, name: String, image: Bool) {
            self.id = id
            self.name = name
            self.image = image
        }

        /// The card's raw `answerAttachments` (entries without an id drop).
        public static func list(_ raw: Any?) -> [AnswerAttachment] {
            (raw as? [Any] ?? []).compactMap { entry in
                guard let object = entry as? [String: Any],
                      let id = object["id"] as? String, !id.isEmpty else { return nil }
                return AnswerAttachment(
                    id: id, name: object["name"] as? String ?? "", image: CardJSON.isTrue(object["image"])
                )
            }
        }
    }

    /// plan-card.json `answerAttachmentsCaps`: the answer strip's own caps
    /// (four pictures, four files; not the composer's shared cap).
    public enum AnswerAttachmentsCaps {
        public static let images = 4
        public static let files = 4
    }

    /// plan-card.json `answerText`: the steered message an answer becomes.
    public enum AnswerText {
        public static let approved = "Plan approved. Go ahead."
        public static let approvedFresh = "Plan approved. Implement the following plan:\n\n{plan}"
        public static let rejected = "Plan not approved. Keep planning."
        public static let answers = "Answers:"
        public static let answerLine = "- {prompt}: {answer}"
        public static let feedback = "Feedback: {feedback}"
        public static let surfaceData = "Form data: {json}"
        public static let question = "Answer to \"{question}\": {answer}"
        public static let joiner = ", "
        public static let dismissedQuestion = "Dismissed: \"{question}\" no longer needs an answer. Don't wait for it; carry on."
        public static let dismissedPlan = "Plan dismissed: it no longer needs a decision. Don't wait for it; carry on."
        public static let attachmentImage = "![image](/api/attachments/{id})"
        public static let attachmentFile = "[{name}](/api/attachments/{id})"
    }

    /// The steered message's attachment block of an answer: every image (in
    /// order) as `attachmentImage`, then every file as `attachmentFile`
    /// (`]` and `\` backslash-escaped), one per line; "" for none.
    public static func answerAttachmentBlock(_ attachments: [AnswerAttachment]) -> String {
        let t = AnswerText.self
        let images = attachments.filter(\.image).map { t.attachmentImage.replacingOccurrences(of: "{id}", with: $0.id) }
        let files = attachments.filter { !$0.image }.map { file -> String in
            var name = ""
            for ch in file.name {
                if ch == "\\" || ch == "]" { name.append("\\") }
                name.append(ch)
            }
            return t.attachmentFile.replacingOccurrences(of: "{id}", with: file.id)
                .replacingOccurrences(of: "{name}", with: name)
        }
        return (images + files).joined(separator: "\n")
    }

    /// The answer as the steered message (TS `answerText`, desktop
    /// `domain::plan_card::answer_text`) over the answered card's JSON.
    public static func answerText(_ card: [String: Any]) -> String {
        let t = AnswerText.self
        let kind = card["kind"] as? String
        let isPlan = kind == "plan"
        func string(_ key: String) -> String { card[key] as? String ?? "" }
        if CardJSON.isTrue(card["dismissed"]) || (isPlan && card["decision"] as? String == "dismissed") {
            return isPlan ? t.dismissedPlan : t.dismissedQuestion.replacingOccurrences(of: "{question}", with: string("question"))
        }
        var parts: [String] = []
        if isPlan {
            if card["decision"] as? String == "approved" {
                parts.append(CardJSON.isTrue(card["fresh"])
                    ? t.approvedFresh.replacingOccurrences(of: "{plan}", with: markdown(card))
                    : t.approved)
            } else {
                parts.append(t.rejected)
            }
            let answers = card["answers"] as? [String: Any] ?? [:]
            // #EXP-2296: the questions of the card's pages, in page order.
            let lines = questions(card).compactMap { question -> String? in
                let picked = (answers[question.id] as? [Any] ?? []).compactMap { $0 as? String }
                guard !picked.isEmpty else { return nil }
                return t.answerLine
                    .replacingOccurrences(of: "{prompt}", with: question.prompt)
                    .replacingOccurrences(of: "{answer}", with: picked.joined(separator: t.joiner))
            }
            if !lines.isEmpty { parts.append(([t.answers] + lines).joined(separator: "\n")) }
        } else {
            let labels = (card["answers"] as? [Any] ?? []).compactMap { $0 as? String }
            let picked = labels.isEmpty ? string("answer") : labels.joined(separator: t.joiner)
            parts.append(t.question
                .replacingOccurrences(of: "{question}", with: string("question"))
                .replacingOccurrences(of: "{answer}", with: picked))
        }
        if let data = card["surfaceData"] as? [String: Any], let json = CardJSON(any: data)?.compactString {
            parts.append(t.surfaceData.replacingOccurrences(of: "{json}", with: json))
        }
        if isPlan {
            let feedback = string("feedback").trimmingCharacters(in: .whitespacesAndNewlines)
            if !feedback.isEmpty { parts.append(t.feedback.replacingOccurrences(of: "{feedback}", with: feedback)) }
        }
        let attachments = AnswerAttachment.list(card["answerAttachments"])
        // #EXP-2740: the annotated pictures' marks, before the files they name.
        let annotations = Annotations.paragraph(Annotations.read(card["answerAnnotations"]), attachments: attachments)
        if !annotations.isEmpty { parts.append(annotations) }
        let block = answerAttachmentBlock(attachments)
        if !block.isEmpty { parts.append(block) }
        return parts.joined(separator: "\n\n")
    }

    /// The markdown a client renders: an embed still pointing at
    /// `upload:<label>` shows the bold pending marker until its upload lands
    /// (#EXP-2322: never silently nothing).
    public static func renderableMarkdown(_ markdown: String) -> String {
        guard markdown.contains("](\(uploadScheme)") else { return markdown }
        let pending = markdown.replacing(#/!\[([^\]]*)\]\(\s*upload:[^)]*\)/#) { match in
            let alt = String(match.1).trimmingCharacters(in: .whitespaces)
            return "**\(PlanPage.Copy.picturePending): \(alt.isEmpty ? "unnamed" : alt)**"
        }
        return pending.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

/// #EXP-2294 (plan-card.json `pages`): one page of a plan as `PlanCard.pages`
/// reads it; `pictures` = labels in the card's `pictures` (`pictureFor`).
public struct PlanCardPage: Equatable, Sendable {
    public let title: String?
    public let text: String?
    public let pictures: [String]
    /// #EXP-2374: the page's own genUI view (painted under its text and
    /// pictures), nil = none. The card's `surface` is not folded in.
    public let surface: CardSurface?
    public let question: ChatPlanQuestion?

    public init(
        title: String? = nil, text: String? = nil, pictures: [String] = [], surface: CardSurface? = nil,
        question: ChatPlanQuestion? = nil
    ) {
        self.title = title
        self.text = text
        self.pictures = pictures
        self.surface = surface
        self.question = question
    }
}

extension PlanCard {
    /// `pages.questionId`: the id of a question card's one page question.
    public static let pageQuestionId = "question"

    private static func trimmedOrNil(_ value: Any?) -> String? {
        guard let text = (value as? String)?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty else { return nil }
        return text
    }

    private static func labels(_ value: Any?) -> [String] {
        ((value as? [Any]) ?? []).compactMap { $0 as? String }
    }

    private static func isFence(_ line: String) -> Bool {
        let rest = line.drop(while: { $0 == " " })
        return line.count - rest.count <= 3 && (rest.hasPrefix("```") || rest.hasPrefix("~~~"))
    }

    /// The card as pages (web `planPages`): stored `pages`; a question card
    /// = one page with its text, pictures and the question.
    /// #EXP-2296 SEALED FALLBACK (permanent): a plan without pages (a SEALED
    /// card from before #EXP-2294 holds only the markdown `plan` + its
    /// `questions` inside its ciphertext, which the server cannot rewrite)
    /// = its `plan` split at its `## ` headings, then one page per question.
    /// That branch (`readPages`, `placedLabels`) is the ONLY place a card's
    /// `plan` / `questions` are read; a plaintext card never carries them.
    /// #EXP-2374: a declared picture no page shows joins the FIRST page's
    /// pictures, so it never vanishes.
    public static func pages(_ card: [String: Any]) -> [PlanCardPage] {
        let pages = readPages(card)
        let placed = placedLabels(card, pages: pages)
        var unplaced: [String] = []
        for picture in PlanCardPicture.list(card["pictures"]) where !placed.contains(picture.label) && !unplaced.contains(picture.label) {
            unplaced.append(picture.label)
        }
        if unplaced.isEmpty { return pages }
        guard let first = pages.first else { return [PlanCardPage(pictures: unplaced)] }
        let joined = PlanCardPage(
            title: first.title, text: first.text, pictures: first.pictures + unplaced, surface: first.surface,
            question: first.question
        )
        return [joined] + pages.dropFirst()
    }

    /// #EXP-2374: the labels some page already shows: a page picture, an
    /// option picture, or an embed in a page's text (`upload:<label>` or,
    /// once uploaded, `/api/attachments/<its id>`). Option pictures are read
    /// raw (the row form resolves them to attachment ids).
    private static func placedLabels(_ card: [String: Any], pages: [PlanCardPage]) -> Set<String> {
        var placed = Set(pages.flatMap(\.pictures))
        func optionPictures(_ raw: Any?) -> [String] {
            guard let question = raw as? [String: Any], question["id"] is String, question["prompt"] is String else { return [] }
            return ((question["options"] as? [Any]) ?? []).compactMap { option in
                guard let option = option as? [String: Any], option["label"] is String else { return nil }
                return option["picture"] as? String
            }
        }
        if card["kind"] as? String == "question" {
            placed.formUnion(((card["optionPictures"] as? [Any]) ?? []).compactMap { $0 as? String })
        } else if let stored = card["pages"] as? [Any], !stored.isEmpty {
            for raw in stored { placed.formUnion(optionPictures((raw as? [String: Any])?["question"])) }
        } else {
            // #EXP-2296 sealed fallback: a pre-pages sealed card's questions.
            for raw in (card["questions"] as? [Any]) ?? [] { placed.formUnion(optionPictures(raw)) }
        }
        let texts = pages.map { $0.text ?? "" }.joined(separator: "\n")
        for picture in PlanCardPicture.list(card["pictures"]) {
            if texts.contains("](\(PlanCard.uploadScheme)\(picture.label))") { placed.insert(picture.label) }
            if let id = picture.attachmentId, texts.contains("](/api/attachments/\(id))") { placed.insert(picture.label) }
        }
        return placed
    }

    private static func readPages(_ card: [String: Any]) -> [PlanCardPage] {
        let pictures = PlanCardPicture.list(card["pictures"])
        if card["kind"] as? String == "question" {
            let descriptions = (card["optionDescriptions"] as? [Any]) ?? []
            let optionPictures = (card["optionPictures"] as? [Any]) ?? []
            let options = ((card["options"] as? [Any]) ?? []).enumerated().compactMap { index, raw -> TreeQuestionOption? in
                guard let label = raw as? String else { return nil }
                let description = index < descriptions.count ? (descriptions[index] as? String).flatMap { $0.isEmpty ? nil : $0 } : nil
                let picture = index < optionPictures.count ? optionPictures[index] as? String : nil
                return TreeQuestionOption(label: label, description: description, attachmentId: pictureFor(pictures, label: picture))
            }
            let question = ChatPlanQuestion(
                id: pageQuestionId,
                prompt: (card["question"] as? String) ?? "",
                multi: CardJSON.isTrue(card["multi"]),
                custom: !CardJSON.isFalse(card["custom"]),
                options: options
            )
            return [PlanCardPage(text: trimmedOrNil(card["text"]), pictures: labels(card["textPictures"]), question: question)]
        }
        if let stored = card["pages"] as? [Any], !stored.isEmpty {
            return stored.compactMap { raw -> PlanCardPage? in
                guard let page = raw as? [String: Any] else { return nil }
                let question = page["question"].flatMap { ChatPlanQuestion.list([$0], pictures: pictures).first }
                let built = PlanCardPage(
                    title: trimmedOrNil(page["title"]),
                    text: trimmedOrNil(page["text"]),
                    pictures: labels(page["pictures"]),
                    surface: CardSurface.parse(page["surface"]),
                    question: question
                )
                let empty = built.title == nil && built.text == nil && built.pictures.isEmpty && built.surface == nil
                    && built.question == nil
                return empty ? nil : built
            }
        }
        // #EXP-2296 SEALED FALLBACK (permanent): no pages = a sealed card
        // from before #EXP-2294: its `plan` (absent = "") split at its `## `
        // headings, then one page per entry of its `questions`.
        var pages: [PlanCardPage] = []
        var title: String?
        var lines: [String] = []
        var headed = false
        var fenced = false
        func flush() {
            let text = trimmedOrNil(lines.joined(separator: "\n"))
            if headed || text != nil { pages.append(PlanCardPage(title: title, text: text)) }
        }
        for line in ((card["plan"] as? String) ?? "").components(separatedBy: "\n") {
            if isFence(line) { fenced.toggle() }
            if !fenced && line.hasPrefix("## ") {
                flush()
                title = trimmedOrNil(String(line.dropFirst(3)))
                lines = []
                headed = true
                continue
            }
            lines.append(line)
        }
        flush()
        for question in ChatPlanQuestion.list(card["questions"], pictures: pictures) {
            pages.append(PlanCardPage(question: question))
        }
        return pages
    }

    /// #EXP-2296 (web `planQuestions`): the questions of the card's pages in
    /// page order (a question card's: its one question), each option's
    /// picture resolved. What answers are keyed by.
    public static func questions(_ card: [String: Any]) -> [ChatPlanQuestion] {
        pages(card).compactMap(\.question)
    }

    /// #EXP-2296 (web `planMarkdown`, `planMarkdownCases`): the plan as ONE
    /// markdown text (a fresh approval, every one-line preview). A question
    /// card = "".
    public static func markdown(_ card: [String: Any]) -> String {
        guard card["kind"] as? String == "plan" else { return "" }
        let pictures = PlanCardPicture.list(card["pictures"])
        let rows = pages(card).map { page in
            ChatPlanPage(
                title: page.title,
                text: page.text,
                pictures: page.pictures.map { ChatPlanPage.Picture(label: $0, attachmentId: pictureFor(pictures, label: $0)) }
            )
        }
        return markdown(pages: rows, title: card["title"] as? String)
    }

    /// `planMarkdown` over pages already in the row form: each page gives
    /// `## {title}`, its text and one embed per picture
    /// (`![{label}](/api/attachments/{id})` once uploaded, else
    /// `![{label}](upload:{label})`); blocks and pages join by a blank line
    /// (a question-only page adds nothing); nothing at all = the title
    /// trimmed, else "".
    public static func markdown(pages: [ChatPlanPage], title: String?) -> String {
        let texts = pages.compactMap { page -> String? in
            var blocks: [String] = []
            if let heading = page.title, !heading.isEmpty { blocks.append("## \(heading)") }
            if let text = page.text, !text.isEmpty { blocks.append(text) }
            for picture in page.pictures {
                let target = picture.attachmentId.flatMap { $0.isEmpty ? nil : "/api/attachments/\($0)" }
                    ?? "\(uploadScheme)\(picture.label)"
                blocks.append("![\(picture.label)](\(target))")
            }
            return blocks.isEmpty ? nil : blocks.joined(separator: "\n\n")
        }
        let joined = texts.joined(separator: "\n\n")
        return joined.isEmpty ? (title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "") : joined
    }

    /// #EXP-2296 (web `planPreviewText`): a plan's one-line-preview source: a
    /// DIGEST card's cut `plan` (no `pages` array rides a digest), else
    /// `markdown(card)`.
    public static func previewText(_ card: [String: Any]) -> String {
        if let plan = card["plan"] as? String, !(card["pages"] is [Any]) { return plan }
        var plan = card
        plan["kind"] = "plan"
        return markdown(plan)
    }
}

/// One `pictures` entry (the card's upload namespace).
public struct PlanCardPicture: Equatable, Sendable {
    public let label: String
    public let attachmentId: String?
    public let width: Double?
    public let height: Double?
    /// A result's caption under the picture (nil = none).
    public let caption: String?

    public init(
        label: String, attachmentId: String?, width: Double? = nil, height: Double? = nil, caption: String? = nil
    ) {
        self.label = label
        self.attachmentId = attachmentId
        self.width = width
        self.height = height
        self.caption = caption
    }

    /// A card's `pictures` in a tolerant read (no string label = dropped).
    public static func list(_ raw: Any?) -> [PlanCardPicture] {
        guard let entries = raw as? [Any] else { return [] }
        return entries.compactMap { entry in
            guard let object = entry as? [String: Any], let label = object["label"] as? String else { return nil }
            return PlanCardPicture(
                label: label,
                attachmentId: object["attachmentId"] as? String,
                width: CardJSON.number(object["width"]),
                height: CardJSON.number(object["height"]),
                caption: object["caption"] as? String
            )
        }
    }
}

/// EXP-1280: one choice question of a plan card in the row form.
public struct ChatPlanQuestion: Equatable, Sendable, Identifiable {
    public let id: String
    public let prompt: String
    public let multi: Bool
    /// Free text allowed (default true).
    public let custom: Bool
    public let options: [TreeQuestionOption]

    public init(id: String, prompt: String, multi: Bool = false, custom: Bool = true, options: [TreeQuestionOption]) {
        self.id = id
        self.prompt = prompt
        self.multi = multi
        self.custom = custom
        self.options = options
    }

    /// A plan card's `questions`: a question without a string id/prompt, or
    /// an option without a string label, drops; an option's picture = its
    /// `picture` label resolved through `pictures`.
    public static func list(_ raw: Any?, pictures: [PlanCardPicture]) -> [ChatPlanQuestion] {
        guard let entries = raw as? [Any] else { return [] }
        return entries.compactMap { entry in
            guard let object = entry as? [String: Any],
                  let id = object["id"] as? String,
                  let prompt = object["prompt"] as? String
            else { return nil }
            let options = ((object["options"] as? [Any]) ?? []).compactMap { raw -> TreeQuestionOption? in
                guard let option = raw as? [String: Any], let label = option["label"] as? String else { return nil }
                let description = (option["description"] as? String).flatMap { $0.isEmpty ? nil : $0 }
                return TreeQuestionOption(
                    label: label,
                    description: description,
                    attachmentId: PlanCard.pictureFor(pictures, label: option["picture"] as? String)
                )
            }
            return ChatPlanQuestion(
                id: id,
                prompt: prompt,
                multi: CardJSON.isTrue(object["multi"]),
                custom: !CardJSON.isFalse(object["custom"]),
                options: options
            )
        }
    }
}

/// #EXP-2331 (plan-card.json `designSystem`): the PUBLISHED design system
/// version every surface of a plan / question card paints with (server-stamped).
public struct CardDesignSystem: Equatable, Hashable, Sendable {
    public let id: String
    public let name: String?
    public let version: Int

    public init(id: String, name: String?, version: Int) {
        self.id = id
        self.name = name
        self.version = version
    }

    /// The raw `designSystem` field (anything malformed = nil).
    public static func parse(_ raw: Any?) -> CardDesignSystem? {
        guard let object = raw as? [String: Any],
              let id = object["id"] as? String, !id.isEmpty,
              let version = CardJSON.number(object["version"]),
              version.isFinite, version == version.rounded(), version >= 1, version < 1e15 else { return nil }
        let name = (object["name"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        return CardDesignSystem(id: id, name: name, version: Int(version))
    }
}

/// EXP-1280: the inline Exponential UI core surface an agent authored.
public struct CardSurface: Equatable, Sendable {
    /// Round 9 §13: `"1.0"`; nil = the stored 0.9 form.
    public let version: String?
    /// The NestedNode root (always an object).
    public let root: CardJSON
    /// The initial data model (an object), nil = none.
    public let data: CardJSON?

    public init(version: String? = nil, root: CardJSON, data: CardJSON?) {
        self.version = version
        self.root = root
        self.data = data
    }

    /// `{root, data}` only when `root` is an object; `data` only an object.
    public static func parse(_ raw: Any?) -> CardSurface? {
        guard let object = raw as? [String: Any], let root = object["root"] as? [String: Any] else { return nil }
        let data = (object["data"] as? [String: Any]).flatMap(CardJSON.init(any:))
        return CardSurface(version: object["version"] as? String, root: CardJSON(any: root) ?? .object([:]), data: data)
    }

    /// The NestedNode the renderer's `setNested` takes (the data model is
    /// written beside it, key by key).
    public var rootJSON: String { root.compactString }

    /// plan-card.json `surfaceReadableCases`: only A2UI `"1.0"` paints; any
    /// other card shows THE inline marker (`ChatExpress.Copy.blockFailed`) in
    /// its surface's place.
    public var readable: Bool { version == "1.0" }
}

/// A JSON value carried through the Sendable card model (the surface, its
/// data model).
public indirect enum CardJSON: Equatable, Sendable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([CardJSON])
    case object([String: CardJSON])

    /// From a `JSONSerialization` value.
    public init?(any value: Any?) {
        switch value {
        case nil, is NSNull: self = .null
        case let number as NSNumber:
            self = CFGetTypeID(number) == CFBooleanGetTypeID() ? .bool(number.boolValue) : .number(number.doubleValue)
        case let string as String: self = .string(string)
        case let array as [Any]: self = .array(array.map { CardJSON(any: $0) ?? .null })
        case let object as [String: Any]:
            var out: [String: CardJSON] = [:]
            for (key, inner) in object { out[key] = CardJSON(any: inner) ?? .null }
            self = .object(out)
        default: return nil
        }
    }

    /// A `JSONSerialization`-ready value.
    public var any: Any {
        switch self {
        case .null: NSNull()
        case let .bool(value): value
        case let .number(value): value
        case let .string(value): value
        case let .array(values): values.map(\.any)
        case let .object(values): values.mapValues(\.any)
        }
    }

    /// Compact JSON with keys sorted at every depth.
    public var compactString: String {
        switch self {
        case .null: return "null"
        case let .bool(value): return value ? "true" : "false"
        case let .number(value):
            if value.isFinite, value == value.rounded(), abs(value) < 1e15 { return String(Int64(value)) }
            return value.isFinite ? String(value) : "null"
        case let .string(value):
            let data = (try? JSONSerialization.data(withJSONObject: [value], options: [.fragmentsAllowed])) ?? Data()
            let wrapped = String(data: data, encoding: .utf8) ?? "[\"\"]"
            return String(wrapped.dropFirst().dropLast())
        case let .array(values):
            return "[" + values.map(\.compactString).joined(separator: ",") + "]"
        case let .object(values):
            return "{" + values.keys.sorted().map { key in
                CardJSON.string(key).compactString + ":" + (values[key] ?? .null).compactString
            }.joined(separator: ",") + "}"
        }
    }

    public var objectValue: [String: CardJSON]? {
        if case let .object(values) = self { return values }
        return nil
    }

    static func number(_ value: Any?) -> Double? {
        guard let number = value as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID() else { return nil }
        return number.doubleValue
    }

    static func isTrue(_ value: Any?) -> Bool {
        guard let number = value as? NSNumber, CFGetTypeID(number) == CFBooleanGetTypeID() else { return false }
        return number.boolValue
    }

    static func isFalse(_ value: Any?) -> Bool {
        guard let number = value as? NSNumber, CFGetTypeID(number) == CFBooleanGetTypeID() else { return false }
        return !number.boolValue
    }
}
