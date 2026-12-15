import Foundation

/// #EXP-2668: the composer's CONTEXT ROW (team · device · account). Pure and
/// locked by `packages/domain-contract/fixtures/composer-context-row.json`,
/// a 1:1 port of the TS reference `src/composer-context-row.ts`; the
/// fixture's `$comment` holds the rules. On iOS the New composer's bottom
/// row (#EXP-2696, `NewComposer.composerBottomRow`) is the one surface
/// (#EXP-2782, owner 2026-12-15: a running chat draws no row; its `move` /
/// `switch` / `pick` values are the "+" Device and Account rows); #EXP-2746: a phone's `local` agent has no
/// login, so `account` is nil (no value at all).
public enum ComposerContextRow {
    /// Fixture `copy`.
    public enum Copy {
        public static let teamTitle = "Team"
        public static let deviceTitle = "Device"
        public static let accountTitle = "Account"
        public static let noDevice = "No device"
        public static let chooseDevice = "Choose device"
        public static let chooseAccount = "Choose account"
        /// #EXP-2772: the session's design system (the read-only `design` value).
        public static let designTitle = "Design system"
    }

    /// Fixture `testIds`.
    public enum TestIds {
        public static let row = "composer-context-row"
        public static let start = "composer-context-start"
        public static let device = "composer-context-device"
        public static let account = "composer-context-account"
        public static let design = "composer-context-design"
    }

    /// #EXP-2772 (`design`): the read-only design value's accessibility
    /// name, `copy.designTitle: <name> v<version>`.
    public static func designName(name: String, version: Int) -> String {
        "\(Copy.designTitle): \(name) v\(version)"
    }

    /// Fixture `searchFrom`.
    public static let searchFrom = 8

    public enum Start: String, Equatable, Sendable, CaseIterable {
        case teams
        case teamRead = "team-read"
    }

    public enum Device: String, Equatable, Sendable, CaseIterable {
        case pick, move, read
    }

    public enum Account: String, Equatable, Sendable, CaseIterable {
        case pick, `switch`, read
    }

    public enum Surface: String, Equatable, Sendable {
        case launch, session, agent
    }

    public enum Recipient: String, Equatable, Sendable {
        case temporary, assistant, agent
    }

    public struct Input: Equatable, Sendable {
        public var surface: Surface
        /// launch: composer-home.json `agentRow`'s pick (nil = temporary).
        public var recipient: Recipient?
        /// The viewer is in several teams.
        public var multiTeam: Bool
        /// session / agent: composer-menu.json's `assistant` condition.
        public var teamsPick: Bool
        /// session: an app editor's composer.
        public var editor: Bool
        /// session: the session (an editor: its root) is live.
        public var live: Bool
        public var canSteer: Bool
        public var deviceOnline: Bool
        /// #EXP-2746: the picked (launch) or session device is a phone
        /// running its `local` agent: no login, so no account value.
        public var local: Bool

        public init(
            surface: Surface, recipient: Recipient? = nil, multiTeam: Bool = false, teamsPick: Bool = false,
            editor: Bool = false, live: Bool = false, canSteer: Bool = false, deviceOnline: Bool = false,
            local: Bool = false
        ) {
            self.surface = surface
            self.recipient = recipient
            self.multiTeam = multiTeam
            self.teamsPick = teamsPick
            self.editor = editor
            self.live = live
            self.canSteer = canSteer
            self.deviceOnline = deviceOnline
            self.local = local
        }
    }

    public struct Row: Equatable, Sendable {
        /// nil = no team value.
        public let start: Start?
        public let device: Device
        /// nil = no account value (#EXP-2746: a phone's `local`).
        public let account: Account?

        public init(start: Start?, device: Device, account: Account?) {
            self.start = start
            self.device = device
            self.account = account
        }
    }

    public static func contextRow(_ input: Input) -> Row {
        let row = baseRow(input)
        return input.local ? Row(start: row.start, device: row.device, account: nil) : row
    }

    private static func baseRow(_ input: Input) -> Row {
        let multi = input.multiTeam
        let steer = input.canSteer && input.deviceOnline
        if input.surface == .launch {
            switch input.recipient ?? .temporary {
            case .temporary: return Row(start: multi ? .teams : nil, device: .pick, account: .pick)
            case .assistant: return Row(start: multi ? .teams : nil, device: .read, account: .read)
            case .agent: return Row(start: .teamRead, device: .read, account: .read)
            }
        }
        // #EXP-2763: an existing chat never picks teams (only a NEW chat does).
        let start: Start? = nil
        if input.surface == .agent { return Row(start: start, device: .read, account: steer ? .switch : .read) }
        if input.editor {
            return input.live ? Row(start: start, device: .read, account: .switch) : Row(start: start, device: .pick, account: .pick)
        }
        let live = input.live && steer
        return Row(start: start, device: live ? .move : .read, account: live ? .switch : .read)
    }
}
