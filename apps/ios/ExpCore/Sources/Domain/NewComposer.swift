import Foundation

/// #EXP-2696: THE New composer (issues and chats behind the one New button).
/// Pure and locked by `packages/domain-contract/fixtures/new-composer.json`
/// (`tabsCases`, `bottomRowCases`, `teamFilterCases`, `teamLabelCases`, `teamFilterShownCases`,
/// `dismissCases`, `contentCases`, `presentationCases`), a 1:1 port of the TS
/// reference `src/new-composer.ts`; the fixture's `$comment` holds the rules.
public enum NewComposer {
    /// Fixture `copy`.
    public enum Copy {
        public static let issue = "Issue"
        public static let createIssue = "Create issue"
        public static let create = "Create"
        public static let allTeams = "All teams"
        public static let teams = "Teams"
        public static let teamsCount = "{count} teams"
        public static let more = "More"
        public static let expand = "Expand"
        public static let collapse = "Collapse"
        public static let close = "Close"
        public static let discard = "Discard draft"
        public static let draftSaved = "Draft saved"
        public static let reopen = "Reopen"
        public static let titlePlaceholder = "Issue title"
        public static let descriptionPlaceholder = "Add description…"
        public static let agentPlaceholder = "Message {name}…"
        public static let devicePlaceholder = "What should we build on {device}?"

        public static func agentPlaceholder(_ name: String) -> String {
            agentPlaceholder.replacingOccurrences(of: "{name}", with: name)
        }

        public static func devicePlaceholder(_ device: String) -> String {
            devicePlaceholder.replacingOccurrences(of: "{device}", with: device)
        }
    }

    /// Fixture `testIds`.
    public enum TestIds {
        public static let root = "new-composer"
        public static let tabs = "new-composer-tabs"
        public static let more = "new-composer-more"
        public static let teamFilter = "new-composer-teams"
        public static let expand = "new-composer-expand"
        public static let close = "new-composer-close"
        public static let title = "new-composer-title"
        public static let field = "new-composer-field"
        public static let bottomRow = "new-composer-row"
        public static let plus = "new-composer-plus"
        public static let action = "new-composer-action"
        public static let dot = "new-button-draft-dot"
    }

    /// Fixture `presentation`.
    public enum Presentation {
        public static let floatingWidth: Double = 880
        public static let expandedWidth: Double = 1120
        public static let topOffset: Double = 120
    }

    /// Fixture `motion.switchMs`.
    public static let switchMs = 180

    /// Fixture `motion.presentMs`: the phone sheet growing into the full-screen
    /// Issue page and back (one spring; reduced motion = instant).
    public static let presentMs = 280

    /// Fixture `teamFilter.allValue`.
    public static let allTeamsValue = "all"

    public enum FormFactor: String, Sendable {
        case phone, wide
    }

    /// Fixture `tabs.maxVisible`.
    public static func maxVisible(_ formFactor: FormFactor) -> Int {
        switch formFactor {
        case .phone: 3
        case .wide: 7
        }
    }

    // MARK: - Tabs

    public enum TabKind: String, Equatable, Sendable {
        case issue, agent, device
    }

    public struct Tab: Equatable, Sendable {
        /// `issue`, `agent:<id>` or `device:<id>`.
        public let value: String
        public let kind: TabKind
        public let label: String
        /// A divider stands before it (the first device the row shows).
        public let separatorBefore: Bool

        public init(value: String, kind: TabKind, label: String, separatorBefore: Bool) {
            self.value = value
            self.kind = kind
            self.label = label
            self.separatorBefore = separatorBefore
        }

        /// The id after `agent:` / `device:` (nil for `issue`).
        public var targetId: String? { NewComposer.targetId(value) }
    }

    public struct Tabs: Equatable, Sendable {
        /// In the row, in order.
        public let visible: [Tab]
        /// In the `···` menu, in order.
        public let overflow: [Tab]
        /// The selected tab's value (never empty).
        public let selected: String
    }

    /// A device as the top row reads it.
    public struct Device: Equatable, Sendable {
        public let id: String
        public let name: String
        public let online: Bool
        /// Runs coding sessions (the desktop app or the CLI daemon).
        public let coding: Bool

        public init(id: String, name: String, online: Bool, coding: Bool) {
            self.id = id
            self.name = name
            self.online = online
            self.coding = coding
        }
    }

    public static let issueValue = "issue"
    public static func agentValue(_ id: String) -> String { "agent:\(id)" }
    public static func deviceValue(_ id: String) -> String { "device:\(id)" }

    /// The kind a tab value names (nil = malformed).
    public static func kind(_ value: String) -> TabKind? {
        if value == issueValue { return .issue }
        if value.hasPrefix("agent:"), value.count > 6 { return .agent }
        if value.hasPrefix("device:"), value.count > 7 { return .device }
        return nil
    }

    /// The id a tab value carries after its kind.
    public static func targetId(_ value: String) -> String? {
        guard let colon = value.firstIndex(of: ":") else { return nil }
        let id = String(value[value.index(after: colon)...])
        return id.isEmpty ? nil : id
    }

    /// The top row for a viewer. `picked` = the last pick or the opener's
    /// seed (nil/unknown = the default: the Assistant, else the first agent,
    /// else Issue).
    public static func composerTabs<A: AgentRoleOrdered>(
        agents: [A], me: String?, devices: [Device], picked: String?, formFactor: FormFactor
    ) -> Tabs {
        let issue = Tab(value: issueValue, kind: .issue, label: Copy.issue, separatorBefore: false)
        let agentTabs = AgentOrdering.orderedAgents(agents, me: me).map {
            Tab(value: agentValue($0.agentId), kind: .agent, label: $0.agentName, separatorBefore: false)
        }
        let deviceTabs = devices.filter { $0.online && $0.coding }.enumerated().map { index, device in
            Tab(value: deviceValue(device.id), kind: .device, label: device.name, separatorBefore: index == 0)
        }
        let all = [issue] + agentTabs + deviceTabs
        let fallback = all.first { $0.kind == .agent }?.value ?? issueValue
        let selected = picked.flatMap { value in all.contains { $0.value == value } ? value : nil } ?? fallback
        let limit = maxVisible(formFactor)
        guard all.count > limit else { return Tabs(visible: all, overflow: [], selected: selected) }
        var visible = Array(all.prefix(limit))
        // The selected tab is never hidden: it takes the last visible place.
        if !visible.contains(where: { $0.value == selected }), let pick = all.first(where: { $0.value == selected }) {
            visible[limit - 1] = pick
        }
        let shown = Set(visible.map(\.value))
        // A divider only before the first device the row actually shows.
        var seenDevice = false
        let fixed = visible.map { tab -> Tab in
            let first = tab.kind == .device && !seenDevice
            if tab.kind == .device { seenDevice = true }
            return Tab(value: tab.value, kind: tab.kind, label: tab.label, separatorBefore: first)
        }
        let overflow = all.filter { !shown.contains($0.value) }.map {
            Tab(value: $0.value, kind: $0.kind, label: $0.label, separatorBefore: false)
        }
        return Tabs(visible: fixed, overflow: overflow, selected: selected)
    }

    // MARK: - Bottom row

    public enum FieldMode: String, Equatable, Sendable {
        case pick, read
    }

    public enum FieldId: String, Equatable, Sendable {
        case teamBoard, status, priority, assignee, labels
        case device, account, model, repository
    }

    public struct Field: Equatable, Sendable {
        public let id: FieldId
        public let mode: FieldMode

        public init(id: FieldId, mode: FieldMode) {
            self.id = id
            self.mode = mode
        }
    }

    public enum Action: String, Equatable, Sendable {
        case create, send
    }

    public struct BottomRow: Equatable, Sendable {
        public let fields: [Field]
        /// The primary action at the far right, after `+`.
        public let action: Action
    }

    /// Fixture `bottomRow`.
    public static let issueFields: [FieldId] = [.teamBoard, .status, .priority, .assignee, .labels]
    public static let agentFields: [FieldId] = [.device, .account, .model]
    public static let deviceFields: [FieldId] = [.repository, .model, .account]

    /// The bottom row under the text for the selected tab. `assistant` =
    /// the Assistant (its device and account are its own); `pinsModel` = an
    /// agent whose definition pins a model. #EXP-2746 (phone-runner.json,
    /// composer-context-row.json `local`): `local` = the device tab is a
    /// phone running its on-device agent: no login and no repository, so
    /// its row is the Model alone (the models it holds; no effort).
    public static func composerBottomRow(
        kind: TabKind, assistant: Bool = false, pinsModel: Bool = false, local: Bool = false
    ) -> BottomRow {
        switch kind {
        case .issue:
            return BottomRow(fields: issueFields.map { Field(id: $0, mode: .pick) }, action: .create)
        case .device:
            // The account follows the context row's rule (a null = no value);
            // a local agent runs on no repository (composer-menu.json).
            let account = ComposerContextRow.contextRow(.init(surface: .launch, recipient: .temporary, local: local)).account
            let ids = deviceFields.filter { id in
                !(local && id == .repository) && !(id == .account && account == nil)
            }
            return BottomRow(fields: ids.map { Field(id: $0, mode: .pick) }, action: .send)
        case .agent:
            return BottomRow(
                fields: agentFields.map { Field(id: $0, mode: $0 == .model && !pinsModel ? .pick : .read) },
                action: .send
            )
        }
    }

    // MARK: - Team filter

    /// The team filter's state: every team or the picked ids.
    public enum TeamFilter: Equatable, Hashable, Sendable {
        case all
        case teams([String])

        /// The picked ids (nil = every team).
        public var teamIds: [String]? {
            if case let .teams(ids) = self { return ids }
            return nil
        }
    }

    /// A pick in the team filter: from All a team checks just it, further
    /// picks toggle, unchecking the last or checking every team returns to
    /// All; an unknown team changes nothing.
    public static func teamFilterPick(_ current: TeamFilter, pick: String, teamIds: [String]) -> TeamFilter {
        if pick == allTeamsValue { return .all }
        guard teamIds.contains(pick) else { return current }
        guard case let .teams(picked) = current else { return .teams([pick]) }
        let next = picked.contains(pick) ? picked.filter { $0 != pick } : picked + [pick]
        let ordered = teamIds.filter { next.contains($0) }
        return ordered.isEmpty || ordered.count == teamIds.count ? .all : .teams(ordered)
    }

    /// #EXP-2782 (`teamFilterShownCases`): the team filter shows only where
    /// it changes something: the issue tab and a device tab (a plain chat),
    /// with more than one team. The Assistant and a team agent have no team
    /// scope (their sends never carry `scopeTeamIds`).
    public static func teamFilterShown(kind: TabKind, teamCount: Int) -> Bool {
        kind != .agent && teamCount > 1
    }

    /// The filter's trigger label.
    public static func teamFilterLabel(_ current: TeamFilter, teams: [(id: String, name: String)]) -> String {
        guard case let .teams(picked) = current else { return Copy.allTeams }
        let names = teams.filter { picked.contains($0.id) }.map(\.name)
        if names.count == 1 { return names[0] }
        return Copy.teamsCount.replacingOccurrences(of: "{count}", with: String(names.count))
    }

    // MARK: - Closing

    public enum Dismiss: String, Equatable, Sendable {
        case escape, close, outside, discard, sent
    }

    public struct DismissResult: Equatable, Sendable {
        /// The draft row survives.
        public let keep: Bool
        /// The "Draft saved · Reopen" toast shows.
        public let toast: Bool
    }

    /// What closing the composer does to its draft.
    public static func composerDismiss(how: Dismiss, hasContent: Bool) -> DismissResult {
        if how == .discard || how == .sent { return DismissResult(keep: false, toast: false) }
        return DismissResult(keep: hasContent, toast: hasContent)
    }

    /// The draft has content: text, a title or a file (picks alone never).
    public static func composerHasContent(text: String, title: String? = nil, attachmentIds: [String]? = nil) -> Bool {
        !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !(title ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !(attachmentIds ?? []).isEmpty
    }

    // MARK: - Presentation

    public enum PresentationKind: String, Equatable, Sendable {
        case fullscreen, sheet, floating, expanded, inline
    }

    public enum Host: String, Equatable, Sendable {
        case dialog, home
    }

    /// How the composer stands (plan v4): a phone docks it as a sheet, the
    /// Issue tab alone full screen; md+ the home page hosts it inline, every
    /// other opener floats it.
    public static func composerPresentation(_ formFactor: FormFactor, expanded: Bool, host: Host, kind: TabKind) -> PresentationKind {
        if formFactor == .phone { return kind == .issue ? .fullscreen : .sheet }
        if expanded { return .expanded }
        return host == .home ? .inline : .floating
    }
}
