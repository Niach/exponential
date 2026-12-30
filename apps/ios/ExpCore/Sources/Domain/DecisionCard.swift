import Foundation

/// #EXP-2293: THE decision card ×4: a waiting plan or question pinned over
/// the composer, paged (one step per plan page, then Review), folding to the
/// one-row DockCard. `packages/domain-contract/fixtures/decision-card.json`
/// (its `$comment` is the spec), TS reference `src/decision-card.ts`;
/// `DecisionCardTests` replays every `*Cases` comparing the WHOLE value.
public enum DecisionCard {
    public enum Kind: String, Equatable, Sendable {
        case plan, question
    }

    /// One page of a card (planPages, #EXP-2294): the fields the card reads.
    public struct Page: Equatable, Sendable {
        public let title: String?
        public let text: String?
        /// Picture LABELS of the card's `pictures` (the resolved ones, drawn
        /// as attachment images at the end of `text`).
        public let pictures: [String]
        /// #EXP-2374: the page's own genUI view (plan-card.json `pages`),
        /// drawn under its text and pictures, never answered.
        public let surface: CardSurface?
        public let question: ChatPlanQuestion?

        public init(title: String?, text: String?, pictures: [String] = [], surface: CardSurface? = nil, question: ChatPlanQuestion?) {
            self.title = title
            self.text = text
            self.pictures = pictures
            self.surface = surface
            self.question = question
        }
    }

    public struct Step: Equatable, Sendable {
        public enum Kind: String, Equatable, Sendable { case page, review }
        public let kind: Kind
        public let index: Int
        public let label: String
        public let questionId: String?
    }

    public struct Footer: Equatable, Sendable {
        public enum Secondary: String, Equatable, Sendable { case requestChanges, dismiss }
        public enum Primary: String, Equatable, Sendable { case next, approve, answer }
        public let back: Bool
        public let secondary: Secondary?
        public let primary: Primary
    }

    /// The card's headline (#EXP-2326, `decisionHeadline`): what the title
    /// row draws, open (wrapped, capped) or folded (one line).
    public struct Headline: Equatable, Sendable {
        public let text: String
        /// nil = wraps over as many lines as it takes.
        public let lines: Int?
        public let markdown: Bool
        /// The scroll region's cap, nil = none (folded).
        public let maxHeight: Double?

        public init(text: String, lines: Int?, markdown: Bool, maxHeight: Double?) {
            self.text = text
            self.lines = lines
            self.markdown = markdown
            self.maxHeight = maxHeight
        }
    }

    public struct ReviewRow: Equatable, Sendable {
        public let questionId: String
        /// The step (page index) holding the question.
        public let step: Int
        public let prompt: String
        /// The picked labels joined, else nil (`Copy.notAnswered`).
        public let answer: String?
    }

    // MARK: - Fixture constants

    public enum Copy {
        public static let needsYou = "Needs you"
        public static let plan = "Plan"
        public static let question = "Question"
        public static let separator = " · "
        public static let counter = "{n} / {m}"
        /// A collapsed Stepper: {n} the 1-based step, {m} the count, {label} its label.
        public static let stepCompact = "Step {n} of {m} · {label}"
        public static let pageN = "Page {n}"
        public static let review = "Review"
        public static let notAnswered = "Not answered"
        public static let notes = "Notes for the agent"
        public static let notesPlaceholder = "Optional"
        public static let back = "Back"
        public static let next = "Next"
        public static let approve = "Approve"
        public static let approveFresh = "Approve with a fresh context"
        public static let requestChanges = "Request changes"
        public static let answer = "Send answer"
        public static let dismiss = "Dismiss"
        public static let fold = "Fold"
        public static let openFull = "Open full plan"
        /// #EXP-2779: a question's corner button in THE Needs you list.
        public static let openChat = "Open chat"
        /// #EXP-2324 ATTACH: the answer field's paperclip.
        public static let attach = "Attach file or image"
        public static let pages = ["page", "pages"]
        public static let questions = ["question", "questions"]
        /// #EXP-2974: the collected row's second count.
        public static let plans = ["plan", "plans"]

        /// `Needs you · Plan` (`· <session>` for a child session's ask);
        /// `list` (#EXP-2779, THE Needs you list) drops `Needs you`: the page says it.
        public static func caption(_ kind: Kind, sessionName: String? = nil, list: Bool = false) -> String {
            var parts = (list ? [] : [needsYou]) + [kind == .plan ? plan : question]
            if let sessionName, !sessionName.isEmpty { parts.append(sessionName) }
            return parts.joined(separator: separator)
        }
    }

    public enum Icons {
        public static let fold = "ui-chevron-down"
        public static let openFull = "ui-fullscreen"
        public static let answered = "ui-check"
        public static let unanswered = "ui-minus"
        public static let approveMenu = "ui-chevron-down"
        public static let attach = "ui-attach"
        /// #EXP-2550: the answer field's leading glyph.
        public static let edit = "ui-edit"
        /// #EXP-2779: a question's corner button in THE Needs you list.
        public static let openChat = "action-chat"
    }

    public enum Layout {
        public static let radius: Double = 12
        public static let padding: Double = 14
        public static let gap: Double = 12
        public static let statusDot: Double = 6
        public static let headerGap: Double = 6
        public static let optionRowRadius: Double = 8
        public static let optionRowPaddingVertical: Double = 6
        public static let optionRowPaddingHorizontal: Double = 10
        public static let optionGap: Double = 2
        public static let radio: Double = 16
        public static let radioDot: Double = 8
        public static let pageDot: Double = 5
        public static let pageDotCurrent: Double = 14
        public static let pageDotGap: Double = 4
        public static let maxBodyFraction: Double = 0.5
        /// The open headline's scroll cap (#EXP-2326).
        public static let maxTitleHeight: Double = 160
        /// #EXP-2550 INLINE ANSWER FIELD: the expanded field's lines (then
        /// it scrolls) and its expand/collapse animation.
        public static let fieldMinLines = 3
        public static let fieldMaxLines = 8
        public static let fieldExpandMs: Double = 180
    }

    public enum TestIds {
        public static let card = "decision-card"
        public static let step = "decision-card-step"
        public static let counter = "decision-card-counter"
        public static let dots = "decision-card-dots"
        public static let fold = "decision-card-fold"
        public static let openFull = "decision-card-open-full"
        public static let back = "decision-card-back"
        public static let next = "decision-card-next"
        public static let approve = "decision-card-approve"
        public static let requestChanges = "decision-card-request-changes"
        public static let answer = "decision-card-answer"
        public static let dismiss = "decision-card-dismiss"
        public static let notes = "decision-card-notes"
        public static let reviewRow = "decision-card-review-row"
        public static let option = "decision-card-option"
        /// #EXP-2324 ATTACH: the paperclip, the card's strip.
        public static let attach = "decision-card-attach"
        public static let attachments = "decision-card-attachments"
        /// #EXP-2550: the card's inline answer field.
        public static let answerField = "decision-card-answer-field"
        public static let openChat = "decision-card-open-chat"
        /// #EXP-2974: the collected row's Review.
        public static let collected = "decision-card-collected"
    }

    // MARK: - Pages

    /// THE one place a plan card's pages come from (web `decisionPagesOf`):
    /// the row's pages (planPages, #EXP-2294; each resolved picture appended
    /// to its text as an attachment image, its question looked up by id in
    /// the row's questions). #EXP-2296: always set, the row's `plan` is never
    /// split. An untitled FIRST page whose text opens with an `# ` h1 line
    /// takes it as its title and drops the line.
    public static func pages(_ row: ChatPlanRow) -> [Page] {
        let byId = Dictionary(row.questions.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        var pages: [Page] = row.pages.map { page in
            let images = page.pictures.map { picture in
                if let attachmentId = picture.attachmentId {
                    return "![\(picture.label)](/api/attachments/\(attachmentId))"
                }
                return "![\(picture.label)](upload:\(picture.label))"
            }
            let text = ([page.text].compactMap { $0 } + images).filter { !$0.isEmpty }.joined(separator: "\n\n")
            return Page(
                title: page.title,
                text: text.isEmpty ? nil : text,
                pictures: page.pictures.map(\.label),
                surface: page.surface,
                question: page.questionId.flatMap { byId[$0] }
            )
        }
        if let first = pages.first, first.title == nil, let text = first.text {
            let lines = text.components(separatedBy: "\n")
            if let title = h1(lines[0]) {
                let rest = lines.dropFirst().joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
                pages[0] = Page(
                    title: title, text: rest.isEmpty ? nil : rest, pictures: first.pictures, surface: first.surface,
                    question: first.question
                )
            }
        }
        // #EXP-2374: a page holding only its surface is kept (plan-card.json `pages`).
        return pages.filter { $0.title != nil || $0.text != nil || $0.surface != nil || $0.question != nil }
    }

    /// A plan card's title (web `decisionFullTitle`): `planCardTitle` over
    /// the row's title and its pages.
    public static func title(_ row: ChatPlanRow, pages: [Page]) -> String {
        planCardTitle(row.title, pages: pages)
    }

    private static let h1Line = try? NSRegularExpression(pattern: #"^#\s+(.+?)\s*#*\s*$"#)

    /// `# Title` → `Title` (an h1 line), else nil.
    static func h1(_ line: String) -> String? {
        guard let regex = h1Line,
              let match = regex.firstMatch(in: line, range: NSRange(line.startIndex..., in: line)),
              let range = Range(match.range(at: 1), in: line)
        else { return nil }
        return trimmed(String(line[range]))
    }

    /// A question card = ONE page holding its question.
    public static func questionPage(text: String, question: ChatPlanQuestion) -> [Page] {
        let body = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return [Page(title: nil, text: body.isEmpty || body == question.prompt ? nil : body, question: question)]
    }

    // MARK: - Pure functions

    private static func fill(_ template: String, _ values: [String: String]) -> String {
        values.reduce(template) { $0.replacingOccurrences(of: "{\($1.key)}", with: $1.value) }
    }

    private static func trimmed(_ text: String?) -> String? {
        guard let text = text?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty else { return nil }
        return text
    }

    /// #EXP-2627: a title opening with its own step number (`1 · Idee` on step 1) reads without it.
    private static func withoutOwnOrdinal(_ title: String, index: Int) -> String {
        guard let regex = try? NSRegularExpression(pattern: #"^(\d+)\s*[·.):-]\s+(\S.*)$"#, options: [.dotMatchesLineSeparators]),
              let match = regex.firstMatch(in: title, range: NSRange(title.startIndex..., in: title)),
              let number = Range(match.range(at: 1), in: title).flatMap({ Int(title[$0]) }), number == index + 1,
              let rest = Range(match.range(at: 2), in: title)
        else { return title }
        return String(title[rest])
    }

    /// A step's label: the page's title (without its own ordinal), else its question's prompt, else `Page n`.
    public static func pageLabel(_ page: Page, index: Int) -> String {
        trimmed(page.title).map { withoutOwnOrdinal($0, index: index) } ?? trimmed(page.question?.prompt) ?? fill(Copy.pageN, ["n": "\(index + 1)"])
    }

    public static func steps(kind: Kind, pages: [Page]) -> [Step] {
        var steps = pages.enumerated().map { index, page in
            Step(kind: .page, index: index, label: pageLabel(page, index: index), questionId: page.question?.id)
        }
        if kind == .plan { steps.append(Step(kind: .review, index: steps.count, label: Copy.review, questionId: nil)) }
        return steps
    }

    private static func counted(_ n: Int, _ words: [String]) -> String { "\(n) \(n == 1 ? words[0] : words[1])" }

    /// THE `N pages · M questions` line.
    public static func countsLine(_ pages: [Page]) -> String {
        let questions = pages.filter { $0.question != nil }.count
        var parts: [String] = []
        if pages.count > 1 { parts.append(counted(pages.count, Copy.pages)) }
        if questions > 0 { parts.append(counted(questions, Copy.questions)) }
        return parts.joined(separator: Copy.separator)
    }

    /// The counts line from a digest's `pageCount` / `questionCount`: that
    /// many pages, the first `questionCount` asking; no `pageCount` (a
    /// digest written before #EXP-2293, or a sealed card's) = the questions
    /// part alone.
    public static func countsLine(pageCount: Int?, questionCount: Int) -> String {
        guard let pageCount else { return questionCount > 0 ? counted(questionCount, Copy.questions) : "" }
        let asked = min(questionCount, pageCount)
        return countsLine((0..<max(pageCount, 0)).map { index in
            Page(title: nil, text: nil, question: index < asked ? ChatPlanQuestion(id: "q\(index)", prompt: "", options: []) : nil)
        })
    }

    public static func clamp(_ step: Int, steps: Int) -> Int { max(0, min(step, steps - 1)) }

    /// The header's `n / m`, nil with one step.
    public static func counter(step: Int, steps: Int) -> String? {
        guard steps > 1 else { return nil }
        return fill(Copy.counter, ["n": "\(clamp(step, steps: steps) + 1)", "m": "\(steps)"])
    }

    /// `list` (#EXP-2779, `listFooterCases`): the card as THE Needs you
    /// list's entry, where a plan's first step dismisses too.
    public static func footer(kind: Kind, step: Int, steps: Int, list: Bool = false) -> Footer {
        let at = clamp(step, steps: steps)
        let last = at >= steps - 1
        if kind == .question {
            return Footer(back: at > 0, secondary: last ? .dismiss : nil, primary: last ? .answer : .next)
        }
        let secondary: Footer.Secondary? = last ? .requestChanges : list && at == 0 ? .dismiss : nil
        return Footer(back: at > 0, secondary: secondary, primary: last ? .approve : .next)
    }

    /// Review's rows: every question in page order with its answer.
    public static func reviewRows(_ pages: [Page], answers: [String: [String]]) -> [ReviewRow] {
        pages.enumerated().compactMap { step, page in
            guard let question = page.question else { return nil }
            let labels = (answers[question.id] ?? [])
                .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                .filter { !$0.isEmpty }
            return ReviewRow(
                questionId: question.id, step: step, prompt: question.prompt,
                answer: labels.isEmpty ? nil : labels.joined(separator: ", ")
            )
        }
    }

    /// The card's title (`titleCases`): the first page's title, else the
    /// first plain line of the first page with text (#EXP-2296: no stored
    /// `plan` markdown).
    public static func planTitle(_ pages: [Page]) -> String {
        if let first = trimmed(pages.first?.title) { return first }
        return AskDock.title(pages.first(where: { trimmed($0.text) != nil })?.text ?? "")
    }

    /// #EXP-2327 (`cardTitleCases`): a plan card's title (the card and the
    /// plan page heading): the card's own title trimmed, else `planTitle`.
    public static func planCardTitle(_ title: String?, pages: [Page]) -> String {
        trimmed(title) ?? planTitle(pages)
    }

    /// THE headline (#EXP-2326): open = the trimmed title wrapped, a
    /// question's prompt as markdown, capped at `maxTitleHeight`; folded =
    /// its first plain line (`AskDock.title`), one line, plain.
    public static func headline(kind: Kind, title: String, folded: Bool) -> Headline {
        let whole = title.trimmingCharacters(in: .whitespacesAndNewlines)
        if folded {
            let first = AskDock.title(title)
            return Headline(text: first.isEmpty ? whole : first, lines: 1, markdown: false, maxHeight: nil)
        }
        return Headline(text: whole, lines: nil, markdown: kind == .question, maxHeight: Layout.maxTitleHeight)
    }

    // MARK: - Arrivals while reading (#EXP-2974)

    /// One of the band's waiting asks (`createdAt` = its message's time, epoch ms).
    public struct WaitingAsk: Equatable, Sendable {
        public let id: String
        public let createdAt: Double

        public init(id: String, createdAt: Double) {
            self.id = id
            self.createdAt = createdAt
        }
    }

    public struct Arrivals: Equatable, Sendable {
        /// The asks in the collected row, oldest first.
        public var collected: [String]
        /// The front ask; nil = the newest one outside `collected`.
        public var front: String?

        public init(collected: [String] = [], front: String? = nil) {
            self.collected = collected
            self.front = front
        }
    }

    /// What an arriving ask does (TS `decisionArrivals`): it opens in front
    /// while the feed follows its tail, and joins THE collected row while the
    /// reader is off it. `asks` oldest first; `openedAt` = when this view
    /// opened (an older ask was already waiting); `previous` = every ask the
    /// last pass saw; `current` = its output; `editing` = the open card is
    /// being filled in; `open` = the card a link, a push or a press asks for;
    /// `review` = the collected row was pressed.
    public static func arrivals(
        asks: [WaitingAsk], openedAt: Double, previous: [String], current: Arrivals,
        following: Bool, editing: Bool, open: String?, review: Bool
    ) -> Arrivals {
        let ids = asks.map(\.id)
        let seen = Set(previous)
        let held = Set(current.collected)
        let fresh = Set(asks.filter { !seen.contains($0.id) && !held.contains($0.id) && $0.createdAt >= openedAt }.map(\.id))
        let waiting = ids.filter { held.contains($0) || fresh.contains($0) }
        let front = current.front.flatMap { ids.contains($0) ? $0 : nil }
        if let open, ids.contains(open) {
            return Arrivals(collected: following ? [] : waiting.filter { $0 != open }, front: open)
        }
        if review, let newest = waiting.last { return Arrivals(front: newest) }
        if !following { return Arrivals(collected: waiting, front: front) }
        if waiting.isEmpty { return Arrivals(front: front) }
        let shown = front ?? ids.last { !waiting.contains($0) }
        return Arrivals(front: editing && fresh.isEmpty ? shown : nil)
    }

    public struct CollectedAsk: Equatable, Sendable {
        public let kind: Kind
        public let title: String

        public init(kind: Kind, title: String) {
            self.kind = kind
            self.title = title
        }
    }

    public struct CollectedRow: Equatable, Sendable {
        public let icon: String
        public let label: String
        public let title: String
    }

    /// THE collected row's words (`asks` oldest first), nil = no row.
    public static func collectedRow(_ asks: [CollectedAsk]) -> CollectedRow? {
        guard let newest = asks.last else { return nil }
        let parts = [(Kind.question, Copy.questions), (Kind.plan, Copy.plans)].compactMap { kind, words in
            let n = asks.filter { $0.kind == kind }.count
            return n == 0 ? nil : counted(n, words)
        }
        return CollectedRow(
            icon: newest.kind == .plan ? Dock.Icons.plan : Dock.Icons.question,
            label: parts.joined(separator: Copy.separator),
            title: headline(kind: newest.kind, title: newest.title, folded: true).text
        )
    }

    public static let collectedRowId = "collected"

    /// THE collected row as a banner DockCard, its action `Review`.
    public static func collectedDockRow(_ asks: [CollectedAsk]) -> Dock.Row? {
        guard let row = collectedRow(asks) else { return nil }
        return Dock.Row(
            id: collectedRowId, kind: .banner, tint: .warning, icon: row.icon, label: row.label,
            caption: nil, meta: nil, title: row.title, expandable: false, action: Copy.review
        )
    }
}
