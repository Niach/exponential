import Foundation

// S-3 (owner 2026-10-28): THE settings nav ×4 = `settings-nav.json` `nav`
// (groups, injected `@lists`, `children`, `pages`, per-platform pages),
// a 1:1 port of the TS reference `settingsNavGroups` /
// `settingsNavItemVisible` / `settingsNavPage`, locked by `navCases`
// (`SettingsNavTests`). The `rows` half stays generated
// (`SettingsNav.generated.swift`).
public extension SettingsNav {
    enum Platform: String, Sendable, CaseIterable {
        case web
        case webMobile = "web-mobile"
        case desktop
        case ios
        case android
    }

    /// A page's label + icon + visibility (a `rows` row or a `pages` page).
    struct Page: Equatable, Sendable {
        public let label: String
        public let icon: String
        public let visible: Visibility
        /// nil = every platform.
        public let platforms: [Platform]?
    }

    struct Group: Equatable, Sendable, Identifiable {
        /// team | boards | agents | apps | device | personal.
        public let id: String
        public let label: String
        /// nil = every platform.
        public let platforms: [Platform]?
        /// Page ids and injected `@lists` in order.
        public let items: [String]
    }

    /// The injected lists (`@…` items): the client renders them in place.
    enum List {
        public static let boards = "@boards"
        public static let newBoard = "@new-board"
        /// The team agents (role agent).
        public static let agents = "@agents"
        public static let newAgent = "@new-agent"
        public static let apps = "@apps"
        public static let newApp = "@new-app"
        /// #EXP-2171: New › Repository (owners).
        public static let newRepository = "@new-repository"
    }

    static let groups: [Group] = [
        Group(id: "team", label: "Team", platforms: nil, items: [
            "general", "members", "issues", "repositories", "prompts", "widget", "storage", "import",
        ]),
        Group(id: "boards", label: "Boards", platforms: nil, items: [List.boards, List.newBoard, "all-boards"]),
        Group(id: "agents", label: "Agents", platforms: nil, items: [
            List.agents, List.newAgent, "mcp", "skills",
        ]),
        Group(id: "apps", label: "Apps", platforms: nil, items: [List.apps, List.newApp]),
        Group(id: "device", label: "This device", platforms: [.desktop], items: [
            "tools", "coding-clis", "worktrees", "sessions", "models",
        ]),
        Group(id: "personal", label: "Personal", platforms: nil, items: [
            "account", "assistant", "model-jobs", "notifications", "security", "about",
        ]),
    ]

    /// A page's sub-pages (Issues › Labels, Statuses).
    static let children: [String: [String]] = ["issues": ["labels", "statuses"]]

    static let pages: [String: Page] = [
        "storage": Page(label: "Storage", icon: "settings-storage", visible: .owner, platforms: nil),
        "import": Page(label: "Import", icon: "settings-import", visible: .owner, platforms: [.web]),
        "all-boards": Page(label: "All boards", icon: "settings-boards", visible: .all, platforms: nil),
        "tools": Page(label: "Tools", icon: "settings-tools", visible: .all, platforms: [.desktop]),
        "coding-clis": Page(label: "Coding CLIs", icon: "settings-agents", visible: .all, platforms: [.desktop]),
        "worktrees": Page(label: "Worktrees", icon: "settings-local-repos", visible: .all, platforms: [.desktop]),
        "sessions": Page(label: "Sessions", icon: "settings-sessions", visible: .all, platforms: [.desktop]),
        // #EXP-2248: the IDE's own models (device-models.json).
        "models": Page(label: "Models", icon: "settings-models", visible: .all, platforms: [.desktop]),
        "account": Page(label: "Account", icon: "settings-account", visible: .all, platforms: nil),
        // #EXP-1987: the viewer's ONE Assistant, an account page (drawn
        // with the brand mark; `icon` only names the concept).
        "assistant": Page(label: "Assistant", icon: "settings-agents", visible: .all, platforms: nil),
        // #AOS-4: one model per job (model-jobs.json).
        "model-jobs": Page(label: "Models", icon: "settings-models", visible: .all, platforms: nil),
        "notifications": Page(label: "Notifications", icon: "settings-notifications", visible: .all, platforms: nil),
        "security": Page(label: "Security", icon: "settings-api", visible: .all, platforms: nil),
        // #EXP-2519: the desktop personal nav's row to this device's settings page.
        "this-device": Page(label: "This device", icon: "ui-device", visible: .all, platforms: [.desktop]),
        "about": Page(label: "About", icon: "settings-about", visible: .all, platforms: [.desktop, .ios, .android]),
    ]

    /// #EXP-2109 (`nav.phone.settings`): the phone's Settings tab.
    static let phoneSettings = ["account", "assistant", "model-jobs", "notifications", "security", "about"]

    /// #EXP-2109 (`nav.phone.team`): a team's settings page on a phone.
    static let phoneTeam: [Id] = [
        .general, .members, .labels, .repositories, .prompts, .boards, .agents, .mcp, .skills,
    ]

    /// The team settings page's rows for a viewer, in `phone.team` order.
    static func visiblePhoneTeam(isOwner: Bool, cloud: Bool = false) -> [Id] {
        phoneTeam.filter { isVisible(row($0), isOwner: isOwner, cloud: cloud) }
    }

    /// `rows` rows that exist on some platforms only.
    static let rowPlatforms: [String: [Platform]] = [
        "devices": [.ios, .android, .webMobile],
    ]

    /// The `@new-…` entries' visibility (an `@list` not named = everyone).
    static let newEntries: [String: Visibility] = [
        List.newBoard: .owner,
        List.newAgent: .owner,
        List.newApp: .owner,
        List.newRepository: .owner,
    ]

    static func group(_ id: String) -> Group? { groups.first { $0.id == id } }

    /// The label + icon of a page id (a `rows` row or a `pages` page).
    static func page(_ id: String) -> Page? {
        if let row = rows.first(where: { $0.id == id }) {
            return Page(label: row.label, icon: row.icon, visible: row.visible, platforms: rowPlatforms[id])
        }
        return pages[id]
    }

    private static func visible(_ visibility: Visibility, isOwner: Bool, cloud: Bool) -> Bool {
        switch visibility {
        case .all: true
        case .owner: isOwner
        case .ownerCloud: isOwner && cloud
        }
    }

    /// One item (page id or `@list`) for a viewer on a platform.
    static func itemVisible(_ item: String, platform: Platform, isOwner: Bool, cloud: Bool = false) -> Bool {
        if item.hasPrefix("@") {
            guard let visibility = newEntries[item] else { return true }
            return visible(visibility, isOwner: isOwner, cloud: cloud)
        }
        guard let page = page(item) else { return false }
        if let platforms = page.platforms, !platforms.contains(platform) { return false }
        return visible(page.visible, isOwner: isOwner, cloud: cloud)
    }

    /// The nav's groups for a viewer on a platform, in order, each with its
    /// visible items (an empty group is dropped).
    static func visibleGroups(platform: Platform, isOwner: Bool, cloud: Bool = false) -> [Group] {
        groups.compactMap { group in
            if let platforms = group.platforms, !platforms.contains(platform) { return nil }
            let items = group.items.filter { itemVisible($0, platform: platform, isOwner: isOwner, cloud: cloud) }
            return items.isEmpty ? nil : Group(id: group.id, label: group.label, platforms: group.platforms, items: items)
        }
    }
}
