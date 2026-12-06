import Foundation
import XCTest
@testable import ExpCore

// #EXP-2514 (P5b of #EXP-2408): the agent settings, Dock and prompt rules as
// their screens pay them, the Swift port beside the domain core's export on
// the same data. `same` = a body re-evaluation over equal rows, `changed` =
// one row differs each run. The core path pays the whole crossing (the
// Swift values converted to `Dc…` records, lowered, lifted, converted back).
// `bare/*` is the transport alone. The rules the core took over time
// their origin/master Swift port (`PortBaseline`) against the ExpCore API
// that now calls the core. Warm (5 discarded runs), n = 50; prints
// `PERF <name> median p95` in µs. Opt-in: EXP_DOMAIN_PERF=1 (on the
// simulator TEST_RUNNER_EXP_DOMAIN_PERF=1), a Release build.
final class DomainCoreSettingsPerfTests: XCTestCase {
    override func setUpWithError() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["EXP_DOMAIN_PERF"] == "1", "EXP_DOMAIN_PERF=1 runs the perf table")
    }

    private func time(_ name: String, n: Int = 50, _ body: (Int) -> Void) {
        for k in 0..<5 { body(k) }
        var samples: [Double] = []
        for k in 0..<n {
            let start = DispatchTime.now().uptimeNanoseconds
            body(k + 5)
            samples.append(Double(DispatchTime.now().uptimeNanoseconds - start) / 1000)
        }
        samples.sort()
        let median = samples[n / 2]
        let p95 = samples[min(n - 1, Int((Double(n) * 0.95).rounded(.up)) - 1)]
        print(String(format: "PERF %@ median %.2f p95 %.2f", name, median, p95))
    }

    /// Port vs core, same and changed rows.
    private func pair<Input>(
        _ name: String, _ make: (Int) -> Input, port: (Input) -> Void, core: (Input) -> Void
    ) {
        let fixed = make(0)
        time("\(name)/same/port") { _ in port(fixed) }
        time("\(name)/same/core") { _ in core(fixed) }
        time("\(name)/changed/port") { k in port(make(k)) }
        time("\(name)/changed/core") { k in core(make(k)) }
    }

    // MARK: - Data

    private func run(_ object: [String: JSONWireValue]) -> [String: JSONWireValue] { ["run": .object(object)] }

    private func triggers(_ k: Int) -> [AgentTrigger] {
        [
            AgentTrigger(id: "t0", enabled: true, when: .schedule(ScheduleTrigger(cron: "0 * * * *", tz: nil)), preset: "1h"),
            AgentTrigger(id: "t1", enabled: k % 2 == 0, when: .schedule(ScheduleTrigger(cron: "30 9 * * 1-5", tz: "Europe/Vienna"))),
            AgentTrigger(id: "t2", when: .event(EventTrigger(name: "issue.created"))),
            AgentTrigger(id: "t3", when: .event(EventTrigger(name: "deploy:prod")), extra: run(["agent": .string("Ops")])),
            AgentTrigger(id: "t4", when: .record(RecordTrigger(record: "request", op: "create")), extra: run(["records": .object(["op": .string("update"), "kind": .string("task")])])),
            AgentTrigger(id: "t5", when: .webhook(WebhookTrigger(name: "stripe")), extra: run(["upstream": .string("linear"), "tool": .string("create_issue")])),
        ]
    }

    private func wakeAgents(_ k: Int) -> [AgentSettings.WakeAgent] {
        [
            .init(id: "a-bro", role: "assistant", name: "Bro", voice: AgentVoice(wakePhrase: "Hey Brother")),
            .init(id: "a-tri", role: "agent", name: "Triage", voice: AgentVoice(wakePhrase: "Hey Triage")),
            .init(id: "a-ops", role: "agent", name: "Ops", voice: AgentVoice()),
            .init(id: "a-rev", role: "coordinator", name: "Reviewer", voice: AgentVoice(language: "de", wakePhrase: "Hallo Prüferin")),
            .init(id: "a-doc", role: "agent", name: "Docs", voice: AgentVoice(wakePhrase: k % 2 == 0 ? "Hey Docs" : "Hey Dox")),
            .init(id: "a-qa", role: "agent", name: "QA", voice: AgentVoice(wakePhrase: "Hey Quality")),
        ]
    }

    private func settings(_ k: Int) -> Voice.Settings {
        Voice.Settings(
            voiceDeviceId: "d-mac", agentId: "a-bro", wakeWord: true, wakePhrase: "Hey Bro",
            wakeAgentIds: k % 2 == 0 ? ["a-tri", "a-ops", "a-rev", "a-doc"] : ["a-tri", "a-ops", "a-rev", "a-doc", "a-qa"]
        )
    }

    private func accounts(_ k: Int) -> [AccountOption] {
        [
            AccountOption(id: "p1", agent: "claude", email: "mara@acme.dev", isLastUsed: false),
            AccountOption(id: "p2", agent: "codex", email: "mara@acme.dev", isLastUsed: k % 2 == 0),
            AccountOption(id: "p3", agent: "claude", email: "ops@acme.dev", isLastUsed: k % 2 == 1),
            AccountOption(id: "p4", agent: "codex", email: "ops@acme.dev", isLastUsed: false),
        ]
    }

    private func devices(_ k: Int) -> [(deviceId: String, kind: String?, online: Bool)] {
        (0..<5).map { (deviceId: "d\($0)", kind: $0 == 3 ? "phone" : "desktop", online: ($0 + k) % 3 != 0) }
    }

    private struct Agent: AgentTeamScoped {
        let agentId: String
        let agentTeamId: String
        let agentName: String
        let agentRole: String?
        let agentOwnerId: String?
        let agentSortOrder: Double
        var dc: DcAgentRef {
            DcAgentRef(id: agentId, teamId: agentTeamId, name: agentName, role: agentRole, ownerId: agentOwnerId, sortOrder: agentSortOrder)
        }
    }

    private let names = ["Triage", "Ärzte", "ops", "Reviewer", "docs", "Zed", "Écrivain", "alpha", "Beta", "gamma"]

    private func agents(_ count: Int, _ k: Int) -> [Agent] {
        (0..<count).map { i in
            Agent(
                agentId: "a\(i)", agentTeamId: i % 4 == 0 ? "t-b" : "t-a",
                agentName: "\(names[(i + k) % names.count]) \(i)",
                agentRole: i == 7 ? "assistant" : i == 11 ? "assistant" : "agent",
                agentOwnerId: i == 7 ? "u-me" : "u-x", agentSortOrder: Double(i % 3)
            )
        }
    }

    private struct Member {
        let id: String
        let name: String?
        let email: String?
    }

    private func members(_ count: Int, _ k: Int) -> [Member] {
        (0..<count).map { i in
            Member(id: "u\(i)", name: i % 5 == 0 ? nil : "\(names[(i + k) % names.count]) \(i)", email: "m\(i)@acme.dev")
        }
    }

    private func dockSources(_ k: Int) -> [Dock.Source] {
        [
            .queued(["Also run the linter", "and the e2e suite"]),
            .tasks(Dock.QueueSummary(
                todoTitle: "3 to do", items: [.init(label: "Write the migration", description: "db"), .init(label: "Ship", description: nil)],
                completedTitle: "2 done"
            ), sessionName: "Live child"),
            .watches([Dock.Watch(id: "w1", label: "PR #412 CI"), Dock.Watch(id: "w2", label: "EXP-12 done")], strip: nil),
            .suggestions(id: "s1", label: "4 suggested", caption: "1 started", title: "Add the index", open: 3),
            .banner(id: "offline", icon: "ui-offline", label: "Offline", text: "The device is offline", tone: .warning, action: "Retry"),
            .plan(
                id: "p1", text: "## Plan: **move** the [Dock](https://x.y) rows\n\n1. Read the fixture\n2. Port it", sessionName: nil,
                questions: k % 3, createdAt: 1
            ),
            .plan(id: "p2", text: "```\ncode\n```\n> - [ ] Ship `it` today", sessionName: "Child", questions: 0, createdAt: 2),
            .question(id: "q1", text: "Which **board** should it go to?", sessionName: nil, createdAt: 3),
        ]
    }

    private func layoutCards(_ rows: [Dock.Row]) -> [DcDockCard] { rows.map { DcDockCard(id: $0.id, expandable: $0.expandable) } }

    // MARK: - The transport alone

    func testBare() throws {
        let names50 = (0..<50).map { "server-\($0)" }
        let agents50 = agents(50, 0).map(\.dc)
        let trigger = [triggers(0)[1].dc]
        let devices50 = (0..<50).map { DcRunsOnDevice(deviceId: "d\($0)", kind: "desktop", online: $0 % 2 == 0) }
        time("bare/noop (agentMcpServersValue [])") { _ in _ = try? agentMcpServersValue(names: []) }
        time("bare/string-arg (promptsDestructiveTool)") { _ in _ = try? promptsDestructiveTool(tool: "issues", op: nil) }
        time("bare/small-record (agentTriggerTexts 1)") { _ in _ = try? agentTriggerTexts(triggers: trigger) }
        time("bare/50-strings-in (agentMcpServersValue 50)") { _ in _ = try? agentMcpServersValue(names: names50) }
        time("bare/50-records-in (agentOrdered 50)") { _ in _ = try? agentOrdered(agents: agents50, me: "u-me") }
        time("bare/50-records-out (agentRunsOnRows 50)") { _ in _ = try? agentRunsOnRows(devices: devices50, boundId: nil, assistant: false) }
    }

    // MARK: - Agent page

    func testAgentPage() throws {
        pair("agent/trigger-texts(6)", triggers, port: { list in
            for t in list { _ = AgentSettings.triggerSummary(t); _ = AgentSettings.triggerDetail(t) }
        }, core: { list in _ = try? agentTriggerTexts(triggers: list.map(\.dc)) })
        pair("agent/check-in(6)", triggers, port: { _ = AgentSettings.checkInOf($0) }, core: { _ = try? agentCheckIn(triggers: $0.map(\.dc)) })
        pair("agent/with-check-in(6)", triggers, port: { _ = AgentSettings.withCheckIn($0, .hourly, tz: "Europe/Vienna") }, core: {
            _ = try? agentWithCheckIn(triggers: $0.map(\.dc), id: "1h", tz: "Europe/Vienna")
        })
        pair("agent/validate", { k in AgentSettings.Form(name: "Triage \(k)", deviceId: "d1", instructions: "Read the inbox") }, port: {
            _ = AgentSettings.validate($0)
        }, core: { _ = try? agentValidateForm(name: $0.name, deviceId: $0.deviceId, instructions: $0.instructions) })
        pair("agent/account(4)", accounts, port: { _ = AgentSettings.agentAccountValue(options: $0, account: "p3", cli: "claude") }, core: {
            _ = try? agentAccountValue(
                options: $0.map { DcAccountOption(id: $0.id, agent: $0.agent, email: $0.email, isLastUsed: $0.isLastUsed) },
                account: "p3", cli: "claude"
            )
        })
        pair("agent/runs-on(5)", devices, port: { _ = AgentSettings.runsOnRows($0, boundId: "d1", assistant: true) }, core: {
            _ = try? agentRunsOnRows(devices: $0.map { DcRunsOnDevice(deviceId: $0.deviceId, kind: $0.kind, online: $0.online) }, boundId: "d1", assistant: true)
        })
        pair("agent/model", { k in k % 2 == 0 ? "" : "opus" }, port: { _ = AgentSettings.assistantModelValue(model: $0, cli: "claude") }, core: {
            _ = try? agentModelValue(model: $0, cli: "claude")
        })
        pair("agent/mcp(3)", { k in ["linear", "sentry", "figma \(k % 2)"] }, port: { _ = AgentSettings.agentMcpServersValue($0) }, core: {
            _ = try? agentMcpServersValue(names: $0)
        })
        pair("agent/voice-of", wakeAgents, port: { _ = AgentSettings.agentVoiceOf(role: "agent", voice: $0[3].voice, member: settings(0)) }, core: {
            _ = try? agentVoiceOf(role: "agent", name: $0[3].name, voice: $0[3].voice.dc, member: settings(0).dcMember)
        })
        pair("agent/wake-listeners", { k in (settings(k), wakeAgents(k)) }, port: { _ = PortBaseline.wakeListeners($0.0, agents: $0.1) }, core: {
            _ = AgentSettings.wakeListeners($0.0, agents: $0.1)
        })
        // The voice section reads the row AND whether the agent listens.
        pair("agent/wake-row", { k in (settings(k), wakeAgents(k)) }, port: {
            _ = PortBaseline.wakeRow($0.0, agents: $0.1, agentId: "a-doc")
            _ = PortBaseline.wakeListeners($0.0, agents: $0.1).contains { $0.agentId == "a-doc" }
        }, core: { _ = AgentSettings.wakeRow($0.0, agents: $0.1, agentId: "a-doc") })
        pair("agent/wake-toggle", { k in (settings(k), wakeAgents(k)) }, port: {
            _ = PortBaseline.wakeToggle($0.0, agents: $0.1, agentId: "a-qa", on: true)
        }, core: { _ = AgentSettings.wakeToggle($0.0, agents: $0.1, agentId: "a-qa", on: true) })
    }

    // MARK: - Agents list, pickers

    func testAgentsList() throws {
        for count in [12, 50] {
            pair("list/ordered(\(count))", { k in self.agents(count, k) }, port: { _ = AgentOrdering.orderedAgents($0, me: "u-me") }, core: {
                _ = try? agentOrdered(agents: $0.map(\.dc), me: "u-me")
            })
            pair("list/in-team(\(count))", { k in self.agents(count, k) }, port: {
                _ = AgentOrdering.agentsInTeam($0, teamId: "t-a", teamIds: ["t-a"], me: "u-me")
            }, core: { _ = try? agentInTeam(agents: $0.map(\.dc), teamId: "t-a", teamIds: ["t-a"], me: "u-me") })
            pair("list/chat-members(\(count))", { k in self.members(count, k) }, port: {
                _ = PortBaseline.chatMembers($0, id: \.id, name: \.name, email: \.email)
            }, core: { _ = AgentSettings.chatMembers($0, id: \.id, name: \.name, email: \.email) })
            pair("list/lead(\(count))", { k in self.members(count, k) }, port: {
                _ = PortBaseline.leadOptions($0.map { AgentSettings.LeadMember(userId: $0.id, name: $0.name ?? $0.email ?? "") })
            }, core: { _ = AgentSettings.leadOptions($0.map { AgentSettings.LeadMember(userId: $0.id, name: $0.name ?? $0.email ?? "") }) })
        }
        pair("list/chat-teams", { k in ["t-a", "t-b", "t-c\(k % 2)"] }, port: {
            _ = AgentSettings.chatTeams(ownTeamId: "t-a", syncedTeamIds: $0, pickedTeamIds: ["t-b"])
        }, core: { _ = try? agentChatTeams(ownTeamId: "t-a", syncedTeamIds: $0, pickedTeamIds: ["t-b"]) })
        // The chat header / agents list: each agent's first enabled trigger's sentence.
        pair("list/first-trigger(12)", { k in (0..<12).map { i in self.triggers(k + i) } }, port: { lists in
            for list in lists { _ = list.first(where: \.enabled).map { AgentSettings.triggerSummary($0) } }
        }, core: { lists in
            _ = try? agentTriggerTexts(triggers: lists.compactMap { $0.first(where: \.enabled)?.dc })
        })
    }

    // MARK: - Dock

    func testDock() throws {
        pair("dock/rows(8)", dockSources, port: { _ = Dock.rows($0) }, core: { sources in
            _ = (try? dockRows(sources: sources.map(\.dc)))?.map(Dock.Row.init)
        })
        let rows = Dock.rows(dockSources(0))
        pair("dock/view", { k in k % 2 == 0 ? "p1" : "q1" }, port: { _ = Dock.view(rows: rows, expanded: false, openId: $0) }, core: {
            _ = try? dockLayout(cards: self.layoutCards(rows), expanded: false, openId: $0)
        })
        pair("dock/auto-open", { k in Set(k % 2 == 0 ? ["p1", "p2"] : ["p1"]) }, port: {
            _ = Dock.autoOpen(previous: $0, rows: rows.map { (id: $0.id, kind: $0.kind) })
        }, core: { seen in
            _ = try? dockAutoOpen(previous: Array(seen), cards: rows.map { DcDockKindCard(id: $0.id, kind: $0.kind == .plan ? .plan : $0.kind == .question ? .question : .banner) })
        })
        let suggestion = { (k: Int) in
            [Dock.SuggestionInput(id: "s1", header: "4 suggested · 1 started", items: [("done", "A"), ("open", "B \(k % 2)"), ("open", "C")])]
        }
        pair("dock/suggestions", suggestion, port: { _ = Dock.suggestionSources($0) }, core: { rows in
            _ = try? dockSuggestionSources(rows: rows.map { row in
                DcDockSuggestionsRow(id: row.id, header: row.header, items: row.items.map { DcDockEntry(id: $0.state, text: $0.title) })
            })
        })
        // The whole band per body evaluation: rows + the band's view.
        pair("dock/screen", dockSources, port: { sources in
            let rows = Dock.rows(sources)
            _ = Dock.view(rows: rows, expanded: false, openId: "p1")
        }, core: { sources in
            let rows = (try? dockRows(sources: sources.map(\.dc)))?.map(Dock.Row.init) ?? []
            _ = try? dockLayout(cards: self.layoutCards(rows), expanded: false, openId: "p1")
        })
    }

    // MARK: - Prompts

    func testPrompts() throws {
        pair("prompts/delete-issue", { k in "EXP-\(k)" }, port: { _ = PortBaseline.deleteIssue(identifier: $0) }, core: {
            _ = Prompts.DeleteIssue.copy(identifier: $0)
        })
        pair("prompts/merge-issue-pr", { k in k }, port: { _ = PortBaseline.mergeIssuePr(number: 400 + $0, issueCount: 2) }, core: {
            _ = Prompts.MergeIssuePr.copy(number: 400 + $0, issueCount: 2)
        })
        pair("prompts/stop-run (no params)", { k in k }, port: { _ in _ = PortBaseline.stopRun() }, core: { _ in
            _ = Prompts.StopRun.copy()
        })
        pair("prompts/destructive-tool", { k in k % 2 == 0 ? "issues_write" : "boards" }, port: { _ = PortBaseline.destructiveTool($0, op: "delete") }, core: {
            _ = Prompts.destructiveTool($0, op: "delete")
        })
    }
}
