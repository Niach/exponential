import Foundation

/// #EXP-2514 (P5b of #EXP-2408): the Swift values of the agent settings, the
/// Dock and the prompts as the domain core's records (`domain-ffi`'s
/// `agent_*`, `dock_*`, `prompts_*`). No JSON crosses: a stored trigger is a
/// `DcAgentTrigger`, a voice a `DcAgentVoice`.

extension AgentTrigger {
    var dc: DcAgentTrigger {
        var trigger = DcAgentTrigger(
            id: id, enabled: enabled, kind: .schedule, cron: nil, tz: nil, name: nil, record: nil, op: nil,
            preset: preset, run: DcTriggerRun(run: extra["run"])
        )
        switch when {
        case let .schedule(schedule):
            trigger.cron = schedule.cron
            trigger.tz = schedule.tz
        case let .event(event):
            trigger.kind = .event
            trigger.name = event.name
        case let .record(record):
            trigger.kind = .record
            trigger.record = record.record
            trigger.op = record.op
        case let .webhook(webhook):
            trigger.kind = .webhook
            trigger.name = webhook.name
        }
        return trigger
    }
}

extension DcTriggerRun {
    /// A trigger's stored `run` object; nil = none (a wake).
    init?(run: JSONWireValue?) {
        guard case let .object(run)? = run else { return nil }
        func text(_ object: [String: JSONWireValue], _ key: String) -> String? {
            if case let .string(value)? = object[key] { return value }
            return nil
        }
        var records: [String: JSONWireValue]?
        if case let .object(object)? = run["records"] { records = object }
        self.init(
            agent: text(run, "agent"),
            records: records != nil,
            recordsOp: records.flatMap { text($0, "op") },
            recordsKind: records.flatMap { text($0, "kind") },
            action: text(run, "action"),
            upstream: text(run, "upstream"),
            tool: text(run, "tool")
        )
    }
}

extension AgentVoice {
    var dc: DcAgentVoice {
        DcAgentVoice(language: language, clipId: clipId, clipName: clipName, transcript: transcript, wakePhrase: wakePhrase)
    }
}

extension Voice.Settings {
    var dcMember: DcMemberVoice {
        DcMemberVoice(language: language, voiceFile: voiceFile, voiceTranscript: voiceTranscript, wakePhrase: wakePhrase)
    }

    func dcWake(_ agents: [AgentSettings.WakeAgent]) -> DcWakeInput {
        DcWakeInput(
            voiceDeviceId: voiceDeviceId, agentId: agentId, wakeWord: wakeWord, wakeAgentIds: wakeAgentIds, member: dcMember,
            agents: agents.map { DcWakeAgent(id: $0.id, role: $0.role, name: $0.name, voice: $0.voice.dc) }
        )
    }
}

extension Dock.Source {
    var dc: DcDockSource {
        switch self {
        case let .plan(id, text, sessionName, questions, createdAt):
            .ask(id: id, plan: true, text: text, sessionName: sessionName, questions: Int64(questions), createdAt: Int64(createdAt))
        case let .question(id, text, sessionName, createdAt):
            .ask(id: id, plan: false, text: text, sessionName: sessionName, questions: 0, createdAt: Int64(createdAt))
        case let .tasks(queue, sessionName):
            .tasks(
                queue: queue.map { queue in
                    DcDockQueue(
                        todoTitle: queue.todoTitle,
                        items: queue.items.map { DcDockQueueItem(label: $0.label, description: $0.description) },
                        completedTitle: queue.completedTitle
                    )
                },
                sessionName: sessionName
            )
        case let .queued(messages):
            .queued(messages: messages.map { DcDockEntry(id: "", text: $0) })
        case let .watches(watches, strip):
            .watches(
                watches: watches.map { DcDockEntry(id: $0.id, text: $0.label) },
                strip: strip.map { DcDockStrip(caption: $0.caption, title: $0.title, meta: $0.meta) }
            )
        case let .suggestions(id, label, caption, title, open):
            .suggestions(id: id, label: label, caption: caption, title: title, open: Int64(open))
        case let .banner(id, icon, label, text, tone, action):
            .banner(id: id, icon: icon, label: label, text: text, tone: tone.dc, action: action)
        }
    }
}

extension Dock.Tint {
    var dc: DcDockTint {
        switch self {
        case .plan: .plan
        case .question: .question
        case .muted: .muted
        case .warning: .warning
        }
    }

    init(_ tint: DcDockTint) {
        switch tint {
        case .plan: self = .plan
        case .question: self = .question
        case .muted: self = .muted
        case .warning: self = .warning
        }
    }
}

extension Dock.Kind {
    init(_ kind: DcDockKind) {
        switch kind {
        case .plan: self = .plan
        case .question: self = .question
        case .tasks: self = .tasks
        case .queued: self = .queued
        case .watches: self = .watches
        case .suggestions: self = .suggestions
        case .banner: self = .banner
        }
    }
}

extension Dock.Row {
    init(_ row: DcDockRow) {
        self.init(
            id: row.id, kind: Dock.Kind(row.kind), tint: Dock.Tint(row.tint), icon: row.icon, label: row.label,
            caption: row.caption, meta: row.meta, title: row.title, expandable: row.expandable, action: row.action
        )
    }
}
