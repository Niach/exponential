import Foundation

// #EXP-2549 (Danny 2026-12-07, draft v2): SETTINGS IS ONE DIALOG ×4.
// A 1:1 port of the TS reference `settings-dialog.ts` over the generated
// `SettingsDialogTables` (`settings-nav.json` `dialog`, whose `$comment` is
// the spec): the groups of the phone list, every page's head, the deep links
// and the search over every row. Locked by `dialogCases`, `linkCases`,
// `searchCases` and `headCases` (`SettingsDialogTests`).
public enum SettingsDialog {
    public enum Platform: String, Sendable, CaseIterable {
        case web
        case webMobile = "web-mobile"
        case desktop
        case ios
        case android

        public var isPhone: Bool { self == .ios || self == .android || self == .webMobile }
    }

    public struct Device: Equatable, Sendable {
        public let id: String
        public let name: String
        public init(id: String, name: String) {
            self.id = id
            self.name = name
        }
    }

    public struct Viewer: Equatable, Sendable {
        public var platform: Platform
        public var isOwner: Bool
        public var isCloud: Bool
        /// The viewer's THIS device (desktop only).
        public var device: Device?
        /// The viewer's own devices, in the devices list's order.
        public var devices: [Device]
        /// The viewer's teams (slugs); none = no Team group.
        public var teams: [String]

        public init(
            platform: Platform,
            isOwner: Bool,
            isCloud: Bool,
            device: Device? = nil,
            devices: [Device] = [],
            teams: [String] = []
        ) {
            self.platform = platform
            self.isOwner = isOwner
            self.isCloud = isCloud
            self.device = device
            self.devices = devices
            self.teams = teams
        }
    }

    public struct Group: Equatable, Sendable, Identifiable {
        public let id: String
        /// The caption, `{device}` filled; nil = no caption.
        public let label: String?
        /// Page ids; a remote device = `device:<deviceId>`.
        public let items: [String]
        public init(id: String, label: String?, items: [String]) {
            self.id = id
            self.label = label
            self.items = items
        }
    }

    public struct Head: Equatable, Sendable {
        public let title: String
        /// The muted line (personal pages and About), else empty.
        public let description: String
        /// The team or device the page changes; nil = none, or not synced yet.
        public let scope: String?
        /// The scope's icon concept; a remote device's page: the device's.
        public let icon: String?
        /// The whole head as one line (the top bar's title).
        public let heading: String
        public init(title: String, description: String, scope: String? = nil, icon: String? = nil, heading: String? = nil) {
            self.title = title
            self.description = description
            self.scope = scope
            self.icon = icon
            self.heading = heading ?? title
        }
    }

    public struct Target: Equatable, Sendable {
        /// nil = the phones' list.
        public let page: String?
        /// The team slug in the switcher.
        public let team: String?
        /// A page's own sub-page (`b-1`, `new`, `activity`…).
        public let sub: String?
        public init(page: String?, team: String?, sub: String?) {
            self.page = page
            self.team = team
            self.sub = sub
        }
    }

    public struct SearchGroup: Equatable, Sendable {
        public let page: String
        public let rows: [SettingsDialogTables.IndexRow]
    }

    /// The personal and This device pages: no team in their scope.
    public static let personalPages = ["account", "assistant", "model-jobs", "notifications", "security", "about"]
    public static var devicePages: [String] {
        SettingsDialogTables.groups.first { $0.id == "this-device" }?.items ?? []
    }

    private static let pagesById: [String: SettingsDialogTables.Page] =
        Dictionary(uniqueKeysWithValues: SettingsDialogTables.pages.map { ($0.id, $0) })

    public static func page(_ id: String) -> SettingsDialogTables.Page? { pagesById[id] }

    /// A remote device's page id.
    public static func devicePageId(_ deviceId: String) -> String { "device:\(deviceId)" }
    /// The device id of a `device:<id>` page, else nil.
    public static func devicePageDevice(_ page: String) -> String? {
        page.hasPrefix("device:") ? String(page.dropFirst("device:".count)) : nil
    }

    /// Whether a page shows for a viewer on a platform (`visible` + `platforms`).
    public static func pageVisible(_ id: String, platform: Platform, isOwner: Bool, isCloud: Bool) -> Bool {
        guard let page = pagesById[id] else { return false }
        if let platforms = page.platforms, !platforms.contains(platform.rawValue) { return false }
        switch page.visible {
        case "owner": return isOwner
        case "ownerCloud": return isOwner && isCloud
        default: return true
        }
    }

    /// THE nav: the groups a viewer sees, in order (an empty group is dropped).
    public static func groups(_ viewer: Viewer) -> [Group] {
        let phone = viewer.platform.isPhone
        let specs = phone ? SettingsDialogTables.phoneGroups : SettingsDialogTables.groups
        var out: [Group] = []
        for group in specs {
            if let platforms = group.platforms, !platforms.contains(viewer.platform.rawValue) { continue }
            if group.id == "team", viewer.teams.isEmpty { continue }
            var items: [String] = []
            for item in group.items {
                if item == "@devices" {
                    for device in viewer.devices where device.id != viewer.device?.id {
                        items.append(devicePageId(device.id))
                    }
                    continue
                }
                if phone, viewer.platform != .webMobile, SettingsDialogTables.phoneWebOnly.contains(item) { continue }
                if pageVisible(item, platform: viewer.platform, isOwner: viewer.isOwner, isCloud: viewer.isCloud) {
                    items.append(item)
                }
            }
            if items.isEmpty { continue }
            var label = group.label
            if let text = label, let device = viewer.device {
                label = text.replacingOccurrences(of: "{device}", with: device.name)
            }
            out.append(Group(id: group.id, label: label, items: items))
        }
        return out
    }

    /// `text` in at most `max` characters (Unicode scalars), a longer one clipped with `…`.
    public static func clipText(_ text: String, max: Int) -> String {
        let scalars = text.unicodeScalars
        guard scalars.count > max else { return text }
        var kept = String(String.UnicodeScalarView(scalars.prefix(max - 1)))
        while let last = kept.last, last.isWhitespace { kept.removeLast() }
        return "\(kept)…"
    }

    /// A page's head (`headCases`): whose setting it is, then its label.
    public static func pageHead(_ id: String, team: String? = nil, device: String? = nil, deviceName: String? = nil) -> Head {
        typealias Spec = SettingsDialogTables.HeadSpec
        if devicePageDevice(id) != nil {
            return Head(title: deviceName ?? "", description: "", icon: Spec.deviceIcon)
        }
        guard let page = pagesById[id] else { return Head(title: "", description: "") }
        let name = page.scope == "team" ? team : page.scope == "device" ? device : nil
        guard let name, !name.isEmpty else { return Head(title: page.label, description: page.description) }
        return Head(
            title: page.label,
            description: "",
            scope: name,
            icon: page.scope == "team" ? Spec.teamIcon : Spec.deviceIcon,
            heading: "\(clipText(name, max: Spec.scopeMax)) \(Spec.separator) \(page.label)"
        )
    }

    private static func firstVisible(_ items: [String], platform: Platform, isOwner: Bool, isCloud: Bool) -> String? {
        items.first { pageVisible($0, platform: platform, isOwner: isOwner, isCloud: isCloud) }
    }

    /// DEEP LINKS (`linkCases`): a settings URL → the page the layer opens on.
    /// `/settings[/<id>]`, `/t/<team>/settings[/<id>[/<sub>]]`,
    /// `/devices/<id>/settings`, `~/settings/<id>` (the current team).
    /// nil = not a settings link.
    public static func linkTarget(
        _ path: String,
        platform: Platform,
        isOwner: Bool,
        isCloud: Bool,
        currentTeam: String?,
        thisDevice: String? = nil
    ) -> Target? {
        let phone = platform.isPhone
        var clean = String(path.trimmingCharacters(in: .whitespacesAndNewlines).split(
            omittingEmptySubsequences: false, whereSeparator: { $0 == "?" || $0 == "#" }
        ).first ?? "")
        while clean.hasSuffix("/") { clean.removeLast() }
        let parts = clean.split(separator: "/", omittingEmptySubsequences: false).map(String.init)

        // /devices/<id>/settings
        if parts.count == 4, parts[0].isEmpty, parts[1] == "devices", !parts[2].isEmpty, parts[3] == "settings" {
            let id = parts[2].removingPercentEncoding ?? parts[2]
            let own = platform == .desktop && thisDevice != nil && id == thisDevice
            return Target(page: own ? "device" : devicePageId(id), team: currentTeam, sub: nil)
        }

        let team: String?
        let segments: [String]
        var teamIndex = false
        if clean == "~/settings" || clean.hasPrefix("~/settings/") {
            team = currentTeam
            segments = clean.dropFirst("~/settings".count).split(separator: "/").map(String.init)
        } else if clean == "/settings" || clean.hasPrefix("/settings/") {
            team = currentTeam
            segments = clean.dropFirst("/settings".count).split(separator: "/").map(String.init)
        } else if parts.count >= 4, parts[0].isEmpty, parts[1] == "t", !parts[2].isEmpty, parts[3] == "settings" {
            team = parts[2].removingPercentEncoding ?? parts[2]
            segments = parts.dropFirst(4).filter { !$0.isEmpty }
            teamIndex = true
        } else {
            return nil
        }

        if segments.isEmpty {
            if phone { return Target(page: nil, team: team, sub: nil) }
            let teamItems = SettingsDialogTables.groups.first { $0.id == "team" }?.items ?? []
            let page = teamIndex
                ? firstVisible(teamItems, platform: platform, isOwner: isOwner, isCloud: isCloud)
                : "account"
            return Target(page: page, team: team, sub: nil)
        }
        var id = SettingsDialogTables.aliases[segments[0]] ?? segments[0]
        if phone { id = SettingsDialogTables.phoneAliases[id] ?? id }
        var sub: String? = segments.count > 1 ? segments.dropFirst().joined(separator: "/") : nil
        if !pageVisible(id, platform: platform, isOwner: isOwner, isCloud: isCloud) {
            let personal = personalPages.contains(id) || devicePages.contains(id)
            let items = SettingsDialogTables.groups.first { $0.id == (personal ? "personal" : "team") }?.items ?? []
            id = firstVisible(items, platform: platform, isOwner: isOwner, isCloud: isCloud) ?? "account"
            sub = nil
        }
        return Target(page: id, team: team, sub: sub)
    }

    // MARK: Search

    /// Case- and diacritic-folded, as the search compares.
    public static func fold(_ text: String) -> String {
        text.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil).lowercased()
    }

    /// The query's words (empty = no search).
    public static func searchWords(_ query: String) -> [String] {
        fold(query).split(whereSeparator: \.isWhitespace).map(String.init)
    }

    /// Whether ONE row matches: every word in its label, description or page label.
    public static func rowMatches(_ words: [String], label: String, description: String?, pageLabel: String) -> Bool {
        if words.isEmpty { return false }
        let haystack = fold("\(label) \(description ?? "") \(pageLabel)")
        return words.allSatisfy { haystack.contains($0) }
    }

    /// THE results over the index (`searchCases`): the pages with matching
    /// rows, in nav order (remote devices excluded), each with its rows in
    /// page order.
    public static func search(_ query: String, viewer: Viewer) -> [SearchGroup] {
        let words = searchWords(query)
        if words.isEmpty { return [] }
        var out: [SearchGroup] = []
        for group in groups(viewer) {
            for page in group.items where devicePageDevice(page) == nil {
                let label = pagesById[page]?.label ?? page
                let rows = (SettingsDialogTables.index[page] ?? []).filter {
                    rowMatches(words, label: $0.label, description: $0.description, pageLabel: label)
                }
                if !rows.isEmpty { out.append(SearchGroup(page: page, rows: rows)) }
            }
        }
        return out
    }

    /// The results head: `Results for “q”` over `4 settings on 2 pages`.
    public static func searchHead(_ query: String, rows: Int, pages: Int) -> Head {
        typealias S = SettingsDialogTables.Search
        let caption = S.caption
            .replacingOccurrences(of: "{rows}", with: String(rows))
            .replacingOccurrences(of: "{rowsWord}", with: rows == 1 ? S.rowsOne : S.rowsOther)
            .replacingOccurrences(of: "{pages}", with: String(pages))
            .replacingOccurrences(of: "{pagesWord}", with: pages == 1 ? S.pagesOne : S.pagesOther)
        return Head(
            title: S.title.replacingOccurrences(of: "{query}", with: query.trimmingCharacters(in: .whitespacesAndNewlines)),
            caption: caption
        )
    }

    public static func searchHead(_ query: String, groups: [SearchGroup]) -> Head {
        searchHead(query, rows: groups.reduce(0) { $0 + $1.rows.count }, pages: groups.count)
    }

    public struct SearchSection: Equatable, Sendable {
        public let page: String
        /// The band's caption: the page's label.
        public let title: String
        /// The band's action (`search.open`): opens the page, clears the search.
        public let action: String
        /// The band's node id (`settings-search-group-<page>`).
        public let id: String
        /// `page` = the PAGE ITSELF in filter mode, never index rows.
        public let render: String
        public init(page: String, title: String, action: String, id: String, render: String) {
            self.page = page
            self.title = title
            self.action = action
            self.id = id
            self.render = render
        }
    }

    public struct SearchView: Equatable, Sendable {
        public let title: String
        /// The muted count line ("" when nothing matches).
        public let caption: String
        public let sections: [SearchSection]
        /// The EmptyState title when nothing matches, else nil.
        public let empty: String?
        public init(title: String, caption: String, sections: [SearchSection], empty: String?) {
            self.title = title
            self.caption = caption
            self.sections = sections
            self.empty = empty
        }
    }

    /// The band's node id for a page.
    public static func searchGroupId(_ page: String) -> String {
        let safe = String(page.map { $0.isASCII && ($0.isLetter || $0.isNumber) ? $0 : "_" })
        return "\(SettingsDialogTables.TestIds.resultGroup)-\(safe)"
    }

    /// THE results pane (`searchCases[].view`): head, then one band per page
    /// with matches (nav order) holding the page in filter mode; nil = no
    /// search (an empty query). Counts are the index's; a renderer re-counts
    /// what its filtered pages really show.
    public static func searchView(query: String, viewer: Viewer) -> SearchView? {
        if searchWords(query).isEmpty { return nil }
        let groups = search(query, viewer: viewer)
        let head = searchHead(query, groups: groups)
        return SearchView(
            title: head.title,
            caption: groups.isEmpty ? "" : head.caption,
            sections: groups.map { group in
                SearchSection(
                    page: group.page,
                    title: pagesById[group.page]?.label ?? group.page,
                    action: SettingsDialogTables.Search.open,
                    id: searchGroupId(group.page),
                    render: SettingsDialogTables.Search.render
                )
            },
            empty: groups.isEmpty ? searchEmpty(query) : nil
        )
    }

    /// The no-match line.
    public static func searchEmpty(_ query: String) -> String {
        SettingsDialogTables.Search.empty.replacingOccurrences(
            of: "{query}", with: query.trimmingCharacters(in: .whitespacesAndNewlines)
        )
    }
}

public extension SettingsDialog.Head {
    /// The search head's muted line (= `description`).
    init(title: String, caption: String) {
        self.init(title: title, description: caption)
    }

    var caption: String { description }
}
