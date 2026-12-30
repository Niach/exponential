import Foundation

/// #EXP-2696: THE New composer (issues and chats behind the one New button).
/// Pure and locked by `packages/domain-contract/fixtures/new-composer.json`
/// (`tabsCases`, `rowCases`, `bottomRowCases`, `teamFilterCases`, `teamLabelCases`, `teamFilterShownCases`,
/// `dismissCases`, `contentCases`, `presentationCases`), a 1:1 port of the TS
/// reference `src/new-composer.ts`; the fixture's `$comment` holds the rules.
public enum NewComposer {
    /// Fixture `copy`.
    public enum Copy {
        public static let issue = "Issue"
        public static let agent = "Agent"
        public static let device = "Device"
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
        public static let unavailable = "{name} is not available."
        public static let agentUnavailable = "This agent is not available."
        public static let deviceUnavailable = "This device is not available."
        public static let deviceOffline = "{name} is offline."
        public static let deviceNoAgent = "No agent is signed in on {name}."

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
        public static let agentPlace = "new-composer-agents"
        public static let devicePlace = "new-composer-devices"
        public static let more = "new-composer-more"
        public static let teamFilter = "new-composer-teams"
        public static let expand = "new-composer-expand"
        public static let close = "new-composer-close"
        public static let title = "new-composer-title"
        public static let field = "new-composer-field"
        public static let bottomRow = "new-composer-row"
        public static let plus = "new-composer-plus"
        public static let action = "new-composer-action"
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
        /// A divider stands before it (the first device).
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

    /// Whether the selected target can be sent to now.
    public enum TargetState: String, Equatable, Sendable {
        case ready
        /// Its list is not in yet: Send is held, no notice.
        case loading
        /// Its list is in and it cannot be sent to: Send is held, `notice` shows.
        case missing
    }

    public struct Tabs: Equatable, Sendable {
        /// Every target, in order: Issue, the agents, the eligible devices.
        public let tabs: [Tab]
        /// The selected tab's value (never empty).
        public let selected: String
        /// The selected target: Send only while `ready`.
        public let state: TargetState
        /// `missing`: the line under the box.
        public let notice: String?

        public init(tabs: [Tab], selected: String, state: TargetState = .ready, notice: String? = nil) {
            self.tabs = tabs
            self.selected = selected
            self.state = state
            self.notice = notice
        }

        /// The selected tab.
        public var current: Tab? { tabs.first { $0.value == selected } }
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

    /// The targets for a viewer. `picked` = the last pick, the opener's seed
    /// or the restored tab: it stays selected even when its target is gone
    /// (#EXP-2974); only nothing picked (nil, malformed) = the default (the
    /// Assistant, else the first agent, else Issue). `devices` = EVERY listed
    /// device, only the online coding ones are targets; `pickedName` = the
    /// picked target's last known name.
    public static func composerTabs<A: AgentRoleOrdered>(
        agents: [A], me: String?, devices: [Device], picked: String?, pickedName: String? = nil,
        agentsLoaded: Bool = true, devicesLoaded: Bool = true
    ) -> Tabs {
        var agentTabs = AgentOrdering.orderedAgents(agents, me: me).map {
            Tab(value: agentValue($0.agentId), kind: .agent, label: $0.agentName, separatorBefore: false)
        }
        var deviceTabs = devices.filter { $0.online && $0.coding }.map {
            Tab(value: deviceValue($0.id), kind: .device, label: $0.name, separatorBefore: false)
        }
        var state = TargetState.ready
        var notice: String?
        let target = picked.flatMap { value in kind(value).map { (value: value, kind: $0) } }
        if let target, target.kind != .issue, !(agentTabs + deviceTabs).contains(where: { $0.value == target.value }) {
            let agent = target.kind == .agent
            let listed = agent ? nil : devices.first { $0.id == targetId(target.value) }
            let name = [listed?.name, pickedName].compactMap { $0 }.first { !$0.isEmpty }
            let tab = Tab(
                value: target.value, kind: target.kind, label: name ?? (agent ? Copy.agent : Copy.device), separatorBefore: false
            )
            if agent { agentTabs.append(tab) } else { deviceTabs.append(tab) }
            state = (agent ? agentsLoaded : devicesLoaded) ? .missing : .loading
            if state == .missing {
                let template: String
                if name == nil {
                    template = agent ? Copy.agentUnavailable : Copy.deviceUnavailable
                } else if let listed {
                    template = listed.online ? Copy.deviceNoAgent : Copy.deviceOffline
                } else {
                    template = Copy.unavailable
                }
                notice = template.replacingOccurrences(of: "{name}", with: name ?? "")
            }
        }
        if let first = deviceTabs.first {
            deviceTabs[0] = Tab(value: first.value, kind: first.kind, label: first.label, separatorBefore: true)
        }
        return Tabs(
            tabs: [Tab(value: issueValue, kind: .issue, label: Copy.issue, separatorBefore: false)] + agentTabs + deviceTabs,
            selected: target?.value ?? agentTabs.first?.value ?? issueValue,
            state: state,
            notice: notice
        )
    }

    // MARK: - The top row (#EXP-2974)

    /// One place of the top row.
    public struct Place: Equatable, Sendable {
        /// What it stands for; nil = the device picker while no device is picked.
        public let value: String?
        public let kind: TabKind
        public let label: String
        public let separatorBefore: Bool
        /// The recipient: the selected look, and the tick in its menu.
        public let selected: Bool
        /// nil = a tab: a press selects `value`. Else a picker: a press only
        /// opens the menu of these values.
        public let menu: [String]?

        public init(value: String?, kind: TabKind, label: String, separatorBefore: Bool, selected: Bool, menu: [String]?) {
            self.value = value
            self.kind = kind
            self.label = label
            self.separatorBefore = separatorBefore
            self.selected = selected
            self.menu = menu
        }
    }

    public struct Row: Equatable, Sendable {
        /// The three fixed places instead of one tab per target.
        public let grouped: Bool
        public let places: [Place]
    }

    /// The top row over `composerTabs`. `fits` = every tab, at its natural
    /// width, fits the row's room (unmeasured = true). `state` = the
    /// selected target's: one that is not ready is no row of its menu.
    /// Never changes `selected`.
    public static func composerRow(
        tabs: [Tab], selected: String, state: TargetState = .ready, formFactor: FormFactor, fits: Bool
    ) -> Row {
        if tabs.count <= 1 || (fits && tabs.count <= maxVisible(formFactor)) {
            return Row(grouped: false, places: tabs.map {
                Place(
                    value: $0.value, kind: $0.kind, label: $0.label, separatorBefore: $0.separatorBefore,
                    selected: $0.value == selected, menu: nil
                )
            })
        }
        let places = [TabKind.issue, .agent, .device].compactMap { kind -> Place? in
            let own = tabs.filter { $0.kind == kind }
            guard let first = own.first else { return nil }
            let current = own.first { $0.value == selected }
            // An unpicked device place names no machine; an agent place, the default.
            let shown = current ?? (kind == .device ? nil : first)
            return Place(
                value: shown?.value,
                kind: kind,
                label: shown?.label ?? Copy.device,
                separatorBefore: false,
                selected: current != nil,
                menu: kind == .issue ? nil : own.filter { $0 != current || state == .ready }.map(\.value)
            )
        }
        return Row(grouped: true, places: places)
    }

    /// The two pickers' widths in a grouped row: they share `room`, each up
    /// to half, one that needs less giving its rest to the other (a long
    /// device name never pushes another place out). `natural` = their own
    /// widths, in order; a lone picker may take the whole room.
    public static func pickerWidths(natural: [Double], room: Double) -> [Double] {
        guard natural.count == 2, natural[0] + natural[1] > room else { return natural.map { min($0, max(room, 0)) } }
        let half = max(room, 0) / 2
        if natural[0] <= half { return [natural[0], room - natural[0]] }
        if natural[1] <= half { return [room - natural[1], natural[1]] }
        return [half, half]
    }

    // MARK: - The pick (#EXP-2974)

    /// The person's pick, kept whatever happens to its target: a press, an
    /// opener's seed or a restored tab, with the target's last known name.
    /// Holds the two rules only the fixture's `$comment` states (`follow`).
    public struct Pick: Equatable, Sendable {
        /// The picked tab; nil = the default shows.
        public private(set) var value: String?
        public private(set) var name: String?
        /// A play button's subject that named no device: it runs on one, the
        /// first the device list resolves to.
        public private(set) var seeking: Bool

        public init(_ value: String? = nil, name: String? = nil, seeking: Bool = false) {
            self.value = value
            self.name = value == nil ? nil : name
            self.seeking = value == nil && seeking
        }

        /// A press or a restored tab.
        public mutating func pick(_ value: String, name: String? = nil) {
            self = Pick(value, name: name)
        }

        /// The targets as they stand. `seekedDevice` = the device a launch
        /// without a named one runs on (nil = none known).
        public func tabs<A: AgentRoleOrdered>(
            agents: [A], me: String?, devices: [Device], seekedDevice: String?, agentsLoaded: Bool, devicesLoaded: Bool
        ) -> Tabs {
            let sought = seeking ? seekedDevice.map(NewComposer.deviceValue) : nil
            let tabs = NewComposer.composerTabs(
                agents: agents, me: me, devices: devices, picked: value ?? sought, pickedName: name,
                agentsLoaded: agentsLoaded, devicesLoaded: devicesLoaded
            )
            // A play button's device is still on its way: nothing goes to the
            // default. Without a device the default takes it, which needs the agents.
            let found = devicesLoaded && (seekedDevice != nil || agentsLoaded)
            guard seeking, !found else { return tabs }
            return Tabs(tabs: tabs.tabs, selected: tabs.selected, state: .loading)
        }

        /// After any change of the lists or the draft: a play button's device
        /// becomes the pick the moment it resolves; the shown default becomes
        /// the pick once the draft has content and the lists are in; the
        /// picked target's name is kept for when it is gone.
        public mutating func follow(_ tabs: Tabs, agentsLoaded: Bool, hasContent: Bool) {
            if value == nil {
                if seeking {
                    guard tabs.state != .loading else { return }
                    seeking = false
                    value = tabs.selected
                } else if hasContent, agentsLoaded {
                    value = tabs.selected
                }
            }
            if value == tabs.selected, tabs.state == .ready, let label = tabs.current?.label { name = label }
        }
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
