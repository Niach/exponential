import Foundation

/// Session 58cb32df (owner 2026-10-23, #EXP-1373): Chats, the phone app's
/// WhatsApp-like list, the context menus ×4, the transcript
/// dividers and the surface card's reply. Pure and byte-locked by
/// `packages/domain-contract/fixtures/chats.json` (its `$comment` holds the
/// rules; TS reference `src/chats.ts`). `ChatsTests` replays every case group.
public enum Chats {
    // MARK: - Fixture constants

    /// Fixture `copy`.
    public enum Copy {
        public static let title = "Chats"
        public enum Tabs {
            public static let chats = "Chats"
            public static let teams = "Teams"
            public static let assistant = "Assistant"
            public static let new = "New"
            /// #EXP-2171: the phones' last cell (Devices · CI · Settings).
            public static let more = "More"
        }
        /// Page header titles.
        public enum Headers {
            public static let chats = "Chats"
            public static let teams = "Teams"
            public static let settings = "Settings"
            public static let devices = "Devices"
            public static let agent = "Agent"
        }
        /// #EXP-2109: the New popup.
        public enum NewMenu {
            public static let issue = "Issue"
            public static let chat = "Chat"
        }
        public enum Preview {
            public static let working = "working…"
            public static let question = "Question: {text}"
            public static let plan = "Plan: {text}"
            public static let you = "You: {text}"
            public static let member = "{name}: {text}"
            public static let picture = "Picture"
            public static let surface = "Preview"
            public static let empty = "No messages yet"
            /// #EXP-1399: the bus's `askText` leads an `ask` mirror's body.
            public static let askQuestionLead = "Asks: "
            public static let askPlanLead = "Proposes a plan:"
            /// #EXP-1399 review: the server's NEUTRAL mirror (a reader may
            /// not see the origin) and the private preview lines.
            public static let askPrivateQuestionLead = "Asks a question in a private chat."
            public static let askPrivatePlanLead = "Proposes a plan in a private chat."
            public static let questionPrivate = "Question in a private chat"
            public static let planPrivate = "Plan in a private chat"
            /// #EXP-1408: the bus's NEUTRAL lines for a private chat.
            public static let privateReplyLead = "A private chat replied."
            public static let privateReportLead = "A private chat finished."
            public static let privatePrLead = "A private chat opened a pull request."
        }
        public enum Time {
            public static let yesterday = "Yesterday"
            public static let weekdaysShort = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            public static let monthsShort = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        }
        public enum Menu {
            public static let delete = "Delete"
            public static let compact = "Compact conversation"
            public static let newConversation = "New conversation"
            public static let settings = "Agent settings"
        }
        public enum ConfirmDelete {
            public static let title = "Delete this chat?"
            public static let body = "Its messages and sessions are deleted for everyone. Pull requests stay on GitHub."
        }
        public enum Toasts {
            public static let deleteFailed = "Couldn't delete the chat"
            public static let selectionFailed = "Couldn't update every chat"
            public static let selectionPartial = "{n} of {m} chats couldn't be updated"
        }
        /// S-3: the composer stop-turn's toasts (`copy.stopTurn`): a refused
        /// `sessions.stop` → `failed`, `delivered == false` → `notDelivered`.
        public enum StopTurn {
            public static let failed = "Couldn't stop the turn"
            public static let notDelivered = "The device didn't get the stop"
        }
        public enum Dividers {
            public static let new = "New conversation"
            public static let compact = "Conversation compacted"
        }
        public static let superseded = "Replaced by a newer plan"
        public enum BoardChips {
            public static let all = "All issues"
            public static let mine = "My issues"
            public static let drafts = "Drafts"
        }
        public static let inbox = "Inbox"
        /// #EXP-1380: the transcript window's ghost button.
        public static let loadEarlier = "Load earlier"
        /// #EXP-1380: the transcript's ONE status line while the chat works.
        public static let working = "Working…"
        /// #EXP-1388: the chat list's selection bar.
        public enum Selection {
            public static let select = "Select"
            public static let count = "{n}"
            public static let markRead = "Mark read"
            public static let markUnread = "Mark unread"
            public static let archive = "Archive"
            public static let unarchive = "Unarchive"
            public static let delete = "Delete"
            public static let confirmDeleteMany = "Delete {n} chats?"

            public static func countLine(_ n: Int) -> String {
                count.replacingOccurrences(of: "{n}", with: String(n))
            }
        }
        /// #EXP-1388: the Archived entry row and page.
        public enum Archived {
            public static let entry = "Archived"
            public static let title = "Archived"
            public static let empty = "No archived chats"
        }
        /// S-3: the list's section headers, drawn only while an agent row
        /// (`agentChatRows`) exists.
        public enum Sections {
            public static let agents = "Agents"
            /// #EXP-1733: the Apps section, between the Agents and the
            /// sections (`appChatRows`).
            public static let apps = "Apps"
            /// #FEED-191: the list's sections (`chatSections`).
            public static let needsYou = "Needs you"
            public static let working = "Working"
            public static let unread = "Unread"
            public static let chats = "Chats"

            public static func title(_ key: ChatSectionKey) -> String {
                switch key {
                case .needsYou: needsYou
                case .working: working
                case .unread: unread
                case .chats: chats
                }
            }
        }
        /// #EDE-98 (`copy.marks`): a chat mark's accessible label.
        public enum Marks {
            public static let team = "Shared with the team"
            public static let unencrypted = "Not encrypted"
        }
    }

    /// EXP-1686 (fixture `agentChat`): the line under an agent's name on a
    /// phone header (`modelLabel` = the model's display name).
    public enum AgentChat {
        public static let subtitle = "Agent"
        public static let subtitleModelSeparator = " · "
    }

    public static func agentChatSubtitle(modelLabel: String?) -> String {
        guard let modelLabel, !modelLabel.isEmpty else { return AgentChat.subtitle }
        return AgentChat.subtitle + AgentChat.subtitleModelSeparator + modelLabel
    }

    /// Fixture `transcript` (#EXP-1380 WINDOW + FOLLOW ×4): a chat paints
    /// its newest `window` rows, `Load earlier` widens by `windowStep`, the
    /// tail is followed within `followSlack` px of the bottom.
    public enum Transcript {
        public static let window = 100
        public static let windowStep = 100
        public static let followSlack: Double = 32
        /// #EXP-2520: the new-messages hint's cap (`CountBadge` max).
        public static let hintMax = 99

        /// #EXP-2520 FOLLOW: what moves a bottom-anchored feed (`followCases`).
        public enum FollowEvent: String, Sendable, CaseIterable {
            case rows, grow, above, scrollUp, scrollDown, send, jump, hold
        }

        /// What a FOLLOW event does: `follow` = scroll to the bottom (else
        /// keep the reading position), `jump` = the jump circle shows,
        /// `hint` = its CountBadge shows, counting `unseen` (capped).
        public struct FollowDecision: Equatable, Sendable {
            public let follow: Bool
            public let jump: Bool
            public let hint: Bool
            public let unseen: Int

            public init(follow: Bool, jump: Bool, hint: Bool, unseen: Int) {
                self.follow = follow
                self.jump = jump
                self.hint = hint
                self.unseen = unseen
            }
        }

        /// The FOLLOW rule (`followCases`, TS `transcriptFollow`): follow only
        /// within the jump circle's threshold of the bottom (`distance` <=
        /// `slack`, px measured before this event's content lays out); anywhere
        /// else the reading position never moves and new rows count into
        /// `unseen`. The reader's send and the circle follow from anywhere,
        /// release a hold and clear `unseen`; while `held` nothing follows.
        public static func follow(
            distance: Double, slack: Double = followSlack, event: FollowEvent,
            held: Bool = false, unseen: Int = 0, added: Int = 1
        ) -> FollowDecision {
            func decide(_ follow: Bool, _ count: Int) -> FollowDecision {
                let capped = follow ? 0 : min(count, hintMax)
                return FollowDecision(follow: follow, jump: !follow, hint: !follow && capped > 0, unseen: capped)
            }
            if event == .send || event == .jump { return decide(true, 0) }
            let unseen = max(0, unseen)
            let added = event == .rows ? max(0, added) : 0
            if event == .hold || held { return decide(false, unseen + added) }
            return decide(distance <= slack, unseen + added)
        }

        /// WINDOW (`windowCases`, TS `transcriptWindowStart`): the index of
        /// the first painted row. The newest `window` rows, the start reaching
        /// up to the oldest WAITING card (`waitingIndexes`, never cut off);
        /// once painted the start is PINNED (`pinnedStart` = the first
        /// paint's start: arrivals append, a shrink only grows the window);
        /// each `Load earlier` press (`loadedSteps`) moves it up one step.
        /// A reopen passes nil / 0 again.
        public static func windowStart(
            rowCount: Int, waitingIndexes: [Int], pinnedStart: Int?, loadedSteps: Int
        ) -> Int {
            let tail = max(0, rowCount - window)
            var base = pinnedStart.map { min(max(0, $0), tail) } ?? tail
            for index in waitingIndexes where index >= 0 && index < rowCount && index < base { base = index }
            return max(0, base - max(0, loadedSteps) * windowStep)
        }
    }

    /// Fixture `testIds`.
    public enum TestIds {
        public static let chatRow = "chat-row"
        public static let inboxButton = "chats-inbox"
        public static let boardChip = "board-chip"
        public static let surfaceCard = "surface-card"
        public static let divider = "transcript-divider"
        public static let pageHeader = "page-header"
        public static let searchButton = "header-search"
        public static let loadEarlier = "transcript-load-earlier"
        public static let jumpToBottom = "jump-to-bottom"
        public static let chatArchived = "chat-archived"
        public static let selectionBar = "bulk-action-bar"
        /// #EXP-1733: an app row of the Chats list.
        public static let appRow = "chat-app-row"
        /// #EDE-98: the chat marks after a chat's title.
        public static let chatMarkTeam = "chat-mark-team"
        public static let chatMarkUnencrypted = "chat-mark-unencrypted"
        /// #EXP-2109: the docked bar and its New popup.
        public static let tabChats = "tab-chats"
        public static let tabTeams = "tab-teams"
        public static let tabAssistant = "tab-assistant"
        public static let tabNew = "tab-new"
        public static let tabMore = "tab-more"
        public static let newMenu = "new-menu"
        public static let newMenuRow = "new-menu-row"
        /// #EXP-2171: the More cell's menu and its rows.
        public static let moreMenu = "more-menu"
        public static let moreMenuRow = "more-menu-row"
    }

    /// Fixture `shell`.
    public enum Shell {
        public enum Tab: String, CaseIterable, Sendable {
            case chats, teams, assistant, new, more

            public var label: String {
                switch self {
                case .chats: Copy.Tabs.chats
                case .teams: Copy.Tabs.teams
                case .assistant: Copy.Tabs.assistant
                case .new: Copy.Tabs.new
                case .more: Copy.Tabs.more
                }
            }

            /// Concept icon (`tabIcons`; the Assistant draws the brand mark).
            public var icon: String {
                switch self {
                case .chats: "nav-chats"
                case .teams: "ui-team"
                case .assistant: "brand-exponential"
                case .new: "ui-add"
                case .more: "ui-more"
                }
            }

            public var testId: String {
                switch self {
                case .chats: TestIds.tabChats
                case .teams: TestIds.tabTeams
                case .assistant: TestIds.tabAssistant
                case .new: TestIds.tabNew
                case .more: TestIds.tabMore
                }
            }
        }

        public static let tabs: [Tab] = Tab.allCases
        public static let tabIcons: [String: String] = Dictionary(
            uniqueKeysWithValues: Tab.allCases.map { ($0.rawValue, $0.icon) }
        )

        /// `shell.dock` (#EXP-2109): the docked bar.
        public enum Dock {
            public static let height: Double = 60
            public static let icon: Double = 22
            public static let label: Double = 11
            public static let gap: Double = 4
            public static let disc: Double = 60
            public static let mark: Double = 50
            public static let raise: Double = 16
            public static let ring: Double = 4
            public static let glow: Double = 26
        }

        /// `shell.newMenu` (#EXP-2109): the New popup.
        public enum NewMenu {
            public enum Item: String, CaseIterable, Sendable {
                case issue, chat

                public var label: String {
                    switch self {
                    case .issue: Copy.NewMenu.issue
                    case .chat: Copy.NewMenu.chat
                    }
                }

                public var icon: String {
                    switch self {
                    case .issue: "nav-create-issue"
                    case .chat: "action-chat"
                    }
                }
            }

            public static let items: [Item] = Item.allCases
            public static let openIcon = "ui-close"
            public static let width: Double = 160
            public static let rowHeight: Double = 48
            public static let radius: Double = 20
            public static let gap: Double = 26
        }

        /// `shell.moreMenu` (#EXP-2171): the More cell's menu, opened upwards
        /// (side top, align end). A row opens its page as the More tab's
        /// root; its badge = that item's count, the cell wears their sum.
        public enum MoreMenu {
            public enum Item: String, CaseIterable, Sendable {
                case devices, ci, settings

                public var label: String {
                    switch self {
                    case .devices: "Devices"
                    case .ci: "CI"
                    case .settings: "Settings"
                    }
                }

                public var icon: String {
                    switch self {
                    case .devices: "nav-devices"
                    case .ci: "nav-ci"
                    case .settings: "nav-settings"
                    }
                }

                /// The nav-badges.json destination of its count, nil = none.
                public var badge: String? {
                    switch self {
                    case .ci: "ci"
                    case .devices, .settings: nil
                    }
                }
            }

            /// The fixture's order (Devices · CI · Settings).
            public static let all: [Item] = Item.allCases

            /// The rows this app draws: a platform without a row's page
            /// leaves it out (`available` = the pages it has).
            public static func items(available: Set<Item>) -> [Item] {
                all.filter(available.contains)
            }
        }

        /// `shell.pages`: the tab a page lights; every listed page shows
        /// the bar.
        public enum Page: String, CaseIterable, Sendable {
            case chats, teams, team, folder, board
            case teamSettings = "team-settings"
            case assistant, settings
            case settingsPage = "settings-page"
            case devices, device

            public var tab: Tab {
                switch self {
                case .chats: .chats
                case .teams, .team, .folder, .board, .teamSettings: .teams
                case .assistant: .assistant
                case .settings, .settingsPage, .devices, .device: .more
                }
            }

            public var bar: Bool { true }
        }

        /// TS `phonePage`: a page not listed is a detail: no tab, no bar.
        public static func phonePage(_ page: String) -> (tab: Tab?, bar: Bool) {
            Page(rawValue: page).map { ($0.tab, $0.bar) } ?? (nil, false)
        }

        /// `shell.bar`: a running app's own screens bar (apps.json); each tab
        /// starts at its label's width.
        public enum Bar {
            public static let height: Double = 52
            public static let padding: Double = 4
            public static let gap: Double = 12
            public static let tabMinWidth: Double = 44
            public static let tabPaddingX: Double = 8
            public enum Drag {
                public static let lensScale: Double = 1.12
                public static let cancelDistance: Double = 56
            }
        }

        /// `shell.header`: the page header on every root page.
        public enum Header {
            public enum Page: String, CaseIterable, Sendable {
                case chats, teams, settings
            }
            public static let pages: [Page] = Page.allCases
            public static let buttons = ["nav-search", "nav-inbox"]
            public static let circle: Double = 44
        }

        /// `shell.chatHeader` (#EXP-1688): every chat's header on a phone.
        public enum ChatHeader {
            public static let row: Double = 48
            public static let paddingX: Double = 8
            public static let gap: Double = 4
            public static let button: Double = 36
            public static let glyph: Double = 16
            public static let disc: Double = 40
            public static let discGlyph: Double = 20
            public static let discGap: Double = 10
            public static let title: Double = 15
            public static let subtitle: Double = 12
        }

        public enum BoardChip: String, CaseIterable, Sendable {
            case all, mine, drafts

            public var label: String {
                switch self {
                case .all: Copy.BoardChips.all
                case .mine: Copy.BoardChips.mine
                case .drafts: Copy.BoardChips.drafts
                }
            }
        }
        public static let boardChips: [BoardChip] = BoardChip.allCases
        public static let leadDisc: Double = 52
        /// #EXP-1388 touch selection: the SELECT BADGE on a selected row's
        /// lead disc (a 4pt-corner square, its ground ring, the ui-check glyph) and the
        /// Archived entry's plain glyph.
        public static let selectBadge: Double = 18
        public static let selectBadgeRing: Double = 2
        public static let selectBadgeGlyph: Double = 14
        public static let selectBadgeRadius: Double = 4
        public static let archivedGlyph: Double = 24
        /// S-3: a DONE chat's row (`ChatRow.dim`) draws at this opacity.
        public static let dimOpacity: Double = 0.5
        /// S-3: a chat row's lead glyph (concept; needs-you = this glyph +
        /// the amber badge). The brand mark is the Assistant's alone.
        public static let chatLead = "action-chat"
        /// #EDE-98: a chat mark's glyph size and the gap after the title
        /// and between marks.
        public static let markGlyph: Double = 12
        public static let markGap: Double = 4
    }

    /// #EDE-98 CHAT MARKS: the glyphs right after a chat's title (header and
    /// list row); the raw value is the concept icon id.
    public enum ChatMark: String, Equatable, Sendable, CaseIterable {
        case team = "ui-team"
        case unencrypted = "ui-unencrypted"

        /// `copy.marks.<team|unencrypted>`.
        public var label: String {
            switch self {
            case .team: Copy.Marks.team
            case .unencrypted: Copy.Marks.unencrypted
            }
        }

        public var testId: String {
            switch self {
            case .team: TestIds.chatMarkTeam
            case .unencrypted: TestIds.chatMarkUnencrypted
            }
        }
    }

    /// `marksCases` (TS `chatMarks`): `ui-team` when the root is shared, then
    /// `ui-unencrypted` when the tree has no key (`sealEpoch` nil). A private
    /// encrypted chat draws nothing.
    public static func chatMarks(shared: Bool, sealEpoch: Int?) -> [ChatMark] {
        var marks: [ChatMark] = []
        if shared { marks.append(.team) }
        if sealEpoch == nil { marks.append(.unencrypted) }
        return marks
    }

    /// Fixture `surfaceCard` (the ENTER animation; motion tokens by name).
    public enum SurfaceEnter {
        public static let replyEvent = "reply"
        public static let surfaceMaxBytes = 65536
        public static let surfaceMaxComponents = 200
        public enum Frame {
            public static let fromOpacity: Double = 0
            public static let fromTranslateY: Double = 12
            public static let fromScale: Double = 0.98
            public static let duration = "slow"
            public static let ease = "decelerate"
        }
        public enum Children {
            public static let fromOpacity: Double = 0
            public static let fromTranslateY: Double = 6
            public static let duration = "standard"
            public static let ease = "decelerate"
            public static let staggerMs: Double = 45
            public static let maxStaggered = 8
            public static let startAfterMs: Double = 90
        }
        public enum Glow {
            public static let fromOpacity: Double = 0.35
            public static let duration = "slow"
            public static let ease = "decelerate"
        }

        /// The delay (ms) of the surface root's `index`-th first-level child:
        /// `startAfterMs` + `staggerMs` × min(index, maxStaggered - 1).
        public static func childDelayMs(_ index: Int) -> Double {
            Children.startAfterMs + Children.staggerMs * Double(min(max(index, 0), Children.maxStaggered - 1))
        }
    }

    /// #EXP-1383 fixture `agentHint`: the agent chat's "Instructions
    /// changed" Dock banner (dock.json kind `banner`, no new component); its
    /// action sends `sends` exactly like the agent menu's New conversation.
    public enum AgentHint {
        public static let id = "instructions"
        public static let icon = "ui-info"
        public static let label = "Instructions changed"
        public static let text = "This conversation still follows the previous instructions"
        public static let tone = "muted"
        public static let action = "Start new conversation"
        public static let sends = "/new"
        /// The Dock row id of the banner (`banner:<id>`).
        public static let rowId = "banner:\(id)"
    }

    /// #EXP-1383 (`agentHint.cases`): the root session fetched its brief
    /// before the agent's instructions last changed. Either stamp missing (or
    /// unreadable) = no hint; equal = current.
    public static func agentInstructionsChanged(sessionStamp: String?, agentStamp: String?) -> Bool {
        guard let sessionStamp, !sessionStamp.isEmpty, let agentStamp, !agentStamp.isEmpty,
              let session = WireTimestamps.parse(sessionStamp),
              let agent = WireTimestamps.parse(agentStamp)
        else { return false }
        return session < agent
    }

    /// Fixture `agentMenu.sends`.
    public static let agentMenuSends: [AgentMenuEntry: String] = [
        .compact: "/compact",
        .newConversation: "/new",
    ]

    // MARK: - Types

    public enum ChatLead: String, Equatable, Sendable {
        case needsYou = "needs_you"
        case working, open, merged, waiting
    }

    public enum ChatPreviewKind: String, Equatable, Sendable {
        case working, question, plan, you, agent, picture, surface, new, compact, empty
        /// #EXP-1990: a teammate's text, under their name; drawn as `you`.
        case member
        /// EXP-1459: the previewed message is sealed and does not open here.
        case locked
    }

    public struct ChatPreview: Equatable, Sendable {
        public let kind: ChatPreviewKind
        /// The whole line as painted (the prefix included); clients truncate.
        public let text: String

        public init(kind: ChatPreviewKind, text: String) {
            self.kind = kind
            self.text = text
        }
    }

    public struct ChatRow: Equatable, Sendable, Identifiable {
        public let sessionId: String
        public let teamId: String
        public let title: String
        public let deviceId: String?
        /// The partitionChats group (`needs_you` | `running` | `recent`).
        public let group: String
        public let lead: ChatLead
        public let preview: ChatPreview
        /// Wire text.
        public let activityAt: String
        public let time: String
        /// Agent messages in the ROOT conversation newer than the root's read.
        public let unreadCount: Int
        public let needsYou: Bool
        public let busy: Bool
        public let word: ChatRowWord?
        /// S-3: the chat is DONE (every PR of the root merged, nothing works
        /// or needs you): it stays in the list at `Shell.dimOpacity`.
        public let dim: Bool

        public var id: String { sessionId }
    }

    public struct ChatList: Equatable, Sendable {
        public let rows: [ChatRow]
        /// #EXP-1388: archived chats of the active team (the Archived entry).
        public let archived: Int

        public init(rows: [ChatRow], archived: Int = 0) {
            self.rows = rows
            self.archived = archived
        }
    }

    /// #EXP-1388: the list's view: the chats, or the Archived page.
    public enum ChatListView: String, Equatable, Sendable {
        case list, archived
    }

    public enum ChatSelectionAction: String, Equatable, Sendable, CaseIterable {
        case markRead, markUnread, archive, unarchive, delete

        public var label: String {
            switch self {
            case .markRead: Copy.Selection.markRead
            case .markUnread: Copy.Selection.markUnread
            case .archive: Copy.Selection.archive
            case .unarchive: Copy.Selection.unarchive
            case .delete: Copy.Selection.delete
            }
        }

        /// Concept icon.
        public var icon: String {
            switch self {
            case .markRead: "ui-mark-read"
            case .markUnread: "ui-mark-unread"
            case .archive: "ui-archive"
            case .unarchive: "ui-unarchive"
            case .delete: "ui-delete"
            }
        }

        public var destructive: Bool { self == .delete }
    }

    public struct ChatSelectionRow: Equatable, Sendable {
        public let sessionId: String
        public let rootStatus: String
        public let unreadCount: Int
        public let canSteer: Bool
        public let canDelete: Bool

        public init(sessionId: String, rootStatus: String, unreadCount: Int, canSteer: Bool, canDelete: Bool) {
            self.sessionId = sessionId
            self.rootStatus = rootStatus
            self.unreadCount = unreadCount
            self.canSteer = canSteer
            self.canDelete = canDelete
        }
    }

    public struct ChatSelectionItem: Equatable, Sendable {
        public let action: ChatSelectionAction
        public let sessionIds: [String]

        public init(action: ChatSelectionAction, sessionIds: [String]) {
            self.action = action
            self.sessionIds = sessionIds
        }
    }

    /// S-3: an agent row pinned on top of the Chats list (`agentRowCases`).
    public struct AgentChatRow: Equatable, Sendable, Identifiable {
        public let agentId: String
        /// The viewer's conversation with the agent; nil = none yet.
        public let sessionId: String?
        public let name: String
        public let icon: String
        public let color: String
        /// The viewer's Assistant: the brand mark instead of icon/color.
        public let assistant: Bool
        public let preview: ChatPreview
        /// `chatTimeLabel` of `activityAt`; empty without a conversation.
        public let time: String
        /// The newest person/agent message of the conversation, else its
        /// creation; nil without one (wire text).
        public let activityAt: String?
        public let unreadCount: Int
        public let needsYou: Bool
        public let busy: Bool

        public var id: String { agentId }

        public init(
            agentId: String, sessionId: String?, name: String, icon: String, color: String, assistant: Bool,
            preview: ChatPreview, time: String, activityAt: String?, unreadCount: Int, needsYou: Bool, busy: Bool
        ) {
            self.agentId = agentId
            self.sessionId = sessionId
            self.name = name
            self.icon = icon
            self.color = color
            self.assistant = assistant
            self.preview = preview
            self.time = time
            self.activityAt = activityAt
            self.unreadCount = unreadCount
            self.needsYou = needsYou
            self.busy = busy
        }
    }

    /// #EXP-1733: one live team app, `appChatRows`' input.
    public struct ChatApp: Equatable, Sendable {
        public let appId: String
        public let slug: String
        public let name: String
        public let icon: String?
        public let color: String?
        /// #EXP-1849: the app's agent (`apps.agent_id`): its chat IS this
        /// row, so the Agents section leaves it out (`sidebarAgents`).
        public let agentId: String?

        public init(appId: String, slug: String, name: String, icon: String?, color: String?, agentId: String? = nil) {
            self.appId = appId
            self.slug = slug
            self.name = name
            self.icon = icon
            self.color = color
            self.agentId = agentId
        }
    }

    /// #EXP-1733: an APP row of the Chats list (`appRowCases`), between the
    /// Agents and the root sessions.
    public struct AppChatRow: Equatable, Sendable, Identifiable {
        public let appId: String
        public let slug: String
        /// The viewer's session with the app; nil = none yet.
        public let sessionId: String?
        public let name: String
        public let icon: String?
        public let color: String?
        public let preview: ChatPreview
        /// `chatTimeLabel` of `activityAt`; empty without a session.
        public let time: String
        public let activityAt: String?
        public let unreadCount: Int
        public let needsYou: Bool
        public let busy: Bool

        public var id: String { appId }

        public init(
            appId: String, slug: String, sessionId: String?, name: String, icon: String?, color: String?,
            preview: ChatPreview, time: String, activityAt: String?, unreadCount: Int, needsYou: Bool, busy: Bool
        ) {
            self.appId = appId
            self.slug = slug
            self.sessionId = sessionId
            self.name = name
            self.icon = icon
            self.color = color
            self.preview = preview
            self.time = time
            self.activityAt = activityAt
            self.unreadCount = unreadCount
            self.needsYou = needsYou
            self.busy = busy
        }
    }

    public enum ChatMenuEntry: String, Equatable, Sendable, CaseIterable {
        case delete

        public var label: String { Copy.Menu.delete }

        /// Concept icon.
        public var icon: String { "ui-delete" }

        public var destructive: Bool { true }
    }

    public enum AgentMenuEntry: String, Equatable, Sendable, CaseIterable {
        case compact, newConversation, settings

        public var label: String {
            switch self {
            case .compact: Copy.Menu.compact
            case .newConversation: Copy.Menu.newConversation
            case .settings: Copy.Menu.settings
            }
        }

        /// Concept icon.
        public var icon: String {
            switch self {
            case .compact: "coding-compact"
            case .newConversation: "ui-clean"
            case .settings: "nav-settings"
            }
        }
    }

    public enum DividerKind: String, Equatable, Sendable {
        case new, compact

        public var label: String {
            switch self {
            case .new: Copy.Dividers.new
            case .compact: Copy.Dividers.compact
            }
        }

        /// Concept icon.
        public var icon: String {
            switch self {
            case .new: "ui-clean"
            case .compact: "coding-compact"
            }
        }
    }

    // MARK: - Rules

    private static func ms(_ iso: String?) -> Double? {
        guard let iso, !iso.isEmpty, let date = WireTimestamps.parse(iso) else { return nil }
        return date.timeIntervalSince1970 * 1000
    }

    private static let previewCards: Set<String> = ["question", "plan", "ask", "picture", "surface", "action"]

    /// A builtin command line a person sent (`/new`, `/compact …`): the
    /// transcript paints it as a divider, never a bubble.
    public static func commandDivider(_ body: String) -> DividerKind? {
        let text = body.trimmingCharacters(in: .whitespacesAndNewlines)
        if text == "/new" { return .new }
        if text == "/compact" || text.hasPrefix("/compact ") { return .compact }
        return nil
    }

    private static func replace(_ text: String, _ pattern: String, _ template: String) -> String {
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return text }
        return regex.stringByReplacingMatches(
            in: text, range: NSRange(text.startIndex..., in: text), withTemplate: template
        )
    }

    /// Markdown → one plain line (the list preview's text).
    public static func plainLine(_ markdown: String) -> String {
        var text = replace(markdown, #"!\[[^\]]*\]\([^)]*\)"#, " ")
        text = replace(text, #"\[([^\]]*)\]\([^)]*\)"#, "$1")
        text = text.components(separatedBy: "\n")
            .map { replace($0, #"^\s*(?:#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+)"#, "") }
            .joined(separator: " ")
        text = replace(text, #"\*\*|__|~~|`"#, "")
        text = replace(text, #"(^|\s)[*_](\S)"#, "$1$2")
        text = replace(text, #"(\S)[*_](?=\s|$)"#, "$1")
        text = replace(text, #"\s+"#, " ")
        return text.trimmingCharacters(in: .whitespaces)
    }

    private static func fill(_ template: String, _ text: String) -> String {
        template.replacingOccurrences(of: "{text}", with: text)
    }

    /// A plan / question card's preview line. #EXP-1399: an `ask` mirror
    /// reads its body, the bus's `askText` (`Asks: <question>` on its first
    /// line with text | `Proposes a plan:` then the plan's first block),
    /// which the list digest keeps too. A PRIVATE origin (the server's
    /// neutral body, or a session outside `visible`) shows the private copy,
    /// never its text.
    public static func askPreview(_ message: TreeMessage, visible: Set<String>? = nil) -> ChatPreview {
        let card = message.card
        if card?.kind == "plan" { return ChatPreview(kind: .plan, text: fill(Copy.Preview.plan, plainLine(card?.plan ?? ""))) }
        if card?.kind != "ask" {
            return ChatPreview(kind: .question, text: fill(Copy.Preview.question, plainLine(card?.question ?? "")))
        }
        let body = message.body.trimmingCharacters(in: .whitespacesAndNewlines)
        let plan = body.hasPrefix(Copy.Preview.askPlanLead) || body.hasPrefix(Copy.Preview.askPrivatePlanLead)
        let origin = card?.sessionId ?? message.authorSessionId ?? ""
        let hidden = body.hasPrefix(Copy.Preview.askPrivatePlanLead)
            || body.hasPrefix(Copy.Preview.askPrivateQuestionLead)
            || visible.map { !$0.contains(origin) } ?? false
        if hidden {
            return plan
                ? ChatPreview(kind: .plan, text: Copy.Preview.planPrivate)
                : ChatPreview(kind: .question, text: Copy.Preview.questionPrivate)
        }
        if body.hasPrefix(Copy.Preview.askPlanLead) {
            let rest = String(body.dropFirst(Copy.Preview.askPlanLead.count))
                .trimmingCharacters(in: .whitespacesAndNewlines)
            let block = rest.range(of: #"\n\s*\n"#, options: .regularExpression)
                .map { String(rest[..<$0.lowerBound]) } ?? rest
            return ChatPreview(kind: .plan, text: fill(Copy.Preview.plan, plainLine(block)))
        }
        let first = body.components(separatedBy: "\n").first(where: { !plainLine($0).isEmpty }) ?? ""
        let question = first.hasPrefix(Copy.Preview.askQuestionLead)
            ? String(first.dropFirst(Copy.Preview.askQuestionLead.count))
            : first
        return ChatPreview(kind: .question, text: fill(Copy.Preview.question, plainLine(question)))
    }

    /// EXP-1459: a sealed message that does not open here.
    static func lockedPreview(_ reason: LockedReason) -> ChatPreview {
        ChatPreview(kind: .locked, text: SealedPlaceholder.copy(reason))
    }

    /// The root conversation's preview line (`previewCases`).
    /// `visible` = the viewer's synced session ids (nil = no check,
    /// #EXP-1399 review). #EXP-1990: `me` and `members` (id → name): a
    /// person's text by anyone else reads `Copy.Preview.member` with their name.
    public static func chatPreview(
        rootId: String,
        messages: [TreeMessage],
        needsYou: Bool,
        busy: Bool,
        visible: Set<String>? = nil,
        me: String? = nil,
        members: [String: String]? = nil
    ) -> ChatPreview {
        let own = messages
            .filter { $0.sessionId == rootId && ($0.authorKind == "user" || $0.authorKind == "agent") }
            .filter { m in
                if m.isLocked { return true }
                if let card = m.card { return previewCards.contains(card.kind ?? "") }
                return !TranscriptGrouping.isBlankText(m.body)
            }
            .sorted { a, b in
                let ta = ms(a.createdAt) ?? 0, tb = ms(b.createdAt) ?? 0
                if ta != tb { return ta > tb }
                return a.id > b.id
            }
        if needsYou,
           let waiting = own.first(where: { m in
               m.answeredAt == nil && ["question", "plan", "ask"].contains(m.card?.kind ?? "")
           }) {
            if let reason = waiting.locked { return lockedPreview(reason) }
            return askPreview(waiting, visible: visible)
        }
        if busy { return ChatPreview(kind: .working, text: Copy.Preview.working) }
        guard let newest = own.first else { return ChatPreview(kind: .empty, text: Copy.Preview.empty) }
        if let reason = newest.locked { return lockedPreview(reason) }
        if newest.authorKind == "user" {
            if let divider = commandDivider(newest.body) {
                return ChatPreview(kind: divider == .new ? .new : .compact, text: divider.label)
            }
            // #EXP-2067 (chat-express.json `previewCases`): an action row
            // reads as its body, else as its marker.
            if newest.card?.kind == "action" {
                let body = plainLine(newest.body)
                return ChatPreview(
                    kind: .you,
                    text: body.isEmpty
                        ? ChatExpress.actionMarker(name: newest.card?.eventName ?? "", author: nil)
                        : fill(Copy.Preview.you, body)
                )
            }
            // #EXP-1990: a teammate's line (a shared chat, a team agent's
            // group chat) reads under their name; an unknown author (an older
            // digest) = you.
            if let author = newest.authorId, !author.isEmpty, let me, !me.isEmpty, author != me {
                let name = members?[author] ?? TranscriptGrouping.Copy.formerMember
                return ChatPreview(
                    kind: .member,
                    text: fill(Copy.Preview.member.replacingOccurrences(of: "{name}", with: name), plainLine(newest.body))
                )
            }
            return ChatPreview(kind: .you, text: fill(Copy.Preview.you, plainLine(newest.body)))
        }
        switch newest.card?.kind {
        case "picture":
            return ChatPreview(kind: .picture, text: Copy.Preview.picture)
        case "surface":
            let title = newest.card?.title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return ChatPreview(kind: .surface, text: title.isEmpty ? Copy.Preview.surface : title)
        case "question", "ask", "plan":
            return askPreview(newest, visible: visible)
        default:
            // #EXP-1408: the bus's neutral relay of a private chat: its lead only.
            if newest.body.hasPrefix(Copy.Preview.privateReplyLead) {
                return ChatPreview(kind: .agent, text: Copy.Preview.privateReplyLead)
            }
            // #EXP-2067: an agent text reads its PURE prose (Express blocks out).
            let text = plainLine(ChatExpress.plainProse(newest.body))
            return ChatPreview(
                kind: .agent,
                text: text.isEmpty && ChatExpress.hasExpressBlock(newest.body) ? ChatExpress.Copy.blockOnly : text
            )
        }
    }

    private static let utc: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }()

    private static func pad2(_ n: Int) -> String { n < 10 ? "0\(n)" : "\(n)" }

    /// The trailing time label (`timeCases`): the viewer's local day by
    /// `utcOffsetMinutes`.
    public static func chatTimeLabel(at: String, now: String, utcOffsetMinutes: Int) -> String {
        chatTimeLabel(
            atMs: ms(at) ?? 0, nowMs: ms(now) ?? 0, utcOffsetMinutes: utcOffsetMinutes
        )
    }

    /// The same off epoch milliseconds.
    public static func chatTimeLabel(atMs: Double, nowMs: Double, utcOffsetMinutes: Int) -> String {
        let shift = Double(utcOffsetMinutes) * 60
        let local = Date(timeIntervalSince1970: atMs / 1000 + shift)
        let today = Date(timeIntervalSince1970: nowMs / 1000 + shift)
        let l = utc.dateComponents([.year, .month, .day, .hour, .minute, .weekday], from: local)
        let t = utc.dateComponents([.year, .month, .day], from: today)
        func dayNumber(_ c: DateComponents) -> Int {
            let date = utc.date(from: DateComponents(year: c.year, month: c.month, day: c.day)) ?? Date(timeIntervalSince1970: 0)
            return Int((date.timeIntervalSince1970 / 86_400).rounded())
        }
        let diff = dayNumber(t) - dayNumber(l)
        if diff <= 0 { return "\(pad2(l.hour ?? 0)):\(pad2(l.minute ?? 0))" }
        if diff == 1 { return Copy.Time.yesterday }
        if diff < 7 { return Copy.Time.weekdaysShort[((l.weekday ?? 1) - 1 + 6) % 7] }
        let date = "\(Copy.Time.monthsShort[(l.month ?? 1) - 1]) \(l.day ?? 1)"
        return l.year == t.year ? date : "\(date), \(l.year ?? 0)"
    }

    /// The viewer's current UTC offset (minutes) for `chatTimeLabel`.
    public static func currentUtcOffsetMinutes(_ zone: TimeZone = .current, at date: Date = Date()) -> Int {
        zone.secondsFromGMT(for: date) / 60
    }

    /// Agent messages of the ROOT conversation (event cards excluded) newer
    /// than the viewer's read of the root.
    public static func unreadCount(rootId: String, messages: [TreeMessage], reads: [TreeSessionRead]) -> Int {
        let read = ms(reads.first(where: { $0.sessionId == rootId })?.readAt) ?? -1
        return messages.filter {
            $0.sessionId == rootId && $0.authorKind == "agent" && $0.card?.kind != "event" && (ms($0.createdAt) ?? 0) > read
        }.count
    }

    /// The phone Chats list (`listCases`): the ROOT rows of
    /// `partitionChats` (active team) flattened and sorted by activity desc
    /// (ties by id), each with its lead, preview, time and unread count.
    public static func chatList(
        groups: [ChatsListGroup],
        messages: [TreeMessage],
        reads: [TreeSessionRead] = [],
        prStates: [String: [String]] = [:],
        words: [String: ChatRowWord] = [:],
        view: ChatListView = .list,
        now: String,
        utcOffsetMinutes: Int,
        visible: Set<String>? = nil,
        me: String? = nil,
        members: [String: String]? = nil
    ) -> ChatList {
        let archivedIds = Set(reads.filter { ($0.archivedAt ?? "").isEmpty == false }.map(\.sessionId))
        let isArchived = { (row: ChatRow) -> Bool in !row.needsYou && archivedIds.contains(row.sessionId) }
        let wantArchived = view == .archived
        // #PERF-25: each row reads only its own root's messages and read
        // (grouped once, input order kept): scanning every digest message per
        // row was rows × messages on the main thread, seconds on a large
        // account.
        let messagesBySession = Dictionary(grouping: messages, by: \.sessionId)
        var readBySession: [String: [TreeSessionRead]] = [:]
        for read in reads where readBySession[read.sessionId] == nil { readBySession[read.sessionId] = [read] }
        let rows: [ChatRow] = groups.flatMap { group in
            group.rows.filter { $0.depth == 0 }.map { row -> ChatRow in
                let mark = SessionTree.chatRowMarkState(needsYou: row.needsYou, busy: row.busy)
                let rowPrStates = prStates[row.sessionId] ?? []
                let lead: ChatLead
                switch mark {
                case .needsYou: lead = .needsYou
                case .working: lead = .working
                case .waiting:
                    switch SessionTree.chatRowLeadPr(prStates: rowPrStates) {
                    case .open: lead = .open
                    case .merged: lead = .merged
                    case nil: lead = .waiting
                    }
                }
                return ChatRow(
                    sessionId: row.sessionId,
                    teamId: row.teamId,
                    title: row.title,
                    deviceId: row.deviceId,
                    group: group.key.rawValue,
                    lead: lead,
                    preview: chatPreview(
                        rootId: row.sessionId,
                        messages: messagesBySession[row.sessionId] ?? [],
                        needsYou: row.needsYou,
                        busy: row.busy,
                        visible: visible,
                        me: me,
                        members: members
                    ),
                    activityAt: row.activityAt,
                    time: chatTimeLabel(at: row.activityAt, now: now, utcOffsetMinutes: utcOffsetMinutes),
                    unreadCount: unreadCount(
                        rootId: row.sessionId,
                        messages: messagesBySession[row.sessionId] ?? [],
                        reads: readBySession[row.sessionId] ?? []
                    ),
                    needsYou: row.needsYou,
                    busy: row.busy,
                    word: words[row.sessionId],
                    dim: mark == .waiting && !rowPrStates.isEmpty
                        && rowPrStates.allSatisfy { $0 == DomainContract.prStateMerged }
                )
            }
        }
        .sorted { a, b in
            let ta = ms(a.activityAt) ?? 0, tb = ms(b.activityAt) ?? 0
            if ta != tb { return ta > tb }
            return a.sessionId < b.sessionId
        }
        return ChatList(
            rows: rows.filter { isArchived($0) == wantArchived },
            archived: rows.filter(isArchived).count
        )
    }

    /// #EXP-1388 (`dotCases`): the Chats nav dot = an unread root outside
    /// the archive (a chat that needs you is never archived).
    public static func chatsUnread(groups: [ChatsListGroup], reads: [TreeSessionRead] = []) -> Bool {
        let archived = Set(reads.filter { ($0.archivedAt ?? "").isEmpty == false }.map(\.sessionId))
        return groups.contains { group in
            group.rows.contains { row in
                row.depth == 0 && row.unread && (row.needsYou || !archived.contains(row.sessionId))
            }
        }
    }

    /// #FEED-191: a chat list section (`sectionCases`).
    public enum ChatSectionKey: String, CaseIterable, Equatable, Sendable {
        case needsYou = "needs_you"
        case working, unread, chats
    }

    public struct ChatSection: Equatable, Sendable, Identifiable {
        public let key: ChatSectionKey
        public let rows: [ChatRow]
        public var id: String { key.rawValue }
    }

    /// #FEED-191: `chatList`'s rows grouped: needs you, working, unread, the
    /// rest by activity; empty sections absent.
    public static func chatSections(_ rows: [ChatRow]) -> [ChatSection] {
        func keyOf(_ row: ChatRow) -> ChatSectionKey {
            if row.group == ChatsListGroup.Key.needsYou.rawValue { return .needsYou }
            if row.group == ChatsListGroup.Key.running.rawValue { return .working }
            return row.unreadCount > 0 ? .unread : .chats
        }
        return ChatSectionKey.allCases.compactMap { key in
            let own = rows.filter { keyOf($0) == key }
            return own.isEmpty ? nil : ChatSection(key: key, rows: own)
        }
    }

    /// #EXP-1388 (`selectionCases`): the selection bar's actions in bar
    /// order, each with the chats it acts on (selection order).
    public static func chatSelectionActions(rows: [ChatSelectionRow], view: ChatListView = .list) -> [ChatSelectionItem] {
        guard !rows.isEmpty else { return [] }
        let ids = rows.map(\.sessionId)
        var out: [ChatSelectionItem] = [
            ChatSelectionItem(action: rows.contains { $0.unreadCount > 0 } ? .markRead : .markUnread, sessionIds: ids),
            ChatSelectionItem(action: view == .archived ? .unarchive : .archive, sessionIds: ids),
        ]
        if rows.allSatisfy({ $0.canSteer && $0.canDelete }) { out.append(ChatSelectionItem(action: .delete, sessionIds: ids)) }
        return out
    }

    /// #EXP-1388 (`rangeCases`): a pointer's range select.
    public static func chatSelectionRange(order: [String], anchor: String?, target: String) -> [String] {
        guard let to = order.firstIndex(of: target) else { return [] }
        guard let anchor, let from = order.firstIndex(of: anchor) else { return [target] }
        return Array(order[min(from, to)...max(from, to)])
    }

    /// #EXP-1836 (`boardMineCases`): the board's My issues = the viewer's
    /// assigned issues on THIS board, input order kept; no viewer = none.
    public static func boardMineIssues<T>(
        _ issues: [T],
        boardId: String,
        me: String?,
        boardIdOf: (T) -> String,
        assigneeIdOf: (T) -> String?
    ) -> [T] {
        guard let me, !me.isEmpty else { return [] }
        return issues.filter { boardIdOf($0) == boardId && assigneeIdOf($0) == me }
    }

    /// #EXP-1388: the (multi-)delete confirm's title.
    public static func chatDeleteTitle(_ count: Int) -> String {
        count == 1 ? Copy.ConfirmDelete.title
            : Copy.Selection.confirmDeleteMany.replacingOccurrences(of: "{n}", with: String(count))
    }

    /// #EXP-1388: the selection bar's failure toast: `selectionPartial` when
    /// SOME of the `total` chats failed, else `selectionFailed`.
    public static func chatSelectionFailedTitle(failed: Int, total: Int) -> String {
        guard failed > 0, failed < total else { return Copy.Toasts.selectionFailed }
        return Copy.Toasts.selectionPartial
            .replacingOccurrences(of: "{n}", with: String(failed))
            .replacingOccurrences(of: "{m}", with: String(total))
    }

    /// S-3: the Chats list's pinned AGENTS section (`agentRowCases`): one
    /// row per `listAgents` row (that order); none on the Archived page.
    public static func agentChatRows(
        agents: [AgentRow],
        sessions: [TreeSession],
        messages: [TreeMessage],
        reads: [TreeSessionRead] = [],
        me: String?,
        members: [String: String]? = nil,
        view: ChatListView = .list,
        now: String,
        utcOffsetMinutes: Int
    ) -> [AgentChatRow] {
        if view == .archived { return [] }
        return agents.map { agent -> AgentChatRow in
            let conversation = AgentSettings.agentChatOf(
                agentId: agent.agentId, groupChatId: agent.groupChatId, sessions: sessions, me: me
            )
            let id = conversation?.id
            var newest: String?
            if let id {
                var newestMs = -1.0
                for m in messages where m.sessionId == id && (m.authorKind == "user" || m.authorKind == "agent") {
                    let at = ms(m.createdAt) ?? 0
                    if at > newestMs {
                        newestMs = at
                        newest = m.createdAt
                    }
                }
            }
            let activityAt = newest ?? conversation?.createdAt
            return AgentChatRow(
                agentId: agent.agentId,
                sessionId: id,
                name: agent.name,
                icon: agent.icon,
                color: agent.color,
                assistant: agent.assistant,
                preview: id.map {
                    chatPreview(rootId: $0, messages: messages, needsYou: agent.needsYou, busy: agent.busy, me: me, members: members)
                } ?? ChatPreview(kind: .empty, text: Copy.Preview.empty),
                time: activityAt.map { chatTimeLabel(at: $0, now: now, utcOffsetMinutes: utcOffsetMinutes) } ?? "",
                activityAt: activityAt,
                unreadCount: id.map { unreadCount(rootId: $0, messages: messages, reads: reads) } ?? 0,
                needsYou: agent.needsYou,
                busy: agent.busy
            )
        }
    }

    /// #EXP-1733: the Chats list's APPS section (`appRowCases`): one row
    /// per live team app in `Apps.sortApps` order, its preview / time /
    /// unread from the viewer's session with the app (the root with `appId`
    /// and `userId == me`); needs you / busy = that root's `sessionAsks` /
    /// `busy`. Never selectable; none on the Archived page.
    public static func appChatRows(
        apps: [ChatApp],
        sessions: [TreeSession],
        messages: [TreeMessage],
        reads: [TreeSessionRead] = [],
        me: String?,
        members: [String: String]? = nil,
        view: ChatListView = .list,
        now: String,
        utcOffsetMinutes: Int
    ) -> [AppChatRow] {
        if view == .archived { return [] }
        return Apps.sortApps(apps, name: \.name).map { app -> AppChatRow in
            let session = me.flatMap { me in
                sessions.first { $0.parentId == nil && $0.appId == app.appId && $0.userId == me }
            }
            let id = session?.id
            let needsYou = session.map(SessionTree.sessionAsks) ?? false
            let busy = session?.busy ?? false
            var newest: String?
            if let id {
                var newestMs = -1.0
                for m in messages where m.sessionId == id && (m.authorKind == "user" || m.authorKind == "agent") {
                    let at = ms(m.createdAt) ?? 0
                    if at > newestMs {
                        newestMs = at
                        newest = m.createdAt
                    }
                }
            }
            let activityAt = newest ?? session?.createdAt
            return AppChatRow(
                appId: app.appId,
                slug: app.slug,
                sessionId: id,
                name: app.name,
                icon: app.icon,
                color: app.color,
                preview: id.map {
                    chatPreview(rootId: $0, messages: messages, needsYou: needsYou, busy: busy, me: me, members: members)
                } ?? ChatPreview(kind: .empty, text: Copy.Preview.empty),
                time: activityAt.map { chatTimeLabel(at: $0, now: now, utcOffsetMinutes: utcOffsetMinutes) } ?? "",
                activityAt: activityAt,
                unreadCount: id.map { unreadCount(rootId: $0, messages: messages, reads: reads) } ?? 0,
                needsYou: needsYou,
                busy: busy
            )
        }
    }

    /// A chat row's context menu ×4 (`menuCases`): S-3 no Stop/End
    /// anywhere: Delete for a viewer who can steer the chat and may delete
    /// it (the chat's starter or a team owner, the server's
    /// `sessions.delete` rule, which ends what is live first); else nothing.
    public static func chatMenuEntries(rootStatus: String, canSteer: Bool, canDelete: Bool) -> [ChatMenuEntry] {
        canSteer && canDelete ? [.delete] : []
    }

    /// The agent chat's header menu (and its row's long-press) ×4
    /// (`agentMenuCases`). S-3: no Stop (the composer's stop-turn is the one).
    public static func agentMenuEntries(busy: Bool, isOwner: Bool) -> [AgentMenuEntry] {
        var entries: [AgentMenuEntry] = [.compact, .newConversation]
        if isOwner { entries.append(.settings) }
        return entries
    }

    /// #FEED-239 (`sidebarAgentCases`): the tablet sidebar's Agents group,
    /// Settings › Agents and (#EXP-1849) the Chats list's Agents section =
    /// the agents minus every app's agent (an app's agent is listed under
    /// Apps only: the member's chat with it IS the app row).
    public static func sidebarAgents<T>(_ agents: [T], agentId: (T) -> String, appAgentIds: [String?]) -> [T] {
        let owned = Set(appAgentIds.compactMap { id -> String? in
            guard let id, !id.isEmpty else { return nil }
            return id
        })
        return agents.filter { !owned.contains(agentId($0)) }
    }

    /// #EXP-1849 (chats.json): the Chats list's Agents section input,
    /// `agentChatRows` takes `sidebarAgents(agents, apps)`.
    public static func chatAgents(_ agents: [AgentRow], apps: [ChatApp]) -> [AgentRow] {
        sidebarAgents(agents, agentId: \.agentId, appAgentIds: apps.map(\.agentId))
    }

    /// A press inside an inline preview (`replyCases`): an event named
    /// `reply` with a non-empty `context.text` posts that text as the
    /// person's message; anything else does nothing.
    public static func surfaceReply(name: String?, context: Any?) -> String? {
        guard name == SurfaceEnter.replyEvent else { return nil }
        let text: String
        switch context {
        case let object as [String: Any]:
            text = (object["text"] as? String) ?? ""
        case let json as CardJSON:
            if case let .object(object) = json, case let .string(value)? = object["text"] { text = value } else { text = "" }
        default:
            text = ""
        }
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }
}

// MARK: - Digest (session e4a04d22)

extension Chats {
    /// `digestMessages` (chats.json `digestCases`, TS `chats.ts`): a
    /// session's server-kept digest (#EXP-1730: `sessions.digest`) back as the
    /// TreeMessages every list rule reads — its messages (first, preview,
    /// waiting; once each), one bodiless agent message per kept agent time
    /// (a time a kept agent message already stands for is skipped, compared
    /// as instants), and the newest agent time as an event card. The open
    /// chat's transcript, unread marking and pickup keep reading messages.
    /// EXP-1459: the digest's bodies and cards are sealed like the messages
    /// they stand for; `rootId` names the tree whose key opens them.
    public static func digestMessages(sessionId: String, digest raw: String?, rootId: String? = nil, opener: SealedOpener? = .shared) -> [TreeMessage] {
        digestMessages(sessionId: sessionId, digest: SessionTree.jsonObject(raw), rootId: rootId, opener: opener)
    }

    /// `opener` nil = the digest as stored (sealed entries stay whole: the
    /// fixture's own view, chats.json `digestCases`).
    public static func digestMessages(sessionId: String, digest: [String: Any]?, rootId: String? = nil, opener: SealedOpener? = .shared) -> [TreeMessage] {
        guard let digest else { return [] }
        func text(_ value: Any?) -> String? { value as? String }
        func msOr0(_ iso: String) -> Double { SessionTree.ms(iso) ?? 0 }
        let agent = DomainContract.messageAuthorKindAgent
        var out: [TreeMessage] = []
        var seen = Set<String>()
        // Kept agent messages by instant (a multiset: two may share one).
        var counted: [Double: Int] = [:]
        // #FEED-191: then EVERY waiting card (`waits`, newest first); absent = [].
        let heads: [Any?] = ["first", "preview", "waiting"].map { key -> Any? in digest[key] }
        let waits: [Any?] = ((digest["waits"] as? [Any]) ?? []).map { entry -> Any? in entry }
        for entry in heads + waits {
            guard let m = entry as? [String: Any], let id = text(m["id"]) else { continue }
            guard seen.insert(id).inserted else { continue }
            let authorKind = text(m["authorKind"]) ?? ""
            let createdAt = text(m["createdAt"]) ?? ""
            let raw = (body: text(m["body"]) ?? "", card: m["card"] as? [String: Any], status: SealStatus.plain)
            let opened = opener.map { SealedMessage.open(body: raw.body, card: raw.card, rootId: rootId, opener: $0) } ?? raw
            let card = opened.card.map(TreeMessageCard.init(object:))
            out.append(TreeMessage(
                id: id,
                sessionId: sessionId,
                authorKind: authorKind,
                authorId: text(m["authorId"]),
                body: opened.body,
                card: card,
                answeredAt: text(m["answeredAt"]),
                consumedAt: nil,
                createdAt: createdAt,
                authorSessionId: text(m["authorSessionId"]),
                sealStatus: opened.status
            ))
            if authorKind == agent, card?.kind != "event" {
                counted[msOr0(createdAt), default: 0] += 1
            }
        }
        let times = (digest["agentTimes"] as? [Any])?.compactMap { $0 as? String } ?? []
        for (index, at) in times.enumerated() {
            let instant = msOr0(at)
            if let kept = counted[instant], kept > 0 {
                counted[instant] = kept - 1
                continue
            }
            out.append(TreeMessage(
                id: "digest:\(sessionId):\(index)",
                sessionId: sessionId,
                authorKind: agent,
                authorId: nil,
                body: "",
                card: nil,
                answeredAt: nil,
                consumedAt: nil,
                createdAt: at
            ))
        }
        if let agentAt = text(digest["agentAt"]), !agentAt.isEmpty {
            out.append(TreeMessage(
                id: "digest:\(sessionId):agent",
                sessionId: sessionId,
                authorKind: agent,
                authorId: nil,
                body: "",
                card: TreeMessageCard(object: ["kind": "event"]),
                answeredAt: nil,
                consumedAt: nil,
                createdAt: agentAt
            ))
        }
        return out
    }
}

// MARK: - The chat's loaded messages (#EXP-1380, TS `useNewestMessages`)

extension Chats {
    /// The newest messages a chat loads at first (TS `CHAT_MESSAGE_LIMIT`,
    /// chats.json WINDOW: `window + windowStep`).
    public static let chatMessageLimit = Transcript.window + Transcript.windowStep

    /// A chat's limit widened by one Load earlier (TS `loadEarlierMessages`).
    public static func widenedMessageLimit(_ limit: Int) -> Int { limit + Transcript.windowStep }

    /// #FEED-191: EVERY waiting card the tree's digests name (`waiting`,
    /// `waits[]`), sorted, once each: loaded by id however old.
    public static func digestWaitingIds(_ digests: [String?]) -> [String] {
        var ids = Set<String>()
        for raw in digests {
            guard let digest = SessionTree.jsonObject(raw) else { continue }
            let waits = (digest["waits"] as? [Any]) ?? []
            for slot in [digest["waiting"] as Any] + waits {
                if let id = (slot as? [String: Any])?["id"] as? String { ids.insert(id) }
            }
        }
        return ids.sorted()
    }

    /// A chat's loaded page: the newest `limit` (`loaded`, oldest first) plus
    /// the waiting cards outside it, in (createdAt, id) order; `more` = older
    /// messages exist unloaded.
    public struct MessagePage<Message> {
        public let rows: [Message]
        public let more: Bool
    }

    public static func newestMessagesPage<Message>(
        loaded: [Message], waiting: [Message], limit: Int,
        id: (Message) -> String, createdAt: (Message) -> String
    ) -> MessagePage<Message> {
        let ids = Set(loaded.map(id))
        var seen = Set<String>()
        let extra = waiting.filter { !ids.contains(id($0)) && seen.insert(id($0)).inserted }
        let rows = extra.isEmpty
            ? loaded
            : (extra + loaded).sorted { a, b in
                let ca = createdAt(a), cb = createdAt(b)
                return ca != cb ? ca < cb : id(a) < id(b)
            }
        return MessagePage(rows: rows, more: loaded.count >= limit)
    }

    /// Per-chat limits for this process (TS `chatLimits`): a reopen keeps what
    /// Load earlier widened, as on web and Android. Keyed by the root id.
    public final class MessageLimits: @unchecked Sendable {
        public static let shared = MessageLimits()
        /// Posted with the root id as `object` when a chat's limit widened.
        public static let changed = Notification.Name("ChatsMessageLimitChanged")

        private let lock = NSLock()
        private var limits: [String: Int] = [:]

        public init() {}

        public func limit(_ key: String) -> Int {
            lock.lock()
            defer { lock.unlock() }
            return limits[key] ?? Chats.chatMessageLimit
        }

        /// One Load earlier: one `windowStep` more messages for this chat.
        @discardableResult
        public func loadEarlier(_ key: String) -> Int {
            lock.lock()
            let next = Chats.widenedMessageLimit(limits[key] ?? Chats.chatMessageLimit)
            limits[key] = next
            lock.unlock()
            NotificationCenter.default.post(name: Self.changed, object: key)
            return next
        }
    }
}
