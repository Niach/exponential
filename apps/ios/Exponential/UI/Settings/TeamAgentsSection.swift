import ExpUI
import ExpCore
import SwiftUI

/// EXP-1291: Team settings → Agents, managed exactly like boards — the
/// filled group band over flat rows (`TeamBoardsSection`), one row per agent
/// DEFINITION (NEW-2; its glyph tinted with its colour + its name). A row opens the agent
/// page (`AgentSettingsPage`); members open it read-only. Creating one is the
/// owner's, like a board.
///
/// S-3 (settings-nav.json `nav` Agents group): `@agents` = the team agents
/// (role agent only: another member's Assistant is never listed),
/// `@new-agent` = the owner's New agent. #EXP-1987: the viewer's own
/// Assistant left the group for Settings › Personal › Assistant.
struct TeamAgentsSection: View {
    /// The team's agent definitions (`SessionQueries.agents`), in their sort
    /// order. Assistants in it are dropped.
    let agents: [AgentDefinitionEntity]
    let isOwner: Bool
    /// #EXP-2997: the label of every device the viewer sees in this team, by
    /// its steer id.
    let deviceLabels: [String: String]
    /// #EXP-1788: the agents have not synced yet: skeleton rows in the
    /// rows' geometry (feedback-states.json `placeholder`).
    var loading = false
    /// nil = a new agent.
    let onOpen: (String?) -> Void

    private var teamAgents: [AgentDefinitionEntity] {
        agents.filter { !$0.isAssistant }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            GlassSectionBand(AgentSettings.Copy.title) {
                if isOwner {
                    GlassPill(AgentSettings.Copy.newAgent, icon: AppIcons.uiAdd, mode: .action {
                        onOpen(nil)
                    })
                    .accessibilityIdentifier("new-agent")
                    .settingsRow(AgentSettings.Copy.newAgent)
                }
            }

            if loading {
                SkeletonRows(rows: 2, rowHeight: Self.agentRowHeight)
                    .settingsChrome()
            }

            ForEach(loading ? [] : teamAgents) { agent in
                Button {
                    onOpen(agent.id)
                } label: {
                    HStack(spacing: 10) {
                        AppIcon(Self.iconName(agent), size: 16)
                            .foregroundStyle(Self.tint(agent))
                        VStack(alignment: .leading, spacing: 2) {
                            Text(agent.name)
                                .font(.expSubheadline)
                                .foregroundStyle(.white)
                                .lineLimit(1)
                            startLines(agent)
                        }
                        Spacer(minLength: 8)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .flatRow()
                .accessibilityIdentifier("agent-settings-row")
                .settingsRow(agent.name)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(AgentSettings.TestIds.list)
        // #EXP-2549: a search hides the band without a matching row.
        .settingsBand()
    }

    /// #EXP-2997 (agent-settings.json `listRow`): what starts the agent (and
    /// how many more triggers are enabled), then the device it runs on.
    @ViewBuilder
    private func startLines(_ agent: AgentDefinitionEntity) -> some View {
        let starts = AgentSettings.listTriggers(AgentTrigger.parseList(agent.triggers))
        HStack(spacing: 6) {
            Text(starts.text)
                .font(.expCaption)
                .lineLimit(1)
                .accessibilityIdentifier(AgentSettings.ListRow.triggerTestId)
            if starts.more > 0 {
                DeviceTag(AgentSettings.ListRow.more(starts.more))
                    .accessibilityIdentifier(AgentSettings.ListRow.moreTestId)
            }
        }
        .foregroundStyle(.white.opacity(TextOpacity.secondary))
        if let device = agent.deviceId.flatMap({ deviceLabels[$0] }), !device.isEmpty {
            Text(device)
                .font(.expCaption)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .lineLimit(1)
                .accessibilityIdentifier(AgentSettings.ListRow.deviceTestId)
        }
    }

    /// An agent row's height: `.subheadline` (20 pt), two `.caption` lines
    /// (16 pt, 2 pt apart) + 2 × 10 pt padding.
    static let agentRowHeight: CGFloat = 76
    /// A one-line row's: `.subheadline` + the padding.
    static let rowHeight: CGFloat = 40

    /// The agent's curated glyph, else the contract default (`bot`).
    static func iconName(_ agent: AgentDefinitionEntity) -> String {
        BoardTypeDisplay.iconName(for: agent.icon) ?? SessionTree.ListCopy.agentDefaultIcon
    }

    static func tint(_ agent: AgentDefinitionEntity) -> Color {
        Color(hex: agent.color ?? SessionTree.ListCopy.agentDefaultColor) ?? .gray
    }
}

/// NEW-2: the team's Events band under the agents (web `AgentEventsBand`):
/// the event stream newest first, capped at `cap`, as flat rows — the
/// trigger-event glyph, the event's name, who emitted it (the session's
/// title, the person's name, or Exponential) and the compact age.
struct TeamEventsSection: View {
    let events: [EventEntity]
    /// An emitting session's title, by id.
    let sessionTitles: [String: String]
    let users: [UserEntity]
    /// #EXP-1788: the stream has not been read yet (skeleton rows).
    var loading = false

    static let title = "Events"
    /// Web `AGENT_EVENTS_CAP`.
    nonisolated static let cap = 50

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            GlassSectionBand(Self.title)
            if loading {
                SkeletonRows(rows: 2, rowHeight: TeamAgentsSection.rowHeight)
                    .settingsChrome()
            } else if events.isEmpty {
                EmptyState(title: "No events yet", icon: AppIcons.triggerEvent, size: .list)
                    .padding(.vertical, 8)
                    .settingsChrome()
            }
            TimelineView(.everyMinute) { context in
                VStack(spacing: 0) {
                    ForEach(events) { event in
                        row(event, now: context.date)
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("agent-events")
        .settingsBand()
    }

    private func row(_ event: EventEntity, now: Date) -> some View {
        HStack(spacing: 10) {
            AppIcon(AppIcons.triggerEvent, size: 16)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
            Text(event.name)
                .font(.expSubheadline.weight(.medium))
                .foregroundStyle(.white)
                .lineLimit(1)
                .layoutPriority(1)
            Text(emitter(event))
                .font(.expSubheadline)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(RelativeTime.compact(wire: event.createdAt, now: now))
                .font(.expSubheadline.monospacedDigit())
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .flatRow()
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("agent-event-\(event.id)")
        .settingsRow(event.name, description: emitter(event))
    }

    /// Who emitted it (web `eventEmitterLabel`).
    private func emitter(_ event: EventEntity) -> String {
        switch event.emittedBy {
        case "session":
            let title = event.sessionId.flatMap { sessionTitles[$0] } ?? ""
            return title.isEmpty ? "Session" : title
        case "user":
            guard let userId = event.userId else { return "Someone" }
            let user = users.first { $0.id == userId }
            return user?.name ?? user?.email ?? "Someone"
        default:
            return "Exponential"
        }
    }
}
