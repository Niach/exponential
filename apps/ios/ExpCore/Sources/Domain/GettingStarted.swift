import Foundation

/// EXP-1270 (EXP-1259 D6): Getting started ×4 = ONE block — a group band
/// (title, `N of M`, a meter, Docs) over flat hairline-divided ROWS.
/// #EXP-2973: the work row (the first session or issue, once there is one),
/// the open core steps, the ONE next of them expanded (its `why` + ONE `cta`
/// button), the other open steps under Optional setup, then the done ones
/// folded behind `{n} completed`; no numbers, no locked state. The
/// pure model `deriveGettingStarted(signals, permissions, platform)` ported
/// from web `components/getting-started/getting-started-model.ts` (desktop
/// `getting_started.rs`, Android `GettingStartedModel.kt`), locked against
/// `packages/domain-contract/fixtures/getting-started.json` by
/// `GettingStartedTests` (every case, whole objects).
public enum GettingStarted {
    public enum Key: String, CaseIterable, Sendable {
        case board, issue, repository, device, push, run, ci, invite, server, mcp, widget, github
    }

    /// What a row's tap runs (`targets` in the fixture's `$comment`).
    public enum Target: String, Sendable {
        case createBoard = "create-board"
        /// THE New composer on its Issue tab (#EXP-2973).
        case newIssue = "new-issue"
        case newRepository = "new-repository"
        case push
        case ci
        case github
        case addDevice = "add-device"
        case agent
        case invite
        case addServer = "add-server"
        case mcp
        case widget
    }

    public enum Platform: String, Sendable {
        case pointer
        case phone
    }

    public struct Signals: Equatable, Sendable {
        public var hasBoard = false
        /// #EXP-2973: the team has an issue.
        public var hasIssue = false
        /// #EXP-2175: the team has a repository, hosted or linked.
        public var hasRepository = false
        /// #EXP-2175: a repository holds code (`repositories.hasCode`).
        public var hasPushedCode = false
        /// #EXP-2175: a synced device has its CI runner on.
        public var hasRunner = false
        /// #EXP-2175: a team CI run succeeded.
        public var hasGreenRun = false
        public var githubInstalled = false
        public var hasDesktopDevice = false
        public var hasServerDevice = false
        /// A root chat (an agent's own conversation and an app's editor are none).
        public var hasCodingSession = false
        public var hasInvitedTeam = false
        public var mcpConnected = false
        public var hasWidget = false

        public init(
            hasBoard: Bool = false,
            hasIssue: Bool = false,
            hasRepository: Bool = false,
            hasPushedCode: Bool = false,
            hasRunner: Bool = false,
            hasGreenRun: Bool = false,
            githubInstalled: Bool = false,
            hasDesktopDevice: Bool = false,
            hasServerDevice: Bool = false,
            hasCodingSession: Bool = false,
            hasInvitedTeam: Bool = false,
            mcpConnected: Bool = false,
            hasWidget: Bool = false
        ) {
            self.hasBoard = hasBoard
            self.hasIssue = hasIssue
            self.hasRepository = hasRepository
            self.hasPushedCode = hasPushedCode
            self.hasRunner = hasRunner
            self.hasGreenRun = hasGreenRun
            self.githubInstalled = githubInstalled
            self.hasDesktopDevice = hasDesktopDevice
            self.hasServerDevice = hasServerDevice
            self.hasCodingSession = hasCodingSession
            self.hasInvitedTeam = hasInvitedTeam
            self.mcpConnected = mcpConnected
            self.hasWidget = hasWidget
        }
    }

    public struct Permissions: Equatable, Sendable {
        public var canManageMembers: Bool
        public var canManageWidgets: Bool

        public init(canManageMembers: Bool, canManageWidgets: Bool) {
            self.canManageMembers = canManageMembers
            self.canManageWidgets = canManageWidgets
        }
    }

    public struct Step: Equatable, Sendable {
        public let key: Key
        /// The row's title (fixture `steps[].title`).
        public let title: String
        /// Concept id (`packages/icons/icons.json`).
        public let icon: String
        public let target: Target
        public let needsDevice: Bool
        /// #EXP-2175: opens New repository while the team has none.
        public var needsRepository = false
        /// #EXP-2175: opens the device step (its runner switch) while no runner is on.
        public var needsRunner = false
        /// #EXP-2973: opens Create a board for an owner, hidden for others.
        public var needsBoard = false
        public let visibleWhen: VisibleWhen?
        public let phones: Bool
        /// The expanded (next) row's ONE sentence.
        public let why: String
        /// The expanded row's primary button label.
        public let cta: String
        /// #EXP-2973: a step of the path (the only counted ones).
        public var core = false
        /// Never counted in `complete` (#EXP-2175: GitHub).
        public var optional = false
    }

    public enum VisibleWhen: String, Sendable {
        case canManageMembers, canManageWidgets
    }

    /// The steps in display order (fixture `steps`; #EXP-2175: GitHub last
    /// and optional).
    public static let steps: [Step] = [
        Step(key: .board, title: "Create a board", icon: "ui-folder", target: .createBoard, needsDevice: false, visibleWhen: .canManageMembers, phones: true,
             why: "A board holds the issues your agents work on.",
             cta: "Create a board", core: true),
        Step(key: .issue, title: "Create your first issue", icon: "ui-add", target: .newIssue, needsDevice: false, needsBoard: true, visibleWhen: nil, phones: true,
             why: "Describe what you want done. An agent or a teammate picks it up.",
             cta: "New issue", core: true),
        Step(key: .repository, title: "Create a repository", icon: "ui-repository", target: .newRepository, needsDevice: false, visibleWhen: nil, phones: true,
             why: "Sessions branch, push and open pull requests on it.",
             cta: "Create a repository"),
        Step(key: .device, title: "Add a device", icon: "ui-device", target: .addDevice, needsDevice: false, visibleWhen: nil, phones: true,
             why: "Sessions run on your computer. The desktop app registers it.",
             cta: "Add a device"),
        Step(key: .push, title: "Push your code", icon: "sc-push", target: .push, needsDevice: true, needsRepository: true, visibleWhen: nil, phones: true,
             why: "Add the remote from your project's folder, then push.",
             cta: "Push your code"),
        Step(key: .run, title: "Start a session", icon: "action-run", target: .agent, needsDevice: true, visibleWhen: nil, phones: true,
             why: "Pick an issue or type what to build, then watch it work.",
             cta: "Start a session"),
        Step(key: .ci, title: "See CI pass", icon: "nav-ci", target: .ci, needsDevice: false, needsRunner: true, visibleWhen: nil, phones: true,
             why: "Your first chat proposes a pipeline when the repository has none.",
             cta: "See CI pass"),
        Step(key: .invite, title: "Invite your team", icon: "ui-invite", target: .invite, needsDevice: false, visibleWhen: .canManageMembers, phones: true,
             why: "Teammates see every board, session and review.",
             cta: "Invite your team"),
        Step(key: .server, title: "Set up a server", icon: "ui-server", target: .addServer, needsDevice: false, visibleWhen: nil, phones: true,
             why: "An always-on machine takes sessions while your laptop is closed.",
             cta: "Set up a server"),
        Step(key: .mcp, title: "Connect your tools", icon: "ui-mcp", target: .mcp, needsDevice: false, visibleWhen: nil, phones: false,
             why: "Claude, ChatGPT or Cursor read and file issues through MCP.",
             cta: "Connect your tools"),
        Step(key: .widget, title: "Feedback widget", icon: "ui-widget", target: .widget, needsDevice: false, visibleWhen: .canManageWidgets, phones: false,
             why: "A snippet on your site turns feedback into issues.",
             cta: "Feedback widget"),
        Step(key: .github, title: "Connect GitHub", icon: "ui-github", target: .github, needsDevice: false, visibleWhen: nil, phones: true,
             why: "Link repositories that stay on GitHub, or mirror to it.",
             cta: "Connect GitHub", optional: true),
    ]

    public struct Entry: Equatable, Sendable, Identifiable {
        public let key: Key
        public let done: Bool
        /// The step's target, or `add-device` for a step that needs a device
        /// while there is none.
        public let target: Target
        /// The first open core step.
        public let next: Bool
        public let group: Group
        public var id: String { key.rawValue }

        public init(key: Key, done: Bool, target: Target, next: Bool, group: Group) {
            self.key = key
            self.done = done
            self.target = target
            self.next = next
            self.group = group
        }
    }

    /// #EXP-2973: where a row sits: the path's open steps, the other open
    /// ones, or folded as done.
    public enum Group: String, Sendable {
        case path, optional, done
    }

    /// #EXP-2973: the real work that finished the path.
    public enum Work: String, CaseIterable, Sendable {
        case session, issue

        public var label: String {
            switch self {
            case .session: "First session started"
            case .issue: "First issue created"
            }
        }

        public var cta: String {
            switch self {
            case .session: "Open chat"
            case .issue: "Open issue"
            }
        }
    }

    public struct State: Equatable, Sendable {
        /// In display order: path, optional, done.
        public let entries: [Entry]
        /// What the block leads with once the path is finished.
        public let work: Work?
        public let done: Int
        public let total: Int
        /// `{done} of {total}` over the core steps (empty without any).
        public let progress: String
        /// Every visible step but GitHub is done: the block (and its entry) disappear.
        public let complete: Bool
    }

    public static let title = "Getting started"
    public static let docsLabel = "Docs"
    public static let docsIcon = "ui-docs"
    public static let docsUrl = URL(string: "https://exponential.at/docs/get-started/")!
    /// The header's progress meter width.
    public static let meterWidth: Double = 160
    /// The small label trailing the expanded (next) row's title.
    public static let nextLabel = "Next"
    /// #EXP-2973: the band over the open steps that are not part of the path.
    public static let optionalLabel = "Optional setup"
    /// The fold over the done steps.
    public static func completed(_ n: Int) -> String { "\(n) completed" }
    /// The block's widest (the pointer dialog's width); phones fill the sheet.
    public static let maxWidth: Double = 560

    /// The row geometry (fixture `row`).
    public enum Row {
        /// A row's least height on a pointer client.
        public static let height: Double = 44
        /// A row's least height on a phone.
        public static let heightPhone: Double = 48
        public static let iconSize: Double = 16
        /// Horizontal padding.
        public static let padding: Double = 16
        /// The expanded row's vertical padding.
        public static let expandedPadding: Double = 14
    }

    public enum TestId {
        public static let block = "getting-started"
        public static let docs = "getting-started-docs"
        public static let entry = "getting-started-entry"
        public static func row(_ key: Key) -> String { "getting-started-row-\(key.rawValue)" }
        public static let cta = "getting-started-cta"
        public static let work = "getting-started-work"
        public static let optional = "getting-started-optional"
        public static let completed = "getting-started-completed"
    }

    public static func progress(done: Int, total: Int) -> String { "\(done) of \(total)" }

    /// The row title for `key`.
    public static func title(_ key: Key) -> String {
        steps.first { $0.key == key }?.title ?? key.rawValue
    }

    /// The expanded row's sentence for `key`.
    public static func why(_ key: Key) -> String {
        steps.first { $0.key == key }?.why ?? ""
    }

    /// The expanded row's button label for `key`.
    public static func cta(_ key: Key) -> String {
        steps.first { $0.key == key }?.cta ?? title(key)
    }

    static func isDone(_ key: Key, _ s: Signals) -> Bool {
        switch key {
        case .board: s.hasBoard
        case .issue: s.hasIssue || s.hasCodingSession
        case .repository: s.hasRepository
        case .github: s.githubInstalled
        case .device: s.hasDesktopDevice || s.hasServerDevice
        case .push: s.hasPushedCode
        case .run: s.hasCodingSession
        case .ci: s.hasGreenRun
        case .invite: s.hasInvitedTeam
        case .server: s.hasServerDevice
        case .mcp: s.mcpConnected
        case .widget: s.hasWidget
        }
    }

    /// A step's tap: the device step first, then New repository, then the
    /// device step again for its runner switch.
    static func target(_ step: Step, _ s: Signals, hasDevice: Bool) -> Target {
        if step.needsBoard && !s.hasBoard { return .createBoard }
        if step.needsDevice && !hasDevice { return .addDevice }
        if step.needsRepository && !s.hasRepository { return .newRepository }
        if step.needsRunner && !s.hasRunner { return .addDevice }
        return step.target
    }

    /// #EXP-2175 (`push`): the Push your code sheet.
    public enum Push {
        public static let title = "Push your code"
        public static let language = "bash"
        public static let commands = [
            "exponential repo add {team}/{repository}",
            "git push -u exponential {branch}",
        ]
    }

    /// The sheet's commands: `{repository}` = the full name after its last `/`.
    public static func pushCommands(team: String, fullName: String, branch: String) -> String {
        let name = fullName.split(separator: "/", omittingEmptySubsequences: false).last.map(String.init) ?? fullName
        return Push.commands
            .map {
                $0.replacingOccurrences(of: "{team}", with: team)
                    .replacingOccurrences(of: "{repository}", with: name)
                    .replacingOccurrences(of: "{branch}", with: branch)
            }
            .joined(separator: "\n")
    }

    /// The block's entries for `signals` as `permissions` and `platform` see it.
    public static func derive(_ signals: Signals, permissions: Permissions, platform: Platform) -> State {
        let hasDevice = signals.hasDesktopDevice || signals.hasServerDevice
        func allowed(_ step: Step) -> Bool {
            switch step.visibleWhen {
            case .canManageMembers: permissions.canManageMembers
            case .canManageWidgets: permissions.canManageWidgets
            case nil: true
            }
        }
        let canCreateBoard = steps.first { $0.key == .board }.map(allowed) ?? false
        let visible = steps.filter { step in
            (platform == .pointer || step.phones) && allowed(step)
                && (!step.needsBoard || signals.hasBoard || canCreateBoard)
        }
        let work: Work? = signals.hasCodingSession ? .session : signals.hasIssue ? .issue : nil
        var path: [Entry] = []
        var optional: [Entry] = []
        var completed: [Entry] = []
        for step in visible {
            let done = isDone(step.key, signals)
            // A session finished the path: there is no first issue to show.
            if step.key == .issue, done, !signals.hasIssue { continue }
            let group: Group = done ? .done : step.core && work == nil ? .path : .optional
            let entry = Entry(
                key: step.key, done: done, target: target(step, signals, hasDevice: hasDevice),
                next: group == .path && path.isEmpty, group: group
            )
            switch group {
            case .path: path.append(entry)
            case .optional: optional.append(entry)
            case .done: completed.append(entry)
            }
        }
        let core = visible.filter(\.core)
        let done = work == nil ? core.filter { isDone($0.key, signals) }.count : core.count
        let required = visible.filter { !$0.optional }
        return State(
            entries: path + optional + completed,
            work: work,
            done: done,
            total: core.count,
            progress: core.isEmpty ? "" : progress(done: done, total: core.count),
            complete: !required.isEmpty && required.allSatisfy { isDone($0.key, signals) }
        )
    }
}
