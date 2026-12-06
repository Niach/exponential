import Foundation
@testable import ExpCore

// #EXP-2514: the Swift ports the core replaced (origin/master's AgentWake,
// AgentSettings member orders, Prompts fill and Dock rows), kept verbatim for
// `DomainCoreSettingsPerfTests` only: the perf table times them beside the
// core on the same data, in the same binary.
enum PortBaseline {
    // MARK: - Wake (AgentWake.swift)

    static let maxEditRatio = 0.25

    static func wakeLetters(_ phrase: String) -> [Character] {
        let folded = phrase.lowercased()
            .replacingOccurrences(of: "ß", with: "ss")
            .folding(options: [.diacriticInsensitive, .caseInsensitive], locale: Locale(identifier: "en_US_POSIX"))
            .lowercased()
        return folded.filter { $0.isLetter || $0.isNumber }.map { $0 }
    }

    static func levenshtein(_ a: [Character], _ b: [Character]) -> Int {
        if a.isEmpty { return b.count }
        if b.isEmpty { return a.count }
        var previous = Array(0...b.count)
        var current = [Int](repeating: 0, count: b.count + 1)
        for i in 1...a.count {
            current[0] = i
            for j in 1...b.count {
                let cost = a[i - 1] == b[j - 1] ? 0 : 1
                current[j] = min(previous[j] + 1, current[j - 1] + 1, previous[j - 1] + cost)
            }
            swap(&previous, &current)
        }
        return previous[b.count]
    }

    static func wakeClash(_ a: String, _ b: String) -> Bool {
        let la = wakeLetters(a)
        let lb = wakeLetters(b)
        let (s, l) = la.count <= lb.count ? (la, lb) : (lb, la)
        let distance = min(levenshtein(s, l), levenshtein(s, Array(l.prefix(s.count))))
        return distance <= Int((Double(s.count) * maxEditRatio).rounded(.down))
    }

    static func wakePhraseOf(_ agent: AgentSettings.WakeAgent, member: Voice.Settings) -> String {
        let phrase = AgentSettings.agentVoiceOf(role: agent.role, voice: agent.voice, member: member).wakePhrase
        return phrase.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? AgentSettings.VoiceRows.wakePhrasePlaceholder(agent.name)
            : phrase
    }

    static func wakeListeners(_ settings: Voice.Settings, agents: [AgentSettings.WakeAgent]) -> [AgentSettings.WakeListener] {
        listeners(settings, agents: agents, ids: settings.wakeAgentIds, leaving: nil)
    }

    private static func listeners(
        _ settings: Voice.Settings, agents: [AgentSettings.WakeAgent], ids: [String], leaving: String?
    ) -> [AgentSettings.WakeListener] {
        guard settings.wakeWord, settings.voiceDeviceId != nil, let voiceAgentId = settings.agentId else { return [] }
        var out: [AgentSettings.WakeListener] = []
        func listener(_ agent: AgentSettings.WakeAgent) -> AgentSettings.WakeListener {
            AgentSettings.WakeListener(
                agentId: agent.id,
                phrase: wakePhraseOf(agent, member: settings),
                language: AgentSettings.agentVoiceOf(role: agent.role, voice: agent.voice, member: settings).language
            )
        }
        if voiceAgentId != leaving, let voiceAgent = agents.first(where: { $0.id == voiceAgentId }) {
            out.append(listener(voiceAgent))
        }
        for id in ids where id != leaving {
            guard out.count < AgentSettings.Wake.maxListeners else { break }
            guard let agent = agents.first(where: { $0.id == id }), agent.isTeamAgent,
                  !out.contains(where: { $0.agentId == id })
            else { continue }
            let next = listener(agent)
            if Voice.wakePhraseError(next.phrase) != nil { continue }
            if out.contains(where: { wakeClash($0.phrase, next.phrase) }) { continue }
            out.append(next)
        }
        return out
    }

    private static func name(_ agentId: String, _ agents: [AgentSettings.WakeAgent]) -> String {
        agents.first { $0.id == agentId }?.name ?? ""
    }

    private static func clashCopy(_ agentName: String) -> String {
        AgentSettings.Wake.Copy.Errors.wakeClash.replacingOccurrences(of: "{agent}", with: agentName)
    }

    static func wakeRow(
        _ settings: Voice.Settings, agents: [AgentSettings.WakeAgent], agentId: String
    ) -> AgentSettings.WakeRowState {
        let on = settings.wakeWord && settings.wakeAgentIds.contains(agentId)
        guard on else { return AgentSettings.WakeRowState(on: false, error: nil) }
        if wakeListeners(settings, agents: agents).contains(where: { $0.agentId == agentId }) {
            return AgentSettings.WakeRowState(on: true, error: nil)
        }
        guard let agent = agents.first(where: { $0.id == agentId }), agent.isTeamAgent else {
            return AgentSettings.WakeRowState(on: true, error: nil)
        }
        let phrase = wakePhraseOf(agent, member: settings)
        if Voice.wakePhraseError(phrase) != nil {
            return AgentSettings.WakeRowState(on: true, error: AgentSettings.Wake.Copy.Errors.wakeTooShort)
        }
        let before = Array(settings.wakeAgentIds.prefix(while: { $0 != agentId }))
        if let clash = listeners(settings, agents: agents, ids: before, leaving: nil)
            .first(where: { wakeClash($0.phrase, phrase) }) {
            return AgentSettings.WakeRowState(on: true, error: clashCopy(name(clash.agentId, agents)))
        }
        return AgentSettings.WakeRowState(on: true, error: AgentSettings.Wake.Copy.Errors.wakeCap)
    }

    static func wakeToggle(
        _ settings: Voice.Settings, agents: [AgentSettings.WakeAgent], agentId: String, on: Bool
    ) -> AgentSettings.WakeToggleResult {
        guard on else {
            return AgentSettings.WakeToggleResult(
                wakeWord: settings.wakeWord, wakeAgentIds: settings.wakeAgentIds.filter { $0 != agentId }, error: nil
            )
        }
        let unchanged = { (error: String?) in
            AgentSettings.WakeToggleResult(wakeWord: settings.wakeWord, wakeAgentIds: settings.wakeAgentIds, error: error)
        }
        guard let agent = agents.first(where: { $0.id == agentId }), agent.isTeamAgent else { return unchanged(nil) }
        let phrase = wakePhraseOf(agent, member: settings)
        if Voice.wakePhraseError(phrase) != nil { return unchanged(AgentSettings.Wake.Copy.Errors.wakeTooShort) }
        var armed = settings
        armed.wakeWord = true
        let listening = listeners(armed, agents: agents, ids: settings.wakeAgentIds, leaving: agentId)
        if let clash = listening.first(where: { wakeClash($0.phrase, phrase) }) {
            return unchanged(clashCopy(name(clash.agentId, agents)))
        }
        if listening.count >= AgentSettings.Wake.maxListeners { return unchanged(AgentSettings.Wake.Copy.Errors.wakeCap) }
        let ids = settings.wakeAgentIds.contains(agentId) ? settings.wakeAgentIds : settings.wakeAgentIds + [agentId]
        return AgentSettings.WakeToggleResult(wakeWord: true, wakeAgentIds: ids, error: nil)
    }

    // MARK: - Member orders (AgentSettings.swift)

    static func chatMembers<T>(
        _ members: [T], id: (T) -> String, name: (T) -> String?, email: (T) -> String?
    ) -> [T] {
        func before(_ a: String, _ b: String) -> Bool? {
            a == b ? nil : a.utf16.lexicographicallyPrecedes(b.utf16)
        }
        return members
            .map { member -> (member: T, shown: String, email: String, id: String) in
                let email = email(member) ?? ""
                let name = name(member) ?? ""
                return (member, (name.isEmpty ? email : name).lowercased(), email.lowercased(), id(member))
            }
            .sorted { a, b in
                before(a.shown, b.shown) ?? before(a.email, b.email) ?? before(a.id, b.id) ?? false
            }
            .map(\.member)
    }

    static func leadOptions(_ members: [AgentSettings.LeadMember]) -> [String] {
        let sorted = members.sorted { a, b in
            let order = a.name.localizedCompare(b.name)
            if order != .orderedSame { return order == .orderedAscending }
            return a.userId < b.userId
        }
        return [AgentSettings.leadNone] + sorted.map(\.userId)
    }

    // MARK: - Prompts (Prompts.swift)

    private static let cancel = PromptAction(id: "cancel", label: "Cancel", role: .cancel)

    private static func fill(_ template: String, _ values: [String: String]) -> String {
        Prompts.fill(template, values)
    }

    static func deleteIssue(identifier: String) -> PromptCopy {
        PromptCopy(
            title: fill("Move {identifier} to trash?", ["identifier": identifier]),
            body: fill(
                "After 30 days it is deleted with its comments and files. Until then anyone on the team can restore it in team settings.",
                ["identifier": identifier]
            ),
            actions: [cancel, PromptAction(id: "delete", label: "Move to trash", role: .destructive)],
            focus: "cancel"
        )
    }

    static func mergeIssuePr(number: Int?, issueCount: Int) -> PromptCopy {
        var values = ["count": "\(issueCount)"]
        if let number { values["number"] = "\(number)" }
        return PromptCopy(
            title: fill(number == nil ? "Merge this pull request?" : "Merge PR #{number}?", values),
            body: fill(issueCount > 1 ? "It is squash-merged. It covers {count} issues." : "It is squash-merged.", values),
            actions: [cancel, PromptAction(id: "merge", label: "Merge", role: .primary)],
            focus: "merge"
        )
    }

    static func stopRun() -> PromptCopy {
        PromptCopy(
            title: fill("Stop this session?", [:]), body: nil,
            actions: [cancel, PromptAction(id: "stop", label: "Stop", role: .destructive)], focus: "cancel"
        )
    }

    static let destructiveToolWords: [String] = ["delete", "merge", "close", "end", "remove", "trash"]

    static func destructiveTool(_ tool: String, op: String? = nil) -> Bool {
        let text = "\(tool) \(op ?? "")".lowercased()
        let words = text.split(whereSeparator: { !("a"..."z").contains($0) }).map(String.init)
        return words.contains(where: destructiveToolWords.contains)
    }

    // MARK: - Dock (Dock.swift)

    static func counted(_ n: Int, one: String, many: String) -> String {
        n == 1 ? one : many.replacingOccurrences(of: "{count}", with: String(n))
    }

    private static func rank(_ kind: Dock.Kind) -> Int {
        switch kind {
        case .queued: Dock.order.firstIndex(of: "queued") ?? 0
        case .tasks: Dock.order.firstIndex(of: "tasks") ?? 1
        case .watches: Dock.order.firstIndex(of: "watches") ?? 2
        case .suggestions: Dock.order.firstIndex(of: "suggestions") ?? 3
        case .banner: Dock.order.firstIndex(of: "banner") ?? 4
        case .plan, .question: Dock.order.firstIndex(of: "ask") ?? 5
        }
    }

    /// The cards, in the Dock's order (queued, tasks, watches, suggestions, banners, then the asks
    /// oldest first, ties by id). An empty queue or no queued message draws
    /// nothing.
    static func dockRows(_ sources: [Dock.Source]) -> [Dock.Row] {
        var rows: [(row: Dock.Row, createdAt: Double)] = []
        for source in sources {
            switch source {
            case let .queued(messages):
                guard let first = messages.first else { continue }
                rows.append((Dock.Row(
                    id: "queued", kind: .queued, tint: .muted, icon: Dock.Icons.queued,
                    label: counted(messages.count, one: Dock.Copy.queuedOne, many: Dock.Copy.queuedMany),
                    caption: nil, meta: nil, title: first, expandable: true, action: nil
                ), 0))
            case let .tasks(queue, sessionName):
                guard let queue, let first = queue.items.first else { continue }
                let caption = [sessionName, queue.completedTitle].compactMap { $0 }.joined(separator: " · ")
                rows.append((Dock.Row(
                    id: "tasks", kind: .tasks, tint: .muted, icon: Dock.Icons.tasks, label: queue.todoTitle,
                    caption: caption.isEmpty ? nil : caption, meta: first.description, title: first.label,
                    expandable: true, action: nil
                ), 0))
            case let .watches(watches, strip):
                guard !watches.isEmpty else { continue }
                rows.append((Dock.Row(
                    id: "watches", kind: .watches, tint: .muted, icon: Dock.Icons.watches, label: Dock.Copy.watches,
                    caption: strip?.caption, meta: strip.map(\.meta) ?? (watches.count > 1 ? String(watches.count) : nil),
                    title: strip?.title ?? watches.map(\.label).joined(separator: ", "), expandable: true, action: nil
                ), 0))
            case let .suggestions(id, label, caption, title, _):
                rows.append((Dock.Row(
                    id: id, kind: .suggestions, tint: .muted, icon: Dock.Icons.suggestions, label: label,
                    caption: caption, meta: nil, title: title, expandable: true, action: nil
                ), 0))
            case let .banner(id, icon, label, text, tone, action):
                rows.append((Dock.Row(
                    id: "banner:\(id)", kind: .banner, tint: tone, icon: icon, label: label,
                    caption: nil, meta: nil, title: text, expandable: false, action: action
                ), 0))
            case let .plan(id, text, sessionName, questions, createdAt):
                let label = AskDock.label(.plan)
                let title = AskDock.title(text)
                rows.append((Dock.Row(
                    id: id, kind: .plan, tint: .plan, icon: Dock.Icons.plan, label: label, caption: sessionName,
                    meta: questions > 0
                        ? counted(questions, one: Dock.Copy.questionsOne, many: Dock.Copy.questionsMany) : nil,
                    title: title.isEmpty ? label : title, expandable: true, action: nil
                ), createdAt))
            case let .question(id, text, sessionName, createdAt):
                let label = AskDock.label(.question)
                let title = AskDock.title(text)
                rows.append((Dock.Row(
                    id: id, kind: .question, tint: .question, icon: Dock.Icons.question, label: label,
                    caption: sessionName, meta: nil, title: title.isEmpty ? label : title,
                    expandable: true, action: nil
                ), createdAt))
            }
        }
        return rows.sorted { a, b in
            let ra = rank(a.row.kind), rb = rank(b.row.kind)
            if ra != rb { return ra < rb }
            if a.createdAt != b.createdAt { return a.createdAt < b.createdAt }
            return a.row.id < b.row.id
        }.map(\.row)
    }
}
