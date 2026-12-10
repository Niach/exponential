import Foundation

/// #EXP-2668: the composer's CONTEXT ROW under the card (team · device ·
/// account), a 1:1 port of the TS reference
/// `packages/domain-contract/src/composer-context-row.ts` (desktop
/// `domain::composer_context_row`, Android `ComposerContextRow.kt`), locked
/// by `fixtures/composer-context-row.json` `cases`
/// (`ComposerContextRowTests`). The fixture's `$comment` holds the rules:
/// WHERE the message goes on the left (`start`), WHERE it runs on the right
/// (`device`, `account`); every value is THE genUI Select, subtle, a value
/// the composer cannot change the same Select `readOnly`.
public enum ComposerContextRow {
    public enum Surface: String, Equatable, Sendable, CaseIterable {
        case launch, session, agent
    }

    /// Launch: composer-home.json `agentRow`'s pick.
    public enum Recipient: String, Equatable, Sendable, CaseIterable {
        case temporary, assistant, agent
    }

    /// The left value: THE teams pick (the scope pill), the agent's team
    /// read-only, or none.
    public enum Start: String, Equatable, Sendable, CaseIterable {
        case teams
        case teamRead = "team-read"
    }

    public enum Device: String, Equatable, Sendable, CaseIterable {
        case pick, move, read
    }

    public enum Account: String, Equatable, Sendable, CaseIterable {
        case pick
        case switchLogin = "switch"
        case read
    }

    public struct Input: Equatable, Sendable {
        public var surface: Surface
        public var recipient: Recipient?
        /// The viewer is in several teams.
        public var multiTeam: Bool
        /// session / agent: composer-menu.json's `assistant` condition (the
        /// viewer's Assistant or a plain chat of theirs: the teams pick).
        public var teamsPick: Bool
        /// session: an app editor's composer.
        public var editor: Bool
        /// session: the session (an editor: its root) is live.
        public var live: Bool
        public var canSteer: Bool
        public var deviceOnline: Bool

        public init(
            surface: Surface,
            recipient: Recipient? = nil,
            multiTeam: Bool = false,
            teamsPick: Bool = false,
            editor: Bool = false,
            live: Bool = false,
            canSteer: Bool = false,
            deviceOnline: Bool = false
        ) {
            self.surface = surface
            self.recipient = recipient
            self.multiTeam = multiTeam
            self.teamsPick = teamsPick
            self.editor = editor
            self.live = live
            self.canSteer = canSteer
            self.deviceOnline = deviceOnline
        }
    }

    public struct Row: Equatable, Sendable {
        /// nil = no left value.
        public let start: Start?
        public let device: Device
        public let account: Account

        public init(start: Start?, device: Device, account: Account) {
            self.start = start
            self.device = device
            self.account = account
        }
    }

    /// Fixture `copy`.
    public enum Copy {
        public static let teamTitle = "Team"
        public static let deviceTitle = "Device"
        public static let accountTitle = "Account"
        public static let noDevice = "No device"
        public static let chooseDevice = "Choose device"
        public static let chooseAccount = "Choose account"
    }

    /// Fixture `testIds`.
    public enum TestIds {
        public static let row = "composer-context-row"
        public static let start = "composer-context-start"
        public static let device = "composer-context-device"
        public static let account = "composer-context-account"
    }

    /// Fixture `searchFrom`: the popup searches past this many options.
    public static let searchFrom = 8

    /// The row for `input` (every fixture case).
    public static func contextRow(_ input: Input) -> Row {
        let multi = input.multiTeam
        let steer = input.canSteer && input.deviceOnline
        if input.surface == .launch {
            switch input.recipient ?? .temporary {
            case .temporary: return Row(start: multi ? .teams : nil, device: .pick, account: .pick)
            case .assistant: return Row(start: multi ? .teams : nil, device: .read, account: .read)
            case .agent: return Row(start: .teamRead, device: .read, account: .read)
            }
        }
        let start: Start? = input.teamsPick && multi ? .teams : nil
        if input.surface == .agent { return Row(start: start, device: .read, account: steer ? .switchLogin : .read) }
        if input.editor {
            return input.live
                ? Row(start: start, device: .read, account: .switchLogin)
                : Row(start: start, device: .pick, account: .pick)
        }
        let live = input.live && steer
        return Row(start: start, device: live ? .move : .read, account: live ? .switchLogin : .read)
    }
}
