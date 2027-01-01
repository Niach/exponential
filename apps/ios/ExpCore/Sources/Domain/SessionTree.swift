import Foundation

// EXP-1291: the session tree's view models — a chat IS a root
// session, an agent's conversation a root with `agentId` (NEW-2), children
// are sub-sessions. A 1:1 port of the TS reference
// `packages/domain-contract/src/session-tree.ts` (desktop
// `domain::session_tree`, Android `domain/SessionTree.kt`), byte-locked by the
// fixtures `SessionTreeTests` replays:
//   fixtures/session-card.json   → `SessionTree.sessionCard` (names = `SessionTitle`)
//   fixtures/session-chat.json → `SessionTree.buildSessionChat`
//   fixtures/chat-list.json   → `SessionTree.partitionChats` + `listAgents` + `chatRowMarkState`
// The fixtures' `$comment`s hold the rules. Pure: callers map their synced
// rows into the `Tree*` inputs.

// MARK: - Inputs

/// A usage wall (`sessions.blocked` jsonb): set = the session is walled.
/// NEW-1: `kind` = why (contract codingSessionBlocked.kinds: `rate_limit`,
/// or a watchdog flag `device_offline` / `unclaimed` / `stuck` /
/// `restarted`); nil = a usage wall written before the column carried it.
public struct TreeSessionBlocked: Equatable, Sendable {
    public let kind: String?
    public let window: String?
    public let resetsAt: String?
    /// EXP-1374: an interruption (`device_offline`, `restarted`) of a run
    /// that was mid-turn: its device continues it by itself when back.
    public let resume: Bool?
    /// EXP-1374: since when its device could continue it (nil = never back).
    public let resumeSince: String?

    public init(
        kind: String? = nil, window: String? = nil, resetsAt: String? = nil, resume: Bool? = nil,
        resumeSince: String? = nil
    ) {
        self.kind = kind
        self.window = window
        self.resetsAt = resetsAt
        self.resume = resume
        self.resumeSince = resumeSince
    }

    /// The synced jsonb TEXT; nil, `null` or a non-object = not walled.
    public static func parse(_ raw: String?) -> TreeSessionBlocked? {
        guard let object = SessionTree.jsonObject(raw) else { return nil }
        return TreeSessionBlocked(
            kind: object["kind"] as? String,
            window: object["window"] as? String,
            resetsAt: object["resetsAt"] as? String,
            resume: object["resume"] as? Bool,
            resumeSince: object["resumeSince"] as? String
        )
    }
}

/// One `sessions.guide` entry, as far as the tree reads it (the Guide tab's
/// dot). The Guide tab itself renders through `SessionResults`.
public struct TreeGuideEntry: Equatable, Sendable {
    public let text: String?
    public let label: String?

    public init(text: String? = nil, label: String? = nil) {
        self.text = text
        self.label = label
    }

    /// The synced jsonb TEXT; nil/`null`/a non-array = no guide.
    public static func parseList(_ raw: String?) -> [TreeGuideEntry]? {
        guard let raw, let data = raw.data(using: .utf8),
              let entries = (try? JSONSerialization.jsonObject(with: data)) as? [Any]
        else { return nil }
        return entries.compactMap { entry in
            guard let object = entry as? [String: Any] else { return nil }
            return TreeGuideEntry(
                text: object["text"] as? String,
                label: object["label"] as? String
            )
        }
    }
}

/// #NEW-49: one entry of `sessions.watching` (eagent wakeups.json WATCH
/// EVENTS): what a session waits on. `kind` = session | pr_checks |
/// pr_closed | issue_status | at (an unknown kind is kept as is).
public struct SessionWatching: Equatable, Sendable, Identifiable {
    public let id: String
    public let kind: String
    public let subjectId: String?
    public let label: String
    public let at: String?
    /// #EXP-2443 (waits.json): an issue watch's target status, nil = any move.
    public let status: String?
    /// #EXP-2443: when the wait was set (the waits row's meta); nil on old rows.
    public let createdAt: String?

    public init(
        id: String, kind: String, subjectId: String? = nil, label: String, at: String? = nil,
        status: String? = nil, createdAt: String? = nil
    ) {
        self.id = id
        self.kind = kind
        self.subjectId = subjectId
        self.label = label
        self.at = at
        self.status = status
        self.createdAt = createdAt
    }

    /// The synced jsonb TEXT, tolerantly: nil, `null`, a non-array or
    /// garbage = nothing; an entry without a string `id` or `label` drops;
    /// unknown kinds stay.
    public static func parseList(_ raw: String?) -> [SessionWatching] {
        guard let raw, let data = raw.data(using: .utf8),
              let entries = (try? JSONSerialization.jsonObject(with: data)) as? [Any]
        else { return [] }
        return entries.compactMap { entry -> SessionWatching? in
            guard let object = entry as? [String: Any],
                  let id = object["id"] as? String,
                  let label = object["label"] as? String
            else { return nil }
            return SessionWatching(
                id: id,
                kind: (object["kind"] as? String) ?? "",
                subjectId: object["subjectId"] as? String,
                label: label,
                at: object["at"] as? String,
                status: object["status"] as? String,
                createdAt: object["createdAt"] as? String
            )
        }
    }
}

/// #EXP-1943: the fields of `sessions.voice_call` the UI reads (etalk
/// voice-call.json `callSession`): non-nil on a session = a call session.
public struct TreeVoiceCall: Equatable, Sendable {
    public let startedAt: String
    public let segmentStartedAt: String
    /// nil = the call is running.
    public let endedAt: String?
    /// The ended segments' total (a resume adds one).
    public let durationMs: Double

    public init(startedAt: String, segmentStartedAt: String, endedAt: String?, durationMs: Double) {
        self.startedAt = startedAt
        self.segmentStartedAt = segmentStartedAt
        self.endedAt = endedAt
        self.durationMs = durationMs
    }

    /// The synced jsonb TEXT, tolerantly: nil, `null`, a non-object or one
    /// without a string `startedAt` = not a call.
    public static func parse(_ raw: String?) -> TreeVoiceCall? {
        guard let object = SessionTree.jsonObject(raw) else { return nil }
        return parse(object: object)
    }

    public static func parse(object: [String: Any]) -> TreeVoiceCall? {
        guard let startedAt = object["startedAt"] as? String else { return nil }
        return TreeVoiceCall(
            startedAt: startedAt,
            segmentStartedAt: (object["segmentStartedAt"] as? String) ?? startedAt,
            endedAt: object["endedAt"] as? String,
            durationMs: (object["durationMs"] as? NSNumber)?.doubleValue ?? 0
        )
    }
}

/// One `sessions` row (root or child).
public struct TreeSession: Equatable, Sendable, Identifiable {
    public let id: String
    public let teamId: String
    /// nil = a root.
    public let parentId: String?
    /// The root's id (a root names itself).
    public let rootId: String
    public let userId: String
    /// Contract `sessionStatusValues`: queued | running | idle | ended.
    public let status: String
    public let busy: Bool
    /// EXP-1374: busy only because background tasks still run after the
    /// turn (absent = false).
    public let background: Bool
    public let needsInput: Bool
    public let blocked: TreeSessionBlocked?
    public let shared: Bool
    public let title: String?
    public let guide: [TreeGuideEntry]?
    public let startedAt: String?
    public let endedAt: String?
    public let createdAt: String
    public let updatedAt: String
    /// EXP-1316: the steer device id of the machine that runs it (the
    /// chat row's device glyph); nil when unknown.
    public let deviceId: String?
    /// NEW-2: the agent this root is a conversation of (nil = a chat).
    public let agentId: String?
    /// NEW-2: the agent whose conversation started this root (nil = a
    /// person); S-3: names the root's `origin`.
    public let startedByAgentId: String?
    /// VAPP-110: the app this root is a member's editor session of (nil =
    /// none); like an agent's conversation it is no chat.
    public let appId: String?
    /// #NEW-49: what it waits on (`sessions.watching`; empty = nothing).
    public let watching: [SessionWatching]
    /// #EXP-1943: a call session's call (`sessions.voice_call`; nil = not a call).
    public let voiceCall: TreeVoiceCall?

    public init(
        id: String,
        teamId: String,
        parentId: String?,
        rootId: String,
        userId: String,
        status: String,
        busy: Bool,
        needsInput: Bool,
        blocked: TreeSessionBlocked?,
        shared: Bool,
        title: String?,
        guide: [TreeGuideEntry]?,
        startedAt: String?,
        endedAt: String?,
        createdAt: String,
        updatedAt: String,
        deviceId: String? = nil,
        agentId: String? = nil,
        appId: String? = nil,
        background: Bool = false,
        startedByAgentId: String? = nil,
        watching: [SessionWatching] = [],
        voiceCall: TreeVoiceCall? = nil
    ) {
        self.watching = watching
        self.voiceCall = voiceCall
        self.agentId = agentId
        self.startedByAgentId = startedByAgentId
        self.appId = appId
        self.background = background
        self.deviceId = deviceId
        self.id = id
        self.teamId = teamId
        self.parentId = parentId
        self.rootId = rootId
        self.userId = userId
        self.status = status
        self.busy = busy
        self.needsInput = needsInput
        self.blocked = blocked
        self.shared = shared
        self.title = title
        self.guide = guide
        self.startedAt = startedAt
        self.endedAt = endedAt
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }
}

/// EXP-1323: one of the viewer's read marks (`session_reads`, user-scoped).
public struct TreeSessionRead: Equatable, Sendable {
    public let sessionId: String
    public let readAt: String
    /// #EXP-1388: the viewer archived the chat (nil = not).
    public let archivedAt: String?

    public init(sessionId: String, readAt: String, archivedAt: String? = nil) {
        self.sessionId = sessionId
        self.readAt = readAt
        self.archivedAt = archivedAt
    }
}

/// One `session_issues` link (session ↔ issue). NEW-1: the row sits on the
/// session that HOLDS the issue (root or child alike).
public struct TreeSessionIssue: Equatable, Sendable {
    public let sessionId: String
    public let issueId: String
    public let sortOrder: Double

    public init(sessionId: String, issueId: String, sortOrder: Double) {
        self.sessionId = sessionId
        self.issueId = issueId
        self.sortOrder = sortOrder
    }
}

public struct TreeIssue: Equatable, Sendable, Identifiable {
    public let id: String
    public let identifier: String
    public let title: String
    /// EXP-1334: the issue's parent (`issue_relations` kind parent): a linked
    /// sub-issue folds under its nearest LINKED ancestor.
    public let parentId: String?

    public init(id: String, identifier: String, title: String, parentId: String? = nil) {
        self.id = id
        self.identifier = identifier
        self.title = title
        self.parentId = parentId
    }
}

/// One question-card option (EXP-1322): the answer IS the label; the
/// description (nil when absent) renders under it. The synced card carries a
/// bare string or `{label, description?}`; both normalise here.
public struct TreeQuestionOption: Equatable, Sendable {
    public let label: String
    public let description: String?
    /// EXP-1280: the option's picture (plan-card.json `pictureFor`); nil = a
    /// text option.
    public let attachmentId: String?

    public init(label: String, description: String? = nil, attachmentId: String? = nil) {
        self.label = label
        self.description = description
        self.attachmentId = attachmentId
    }
}

extension TreeQuestionOption: ExpressibleByStringLiteral {
    public init(stringLiteral value: String) {
        self.init(label: value)
    }
}

/// EXP-1323: one raw `suggestions` card item (domain `SuggestionItem`).
public struct TreeSuggestionItem: Equatable, Sendable, Identifiable {
    public let id: String
    public let title: String
    public let text: String
    public let sessionId: String?
    public let issueId: String?
    /// The issues a Start links (#EXP-1958: a sealed card's Start names them).
    public let issueIds: [String]
    public let here: Bool
    public let dismissed: Bool
    /// EXP-1211 `replies` item: already sent as a message.
    public let sent: Bool
    /// EXP-1211: `text` was a JSON string (a coerced scalar never renders as a reply).
    public let textIsString: Bool

    public init(
        id: String,
        title: String,
        text: String,
        sessionId: String? = nil,
        issueId: String? = nil,
        issueIds: [String] = [],
        here: Bool = false,
        dismissed: Bool = false,
        sent: Bool = false,
        textIsString: Bool = true
    ) {
        self.issueIds = issueIds
        self.sent = sent
        self.textIsString = textIsString
        self.id = id
        self.title = title
        self.text = text
        self.sessionId = sessionId
        self.issueId = issueId
        self.here = here
        self.dismissed = dismissed
    }
    /// Not started, done here, filed or dismissed (`suggestionState` open).
    public var isOpen: Bool { sessionId == nil && !here && issueId == nil && !dismissed }
}

/// #EXP-2969: the files of an encrypted card: none of its own, `listed` ones,
/// or ones that don't open (`SealedFileText.refused`).
public enum SealedCardFiles: Equatable, Sendable {
    case none, listed, refused
}

/// A message's `card` jsonb (contract `messageCardKindValues`), read
/// tolerantly: every field the rows use, nil when absent or mistyped.
public struct TreeMessageCard: Equatable, Sendable {
    public let kind: String?
    /// session | thread_started.
    public let sessionId: String?
    /// question.
    public let question: String?
    public let options: [TreeQuestionOption]
    public let answer: String?
    /// EXP-1280 question: several picks; free text offered (default true);
    /// the picked labels (nil on a legacy card = `answer` alone).
    public let multi: Bool
    public let custom: Bool
    public let labels: [String]?
    /// plan (#EXP-2296): its one-line-preview source, `PlanCard.previewText`
    /// (a digest's cut `plan`, else the pages as one markdown).
    public let plan: String?
    public let decision: String?
    /// An approval that started in a fresh context (ask-dock.json).
    public let fresh: Bool
    /// EXP-1280 plan: the choice questions (#EXP-2296: `PlanCard.questions`,
    /// its pages' questions in page order), the picked labels per question,
    /// the note.
    public let questions: [ChatPlanQuestion]
    public let planAnswers: [String: [String]]?
    public let feedback: String?
    /// EXP-1280 plan + question: the inline Exponential UI surface, and its
    /// data model as the person answered it.
    public let surface: CardSurface?
    public let surfaceData: CardJSON?
    /// The open ACP ask a device mirrored (nil = a tool-posted card,
    /// `exponential_plan_propose` / `exponential_sessions_ask`, EXP-1280).
    public let questionId: String?
    /// subagent.
    public let title: String?
    public let status: String?
    /// picture.
    public let attachmentId: String?
    public let width: Double?
    public let height: Double?
    public let caption: String?
    /// event (contract `messageEventKindValues`).
    public let event: String?
    public let issueId: String?
    public let pullRequestId: String?
    /// EXP-1323 report.
    public let summary: String?
    /// EXP-1323 suggestions: nil = no items array (no row).
    public let items: [TreeSuggestionItem]?
    /// NEW-2 `trigger_fired`: the event name the card's `name` carries; nil =
    /// none (a schedule firing draws no line).
    public let eventName: String?
    /// NEW-1 / #EXP-1399 `ask` mirror: the origin question / plan message.
    public let messageId: String?
    /// surface: `result`'s older name, still read on old cards (results-tab.json).
    public let story: Bool?
    /// #FEED-191 (results-tab.json) surface: the explicit result flag (nil =
    /// absent: `story`, else a resolved picture makes it one).
    public let result: Bool?
    /// The card's `pictures` (plan uploads; a result's screenshots).
    public let pictures: [PlanCardPicture]
    /// #EXP-1432: a result's one line under its title.
    public let description: String?
    /// #EXP-1561 plan | question: a person dismissed it (`dismissed: true`).
    public let dismissed: Bool
    /// #FEED-344 plan | question (waiting-cards.json WITHDRAW): its session
    /// withdrew it (`withdrawn: true`) + the reason (empty = nil).
    public let withdrawn: Bool
    public let withdrawnReason: String?
    /// #NEW-146 question: a third-party MCP server's elicitation
    /// (elicitation-card.json); nil unless well formed.
    public let elicitation: ElicitationCard.Sidecar?
    /// #EXP-1710 event `pr_merge`: merged | conflict | failing | held (nil =
    /// an older card: the fallback line).
    public let mergeOutcome: String?
    /// #EXP-2067 (chat-express.json) action: the surface that fired, its
    /// block key (nil = an exponential_show surface) and the event's context
    /// (nil = none); its `name` = `eventName`, its row = `messageId`.
    public let actionSurfaceId: String?
    public let actionBlock: String?
    public let actionContext: [String: CardJSON]?
    /// #EXP-2293 (#EXP-2294) plan: the card's pages (`PlanCard.pages`), their
    /// picture labels resolved through `pictures`; #EXP-2296: always set on a
    /// plan (nil = another kind).
    public let pages: [ChatPlanPage]?
    /// #EXP-2293 digest plan: the page and question counts (nil = none).
    public let pageCount: Int?
    public let questionCount: Int?
    /// #EXP-2324 question / plan: the answer's pictures and files (strip
    /// order, server-stamped).
    public let answerAttachments: [PlanCard.AnswerAttachment]
    /// #EXP-2740 (annotation.json): the answer's annotated pictures (read
    /// tolerantly; those without marks dropped).
    public let answerAnnotations: [Annotation]
    /// #EXP-2331 question / plan: the design system version its surfaces
    /// paint with (plan-card.json `designSystem`; nil = the default theme).
    public let designSystem: CardDesignSystem?
    /// #EXP-2969: what opening the card said, never the card itself.
    public private(set) var sealedFiles: SealedCardFiles = .none

    public init(
        kind: String?,
        sessionId: String? = nil,
        question: String? = nil,
        options: [TreeQuestionOption] = [],
        answer: String? = nil,
        multi: Bool = false,
        custom: Bool = true,
        labels: [String]? = nil,
        plan: String? = nil,
        decision: String? = nil,
        fresh: Bool = false,
        questions: [ChatPlanQuestion] = [],
        planAnswers: [String: [String]]? = nil,
        feedback: String? = nil,
        surface: CardSurface? = nil,
        surfaceData: CardJSON? = nil,
        questionId: String? = nil,
        title: String? = nil,
        status: String? = nil,
        attachmentId: String? = nil,
        width: Double? = nil,
        height: Double? = nil,
        caption: String? = nil,
        event: String? = nil,
        issueId: String? = nil,
        pullRequestId: String? = nil,
        summary: String? = nil,
        items: [TreeSuggestionItem]? = nil,
        eventName: String? = nil,
        messageId: String? = nil,
        story: Bool? = nil,
        result: Bool? = nil,
        pictures: [PlanCardPicture] = [],
        description: String? = nil,
        dismissed: Bool = false,
        withdrawn: Bool = false,
        withdrawnReason: String? = nil,
        elicitation: ElicitationCard.Sidecar? = nil,
        mergeOutcome: String? = nil,
        actionSurfaceId: String? = nil,
        actionBlock: String? = nil,
        actionContext: [String: CardJSON]? = nil,
        pages: [ChatPlanPage]? = nil,
        pageCount: Int? = nil,
        questionCount: Int? = nil,
        answerAttachments: [PlanCard.AnswerAttachment] = [],
        answerAnnotations: [Annotation] = [],
        designSystem: CardDesignSystem? = nil
    ) {
        self.kind = kind
        self.designSystem = designSystem
        self.answerAttachments = answerAttachments
        self.answerAnnotations = answerAnnotations
        self.pages = pages
        self.pageCount = pageCount
        self.questionCount = questionCount
        self.actionSurfaceId = actionSurfaceId
        self.actionBlock = actionBlock
        self.actionContext = actionContext
        self.dismissed = dismissed
        self.withdrawn = withdrawn
        self.withdrawnReason = withdrawnReason
        self.elicitation = elicitation
        self.mergeOutcome = mergeOutcome
        self.story = story
        self.result = result
        self.pictures = pictures
        self.description = description
        self.eventName = eventName
        self.messageId = messageId
        self.summary = summary
        self.items = items
        self.sessionId = sessionId
        self.question = question
        self.options = options
        self.answer = answer
        self.multi = multi
        self.custom = custom
        self.labels = labels
        self.plan = plan
        self.decision = decision
        self.fresh = fresh
        self.questions = questions
        self.planAnswers = planAnswers
        self.feedback = feedback
        self.surface = surface
        self.surfaceData = surfaceData
        self.questionId = questionId
        self.title = title
        self.status = status
        self.attachmentId = attachmentId
        self.width = width
        self.height = height
        self.caption = caption
        self.event = event
        self.issueId = issueId
        self.pullRequestId = pullRequestId
    }

    /// A decoded JSON object (JSONSerialization).
    public init(object: [String: Any]) {
        func text(_ key: String) -> String? { object[key] as? String }
        // `String(card.x ?? '')` in the reference: a scalar reads as text.
        func loose(_ key: String) -> String? {
            switch object[key] {
            case let string as String: string
            case let number as NSNumber: number.stringValue
            default: nil
            }
        }
        func number(_ key: String) -> Double? {
            guard let value = object[key] as? NSNumber,
                  CFGetTypeID(value) != CFBooleanGetTypeID()
            else { return nil }
            return value.doubleValue
        }
        func count(_ key: String) -> Int? { number(key).map { Int($0) } }
        let pictures = PlanCardPicture.list(object["pictures"])
        func sidecar(_ key: String, _ index: Int) -> String? {
            guard let list = object[key] as? [Any], index < list.count,
                  let value = list[index] as? String, !value.isEmpty
            else { return nil }
            return value
        }
        self.init(
            kind: text("kind"),
            sessionId: text("sessionId"),
            question: loose("question"),
            // EXP-1322: `options` = plain labels, descriptions ride the
            // parallel `optionDescriptions` sidecar (null / "" = none), zipped
            // by ORIGINAL index before non-string options drop. EXP-1280:
            // pictures ride `optionPictures` (labels resolved through
            // `pictures`) the same way.
            options: (object["options"] as? [Any])?.enumerated().compactMap { index, option -> TreeQuestionOption? in
                guard let label = option as? String else { return nil }
                return TreeQuestionOption(
                    label: label,
                    description: sidecar("optionDescriptions", index),
                    attachmentId: PlanCard.pictureFor(pictures, label: sidecar("optionPictures", index))
                )
            } ?? [],
            answer: text("answer"),
            multi: CardJSON.isTrue(object["multi"]),
            custom: !CardJSON.isFalse(object["custom"]),
            labels: (object["answers"] as? [Any]).map { $0.compactMap { $0 as? String } },
            // #EXP-2296: a plan reads through its pages (`PlanCard`); the
            // raw `plan` only as a digest's preview / the sealed fallback.
            plan: text("kind") == "plan" ? PlanCard.previewText(object) : loose("plan"),
            decision: text("decision"),
            // `card.fresh === true` in the reference.
            fresh: (object["fresh"] as? NSNumber).map { CFGetTypeID($0) == CFBooleanGetTypeID() && $0.boolValue } ?? false,
            questions: text("kind") == "plan" ? PlanCard.questions(object) : [],
            planAnswers: (object["answers"] as? [String: Any]).map { raw in
                var answers: [String: [String]] = [:]
                for (id, labels) in raw {
                    guard let labels = labels as? [Any] else { continue }
                    answers[id] = labels.compactMap { $0 as? String }
                }
                return answers
            },
            feedback: text("feedback").flatMap { $0.isEmpty ? nil : $0 },
            surface: CardSurface.parse(object["surface"]),
            surfaceData: (object["surfaceData"] as? [String: Any]).flatMap(CardJSON.init(any:)),
            questionId: text("questionId"),
            title: loose("title"),
            status: loose("status"),
            attachmentId: text("attachmentId"),
            width: number("width"),
            height: number("height"),
            caption: text("caption"),
            event: loose("event"),
            issueId: text("issueId"),
            pullRequestId: text("pullRequestId"),
            summary: text("summary"),
            // `String(raw.x ?? '')`: a scalar reads as text, absent/null = "".
            items: (object["items"] as? [Any]).map { raw in
                raw.compactMap { entry -> TreeSuggestionItem? in
                    guard let item = entry as? [String: Any], let id = item["id"] as? String else { return nil }
                    func scalar(_ key: String) -> String {
                        switch item[key] {
                        case let string as String: string
                        case let number as NSNumber:
                            CFGetTypeID(number) == CFBooleanGetTypeID()
                                ? (number.boolValue ? "true" : "false")
                                : number.stringValue
                        default: ""
                        }
                    }
                    return TreeSuggestionItem(
                        id: id,
                        title: scalar("title"),
                        text: scalar("text"),
                        sessionId: item["sessionId"] as? String,
                        issueId: item["issueId"] as? String,
                        issueIds: (item["issueIds"] as? [Any])?.compactMap { $0 as? String } ?? [],
                        here: (item["here"] as? Bool) == true,
                        dismissed: (item["dismissed"] as? Bool) == true,
                        sent: (item["sent"] as? NSNumber).map { CFGetTypeID($0) == CFBooleanGetTypeID() && $0.boolValue } ?? false,
                        textIsString: item["text"] is String
                    )
                }
            },
            eventName: text("name"),
            messageId: text("messageId"),
            // `typeof card.story === 'boolean'` in the reference.
            story: (object["story"] as? NSNumber).flatMap {
                CFGetTypeID($0) == CFBooleanGetTypeID() ? $0.boolValue : nil
            },
            result: (object["result"] as? NSNumber).flatMap {
                CFGetTypeID($0) == CFBooleanGetTypeID() ? $0.boolValue : nil
            },
            pictures: pictures,
            description: text("description"),
            // `card.dismissed === true` in the reference.
            dismissed: CardJSON.isTrue(object["dismissed"]),
            withdrawn: CardJSON.isTrue(object["withdrawn"]),
            withdrawnReason: text("withdrawnReason").flatMap { $0.isEmpty ? nil : $0 },
            elicitation: ElicitationCard.Sidecar.parse(object["elicitation"]),
            mergeOutcome: text("mergeOutcome"),
            actionSurfaceId: text("kind") == "action" ? text("surfaceId") : nil,
            actionBlock: text("kind") == "action" ? text("block") : nil,
            actionContext: text("kind") == "action"
                ? (object["context"] as? [String: Any]).flatMap(CardJSON.init(any:))?.objectValue
                : nil,
            pages: text("kind") == "plan" ? ChatPlanPage.list(object, pictures: pictures) : nil,
            pageCount: count("pageCount"),
            questionCount: count("questionCount"),
            answerAttachments: PlanCard.AnswerAttachment.list(object["answerAttachments"]),
            answerAnnotations: Annotations.read(object["answerAnnotations"]).filter { !$0.marks.isEmpty },
            designSystem: PlanCard.cardDesignSystem(object)
        )
    }

    /// #EXP-2969: an opened card with what its opening said of its files.
    public init?(opened: SealedMessage.Content?) {
        guard let opened, let card = TreeMessageCard.parse(opened.card) else { return nil }
        self = card
        if opened.cardHasFiles, opened.cardStatus == .opened { sealedFiles = opened.cardFilesRefused ? .refused : .listed }
    }

    /// The synced jsonb TEXT; nil/`null`/a non-object = no card.
    public static func parse(_ raw: String?) -> TreeMessageCard? {
        SessionTree.jsonObject(raw).map(TreeMessageCard.init(object:))
    }
}

/// EXP-1211: one quick reply above the session composer.
public struct ComposerReply: Equatable, Sendable, Identifiable {
    public let id: String
    public let text: String

    public init(id: String, text: String) {
        self.id = id
        self.text = text
    }
}

/// EXP-1211: `composerReplies` — the newest replies card's open items.
public struct ComposerReplies: Equatable, Sendable {
    public let messageId: String
    public let items: [ComposerReply]
    /// #EXP-1958: the card's session and its own seal status (a sealed
    /// card's tap is the client's, `CardItemWire`).
    public let sessionId: String?
    public let cardSealStatus: SealStatus

    public init(messageId: String, items: [ComposerReply], sessionId: String? = nil, cardSealStatus: SealStatus = .plain) {
        self.messageId = messageId
        self.items = items
        self.sessionId = sessionId
        self.cardSealStatus = cardSealStatus
    }
}

/// One `messages` row.
public struct TreeMessage: Equatable, Sendable, Identifiable {
    public let id: String
    /// #EXP-1730: the session it lives in (`messages.session_id`).
    public let sessionId: String
    /// Contract `messageAuthorKindValues`: user | agent | system.
    public let authorKind: String
    public let authorId: String?
    public let body: String
    public let card: TreeMessageCard?
    public let answeredAt: String?
    public let consumedAt: String?
    public let createdAt: String
    /// EXP-1323: the session that posted it (nil = none).
    public let authorSessionId: String?
    /// EXP-1459: `plain` / `opened` = readable; anything else = this install
    /// can't open it (yet): the body is empty and the card is its clear part.
    public let sealStatus: SealStatus
    /// #EXP-1958: the card's own status: `plain` = an unsealed card,
    /// `opened` = a sealed one this install opened, else locked.
    public let cardSealStatus: SealStatus
    /// EXP-1459: an escalated `ask` mirror's `sealedCard` (the origin card
    /// sealed to THIS tree), opened; nil = none or locked.
    public let escalated: TreeMessageCard?
    /// #EXP-1682: the files the message carries in the clear
    /// (`messages.attachment_ids`; empty = none).
    public let attachmentIds: [String]

    /// The content is sealed and this install can't open it (yet).
    public var isLocked: Bool { !sealStatus.isReadable }

    /// EXP-1459: this origin as an escalated mirror shows it: itself when
    /// readable, else the mirror's opened `sealedCard` of the same kind.
    public func opened(escalated: TreeMessageCard?) -> TreeMessage {
        guard isLocked, let escalated, escalated.kind == card?.kind else { return self }
        return TreeMessage(
            id: id, sessionId: sessionId, authorKind: authorKind, authorId: authorId,
            body: body, card: escalated, answeredAt: answeredAt, consumedAt: consumedAt,
            createdAt: createdAt, authorSessionId: authorSessionId, sealStatus: .opened,
            attachmentIds: attachmentIds
        )
    }
    /// Why (sealed-content.json `placeholder`); nil = readable.
    public var locked: LockedReason? { SealedPlaceholder.reason(sealStatus) }

    public init(
        id: String,
        sessionId: String,
        authorKind: String,
        authorId: String?,
        body: String,
        card: TreeMessageCard?,
        answeredAt: String?,
        consumedAt: String?,
        createdAt: String,
        authorSessionId: String? = nil,
        sealStatus: SealStatus = .plain,
        escalated: TreeMessageCard? = nil,
        attachmentIds: [String] = [],
        cardSealStatus: SealStatus = .plain
    ) {
        self.authorSessionId = authorSessionId
        self.sealStatus = sealStatus
        self.cardSealStatus = cardSealStatus
        self.escalated = escalated
        self.attachmentIds = attachmentIds
        self.id = id
        self.sessionId = sessionId
        self.authorKind = authorKind
        self.authorId = authorId
        self.body = body
        self.card = card
        self.answeredAt = answeredAt
        self.consumedAt = consumedAt
        self.createdAt = createdAt
    }
}

/// #EXP-1682 (session-chat.json `$comment`, "ATTACHMENTS"): a message's
/// row body = its body, then a blank line and one
/// `![image](/api/attachments/<id>)` line per `attachmentIds` entry the body
/// does not already name. A sealed or main-composer message keeps its files
/// ONLY in `attachment_ids`, so without this its pictures never showed.
public func messageRowBody(_ body: String, _ attachmentIds: [String]) -> String {
    var seen = Set<String>()
    var missing: [String] = []
    for id in attachmentIds where !id.isEmpty && !seen.contains(id) {
        seen.insert(id)
        if !body.contains("/api/attachments/\(id)") { missing.append(id) }
    }
    if missing.isEmpty { return body }
    let embeds = missing.map { "![image](/api/attachments/\($0))" }.joined(separator: "\n")
    let text = body.trimmingCharacters(in: .whitespacesAndNewlines)
    return text.isEmpty ? embeds : "\(text)\n\n\(embeds)"
}

public struct TreePullRequest: Equatable, Sendable, Identifiable {
    public let id: String
    public let number: Int
    /// NEW-1: `open` | `merged` | `closed` (`treeState` reads it; nil = unknown).
    public let state: String?

    public init(id: String, number: Int, state: String? = nil) {
        self.id = id
        self.number = number
        self.state = state
    }
}

// MARK: - Outputs

/// S-3 (owner 2026-10-28): the FOUR display states ×4, nothing else (no
/// running, paused, interrupted or stale in the UI): `working` = queued or
/// busy (background tasks included), `needsYou` = needsInput, `done` =
/// ended, `idle` = the rest.
public enum SessionState: String, Equatable, Sendable, CaseIterable {
    case working
    case needsYou = "needs_you"
    case idle
    case done

    /// Fixture `copy.states`.
    public var word: String {
        switch self {
        case .working: "Working"
        case .needsYou: "Needs you"
        case .idle: "Idle"
        case .done: "Done"
        }
    }

    /// Fixture `icons` (concept names).
    public var icon: String {
        switch self {
        case .working: "coding-running"
        case .needsYou: "coding-needs-input"
        case .idle: "coding-assistant"
        case .done: "coding-ended"
        }
    }

    /// Fixture `tones`: muted | foreground | amber.
    public var tone: String {
        switch self {
        case .working: "foreground"
        case .needsYou: "amber"
        case .idle, .done: "muted"
        }
    }
}

/// EXP-1312: a chat row's mark (`chat-list.json` `markCases`).
public enum ChatRowMark: String, Equatable, Sendable, CaseIterable {
    case needsYou = "needs_you"
    case working
    case waiting
}

/// THE session card = the Work card's header row (EXP-1240 `WorkCardView`):
/// icon, name, the muted state word, trailing elapsed, a spinner while
/// `running`. Tapping it opens that session's raw view.
public struct SessionCard: Equatable, Sendable {
    public let sessionId: String
    /// Concept name.
    public let icon: String
    public let name: String
    public let kindWord: String
    public let state: SessionState
    public let tone: String
    public let elapsed: String?
    public let running: Bool
    public let testId: String
    /// #EXP-1943: a call card (`SessionTree.callCard`): its tap opens the
    /// call view. Only call cards carry `caption`.
    public let isCall: Bool
    /// #EXP-1943: a call card's muted second line (its summary; nil = none).
    public let caption: String?

    public init(
        sessionId: String,
        icon: String,
        name: String,
        kindWord: String,
        state: SessionState,
        tone: String,
        elapsed: String?,
        running: Bool,
        testId: String,
        isCall: Bool = false,
        caption: String? = nil
    ) {
        self.isCall = isCall
        self.caption = caption
        self.sessionId = sessionId
        self.icon = icon
        self.name = name
        self.kindWord = kindWord
        self.state = state
        self.tone = tone
        self.elapsed = elapsed
        self.running = running
        self.testId = testId
    }
}

/// #EXP-1943: THE call view (`SessionTree.callView`, session-card.json
/// `callViewCases`): a call session's own screen.
public struct CallView: Equatable, Sendable {
    public let sessionId: String
    public let title: String
    public let subtitle: String
    public let running: Bool
    /// The newest summary, nil = none yet (no band).
    public let summary: String?
    public let summaryLabel: String
    /// The spoken turns: `message` and `locked` rows.
    public let rows: [SessionChatRow]

    public init(
        sessionId: String, title: String, subtitle: String, running: Bool,
        summary: String?, summaryLabel: String, rows: [SessionChatRow]
    ) {
        self.sessionId = sessionId
        self.title = title
        self.subtitle = subtitle
        self.running = running
        self.summary = summary
        self.summaryLabel = summaryLabel
        self.rows = rows
    }
}

/// EXP-1374: the Dock card of a background session, (#EXP-1405) of a
/// queued one and (#EXP-1703) of one whose device stayed away (a dock.json
/// `banner` source without its `kind`; `SessionTree.sessionBanner`). S-3: a
/// plain interruption has no card.
public struct SessionBanner: Equatable, Sendable {
    /// `background` | `queued` | `offline`.
    public let id: String
    /// Concept name.
    public let icon: String
    public let label: String
    public let text: String
    /// `muted`, or `warning` (#EXP-1703: `offline`).
    public let tone: String
    /// #EXP-1703: `Move` opens the device-move picker; nil = no button.
    public let action: String?

    public init(id: String, icon: String, label: String, text: String, tone: String, action: String?) {
        self.id = id
        self.icon = icon
        self.label = label
        self.text = text
        self.tone = tone
        self.action = action
    }
}

/// EXP-1334: one row of a folded issue chip's subtree; `depth` is relative
/// to the chip (its children = 1).
public struct ChatTabNestedIssue: Equatable, Sendable {
    public let issueId: String
    public let identifier: String
    public let depth: Int

    public init(issueId: String, identifier: String, depth: Int) {
        self.issueId = issueId
        self.identifier = identifier
        self.depth = depth
    }
}

/// EXP-1334: one row of a folded session chip's subtree (THE tree rows).
public struct ChatTabNestedSession: Equatable, Sendable {
    public let sessionId: String
    public let name: String
    public let markState: SessionState
    public let depth: Int

    public init(sessionId: String, name: String, markState: SessionState, depth: Int) {
        self.sessionId = sessionId
        self.name = name
        self.markState = markState
        self.depth = depth
    }
}

/// The chat header's tab strip (EXP-1334: + · Conversation · issue chips ·
/// session chips; nothing scrolls). S-3: the Guide tab is gone ×4 (the Results
/// tab replaces it).
public enum ChatTab: Equatable, Sendable {
    /// The "+" (link/file an issue), LEFT of Conversation.
    case add
    case conversation
    /// A TOP-LEVEL linked issue; sub-issues fold into `nested`.
    case issue(issueId: String, identifier: String, nested: [ChatTabNestedIssue])
    /// EXP-1334: one chip per DIRECT child of the dispatcher (the root has
    /// no chip); every deeper session folds into `nested`. `markState` =
    /// that session's display state (S-3).
    case session(sessionId: String, name: String, markState: SessionState, nested: [ChatTabNestedSession])
}

/// S-3 inter-session links: a compact header naming ANOTHER session (the
/// lead `ChatCopy.xref(kind)`, the agent's mark, the session's name, `›`);
/// a tap pushes that session on the back stack.
public struct SessionXref: Equatable, Sendable {
    public enum Kind: String, Equatable, Sendable, CaseIterable {
        case message, report, started, reported
    }

    public let kind: Kind
    public let sessionId: String
    public let name: String
    /// The agent whose tree the session belongs to (its mark), else nil.
    public let agentId: String?

    public init(kind: Kind, sessionId: String, name: String, agentId: String?) {
        self.kind = kind
        self.sessionId = sessionId
        self.name = name
        self.agentId = agentId
    }

    /// `copy.xref[kind]`.
    public var lead: String { SessionTree.ChatCopy.xref[kind.rawValue] ?? "" }
}

/// One Conversation row.
public enum SessionChatRow: Equatable, Sendable {
    /// `author` = user | agent | system; a person's row is `queued` until
    /// the device consumed it.
    /// `authorSessionId` (EXP-1323) = the session that posted it (a child
    /// asking its parent); S-3 `xref` = its `message` link when ANOTHER
    /// (synced) session posted it.
    case message(id: String, author: String, authorId: String?, body: String, queued: Bool, authorSessionId: String?, xref: SessionXref? = nil)
    /// `id` = the root's id for its own card, else the card message's id.
    case session(id: String, card: SessionCard)
    /// EXP-1323: a child's end report — `text` = `Report from <name>`;
    /// S-3: it renders AS its `xref` header line.
    case report(id: String, sessionId: String, text: String, summary: String, xref: SessionXref)
    /// EXP-1323: ONE suggested-tasks card; `sessionId` = the posting session
    /// (Do it here messages it).
    case suggestions(id: String, sessionId: String, header: String, startAll: Bool, items: [SuggestionRow])
    /// A question card (EXP-1280: rich, plan-card.json).
    case question(ChatQuestionRow)
    /// A plan card (EXP-1280: rich, plan-card.json).
    case plan(ChatPlanRow)
    case subagent(id: String, title: String, status: String)
    case picture(id: String, attachmentId: String, width: Double?, height: Double?, caption: String?)
    /// One muted line. #EXP-1464: `sessionId` = the synced session the
    /// line is about (its card's `sessionId`), else nil;
    /// chat-row-action.json opens it.
    case event(id: String, event: String, text: String, sessionId: String?)
    /// Session 58cb32df (chats.json): a person's `/new` or `/compact` line,
    /// the centred divider pill; `at` = the message's createdAt (wire text).
    case divider(id: String, kind: Chats.DividerKind, at: String)
    /// EXP-1459 (sealed-content.json `placeholder`): content this install
    /// cannot open (yet), whatever its kind: THE transcript pill, no time.
    case locked(id: String, reason: LockedReason, author: String)
    /// Session 58cb32df (chats.json): an agent's inline Exponential UI
    /// preview (`surface` card); `title` trimmed, nil = none.
    case surface(id: String, sessionId: String, title: String?, surface: CardSurface)

    /// A `surface` card message as its row (nil = another kind or no
    /// surface); `title` trimmed, empty = nil.
    public static func surfaceCard(_ message: TreeMessage) -> SessionChatRow? {
        guard let card = message.card, card.kind == "surface", let surface = card.surface else { return nil }
        let title = card.title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return .surface(id: message.id, sessionId: message.sessionId, title: title.isEmpty ? nil : title, surface: surface)
    }

    /// A `question` / `plan` card message as its row (nil = another kind).
    public static func askCard(_ message: TreeMessage) -> SessionChatRow? {
        guard let card = message.card else { return nil }
        switch card.kind {
        case "question":
            return .question(ChatQuestionRow(
                id: message.id,
                sessionId: message.sessionId,
                question: card.question ?? "",
                options: card.options,
                custom: card.custom,
                multi: card.multi,
                surface: card.surface,
                answer: card.answer,
                answers: card.labels,
                surfaceData: card.surfaceData,
                answered: message.answeredAt != nil,
                dismissed: card.dismissed ? true : nil,
                elicitation: card.elicitation,
                answerAttachments: card.answerAttachments,
                answerAnnotations: card.answerAnnotations,
                withdrawn: card.withdrawn ? true : nil,
                withdrawnReason: card.withdrawn ? card.withdrawnReason : nil,
                designSystem: card.designSystem,
                sealedFiles: card.sealedFiles
            ))
        case "plan":
            // #EXP-2296: pages + title always set; `plan` = the pages as one
            // markdown (web `planMarkdown`), no client splits it.
            let pages = card.pages ?? []
            let title = card.title.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.flatMap { $0.isEmpty ? nil : $0 }
            return .plan(ChatPlanRow(
                id: message.id,
                sessionId: message.sessionId,
                plan: PlanCard.markdown(pages: pages, title: title),
                questions: card.questions,
                surface: card.surface,
                decision: card.decision,
                fresh: card.fresh,
                answers: card.planAnswers,
                feedback: card.feedback,
                surfaceData: card.surfaceData,
                title: title,
                pages: pages,
                answerAttachments: card.answerAttachments,
                answerAnnotations: card.answerAnnotations,
                withdrawn: card.withdrawn ? true : nil,
                withdrawnReason: card.withdrawn ? card.withdrawnReason : nil,
                designSystem: card.designSystem,
                sealedFiles: card.sealedFiles
            ))
        default:
            return nil
        }
    }

    public var id: String {
        switch self {
        case let .question(row): row.id
        case let .plan(row): row.id
        case let .message(id, _, _, _, _, _, _),
             let .session(id, _),
             let .report(id, _, _, _, _),
             let .suggestions(id, _, _, _, _),
             let .subagent(id, _, _),
             let .picture(id, _, _, _, _),
             let .event(id, _, _, _),
             let .divider(id, _, _),
             let .locked(id, _, _),
             let .surface(id, _, _, _):
            id
        }
    }
}

/// A question card row. `custom` = a free-text answer is offered beside the
/// options (unless the card says `custom: false`, EXP-1280). `sessionId`
/// (EXP-1334) = the session whose card it is (the root, or a child whose own
/// ask surfaces in the Conversation).
public struct ChatQuestionRow: Equatable, Sendable, Identifiable {
    public let id: String
    public let sessionId: String
    public let question: String
    public let options: [TreeQuestionOption]
    public let custom: Bool
    /// EXP-1280: several picks allowed.
    public let multi: Bool
    /// EXP-1280: the inline Exponential UI surface, if any.
    public let surface: CardSurface?
    public let answer: String?
    /// EXP-1280: the picked labels (nil on a legacy card = `answer` alone).
    public let answers: [String]?
    /// EXP-1280: the surface's data model as the person answered it.
    public let surfaceData: CardJSON?
    public let answered: Bool
    /// #EXP-1561 (waiting-cards.json): a person dismissed it; nil unless true.
    public let dismissed: Bool?
    /// #NEW-146 (elicitation-card.json): a third-party MCP server's
    /// elicitation; present only on such a card.
    public let elicitation: ElicitationCard.Sidecar?
    /// #EXP-2324: the answer's pictures and files (read-only once closed).
    public let answerAttachments: [PlanCard.AnswerAttachment]
    /// #EXP-2740: the answer's annotated pictures (empty = none).
    public let answerAnnotations: [Annotation]
    /// #FEED-344 (waiting-cards.json WITHDRAW): its session withdrew it
    /// (+ the reason); nil = not withdrawn / no reason.
    public let withdrawn: Bool?
    public let withdrawnReason: String?
    /// #EXP-2331 (plan-card.json `designSystem`): the version its surfaces
    /// paint with; nil = not pinned (the default theme).
    public let designSystem: CardDesignSystem?
    /// #EXP-2969: the files of an encrypted card.
    public let sealedFiles: SealedCardFiles

    public init(
        id: String,
        sessionId: String,
        question: String,
        options: [TreeQuestionOption],
        custom: Bool = true,
        multi: Bool = false,
        surface: CardSurface? = nil,
        answer: String? = nil,
        answers: [String]? = nil,
        surfaceData: CardJSON? = nil,
        answered: Bool,
        dismissed: Bool? = nil,
        elicitation: ElicitationCard.Sidecar? = nil,
        answerAttachments: [PlanCard.AnswerAttachment] = [],
        answerAnnotations: [Annotation] = [],
        withdrawn: Bool? = nil,
        withdrawnReason: String? = nil,
        designSystem: CardDesignSystem? = nil,
        sealedFiles: SealedCardFiles = .none
    ) {
        self.designSystem = designSystem
        self.sealedFiles = sealedFiles
        self.withdrawn = withdrawn
        self.withdrawnReason = withdrawnReason
        self.dismissed = dismissed
        self.elicitation = elicitation
        self.answerAttachments = answerAttachments
        self.answerAnnotations = answerAnnotations
        self.id = id
        self.sessionId = sessionId
        self.question = question
        self.options = options
        self.custom = custom
        self.multi = multi
        self.surface = surface
        self.answer = answer
        self.answers = answers
        self.surfaceData = surfaceData
        self.answered = answered
    }

    /// The labels shown picked (web `closedPicks`): `answers`, else a legacy
    /// `answer` that names an option. A bare answer that is no option (free
    /// text, or an old joined multi answer "A, B") highlights nothing and
    /// reads as the answer line (`closedAnswerLine`).
    public var picked: [String] {
        PlanCard.closedPicks(options: options, answer: answer, answers: answers)
    }

    /// A closed card's resolution line: the picks that are no option (a typed
    /// answer), else — with nothing picked — the legacy `answer` itself.
    public var closedAnswerLine: [String] {
        let picks = picked
        if !picks.isEmpty { return picks.filter { pick in !options.contains { $0.label == pick } } }
        if let answer, !answer.isEmpty { return [answer] }
        return []
    }
}

/// A plan card row. `fresh` = an approval that started in a fresh context
/// (ask-dock.json).
public struct ChatPlanRow: Equatable, Sendable, Identifiable {
    public let id: String
    public let sessionId: String
    /// #EXP-2296: the pages as ONE markdown (`PlanCard.markdown`: previews,
    /// a fresh approval); never split back into pages.
    public let plan: String
    /// EXP-1280: the choice questions (`PlanCard.questions`, page order),
    /// the inline surface.
    public let questions: [ChatPlanQuestion]
    public let surface: CardSurface?
    public let decision: String?
    public let fresh: Bool
    /// EXP-1280: the picked labels per question, the note.
    public let answers: [String: [String]]?
    public let feedback: String?
    /// EXP-1280: the surface's data model as the person answered it.
    public let surfaceData: CardJSON?
    /// #EXP-2293: the card's title (trimmed, empty = nil) and its pages
    /// (`PlanCard.pages`, pictures resolved; #EXP-2296: always set).
    public let title: String?
    public let pages: [ChatPlanPage]
    /// #EXP-2324: the answer's pictures and files (read-only once decided).
    public let answerAttachments: [PlanCard.AnswerAttachment]
    /// #EXP-2740: the answer's annotated pictures (empty = none).
    public let answerAnnotations: [Annotation]
    /// #FEED-344 (waiting-cards.json WITHDRAW): its session withdrew it
    /// (+ the reason); nil = not withdrawn / no reason.
    public let withdrawn: Bool?
    public let withdrawnReason: String?
    /// #EXP-2331 (plan-card.json `designSystem`): the version its surfaces
    /// paint with; nil = not pinned (the default theme).
    public let designSystem: CardDesignSystem?
    /// #EXP-2969: the files of an encrypted card.
    public let sealedFiles: SealedCardFiles

    public init(
        id: String,
        sessionId: String,
        plan: String,
        questions: [ChatPlanQuestion] = [],
        surface: CardSurface? = nil,
        decision: String? = nil,
        fresh: Bool = false,
        answers: [String: [String]]? = nil,
        feedback: String? = nil,
        surfaceData: CardJSON? = nil,
        title: String? = nil,
        pages: [ChatPlanPage] = [],
        answerAttachments: [PlanCard.AnswerAttachment] = [],
        answerAnnotations: [Annotation] = [],
        withdrawn: Bool? = nil,
        withdrawnReason: String? = nil,
        designSystem: CardDesignSystem? = nil,
        sealedFiles: SealedCardFiles = .none
    ) {
        self.designSystem = designSystem
        self.sealedFiles = sealedFiles
        self.id = id
        self.sessionId = sessionId
        self.plan = plan
        self.withdrawn = withdrawn
        self.withdrawnReason = withdrawnReason
        self.answerAttachments = answerAttachments
        self.answerAnnotations = answerAnnotations
        self.title = title
        self.pages = pages
        self.questions = questions
        self.surface = surface
        self.decision = decision
        self.fresh = fresh
        self.answers = answers
        self.feedback = feedback
        self.surfaceData = surfaceData
    }
}

/// #EXP-2293: one page of a paged plan in the row form (TS `ChatPlanPage`).
public struct ChatPlanPage: Equatable, Sendable {
    public struct Picture: Equatable, Sendable {
        public let label: String
        /// nil = its upload has not landed.
        public let attachmentId: String?

        public init(label: String, attachmentId: String?) {
            self.label = label
            self.attachmentId = attachmentId
        }
    }

    public let title: String?
    public let text: String?
    public let pictures: [Picture]
    /// #EXP-2374: the page's own genUI view (plan-card.json `pages`), else nil.
    public let surface: CardSurface?
    /// The id of the page's question (in the row's `questions`), else nil.
    public let questionId: String?

    public init(title: String?, text: String?, pictures: [Picture] = [], surface: CardSurface? = nil, questionId: String? = nil) {
        self.title = title
        self.text = text
        self.pictures = pictures
        self.surface = surface
        self.questionId = questionId
    }

    /// #EXP-2294 + #EXP-2374 (TS `pagedFields`): the row's pages =
    /// `PlanCard.pages` over the card, its pictures resolved. #EXP-2296:
    /// always set; a sealed card from before pages splits inside
    /// `PlanCard.pages` (the one fallback), so no client splits `plan`.
    public static func list(_ card: [String: Any], pictures: [PlanCardPicture]) -> [ChatPlanPage] {
        var read = card
        read["kind"] = "plan"
        return PlanCard.pages(read).map { page in
            ChatPlanPage(
                title: page.title,
                text: page.text,
                pictures: page.pictures.map { Picture(label: $0, attachmentId: PlanCard.pictureFor(pictures, label: $0)) },
                surface: page.surface,
                questionId: page.question?.id
            )
        }
    }
}

/// EXP-1323: one suggested task: `open` (× · Options · Do it here · Start),
/// `started` (the child's card once synced), `here` (sent to the posting
/// session), `filed` (the issue it became). Dismissed items drop.
public struct SuggestionRow: Equatable, Sendable, Identifiable {
    public enum State: String, Equatable, Sendable {
        case open
        case started
        case here
        case filed
    }

    public let id: String
    public let title: String
    public let text: String
    public let state: State
    public let card: SessionCard?
    public let issueId: String?
    public let identifier: String?

    public init(
        id: String,
        title: String,
        text: String,
        state: State,
        card: SessionCard?,
        issueId: String?,
        identifier: String?
    ) {
        self.id = id
        self.title = title
        self.text = text
        self.state = state
        self.card = card
        self.issueId = issueId
        self.identifier = identifier
    }
}

/// The composer below a chat: THE session composer box.
public struct ChatComposer: Equatable, Sendable {
    /// `sessions.send({sessionId})` target (the root).
    public let sessionId: String
    public let placeholder: String

    public init(sessionId: String, placeholder: String) {
        self.sessionId = sessionId
        self.placeholder = placeholder
    }
}

public struct SessionChatView: Equatable, Sendable {
    public let rootId: String
    public let title: String
    /// `!root.shared` (#EDE-98: no glyph of its own; the title's glyphs
    /// are `Chats.chatMarks`).
    public let isPrivate: Bool
    /// The focused session (nil = the chat itself).
    public let focusId: String?
    public let tabs: [ChatTab]
    public let rows: [SessionChatRow]
    public let composer: ChatComposer
    public let live: Bool
    /// EXP-1323: the live tail (Tasks card + status line) reads this
    /// session's relay state; nil once the root ended.
    public let liveSessionId: String?
    public let busy: Bool
    public let needsYou: Bool
    /// NEW-6 (N-1): a chat with ONE session (the root alone) shows that
    /// session's raw work as the main thing: its id, and no Conversation
    /// tab. Nil once a second session exists.
    public let mainSessionId: String?
    /// S-3: who started the viewed session (the focus, else the root): its
    /// parent, else the agent conversation that started the root;
    /// `reported` once the viewed session ended. Nil = a person started it.
    public let origin: SessionXref?

    public init(
        rootId: String,
        title: String,
        isPrivate: Bool,
        focusId: String?,
        tabs: [ChatTab],
        rows: [SessionChatRow],
        composer: ChatComposer,
        live: Bool,
        liveSessionId: String? = nil,
        busy: Bool,
        needsYou: Bool,
        mainSessionId: String? = nil,
        origin: SessionXref? = nil
    ) {
        self.liveSessionId = liveSessionId
        self.mainSessionId = mainSessionId
        self.origin = origin
        self.rootId = rootId
        self.title = title
        self.isPrivate = isPrivate
        self.focusId = focusId
        self.tabs = tabs
        self.rows = rows
        self.composer = composer
        self.live = live
        self.busy = busy
        self.needsYou = needsYou
    }
}

public struct ChatsListRow: Equatable, Sendable, Identifiable {
    public let sessionId: String
    public let teamId: String
    /// EXP-1323: 0 = the chat (opens the chat), >0 = a nested child
    /// (opens that session); `parentId` nil on a root.
    public let depth: Int
    public let parentId: String?
    public let rootId: String
    public let title: String
    public let busy: Bool
    public let needsYou: Bool
    /// The tree's newest `updatedAt` (wire text).
    public let activityAt: String
    /// EXP-1316: the ROOT's device (the row's trailing device glyph,
    /// resolved against the synced devices rows); nil = none.
    public let deviceId: String?
    /// EXP-1323: bold title (the tree's newest agent message is newer than
    /// the viewer's read of the root).
    public let unread: Bool
    /// #FEED-263: `SessionTree.treeWall` (set only when nothing asks and a
    /// wall holds; the `wall` word names it); nil = none.
    public let wall: TreeWall?

    public var id: String { sessionId }

    public init(
        sessionId: String,
        teamId: String,
        depth: Int = 0,
        parentId: String? = nil,
        rootId: String? = nil,
        title: String,
        busy: Bool,
        needsYou: Bool,
        unread: Bool = false,
        activityAt: String,
        deviceId: String? = nil,
        wall: TreeWall? = nil
    ) {
        self.deviceId = deviceId
        self.wall = wall
        self.depth = depth
        self.parentId = parentId
        self.rootId = rootId ?? sessionId
        self.unread = unread
        self.sessionId = sessionId
        self.teamId = teamId
        self.title = title
        self.busy = busy
        self.needsYou = needsYou
        self.activityAt = activityAt
    }
}

/// #FEED-263 (web `TreeWall`): the wall a chat row names: its kind and the
/// walled session's device (the word's `{device}`).
public struct TreeWall: Equatable, Sendable {
    public let sessionId: String
    public let kind: String
    public let deviceId: String?

    public init(sessionId: String, kind: String, deviceId: String?) {
        self.sessionId = sessionId
        self.kind = kind
        self.deviceId = deviceId
    }
}

public struct ChatsListGroup: Equatable, Sendable, Identifiable {
    public enum Key: String, Equatable, Sendable, CaseIterable {
        case needsYou = "needs_you"
        case running
        case recent

        /// Fixture `copy.groups`.
        public var title: String {
            switch self {
            case .needsYou: "Needs you"
            case .running: "Working"
            case .recent: "Recent"
            }
        }
    }

    public let key: Key
    public let title: String
    public let rows: [ChatsListRow]

    public var id: String { key.rawValue }

    public init(key: Key, title: String, rows: [ChatsListRow]) {
        self.key = key
        self.title = title
        self.rows = rows
    }
}

/// EXP-1309: a Chats row's ONE quiet trailing word (web
/// `CHAT_ROW_WORDS`); `SessionTree.chatRowWord` picks it.
public enum ChatRowWord: String, Equatable, Sendable, CaseIterable {
    case stack
    case readyToMerge
    case merged
    case question
    /// #FEED-263: the row's wall (`SessionTree.chatRowWordText` names it).
    case wall
    /// An agent row waiting on a person.
    case needsInput
    /// #NEW-49: an idle root that waits on something (its `sessionWaiting`).
    case waiting

    /// EXP-1339: `merged` has no text (it only turns the lead violet).
    /// #NEW-49: `waiting` is a template (`{labels}`): draw it through
    /// `SessionTree.chatRowWordText`.
    public var text: String? {
        switch self {
        case .readyToMerge: "ready to merge"
        case .stack: "stack"
        case .merged: nil
        case .wall: nil
        case .question: "question"
        case .needsInput: "needs input"
        case .waiting: "waiting on {labels}"
        }
    }
}

/// A pull request as far as the stack test reads it.
public struct StackPr: Equatable, Sendable {
    public let id: String
    public let state: String
    public let basePullRequestId: String?

    public init(id: String, state: String, basePullRequestId: String?) {
        self.id = id
        self.state = state
        self.basePullRequestId = basePullRequestId
    }

    public init(_ pr: PullRequestEntity) {
        self.init(id: pr.id, state: pr.state, basePullRequestId: pr.basePullRequestId)
    }
}

/// NEW-2: an `agents` definition row as the Agents band needs it.
public struct AgentLike: Equatable, Sendable, Identifiable {
    public let id: String
    public let teamId: String
    public let name: String
    public let icon: String?
    public let color: String?
    public let sortOrder: Double
    /// S-3: contract `agentRole` (nil/absent = `agent`).
    public let role: String?
    /// S-3: who owns it (an Assistant shows to its owner only).
    public let ownerId: String?
    /// #EXP-1990: `agents.group_chat_id`.
    public let groupChatId: String?

    public init(
        id: String, teamId: String, name: String, icon: String?, color: String?, sortOrder: Double,
        role: String? = nil, ownerId: String? = nil, groupChatId: String? = nil
    ) {
        self.id = id
        self.teamId = teamId
        self.name = name
        self.icon = icon
        self.color = color
        self.sortOrder = sortOrder
        self.role = role
        self.ownerId = ownerId
        self.groupChatId = groupChatId
    }

    public init(_ agent: AgentDefinitionEntity) {
        self.init(
            id: agent.id, teamId: agent.teamId, name: agent.name,
            icon: agent.icon, color: agent.color, sortOrder: agent.sortOrder,
            role: agent.role, ownerId: agent.ownerId, groupChatId: agent.groupChatId
        )
    }

    /// S-3: `agents.role = assistant`.
    public var isAssistant: Bool { role == DomainContract.agentRoleAssistant }
}

/// One row of the Agents band (icon + color like a board row): an agent
/// DEFINITION (NEW-2); opening it opens the viewer's conversation with it.
public struct AgentRow: Equatable, Sendable, Identifiable {
    public let agentId: String
    public let teamId: String
    public let name: String
    /// Icon NAME (contract `boardIconValues`).
    public let icon: String
    /// `#rrggbb`.
    public let color: String
    public let busy: Bool
    public let needsYou: Bool
    /// S-3: the viewer's own Assistant (agents.role assistant): the brand
    /// mark instead of icon/color, always first.
    public let assistant: Bool
    /// #EXP-1990 (agent-settings.json `groupChat`): a team agent's group chat
    /// root; nil while it has none.
    public let groupChatId: String?

    public var id: String { agentId }

    public init(
        agentId: String,
        teamId: String,
        name: String,
        icon: String,
        color: String,
        busy: Bool,
        needsYou: Bool,
        assistant: Bool = false,
        groupChatId: String? = nil
    ) {
        self.groupChatId = groupChatId
        self.agentId = agentId
        self.teamId = teamId
        self.name = name
        self.icon = icon
        self.color = color
        self.busy = busy
        self.needsYou = needsYou
        self.assistant = assistant
    }
}

// MARK: - The rules

public enum SessionTree {
    /// fixtures/session-card.json `copy` + `testIds`.
    public enum CardCopy {
        public static let testId = "session-card"
        /// NEW-1: `copy.blockedKinds` — the needs-you word per `blocked.kind`
        /// (an unknown kind reads `SessionState.needsYou.word`).
        public static let blockedKinds: [String: String] = [
            "rate_limit": "Usage limit",
            "unclaimed": "Not picked up",
            "stuck": "Stuck",
            // EXP-1536: a failed start reads as failed, never Idle.
            "start_failed": "Couldn't start",
            // #EXP-1703: a device that stays away.
            "device_offline": "Device offline",
        ]
        /// S-3: `bannerIcons` / `bannerLabels` / `banner` per banner id.
        public static let bannerIcons: [String: String] = [
            "background": "trace-background",
            "queued": "ui-clock",
            "offline": "ui-device-offline",
        ]
        public static let bannerLabels: [String: String] = [
            "background": "Background task",
            "queued": "Queued",
            "offline": "Device offline",
        ]
        public static let banner: [String: String] = [
            "background": "The turn is over; background tasks still run on its device.",
            "queued": "Waiting for its device to pick it up. It starts by itself once the device is online.",
            "offline": "{device} is offline. This session continues when it's back.",
        ]
        /// #EXP-1703: `bannerActions` + `bannerDevice` (an unknown device's name).
        public static let bannerActions: [String: String] = [
            "offline": "Move",
        ]
        public static let bannerDevice = "Its device"
        /// #NEW-49: an idle card's word while it waits (`{labels}` =
        /// `sessionWaiting`), its `+N` tail and how many labels show.
        public static let waiting = "Waiting on {labels}"
        public static let waitingMore = " +{count}"
        public static let waitingMax = 3
    }

    /// #EXP-1943: fixtures/session-card.json `call` (a call in the chat).
    public enum CallCopy {
        public static let icon = "voice-call"
        public static let tone = "foreground"
        public static let running = "In a call · {timer}"
        public static let ended = "Call ended after {duration}"
        public static let seconds = "{count} sec"
        public static let minutes = "{count} min"
        public static let hours = "{hours} h {minutes} min"
        public static let viewTitle = "Call · {duration}"
        public static let viewRunning = "Call · {timer}"
        public static let subtitle = "{when} · {agent}"
        public static let when = "{day} {start} – {end}"
        public static let whenRunning = "{day} {start}"
        public static let today = "Today"
        public static let summary = "Summary"
        /// The server's lines in a call session (etalk `callSession`
        /// request / resumeText / endedText), ONE {placeholder} each.
        public static let prompts: [(key: String, template: String)] = [
            ("request", "The person is calling you and the phone is ringing. Answer with ONE short opening line in your own words that fits where the chat stands, in {language}, then wait for them to speak."),
            ("resume", "The person called back. Open again with ONE short line in {language}, then wait."),
            ("ended", "The call ended after {minutes}. Reply with the call's summary for the main chat, nothing else: what was said and decided, what you did, and what you handed to the chat. Plain sentences, no greeting."),
        ]
    }

    /// fixtures/session-chat.json `copy` + `testIds` (titles: `SessionTitle`).
    public enum ChatCopy {
        public static let untitled = "Untitled"
        public static let placeholder = "Type / for commands"
        public static let conversation = "Conversation"
        public static let guide = "Guide"
        /// `{issue}` = the identifier, `{pr}` = `#<number>`, `{session}` =
        /// the named session's card name (NEW-1).
        public static let events: [String: String] = [
            "issue_linked": "Linked {issue}",
            "issue_filed": "Filed {issue}",
            "issue_unlinked": "Unlinked {issue}",
            "pr_opened": "Opened PR {pr}",
            "pr_merged": "Merged PR {pr}",
            "pr_closed": "Closed PR {pr}",
            "session_ended": "Session ended",
            "session_claimed": "{session} started",
            "session_blocked": "{session} hit a usage limit",
            "session_unclaimed": "{session} was not picked up",
            "session_stuck": "{session} shows no sign of life",
            // NEW-2: an agent's trigger fired ({name} = the event name, else
            // the schedule's cron).
            "trigger_fired": "Trigger fired: {name}",
            // EXP-1391: a refused merge the server posted into the root.
            "pr_merge_refused": "Merge of PR {pr} refused",
            "pr_checks": "CI on PR {pr}",
            // EXP-1709: the merge train's line (#EXP-1710 renders it by mergeOutcome).
            "pr_merge": "Auto-merge of PR {pr}",
            // #EXP-1772: a schedule's firing (no name) as the marker.
            "trigger_schedule": "Schedule",
            // #NEW-49: a fired watch reads its own body.
            "watch_fired": "{body}",
        ]
        /// S-3: the lead of a `SessionXref` header, per kind.
        public static let xref: [String: String] = [
            "message": "Message from",
            "report": "Report from",
            "started": "Started by",
            "reported": "Reported to",
        ]
        public static let xrefTestId = "chat-xref"
        public static let tabsTestId = "chat-tabs"
        public static let conversationTestId = "chat-conversation"
        public static let composerTestId = "chat-composer"
        /// EXP-1306: the Guide's stack band.
        public static let stack = "Stack"
        public static let guideStackTestId = "chat-guide-stack"
        public static let guideMergeTestId = "chat-guide-merge"
        /// EXP-1307: the header's `…` (merge-train `mergeMenuEntries`).
        public static let guideMenuTestId = "chat-guide-menu"
        /// EXP-1323: `copy.report`, `{session}` = the card name.
        public static let report = "Report from {session}"
    }

    /// EXP-1323: fixtures/session-chat.json `copy.suggestions`.
    public enum SuggestionsCopy {
        public static let one = "1 suggested task"
        /// `{count}`.
        public static let many = "{count} suggested tasks"
        public static let started = "{count} started"
        public static let startAll = "Start all"
        public static let start = "Start"
        public static let here = "Do it here"
        public static let options = "Options"
        public static let startOn = "Start on…"
        public static let startWith = "Start with…"
        public static let file = "File as issue"
        public static let dismiss = "Dismiss"
        public static let sentHere = "Sent here"
        /// `{issue}`.
        public static let filed = "Filed {issue}"
    }

    /// EXP-1211: fixtures/session-chat.json `copy.replies` + `testIds.replies`.
    public enum RepliesCopy {
        public static let label = "Quick replies"
        public static let dismiss = "Dismiss quick replies"
        public static let testId = "chat-replies"
    }

    /// fixtures/chat-list.json `copy` + `agentDefaults` + `testIds`
    /// (group titles = `ChatsListGroup.Key.title`, words =
    /// `ChatRowWord.text`).
    public enum ListCopy {
        public static let title = "Chats"
        /// The rail's one band (web + IDE).
        public static let rail = "Active"
        public static let agents = "Agents"
        public static let empty = "No sessions yet"
        public static let agentDefaultIcon = "bot"
        public static let agentDefaultColor = "#6366f1"
        public static let listTestId = "chats-list"
        public static let rowTestId = "chats-row"
        public static let agentRowTestId = "agents-row"
    }

    /// The work card's elapsed ladder: `37s`, `2m 04s`, `1h 03m`.
    public static func formatElapsed(ms durationMs: Double) -> String {
        let total = max(0, Int((durationMs / 1000).rounded(.down)))
        let hours = total / 3600
        let minutes = (total % 3600) / 60
        let seconds = total % 60
        func pad(_ value: Int) -> String { value < 10 ? "0\(value)" : "\(value)" }
        if hours > 0 { return "\(hours)h \(pad(minutes))m" }
        if minutes > 0 { return "\(minutes)m \(pad(seconds))s" }
        return "\(seconds)s"
    }

    /// S-3: one of the four display states per session.
    public static func sessionState(_ session: TreeSession) -> SessionState {
        if session.status == "ended" { return .done }
        if session.needsInput { return .needsYou }
        if session.status == "queued" || session.busy { return .working }
        return .idle
    }

    /// S-3: a NESTED session (a child row, a strip chip) shows while it works
    /// or needs you, or while its last activity (done: endedAt, else
    /// updatedAt) is within `ListRules.recentChildMinutes` of `now` (nil =
    /// never).
    public static func visibleChild(_ session: TreeSession, now: Date?) -> Bool {
        let state = sessionState(session)
        if state == .working || state == .needsYou { return true }
        guard let now else { return false }
        let last = state == .done ? (ms(session.endedAt) ?? ms(session.updatedAt)) : ms(session.updatedAt)
        guard let last else { return false }
        return ms(now) - last <= ListRules.recentChildMinutes * 60 * 1000
    }

    /// S-3: the ids of a tree's sessions that show nested: `visibleChild` or
    /// an ancestor of one (a working grandchild keeps its idle parent).
    public static func visibleTree(_ tree: [TreeSession], now: Date?) -> Set<String> {
        var byId: [String: TreeSession] = [:]
        for session in tree where byId[session.id] == nil { byId[session.id] = session }
        var out = Set<String>()
        for session in tree where visibleChild(session, now: now) {
            var at: TreeSession? = session
            var seen = Set<String>()
            while let current = at, !seen.contains(current.id) {
                seen.insert(current.id)
                out.insert(current.id)
                at = current.parentId.flatMap { byId[$0] }
            }
        }
        return out
    }

    /// EXP-1312: a chat row's lead outside the Chats tab (Home's Running
    /// band) ×4: needs you beats working, else the bare mark
    /// (`chat-list.json` `markCases`).
    public static func chatRowMarkState(needsYou: Bool, busy: Bool) -> ChatRowMark {
        if needsYou { return .needsYou }
        if busy { return .working }
        return .waiting
    }

    /// NEW-41 ×4: the PR glyph a chat row leads with once
    /// `chatRowMarkState` is `.waiting`, off the ROOT's PR states (never the
    /// word, so a stacked open PR still leads emerald): any open → `.open`,
    /// else any merged → `.merged`, else none (`chat-list.json`
    /// `leadCases`).
    public enum ChatRowLeadPr: String { case open, merged }

    public static func chatRowLeadPr(prStates: [String]) -> ChatRowLeadPr? {
        if prStates.contains(DomainContract.prStateOpen) { return .open }
        if prStates.contains(DomainContract.prStateMerged) { return .merged }
        return nil
    }

    /// EXP-1316 / S-3: a session chip's lead = that session's display state.
    public static func sessionTabMarkState(_ session: TreeSession) -> SessionState {
        sessionState(session)
    }

    /// Sessions of one tree in creation order (ties by id).
    public static func treeOrder(_ sessions: [TreeSession]) -> [TreeSession] {
        sessions.sorted { a, b in
            let ma = ms(a.createdAt) ?? 0, mb = ms(b.createdAt) ?? 0
            if ma != mb { return ma < mb }
            return a.id < b.id
        }
    }

    /// THE session card. `title` = its `SessionTitle.title` (EXP-1341,
    /// fixtures/session-title.json; never `Session N`). S-3: elapsed only
    /// while working (not queued; startedAt → now) and once done (startedAt
    /// → endedAt, else updatedAt).
    /// #NEW-49: `waiting` = its `sessionWaiting`; an IDLE card reads
    /// "Waiting on …" (`CardCopy.waiting`).
    public static func sessionCard(_ session: TreeSession, title: String, now: Date, waiting: String? = nil) -> SessionCard {
        let state = sessionState(session)
        let start = ms(session.startedAt)
        let end: Double? =
            state == .done
            ? (ms(session.endedAt) ?? ms(session.updatedAt))
            : state == .working && session.status != "queued" ? ms(now) : nil
        var elapsed: String?
        if let start, let end { elapsed = formatElapsed(ms: end - start) }
        return SessionCard(
            sessionId: session.id,
            icon: state.icon,
            name: title,
            kindWord: state == .idle && !(waiting ?? "").isEmpty
                ? CardCopy.waiting.replacingOccurrences(of: "{labels}", with: waiting ?? "")
                : sessionKindWord(session, state: state),
            state: state,
            tone: state.tone,
            elapsed: elapsed,
            running: state == .working,
            testId: CardCopy.testId
        )
    }

    /// NEW-1: the card's state word; a session that needs you because of a
    /// flag names WHY (`CardCopy.blockedKinds[blocked.kind]`). Web
    /// `sessionKindWord`.
    public static func sessionKindWord(_ session: TreeSession, state: SessionState) -> String {
        if state == .needsYou, let kind = session.blocked?.kind, let word = CardCopy.blockedKinds[kind] {
            // #EXP-1703: `device_offline` names it only while the device is away.
            if kind == "device_offline", !(session.blocked?.resumeSince ?? "").isEmpty { return state.word }
            return word
        }
        return state.word
    }

    // MARK: #EXP-1943 (session-card.json `call`): a call in the chat

    /// A call session (a non-nil `voiceCall`).
    public static func isCallSession(_ session: TreeSession?) -> Bool {
        session?.voiceCall != nil
    }

    /// The call is running: not ended, its segment open.
    public static func callRunning(_ session: TreeSession) -> Bool {
        session.status != "ended" && session.voiceCall != nil && session.voiceCall?.endedAt == nil
    }

    /// The call's length so far: the ended segments + the running one.
    public static func callTotalMs(_ session: TreeSession, now: Date) -> Double {
        guard let call = session.voiceCall else { return 0 }
        if !callRunning(session) { return call.durationMs }
        guard let since = ms(call.segmentStartedAt) else { return call.durationMs }
        return call.durationMs + max(0, ms(now) - since)
    }

    /// The live timer: `02:14`, `1:02:14` past an hour (the call surface's).
    public static func callClock(_ durationMs: Double) -> String {
        let total = max(0, Int((durationMs / 1000).rounded(.down)))
        let hours = total / 3600
        let minutes = (total % 3600) / 60
        let seconds = total % 60
        func pad(_ value: Int) -> String { value < 10 ? "0\(value)" : "\(value)" }
        return hours > 0 ? "\(hours):\(pad(minutes)):\(pad(seconds))" : "\(pad(minutes)):\(pad(seconds))"
    }

    /// An ended call's length: `42 sec`, `4 min`, `1 h 5 min`.
    public static func callLength(_ durationMs: Double) -> String {
        let safe = max(0, durationMs)
        if safe < 60_000 {
            return CallCopy.seconds.replacingOccurrences(of: "{count}", with: String(Int((safe / 1000).rounded(.down))))
        }
        let minutes = max(1, Int((safe / 60_000).rounded()))
        if minutes < 60 { return CallCopy.minutes.replacingOccurrences(of: "{count}", with: String(minutes)) }
        return CallCopy.hours
            .replacingOccurrences(of: "{hours}", with: String(minutes / 60))
            .replacingOccurrences(of: "{minutes}", with: String(minutes % 60))
    }

    /// THE session card of a call session (`callCases`).
    public static func callCard(_ session: TreeSession, summary: String?, now: Date) -> SessionCard {
        let running = callRunning(session)
        let total = callTotalMs(session, now: now)
        let trimmed = summary?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return SessionCard(
            sessionId: session.id,
            icon: CallCopy.icon,
            name: running
                ? CallCopy.running.replacingOccurrences(of: "{timer}", with: callClock(total))
                : CallCopy.ended.replacingOccurrences(of: "{duration}", with: callLength(total)),
            kindWord: "",
            state: running ? .working : .done,
            tone: CallCopy.tone,
            elapsed: nil,
            running: false,
            testId: CardCopy.testId,
            isCall: true,
            caption: !running && !trimmed.isEmpty ? trimmed : nil
        )
    }

    /// Which of `CallCopy.prompts` (the server's lines in a call session) a
    /// body is, else nil: ONE {placeholder} each, matched by the text around it.
    public static func callPrompt(_ body: String) -> String? {
        let text = body.trimmingCharacters(in: .whitespacesAndNewlines)
        for (key, template) in CallCopy.prompts {
            guard let open = template.firstIndex(of: "{"),
                  let close = template[open...].firstIndex(of: "}") else { continue }
            let before = String(template[..<open])
            let after = String(template[template.index(after: close)...])
            if text.count > before.count + after.count, text.hasPrefix(before), text.hasSuffix(after) {
                return key
            }
        }
        return nil
    }

    /// The live feed (`feedCases`): the call session whose REPORT this
    /// device input relays (`Report from <name> (session <id>): …`), else nil.
    public static func feedCallSession(_ text: String, callIds: Set<String>) -> String? {
        guard let input = TranscriptGrouping.crossSessionInput(text), input.kind == .report,
              callIds.contains(input.sessionId) else { return nil }
        return input.sessionId
    }

    /// Local HH:mm of a wire timestamp at `utcOffsetMinutes`.
    private static func callHHmm(_ iso: String, utcOffsetMinutes: Int) -> String {
        let seconds: Double = (ms(iso) ?? 0) / 1000 + Double(utcOffsetMinutes * 60)
        let local = Int(seconds.rounded(.down))
        let ofDay = ((local % 86_400) + 86_400) % 86_400
        func pad(_ value: Int) -> String { value < 10 ? "0\(value)" : "\(value)" }
        return "\(pad(ofDay / 3600)):\(pad((ofDay % 3600) / 60))"
    }

    /// THE call view (`callViewCases`): the call session's own screen.
    /// `agentName` = the chat's agent; `messages` = the call session's own.
    public static func callView(
        session: TreeSession,
        messages: [TreeMessage],
        agentName: String,
        now: Date,
        utcOffsetMinutes: Int
    ) -> CallView {
        let running = callRunning(session)
        let total = callTotalMs(session, now: now)
        let call = session.voiceCall
        let startedAt = call?.startedAt ?? session.createdAt
        func localDay(_ value: Double) -> Int {
            let shifted: Double = (value + Double(utcOffsetMinutes) * 60_000) / 86_400_000
            return Int(shifted.rounded(.down))
        }
        let startMs: Double = ms(startedAt) ?? 0
        let nowMs: Double = ms(now)
        let day: String = localDay(startMs) >= localDay(nowMs)
            ? CallCopy.today
            : Chats.chatTimeLabel(atMs: startMs, nowMs: nowMs, utcOffsetMinutes: utcOffsetMinutes)
        let start: String = callHHmm(startedAt, utcOffsetMinutes: utcOffsetMinutes)
        let when: String
        if !running, let endedAt = call?.endedAt {
            let end: String = callHHmm(endedAt, utcOffsetMinutes: utcOffsetMinutes)
            when = CallCopy.when
                .replacingOccurrences(of: "{day}", with: day)
                .replacingOccurrences(of: "{start}", with: start)
                .replacingOccurrences(of: "{end}", with: end)
        } else {
            when = CallCopy.whenRunning
                .replacingOccurrences(of: "{day}", with: day)
                .replacingOccurrences(of: "{start}", with: start)
        }
        var createdMs: [String: Double] = [:]
        for message in messages where message.sessionId == session.id {
            let at: Double = ms(message.createdAt) ?? 0
            createdMs[message.id] = at
        }
        let own: [TreeMessage] = messages
            .filter { $0.sessionId == session.id }
            .sorted { (a: TreeMessage, b: TreeMessage) -> Bool in
                let ma = createdMs[a.id] ?? 0, mb = createdMs[b.id] ?? 0
                if ma != mb { return ma < mb }
                return a.id < b.id
            }
        var rows: [SessionChatRow] = []
        var summary: String?
        var afterEnded = false
        for message in own {
            if message.card != nil { continue }
            if let by = message.authorSessionId, !by.isEmpty, by != session.id { continue }
            guard message.authorKind == "user" || message.authorKind == "agent" else { continue }
            let author = message.authorKind
            if author == "user", message.locked == nil, let prompt = callPrompt(message.body) {
                afterEnded = prompt == "ended"
                continue
            }
            if author == "agent", afterEnded {
                afterEnded = false
                if message.locked == nil, !TranscriptGrouping.isBlankText(message.body) {
                    summary = message.body.trimmingCharacters(in: .whitespacesAndNewlines)
                }
                continue
            }
            if let reason = message.locked {
                rows.append(.locked(id: message.id, reason: reason, author: author))
                continue
            }
            let body = messageRowBody(message.body, message.attachmentIds)
            if TranscriptGrouping.isBlankText(body) { continue }
            rows.append(.message(
                id: message.id, author: author, authorId: message.authorId, body: body,
                queued: false, authorSessionId: message.authorSessionId, xref: nil
            ))
        }
        return CallView(
            sessionId: session.id,
            title: running
                ? CallCopy.viewRunning.replacingOccurrences(of: "{timer}", with: callClock(total))
                : CallCopy.viewTitle.replacingOccurrences(of: "{duration}", with: callLength(total)),
            subtitle: CallCopy.subtitle
                .replacingOccurrences(of: "{when}", with: when)
                .replacingOccurrences(of: "{agent}", with: agentName),
            running: running,
            summary: summary,
            summaryLabel: CallCopy.summary,
            rows: rows
        )
    }

    /// #NEW-49 (session-card.json `waitingCases`): what an IDLE session
    /// waits on, as one label list: its live children's names (tree order),
    /// then its watches' labels (a watched session that is also a listed
    /// child once), each trimmed label once, the first `waitingMax` shown
    /// and ` +N` for the rest. nil = nothing. Web `sessionWaiting`.
    public static func sessionWaiting(
        watching: [SessionWatching],
        children: [(id: String, name: String)] = []
    ) -> String? {
        let childIds = Set(children.map { $0.id })
        var labels: [String] = children.map { $0.name }
        for watch in watching {
            if watch.kind == "session", let subjectId = watch.subjectId, !subjectId.isEmpty,
               childIds.contains(subjectId) {
                continue
            }
            labels.append(watch.label)
        }
        var unique: [String] = []
        for label in labels {
            let trimmed = label.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty && !unique.contains(trimmed) { unique.append(trimmed) }
        }
        if unique.isEmpty { return nil }
        let shown = Array(unique.prefix(CardCopy.waitingMax))
        let more = unique.count - shown.count
        let tail = more > 0 ? CardCopy.waitingMore.replacingOccurrences(of: "{count}", with: String(more)) : ""
        return shown.joined(separator: ", ") + tail
    }

    /// #NEW-49: `sessionWaiting` of one synced session: its non-ended
    /// CHILD sessions (direct children of `session` among `sessions`, tree
    /// order) named by `name` (the title their card shows), then its own
    /// watches.
    public static func sessionWaiting(
        _ session: TreeSession,
        sessions: [TreeSession],
        name: (TreeSession) -> String
    ) -> String? {
        let children = treeOrder(sessions.filter {
            $0.parentId == session.id && $0.id != session.id && $0.status != "ended"
        })
        if children.isEmpty && session.watching.isEmpty { return nil }
        return sessionWaiting(
            watching: session.watching,
            children: children.map { (id: $0.id, name: name($0)) }
        )
    }

    /// #EXP-1703: on a person because its device stayed away (#EXP-1675): it
    /// needs you, its flag is `device_offline` and its device never came
    /// back. Web `sessionOffline`.
    public static func sessionOffline(_ session: TreeSession) -> Bool {
        session.status != "ended" && session.needsInput
            && session.blocked?.kind == "device_offline"
            && (session.blocked?.resumeSince ?? "").isEmpty
    }

    /// #FEED-263 (chat-list.json `copy.walls`): the walls a row names by
    /// `blocked.kind` (`{device}` = the walled session's device name, else
    /// `wallDevice`).
    public static let walls: [String: String] = [
        "device_offline": "{device} offline",
        "unclaimed": "not picked up",
        "start_failed": "couldn't start",
        "rate_limit": "usage limit",
        "stuck": "stuck",
    ]
    public static let wallDevice = "device"

    /// #FEED-263 (web `sessionWall`): the WALL a live session sits behind
    /// that no answer in the chat can lift: `needsInput` set and its
    /// `blocked.kind` a key of `walls` (`device_offline` only while its
    /// device stays away). nil otherwise.
    public static func sessionWall(_ session: TreeSession) -> String? {
        wall(status: session.status, needsInput: session.needsInput,
             kind: session.blocked?.kind, resumed: !(session.blocked?.resumeSince ?? "").isEmpty)
    }

    /// `sessionWall` over plain fields (the chat header's status inputs).
    public static func wall(status: String, needsInput: Bool, kind: String?, resumed: Bool) -> String? {
        guard status != "ended", needsInput, let kind, !kind.isEmpty, walls[kind] != nil else { return nil }
        if kind == "device_offline", resumed { return nil }
        return kind
    }

    /// #FEED-263 (web `sessionAsks`): a live session ASKS a person (needs
    /// input ×4): `needsInput` set and no wall (`sessionWall`).
    public static func sessionAsks(_ session: TreeSession) -> Bool {
        session.status != "ended" && session.needsInput && sessionWall(session) == nil
    }

    /// #FEED-263 (web `chatWallText`, `wordTextCases`): a wall's words; nil
    /// = no wall of that kind.
    public static func chatWallText(_ kind: String, device: String? = nil) -> String? {
        guard let text = walls[kind] else { return nil }
        let name = device?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return text.replacingOccurrences(of: "{device}", with: name.isEmpty ? wallDevice : name)
    }

    /// EXP-1374: the Dock card of a background session and (#EXP-1405) of a
    /// queued one waiting for its device (a dock.json `banner` source;
    /// session-card.json `bannerCases`), nil otherwise. S-3: an interruption
    /// has no card. Web `sessionBanner`.
    public static func sessionBanner(_ session: TreeSession, deviceName: String? = nil) -> SessionBanner? {
        // #EXP-1703: a device that stayed away names itself, with Move.
        if sessionOffline(session) {
            let id = "offline"
            let device = (deviceName ?? "").isEmpty ? CardCopy.bannerDevice : deviceName ?? ""
            return SessionBanner(
                id: id,
                icon: CardCopy.bannerIcons[id] ?? "",
                label: CardCopy.bannerLabels[id] ?? "",
                text: (CardCopy.banner[id] ?? "").replacingOccurrences(of: "{device}", with: device),
                tone: "warning",
                action: CardCopy.bannerActions[id]
            )
        }
        if session.status == "ended" || session.needsInput { return nil }
        let id: String
        if session.status == "queued" {
            id = "queued"
        } else if session.busy && session.background {
            id = "background"
        } else {
            return nil
        }
        return SessionBanner(
            id: id,
            icon: CardCopy.bannerIcons[id] ?? "",
            label: CardCopy.bannerLabels[id] ?? "",
            text: CardCopy.banner[id] ?? "",
            tone: "muted",
            action: nil
        )
    }

    /// THE display title of one tree session off the tree rows
    /// (`SessionTitle.title`).
    public static func sessionTitle(
        _ session: TreeSession,
        sessionIssues: [TreeSessionIssue],
        issues: [TreeIssue],
        messages: [TreeMessage]
    ) -> String {
        SessionTitle.title(session, sessionIssues: sessionIssues, issues: issues, messages: messages)
    }

    /// The chat screen: the header tabs, the root's conversation as rows
    /// (its messages + its children's question/plan cards, oldest first; no
    /// root card, EXP-1334) and the composer target (the root). `focus` = the
    /// open session (echoed as `focusId`; it no longer changes the chips).
    public static func buildSessionChat(
        root: TreeSession,
        sessions: [TreeSession],
        sessionIssues: [TreeSessionIssue],
        issues: [TreeIssue],
        messages: [TreeMessage],
        pullRequests: [TreePullRequest],
        now: Date,
        focus: String? = nil,
        titles givenTitles: [String: String]? = nil
    ) -> SessionChatView {
        var tree = treeOrder(sessions.filter { $0.rootId == root.id || $0.id == root.id })
        if !tree.contains(where: { $0.id == root.id }) { tree.insert(root, at: 0) }
        var byId: [String: TreeSession] = [:]
        for session in sessions { byId[session.id] = session }
        byId[root.id] = root
        // #EXP-1380 (TS `buildSessionChat(…, { titles })`): a windowed chat
        // passes the titles it derived off the tree's digests (a first
        // prompt older than the loaded messages still names its session).
        let titles = givenTitles
            ?? SessionTitle.titles(Array(byId.values), sessionIssues: sessionIssues, issues: issues, messages: messages)
        // S-3: a link to another session = its name + its agent's mark; an
        // unsynced session (the viewer may not see it) never links.
        func agentOf(_ session: TreeSession) -> String? {
            let top = byId[session.rootId] ?? session
            return session.agentId ?? top.agentId ?? top.startedByAgentId
        }
        func xref(_ kind: SessionXref.Kind, _ id: String?) -> SessionXref? {
            guard let id, !id.isEmpty, let target = byId[id] else { return nil }
            return SessionXref(
                kind: kind, sessionId: target.id,
                name: sessionCard(target, title: titles[target.id] ?? "", now: now).name,
                agentId: agentOf(target)
            )
        }
        let linked = treeIssues(tree, sessionIssues: sessionIssues, issues: issues)
        var issueMap: [String: TreeIssue] = [:]
        for issue in issues { issueMap[issue.id] = issue }
        var prMap: [String: TreePullRequest] = [:]
        for pr in pullRequests { prMap[pr.id] = pr }
        // #EXP-1380: each timestamp parses ONCE per build (the comparators
        // parsed two per comparison: ~60k parses on a 1500-message chat).
        var createdMs: [String: Double] = [:]
        createdMs.reserveCapacity(messages.count)
        for message in messages { createdMs[message.id] = ms(message.createdAt) ?? 0 }
        func chronological(_ a: TreeMessage, _ b: TreeMessage) -> Bool {
            let ma = createdMs[a.id] ?? 0, mb = createdMs[b.id] ?? 0
            if ma != mb { return ma < mb }
            return a.id < b.id
        }
        let own = messages
            .filter { $0.sessionId == root.id }
            .sorted(by: chronological)
        let title = titles[root.id] ?? SessionTitle.Copy.untitled
        let focused = focus.flatMap { id in tree.first { $0.id == id } }
        // EXP-1334: the conversation IS the dispatcher (no chip of its own);
        // the chips = its DIRECT children, every deeper session folded under
        // its top-level ancestor (the chip's dropdown).
        func nameOf(_ session: TreeSession) -> String {
            sessionCard(session, title: titles[session.id] ?? "", now: now).name
        }
        let treeIds = Set(tree.map(\.id))
        // S-3: only the VISIBLE sessions get chips (`visibleTree`), the
        // focused one always; the rest stay reachable through their cards.
        let shown = visibleTree(tree.filter { $0.id != root.id }, now: now)
        let sessionTabs: [ChatTab] = foldForest(
            tree.filter { $0.id != root.id && (shown.contains($0.id) || $0.id == focused?.id) },
            id: \.id,
            foldParent: { session in
                guard let parent = session.parentId, parent != root.id, treeIds.contains(parent) else { return nil }
                return parent
            }
        ).map { top, nested in
            .session(
                sessionId: top.id,
                name: nameOf(top),
                markState: sessionTabMarkState(top),
                nested: nested.map {
                    ChatTabNestedSession(
                        sessionId: $0.item.id, name: nameOf($0.item),
                        markState: sessionTabMarkState($0.item), depth: $0.depth
                    )
                }
            )
        }
        let linkedIds = Set(linked.map(\.id))
        let issueTabs: [ChatTab] = foldForest(
            linked,
            id: \.id,
            foldParent: { issueFoldParent($0, linked: linkedIds, all: issueMap) }
        ).map { top, nested in
            .issue(
                issueId: top.id,
                identifier: top.identifier,
                nested: nested.map {
                    ChatTabNestedIssue(issueId: $0.item.id, identifier: $0.item.identifier, depth: $0.depth)
                }
            )
        }

        // EXP-1334: no root card; a CHILD's own question / plan card surfaces
        // in the Conversation (answered here, straight back to that child).
        let asks = messages.filter { message in
            guard message.sessionId != root.id, treeIds.contains(message.sessionId),
                  let kind = message.card?.kind else { return false }
            return kind == "question" || kind == "plan"
        }
        let conversation = asks.isEmpty ? own : (own + asks).sorted(by: chronological)
        // #EXP-1943 (session-card.json `call`): a call's reports fold into
        // its ONE card as the caption (the newest summary); they draw no row.
        func callOf(_ card: TreeMessageCard?) -> TreeSession? {
            guard let id = card?.sessionId, let target = byId[id], isCallSession(target) else { return nil }
            return target
        }
        var callSummaries: [String: String] = [:]
        for message in conversation where message.card?.kind == "report" {
            guard let call = callOf(message.card) else { continue }
            let given = message.card?.summary ?? ""
            let summary = !given.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? given
                : message.locked != nil ? "" : message.body
            if !summary.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { callSummaries[call.id] = summary }
        }
        func cardOf(_ target: TreeSession) -> SessionCard {
            isCallSession(target)
                ? callCard(target, summary: callSummaries[target.id], now: now)
                : sessionCard(target, title: titles[target.id] ?? "", now: now)
        }
        var rows: [SessionChatRow] = []
        var messagesById: [String: TreeMessage] = [:]
        for message in messages { messagesById[message.id] = message }
        var escalated = Set<String>()
        var fires = Set<String>()
        for message in conversation {
            if let reason = message.locked {
                // #EXP-1943: a call's locked report is folded into its card too.
                if message.card?.kind == "report" || message.card?.kind == "event", callOf(message.card) != nil { continue }
                let author = message.authorKind == "user" || message.authorKind == "agent" ? message.authorKind : "system"
                rows.append(.locked(id: message.id, reason: reason, author: author))
                continue
            }
            guard let card = message.card else {
                let author = message.authorKind == "user" || message.authorKind == "agent"
                    ? message.authorKind
                    : "system"
                let body = messageRowBody(message.body, message.attachmentIds)
                // #FEED-256 (transcript-grouping.json `blank`): a blank body (a lone U+200B) draws nothing.
                if TranscriptGrouping.isBlankText(body) { continue }
                if author == "user", let divider = Chats.commandDivider(message.body) {
                    rows.append(.divider(id: message.id, kind: divider, at: message.createdAt))
                    continue
                }
                rows.append(.message(
                    id: message.id,
                    author: author,
                    authorId: message.authorId,
                    body: body,
                    queued: author == "user" && message.consumedAt == nil,
                    authorSessionId: message.authorSessionId,
                    xref: message.authorSessionId.flatMap { $0.isEmpty || $0 == root.id ? nil : xref(.message, $0) }
                ))
                continue
            }
            switch card.kind {
            case "session", "thread_started":
                guard let targetId = card.sessionId, let target = byId[targetId] else { break }
                rows.append(.session(id: message.id, card: cardOf(target)))
            case "question", "plan":
                if let row = SessionChatRow.askCard(message) { rows.append(row) }
            case "subagent":
                rows.append(.subagent(id: message.id, title: card.title ?? "", status: card.status ?? ""))
            case "picture":
                guard let attachmentId = card.attachmentId else { break }
                rows.append(.picture(
                    id: message.id,
                    attachmentId: attachmentId,
                    width: card.width,
                    height: card.height,
                    caption: card.caption
                ))
            case "report":
                guard let targetId = card.sessionId, let target = byId[targetId],
                      !isCallSession(target),
                      let link = xref(.report, target.id) else { break }
                rows.append(.report(
                    id: message.id,
                    sessionId: target.id,
                    text: ChatCopy.report.replacingOccurrences(
                        of: "{session}",
                        with: sessionCard(target, title: titles[target.id] ?? "", now: now).name
                    ),
                    summary: card.summary ?? message.body,
                    xref: link
                ))
            case "suggestions":
                if let row = suggestionsRow(message, card: card, byId: byId, titles: titles, issues: issueMap, now: now) {
                    rows.append(row)
                }
            case "event":
                // #EXP-1943: a line about a call session draws nothing (its card speaks).
                if callOf(card) != nil { break }
                // #EXP-1772: a firing draws nothing of its own; one the agent
                // answered is THE marker above that reply (`fires`, below).
                if card.event == DomainContract.messageEventKindTriggerFired {
                    let named = !(card.eventName ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    let text = named
                        ? eventText(card, issues: issueMap, pullRequests: prMap)
                        : ChatCopy.events["trigger_schedule"]
                    guard let text else { break }
                    fires.insert(message.id)
                    rows.append(.event(id: message.id, event: DomainContract.messageEventKindTriggerFired, text: text, sessionId: nil))
                    break
                }
                let text = eventText(
                    card, issues: issueMap, pullRequests: prMap,
                    sessionName: { id in
                        byId[id].map { sessionCard($0, title: titles[$0.id] ?? "", now: now).name }
                    },
                    body: message.body
                )
                if let text {
                    let about = card.sessionId.flatMap { byId[$0] == nil ? nil : $0 }
                    rows.append(.event(id: message.id, event: card.event ?? "", text: text, sessionId: about))
                }
            // NEW-1: a child's ask mirrored into its parent (`ask`): the
            // child's own card already surfaces in the Conversation, so the
            // mirror draws nothing here. #EXP-1399: a mirror from ANOTHER
            // tree (an agent's conversation watching a chat, `escalate`) =
            // the origin's session card + THE origin card, read from its
            // message (first mirror wins). EXP-1459: an origin this install
            // can't open draws the mirror's `sealedCard` (sealed to this tree).
            case "ask":
                guard let targetId = card.sessionId, let target = byId[targetId],
                      !treeIds.contains(target.id),
                      let originId = card.messageId, let synced = messagesById[originId],
                      case let origin = synced.opened(escalated: message.escalated),
                      origin.sessionId == target.id,
                      // #EXP-1399 review: only the origin session's own mirror draws it.
                      message.authorSessionId == target.id,
                      origin.card?.kind == "question" || origin.card?.kind == "plan",
                      !escalated.contains(origin.id),
                      let row = SessionChatRow.askCard(origin)
                else { break }
                escalated.insert(origin.id)
                rows.append(.session(
                    id: message.id,
                    card: sessionCard(target, title: titles[target.id] ?? "", now: now)
                ))
                rows.append(row)
            case "surface":
                if let row = SessionChatRow.surfaceCard(message) { rows.append(row) }
            default:
                break
            }
            // #EXP-2969: a card whose files don't open says so below it (a
            // question and a plan inside their card).
            if card.sealedFiles == .refused, card.kind != "question", card.kind != "plan" {
                rows.append(.message(
                    id: "\(message.id)#files", author: "agent", authorId: nil, body: SealedFileText.refused,
                    queued: false, authorSessionId: nil
                ))
            }
        }

        // #EXP-1772: a firing stays only right above the chat's own agent reply.
        if !fires.isEmpty {
            rows = rows.enumerated().filter { index, row in
                guard fires.contains(row.id) else { return true }
                guard index + 1 < rows.count,
                      case let .message(_, author, _, _, _, _, xref) = rows[index + 1] else { return false }
                return author == "agent" && xref == nil
            }.map(\.element)
        }

        let live = tree.filter { $0.status != "ended" }
        // NEW-6 (N-1): the root alone = the chat IS that session (the
        // Conversation tab opens its raw work, `mainSessionId`); NEW-46: the
        // tab itself is always in the strip.
        let single = tree.allSatisfy { $0.id == root.id }
        let viewed = focused ?? root
        let starter: String? = viewed.parentId ?? {
            guard viewed.id == root.id, let agent = root.startedByAgentId, !agent.isEmpty else { return nil }
            return (sessions + [root]).first {
                $0.agentId == agent && $0.id == $0.rootId && $0.userId == root.userId
            }?.id
        }()
        let origin = xref(viewed.status == "ended" ? .reported : .started, starter)
        return SessionChatView(
            rootId: root.id,
            title: title,
            isPrivate: !root.shared,
            focusId: focused?.id,
            // EXP-1686 (chats.json AGENT CHAT): an agent's chat is the conversation only.
            tabs: chatMode(agentId: root.agentId) == .bubbles
                ? [.conversation]
                : [.add, .conversation] + issueTabs + sessionTabs,
            rows: rows,
            composer: ChatComposer(sessionId: root.id, placeholder: ChatCopy.placeholder),
            live: !live.isEmpty,
            liveSessionId: root.status == "ended" ? nil : root.id,
            busy: live.contains { $0.busy },
            // #FEED-263: a wall is not needs input.
            needsYou: live.contains(where: sessionAsks),
            mainSessionId: single ? root.id : nil,
            origin: origin
        )
    }

    /// Depth-first walk of a forest given each node's FOLD parent (nil = a
    /// top-level node), children in the given order.
    static func foldForest<T>(
        _ items: [T],
        id: (T) -> String,
        foldParent: (T) -> String?
    ) -> [(top: T, nested: [(item: T, depth: Int)])] {
        var children: [String: [T]] = [:]
        var tops: [T] = []
        for item in items {
            if let parent = foldParent(item) {
                children[parent, default: []].append(item)
            } else {
                tops.append(item)
            }
        }
        var seen: Set<String> = []
        func fold(_ top: T) -> (top: T, nested: [(item: T, depth: Int)]) {
            var nested: [(item: T, depth: Int)] = []
            seen.insert(id(top))
            func walk(_ parentId: String, _ depth: Int) {
                for child in children[parentId] ?? [] {
                    let childId = id(child)
                    if seen.contains(childId) { continue }
                    seen.insert(childId)
                    nested.append((child, depth))
                    walk(childId, depth + 1)
                }
            }
            walk(id(top), 1)
            return (top, nested)
        }
        var out = tops.map(fold)
        // A fold-parent cycle (a <-> b) reaches no top: its first unreached
        // item (input order) becomes a top-level chip.
        for item in items where !seen.contains(id(item)) { out.append(fold(item)) }
        return out
    }

    /// EXP-1334: a linked issue's fold parent = its nearest LINKED ancestor
    /// (an unlinked parent is skipped; a cycle or none = top-level).
    static func issueFoldParent(
        _ issue: TreeIssue,
        linked: Set<String>,
        all: [String: TreeIssue]
    ) -> String? {
        var seen: Set<String> = [issue.id]
        var parent = issue.parentId
        while let current = parent, !seen.contains(current) {
            if linked.contains(current) { return current }
            seen.insert(current)
            parent = all[current]?.parentId
        }
        return nil
    }

    private static func suggestionsRow(
        _ message: TreeMessage,
        card: TreeMessageCard,
        byId: [String: TreeSession],
        titles: [String: String],
        issues: [String: TreeIssue],
        now: Date
    ) -> SessionChatRow? {
        guard let raw = card.items else { return nil }
        let items: [SuggestionRow] = raw.filter { !$0.dismissed }.map { item in
            let target = item.sessionId.flatMap { byId[$0] }
            let state: SuggestionRow.State = item.sessionId != nil
                ? .started
                : item.here ? .here : item.issueId != nil ? .filed : .open
            return SuggestionRow(
                id: item.id,
                title: item.title,
                text: item.text,
                state: state,
                card: target.map { sessionCard($0, title: titles[$0.id] ?? "", now: now) },
                issueId: item.issueId,
                identifier: item.issueId.flatMap { issues[$0]?.identifier }
            )
        }
        guard !items.isEmpty else { return nil }
        let started = items.filter { $0.state == .started }.count
        let count = items.count == 1
            ? SuggestionsCopy.one
            : SuggestionsCopy.many.replacingOccurrences(of: "{count}", with: String(items.count))
        return .suggestions(
            id: message.id,
            sessionId: message.sessionId,
            header: started > 0
                ? "\(count) · \(SuggestionsCopy.started.replacingOccurrences(of: "{count}", with: String(started)))"
                : count,
            startAll: items.filter { $0.state == .open }.count > 1,
            items: items
        )
    }

    /// The Chats list: the roots of kind `chat` in scope (`teamId` = the
    /// ACTIVE team; nil = every team, phones band rows per team), grouped
    /// Needs you · Running · Recent, each by the tree's newest `updatedAt`
    /// desc. Empty groups are omitted.
    public static func partitionChats(
        sessions: [TreeSession],
        sessionIssues: [TreeSessionIssue],
        issues: [TreeIssue],
        messages: [TreeMessage],
        teamId: String?,
        reads: [TreeSessionRead] = [],
        now: String? = nil
    ) -> [ChatsListGroup] {
        // EXP-1323: unread = the root's own newest agent message (event cards
        // excluded) is newer than the viewer's read: `Chats.unreadCount` > 0.
        var readAt: [String: Double] = [:]
        for read in reads { readAt[read.sessionId] = ms(read.readAt) ?? 0 }
        var newestAgent: [String: Double] = [:]
        for message in messages where message.authorKind == "agent" && message.card?.kind != "event" {
            newestAgent[message.sessionId] = max(newestAgent[message.sessionId] ?? 0, ms(message.createdAt) ?? 0)
        }
        func unread(_ newest: Double?, _ sessionId: String) -> Bool {
            guard let newest else { return false }
            return newest > (readAt[sessionId] ?? -1)
        }
        let roots = sessions.filter {
            // NEW-2: an agent's conversation (a root with `agentId`) is no chat;
            // VAPP-110: neither is an app's editor session (`appId`).
            $0.parentId == nil && ($0.agentId ?? "").isEmpty && ($0.appId ?? "").isEmpty
                && (teamId == nil || $0.teamId == teamId)
        }
        var byRoot: [String: [TreeSession]] = [:]
        for session in sessions { byRoot[session.rootId, default: []].append(session) }
        // EXP-1358: the title lookups and every `updatedAt` parsed ONCE —
        // this ran per row (and per sort comparison) on the main actor.
        let titleIndex = SessionTitle.index(sessionIssues: sessionIssues, issues: issues, messages: messages)
        var updatedMs: [String: Double] = [:]
        for session in sessions { updatedMs[session.id] = ms(session.updatedAt) ?? 0 }
        var buckets: [ChatsListGroup.Key: [(row: ChatsListRow, activityMs: Double)]] = [:]
        for root in roots {
            let tree = byRoot[root.id] ?? [root]
            let live = tree.filter { $0.status != "ended" }
            // #FEED-263: needs you = something ASKS; a wall is named instead.
            let needsYou = live.contains(where: sessionAsks)
            let running = live.contains { $0.status == "queued" || $0.busy }
            var activity = root.updatedAt
            var activityMs = ms(root.updatedAt) ?? 0
            for session in tree where (updatedMs[session.id] ?? 0) > activityMs {
                activity = session.updatedAt
                activityMs = updatedMs[session.id] ?? 0
            }
            let title = SessionTitle.title(SessionTitle.Session(root), index: titleIndex)
            let row = ChatsListRow(
                sessionId: root.id,
                teamId: root.teamId,
                depth: 0,
                parentId: nil,
                rootId: root.id,
                title: title,
                busy: live.contains { $0.busy },
                needsYou: needsYou,
                unread: unread(newestAgent[root.id], root.id),
                activityAt: activity,
                deviceId: root.deviceId,
                wall: treeWall(tree)
            )
            // #EXP-1461 (owner 2026-10-30: 'only the root ones'): a row is a
            // ROOT, never a child; the tree's state rolls up into it.
            let key: ChatsListGroup.Key = needsYou ? .needsYou : running ? .running : .recent
            buckets[key, default: []].append((row, activityMs))
        }
        // NEW-1: Recent = every tree active in the last `recent.hours`,
        // filled up to the last `recent.max` by activity (no clock = the
        // last `recent.max` only). Ended trees stay openable.
        let at = ms(now)
        return ChatsListGroup.Key.allCases.compactMap { key in
            var entries = (buckets[key] ?? []).sorted { a, b in
                if a.activityMs != b.activityMs { return a.activityMs > b.activityMs }
                return a.row.sessionId < b.row.sessionId
            }
            if key == .recent {
                entries = entries.enumerated().filter { index, entry in
                    index < ListRules.recentMax
                        || (at.map { $0 - entry.activityMs <= ListRules.recentHours * 60 * 60 * 1000 } ?? false)
                }.map(\.element)
            }
            let rows = entries.map(\.row)
            return rows.isEmpty ? nil : ChatsListGroup(key: key, title: key.title, rows: rows)
        }
    }

    /// NEW-1: fixtures/chat-list.json `recent` + (S-3) `recentChildMinutes`.
    public enum ListRules {
        public static let recentHours: Double = 24
        public static let recentMax = 20
        public static let recentChildMinutes: Double = 120
    }

    /// S-3: a tree's display state = the session's four (`SessionState`).
    public typealias TreeState = SessionState

    /// NEW-1 / S-3: `needsYou` = a live session waits on a person (a card,
    /// a usage wall or a watchdog flag all set `needsInput`); `working` =
    /// any live session queued or busy; `done` = every session ended, or
    /// every PR of the chat merged (none = never done this way); else
    /// `idle`. `now` is kept for the signature.
    public static func treeState(
        _ tree: [TreeSession],
        pullRequests: [TreePullRequest],
        now: String?
    ) -> TreeState {
        let live = tree.filter { $0.status != "ended" }
        if live.contains(where: sessionAsks) { return .needsYou }
        if live.contains(where: { $0.status == "queued" || $0.busy }) { return .working }
        if live.isEmpty { return .done }
        if !pullRequests.isEmpty, pullRequests.allSatisfy({ $0.state == "merged" }) { return .done }
        return .idle
    }

    /// EXP-1323: the Chats nav dot = any chat (depth 0) row is unread.
    public static func chatsUnread(_ groups: [ChatsListGroup]) -> Bool {
        groups.contains { group in group.rows.contains { $0.depth == 0 && $0.unread } }
    }

    /// The Agents band: one row per `agents` definition of the team (nil =
    /// every team, NEW-2) by `sortOrder`, then name, then id. The spinner /
    /// needs-you dot read the agent's chat for the viewer (`agentChatOf`,
    /// #EXP-1990: a team agent's group chat, else the root with `agentId`
    /// and `userId == me`); none = a quiet row.
    public static func listAgents(
        agents: [AgentLike], sessions: [TreeSession], teamId: String?, me: String?
    ) -> [AgentRow] {
        let roots = sessions.filter { $0.parentId == nil }
        return agents
            .filter { teamId == nil || $0.teamId == teamId }
            // S-3: another member's Assistant is never listed
            // (agent-settings.json `assistant.visibleCases`); the viewer's
            // own comes first.
            .filter { !$0.isAssistant || $0.ownerId == me }
            .sorted { a, b in
                if a.isAssistant != b.isAssistant { return a.isAssistant }
                if a.sortOrder != b.sortOrder { return a.sortOrder < b.sortOrder }
                let byName = a.name.localizedCompare(b.name)
                if byName != .orderedSame { return byName == .orderedAscending }
                return a.id < b.id
            }
            .map { agent in
                let conversation = AgentSettings.agentChatOf(
                    agentId: agent.id, groupChatId: agent.groupChatId, sessions: roots, me: me
                )
                let live = conversation.map { $0.status != "ended" } ?? false
                return AgentRow(
                    agentId: agent.id,
                    teamId: agent.teamId,
                    name: agent.name,
                    icon: agent.icon ?? ListCopy.agentDefaultIcon,
                    color: agent.color ?? ListCopy.agentDefaultColor,
                    busy: live && conversation?.busy == true,
                    needsYou: conversation.map(sessionAsks) ?? false,
                    assistant: agent.isAssistant,
                    groupChatId: (agent.groupChatId ?? "").isEmpty ? nil : agent.groupChatId
                )
            }
    }

    /// S-3 (session-chat.json `chatModeCases`): THE chat screen's mode:
    /// an agent conversation paints chat bubbles, a chat its transcript.
    public enum ChatMode: String, Equatable, Sendable {
        case bubbles
        case transcript
    }

    public static func chatMode(agentId: String?) -> ChatMode {
        (agentId ?? "").isEmpty ? .transcript : .bubbles
    }

    /// The caller's own working sessions counted per team — the board
    /// switcher SHEET's per-team dots (EXP-1075/EXP-1210). A session counts
    /// while it is queued or running; `needsInput` while any own non-ended
    /// session waits on a person. No resolved user owns nothing.
    public struct TeamLiveSessions: Equatable, Sendable {
        public var count: Int
        public var needsInput: Bool

        public init(count: Int = 0, needsInput: Bool = false) {
            self.count = count
            self.needsInput = needsInput
        }
    }

    public static func liveByTeam(_ sessions: [TreeSession], userId: String?) -> [String: TeamLiveSessions] {
        guard let userId, !userId.isEmpty else { return [:] }
        var byTeam: [String: TeamLiveSessions] = [:]
        for session in sessions where session.userId == userId && session.status != "ended" {
            let working = session.status == "queued" || session.status == "running"
            guard working || session.needsInput else { continue }
            var entry = byTeam[session.teamId] ?? TeamLiveSessions()
            if working { entry.count += 1 }
            if session.needsInput { entry.needsInput = true }
            byTeam[session.teamId] = entry
        }
        return byTeam
    }

    /// EXP-1306: the ONE pull request a chat's Guide speaks for (its stack
    /// rail + the bottom Merge capsule): the newest open one, else the newest
    /// merged one (createdAt, ties by the higher number); a closed PR never
    /// counts.
    public static func guidePullRequest(_ pullRequests: [PullRequestEntity]) -> PullRequestEntity? {
        func newest(_ state: String) -> PullRequestEntity? {
            pullRequests.filter { $0.state == state }.reduce(nil) { best, pr in
                guard let best else { return pr }
                let diff = (ms(pr.createdAt) ?? 0) - (ms(best.createdAt) ?? 0)
                return diff > 0 || (diff == 0 && pr.number > best.number) ? pr : best
            }
        }
        return newest(DomainContract.prStateOpen) ?? newest(DomainContract.prStateMerged)
    }

    /// EXP-1318: an open PR of the chat sits in an open stack: based on
    /// another open PR, or another open PR is based on it. `teamPrs` = the
    /// team's PRs (a stack edge may cross chats). Fixture `stackCases`.
    public static func chatInStack(_ prs: [StackPr], teamPrs: [StackPr]) -> Bool {
        let open = DomainContract.prStateOpen
        let openIds = Set(teamPrs.filter { $0.state == open }.map(\.id))
        return prs.filter { $0.state == open }.contains { pr in
            (pr.basePullRequestId.map(openIds.contains) ?? false)
                || teamPrs.contains { $0.state == open && $0.basePullRequestId == pr.id }
        }
    }

    /// EXP-1309/1318: ONE quiet trailing word for a Chats row ×4 (the lock
    /// rides beside it): an open PR in a stack → `stack`; an open PR while
    /// nothing works → `readyToMerge` (working = no word); no open PR but a
    /// merged one → `merged`; else waiting on a person → `question`; else
    /// (#FEED-263) a wall → `wall`; else (#NEW-49) an idle root that waits on something →
    /// `waiting` (`waiting` = the root's `sessionWaiting` while it is idle);
    /// else none. Fixture `wordCases`.
    public static func chatRowWord(
        prStates: [String],
        busy: Bool,
        needsYou: Bool,
        inStack: Bool,
        wall: Bool = false,
        waiting: String? = nil
    ) -> ChatRowWord? {
        if prStates.contains(DomainContract.prStateOpen) {
            if inStack { return .stack }
            return busy ? nil : .readyToMerge
        }
        if prStates.contains(DomainContract.prStateMerged) { return .merged }
        if needsYou { return .question }
        if wall { return .wall }
        // #EXP-2556: a working row (any session of its tree) never waits.
        if let waiting, !waiting.isEmpty, !busy { return .waiting }
        return nil
    }

    /// #NEW-49 (chat-list.json `wordTextCases`): a row word's text; `waiting`
    /// names what it waits on; #FEED-263 `wall` = `chatWallText` of
    /// `wallKind` on `wallDevice` (no wall = no text). nil = no word, or a
    /// word without text (`merged`, `waiting` without labels).
    public static func chatRowWordText(
        _ word: ChatRowWord?,
        waiting: String? = nil,
        wallKind: String? = nil,
        wallDevice: String? = nil
    ) -> String? {
        guard let word else { return nil }
        if word == .wall { return wallKind.flatMap { chatWallText($0, device: wallDevice) } }
        guard let text = word.text else { return nil }
        if word == .waiting {
            guard let waiting, !waiting.isEmpty else { return nil }
            return text.replacingOccurrences(of: "{labels}", with: waiting)
        }
        return text
    }

    /// The synced-row form: `prs` = the root's own pull requests, `teamPrs`
    /// = its team's.
    public static func chatRowWord(
        busy: Bool,
        needsYou: Bool,
        prs: [PullRequestEntity],
        teamPrs: [PullRequestEntity],
        wall: Bool = false,
        waiting: String? = nil
    ) -> ChatRowWord? {
        chatRowWord(
            prStates: prs.map(\.state),
            busy: busy,
            needsYou: needsYou,
            inStack: chatInStack(prs.map(StackPr.init), teamPrs: teamPrs.map(StackPr.init)),
            wall: wall,
            waiting: waiting
        )
    }

    /// #FEED-263 (web `treeWall`, fixture `wallCases`): the wall a tree's
    /// row names: nil while any session ASKS (`sessionAsks`), else the first
    /// walled session (`sessionWall`) in tree order (the root first, then
    /// creation order, ties by id).
    public static func treeWall(_ tree: [TreeSession]) -> TreeWall? {
        if tree.contains(where: sessionAsks) { return nil }
        let ordered = tree.sorted { a, b in
            let ra = a.parentId == nil ? 0 : 1, rb = b.parentId == nil ? 0 : 1
            if ra != rb { return ra < rb }
            let ma = ms(a.createdAt) ?? 0, mb = ms(b.createdAt) ?? 0
            if ma != mb { return ma < mb }
            return a.id < b.id
        }
        for session in ordered {
            if let kind = sessionWall(session) {
                return TreeWall(sessionId: session.id, kind: kind, deviceId: session.deviceId)
            }
        }
        return nil
    }

    /// The rail's Active band (`ListCopy.rail`): every Needs you row, every
    /// Running row, then the Recent rows whose word still asks for a merge
    /// (`readyToMerge` or `stack`) or (#FEED-263) names a wall, in group
    /// order. Fixture `railCases`.
    public static func railChats(
        _ groups: [ChatsListGroup],
        wordOf: (ChatsListRow) -> ChatRowWord?
    ) -> [ChatsListRow] {
        groups.flatMap { group -> [ChatsListRow] in
            guard group.key == .recent else { return group.rows }
            return group.rows.filter { row in
                let word = wordOf(row)
                return word == .readyToMerge || word == .stack || word == .wall
            }
        }
    }

    /// EXP-1211: the quick replies above a session's composer = its NEWEST
    /// `replies` card (createdAt, then id) minus the sent items; nil = none
    /// (a newer card replaces an older one even when it is all sent).
    public static func composerReplies(sessionId: String, messages: [TreeMessage]) -> ComposerReplies? {
        var newest: TreeMessage?
        for message in messages where message.sessionId == sessionId && message.card?.kind == "replies" {
            guard let current = newest else { newest = message; continue }
            let m = ms(message.createdAt) ?? 0, n = ms(current.createdAt) ?? 0
            if m > n || (m == n && message.id > current.id) { newest = message }
        }
        guard let newest, let raw = newest.card?.items else { return nil }
        let items = raw.compactMap { item -> ComposerReply? in
            guard !item.sent, item.textIsString,
                  !item.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            else { return nil }
            return ComposerReply(id: item.id, text: item.text)
        }
        return items.isEmpty
            ? nil
            : ComposerReplies(messageId: newest.id, items: items, sessionId: newest.sessionId, cardSealStatus: newest.cardSealStatus)
    }

    // MARK: - Helpers

    /// NEW-1: a chat's issues = the UNION over its tree's rows: the
    /// sessions in tree order (the root first, then creation order), each
    /// one's rows by `sortOrder` then `issueId`, every issue once.
    public static func treeIssues(
        _ tree: [TreeSession],
        sessionIssues: [TreeSessionIssue],
        issues: [TreeIssue]
    ) -> [TreeIssue] {
        var byId: [String: TreeIssue] = [:]
        for issue in issues { byId[issue.id] = issue }
        var bySession: [String: [TreeSessionIssue]] = [:]
        for link in sessionIssues { bySession[link.sessionId, default: []].append(link) }
        var seen = Set<String>()
        var out: [TreeIssue] = []
        for session in tree {
            let rows = (bySession[session.id] ?? []).sorted { a, b in
                a.sortOrder != b.sortOrder ? a.sortOrder < b.sortOrder : a.issueId < b.issueId
            }
            for link in rows {
                guard let issue = byId[link.issueId], !seen.contains(issue.id) else { continue }
                seen.insert(issue.id)
                out.append(issue)
            }
        }
        return out
    }

    private static func eventText(
        _ card: TreeMessageCard,
        issues: [String: TreeIssue],
        pullRequests: [String: TreePullRequest],
        sessionName: (String) -> String? = { _ in nil },
        body: String = ""
    ) -> String? {
        guard var template = ChatCopy.events[card.event ?? ""] else { return nil }
        // #EXP-1710: the merge train's line by its outcome (merge-train.json
        // copy.events); an older card keeps the fallback.
        if card.event == DomainContract.messageEventKindPrMerge,
           let outcome = MergeTrain.eventTemplate(outcome: card.mergeOutcome) {
            template = outcome
        }
        var text = template
        if text.contains("{issue}") {
            guard let issue = card.issueId.flatMap({ issues[$0] }) else { return nil }
            text = text.replacingOccurrences(of: "{issue}", with: issue.identifier)
        }
        if text.contains("{pr}") {
            guard let pr = card.pullRequestId.flatMap({ pullRequests[$0] }) else { return nil }
            text = text.replacingOccurrences(of: "{pr}", with: "#\(pr.number)")
        }
        if text.contains("{session}") {
            // NEW-1: a bus line about a session of the tree; an unsynced one drops.
            guard let name = card.sessionId.flatMap(sessionName), !name.isEmpty else { return nil }
            text = text.replacingOccurrences(of: "{session}", with: name)
        }
        if text.contains("{body}") {
            // #NEW-49: a fired watch reads its own line ('CI on #1130:
            // success.'); a blank body draws none.
            let said = body.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !said.isEmpty else { return nil }
            text = text.replacingOccurrences(of: "{body}", with: said)
        }
        if text.contains("{name}") {
            // NEW-2: a nameless firing drops, like any unresolvable target.
            guard let name = card.eventName, !name.isEmpty else { return nil }
            text = text.replacingOccurrences(of: "{name}", with: name)
        }
        return text
    }

    /// Epoch milliseconds of a wire timestamp; nil when missing or unreadable.
    public static func ms(_ value: String?) -> Double? {
        guard let value, !value.isEmpty, let date = WireTimestamps.parse(value) else { return nil }
        return ms(date)
    }

    static func ms(_ date: Date) -> Double {
        (date.timeIntervalSince1970 * 1000).rounded()
    }

    static func jsonObject(_ raw: String?) -> [String: Any]? {
        guard let raw, let data = raw.data(using: .utf8) else { return nil }
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    }
}
