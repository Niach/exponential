import Foundation

/// #EXP-2443 (fixtures/waits.json, its `$comment` is the spec): THE
/// "Waiting on" view ×4 (what a session waits on: the Dock's `watches` strip
/// and its sheet). A line-for-line port of `packages/domain-contract/src/waits.ts`
/// (`waitsView` + `waitsSurface`); `WaitsTests` replays every case comparing
/// the WHOLE expected value. Every row is resolved LIVE from the rows the
/// host already syncs; the watch's stored `label` is only the fallback.
public enum Waits {
    public enum Copy {
        public static let sections: [SectionKind: String] = [
            .sessions: "Sessions", .pullRequests: "Pull requests", .issues: "Issues", .times: "Times",
        ]
        public static let counts: [SectionKind: (one: String, other: String)] = [
            .sessions: ("{n} session", "{n} sessions"),
            .pullRequests: ("{n} PR", "{n} PRs"),
            .issues: ("{n} issue", "{n} issues"),
            .times: ("{n} time", "{n} times"),
        ]
        public static let stripNeedsOne = "{name} needs input"
        public static let stripNeedsMany = "{n} need input · {name}"
        public static let stripWorking = "{name} working"
        public static let needsInput = "Needs input"
        public static let working = "Working"
        public static let idle = "Idle"
        public static let ended = "Ended"
        public static let session = "Session"
        public static let pullRequest = "Pull request"
        public static let checks: [Checks: String] = [
            .pending: "CI queued", .running: "CI running", .success: "CI passed", .failure: "CI failed",
        ]
        public static let pr: [PullRequestState: String] = [
            .open: "Open", .draft: "Draft", .merged: "Merged", .closed: "Closed",
        ]
        public static let wakesOnChecks = "wakes when it settles"
        public static let wakesOnClose = "wakes on merge or close"
        public static let wakesOnStatus = "wakes on {status}"
        public static let wakesOnAnyMove = "wakes on any move"
        public static let wakesIn = "Wakes in {duration}"
        public static let due = "Due now"
        public static let minutes = "{n} min"
        public static let hours = "{n} h"
        public static let days = "{n} d"
        public static let ageNow = "now"
        public static let open: [Target.Kind: String] = [
            .session: "Open session", .pr: "Open pull request", .issue: "Open issue",
        ]
        public static let stop = "Stop waiting"
        public static let bulk = "Stop waiting on idle ({n})"
        public static let bulkFolded = "Stop idle ({n})"
        public static let showMore = "Show {n} more"
        public static let search = "Search {n} waits"
        public static let noMatch = "No waits match"
        public static let stopped = "Stopped waiting"
        public static let stopFailed = "Couldn't stop waiting"
        public static let more = "More"
        public static let searchLabel = "Search"
    }

    public enum Icons {
        public static let session: [SessionState: String] = [
            .needsInput: "coding-needs-input", .working: "coding-running", .idle: "circle-pause", .ended: "coding-ended",
        ]
        public static let unknownSession = "lock"
        public static let pullRequest = "git-pull-request"
        public static let pr: [PullRequestState: String] = [
            .open: "pr-open", .draft: "pr-draft", .merged: "pr-merged", .closed: "pr-closed",
        ]
        public static let checks: [Checks: String] = [
            .pending: "ci-queued", .running: "ci-running", .success: "ci-passed", .failure: "ci-failed",
        ]
        public static let issue = "nav-issues"
        public static let time = "clock"
        public static let menu = "ellipsis"
        public static let open = "external-link"
        public static let stop = "bell-off"
        public static let noMatch = "search-x"
    }

    public enum Events {
        public static let open = "waits_open"
        public static let menu = "waits_menu"
        public static let search = "waits_search"
        public static let more = "waits_more"
        public static let bulk = "waits_bulk"
        public static let toggle = "waits_toggle"
    }

    public enum Rules {
        public static let foldAbove = 20
        public static let foldRows = 5
        public static let idleMinutes = 60
        public static let soonMinutes = 60
    }

    public enum WatchKind: String, Sendable {
        case session, prChecks = "pr_checks", prClosed = "pr_closed", issueStatus = "issue_status", at
    }

    public enum SessionState: String, Sendable {
        case needsInput = "needs_input", working, idle, ended
    }

    public enum SectionKind: String, Sendable, CaseIterable {
        case sessions, pullRequests, issues, times
    }

    public enum PullRequestState: String, Sendable {
        case open, draft, merged, closed
    }

    public enum Checks: String, Sendable {
        case pending, running, success, failure
    }

    // MARK: Input

    public struct Watch: Equatable, Sendable {
        public let id: String
        public let kind: WatchKind
        public let subjectId: String?
        public let label: String
        public let status: String?
        public let at: String?
        public let createdAt: String?

        public init(id: String, kind: WatchKind, subjectId: String?, label: String, status: String? = nil, at: String? = nil, createdAt: String? = nil) {
            self.id = id
            self.kind = kind
            self.subjectId = subjectId
            self.label = label
            self.status = status
            self.at = at
            self.createdAt = createdAt
        }
    }

    /// `title` = THE display title (session-title.json); `identifier` = its first linked issue's.
    public struct Session: Equatable, Sendable {
        public let id: String
        public let title: String
        public let identifier: String?
        public let state: SessionState
        public let since: String?

        public init(id: String, title: String, identifier: String?, state: SessionState, since: String?) {
            self.id = id
            self.title = title
            self.identifier = identifier
            self.state = state
            self.since = since
        }
    }

    public struct PullRequest: Equatable, Sendable {
        public let id: String
        public let number: Int
        public let title: String
        public let state: PullRequestState
        public let checks: Checks?

        public init(id: String, number: Int, title: String, state: PullRequestState, checks: Checks?) {
            self.id = id
            self.number = number
            self.title = title
            self.state = state
            self.checks = checks
        }
    }

    /// `category` = the status anchor; `status` = its display name.
    public struct Issue: Equatable, Sendable {
        public let id: String
        public let identifier: String
        public let title: String
        public let status: String
        public let category: String

        public init(id: String, identifier: String, title: String, status: String, category: String) {
            self.id = id
            self.identifier = identifier
            self.title = title
            self.status = status
            self.category = category
        }
    }

    public struct Input: Equatable, Sendable {
        /// `sessions.watching`, oldest first.
        public var watches: [Watch]
        public var sessions: [Session]
        public var pullRequests: [PullRequest]
        public var issues: [Issue]
        /// The sheet's search field (folded only).
        public var query: String
        /// Sections whose `Show N more` was pressed.
        public var expanded: [SectionKind]
        /// Epoch ms.
        public var now: Double

        public init(
            watches: [Watch], sessions: [Session] = [], pullRequests: [PullRequest] = [], issues: [Issue] = [],
            query: String = "", expanded: [SectionKind] = [], now: Double
        ) {
            self.watches = watches
            self.sessions = sessions
            self.pullRequests = pullRequests
            self.issues = issues
            self.query = query
            self.expanded = expanded
            self.now = now
        }
    }

    // MARK: Output

    public struct Target: Equatable, Sendable {
        public enum Kind: String, Sendable { case session, pr, issue }
        public let kind: Kind
        public let id: String
    }

    public struct MenuItem: Equatable, Sendable {
        /// `open` | `stop`.
        public let value: String
        public let label: String
    }

    public struct Row: Equatable, Sendable, Identifiable {
        /// The watch id (`sessions.unwatch`).
        public let id: String
        public let kind: WatchKind
        public let icon: String
        public let identifier: String?
        /// nil for a time: the host prints `at` in local time.
        public let title: String?
        public let at: String?
        public let subtitle: String
        /// How long ago the wait was set (`12m`).
        public let meta: String?
        public let target: Target?
        public let menu: [MenuItem]
    }

    public struct Bulk: Equatable, Sendable {
        public let label: String
        public let ids: [String]
    }

    public struct Section: Equatable, Sendable {
        public let kind: SectionKind
        public let title: String
        public let count: Int
        public let open: Bool
        public let rows: [Row]
        /// Rows behind `Show N more`.
        public let more: Int
        public let moreLabel: String?
        /// Folded only: the Sessions band's action.
        public let bulk: Bulk?
    }

    public struct Strip: Equatable, Sendable {
        public let caption: String
        public let title: String
        public let meta: String?

        public init(caption: String, title: String, meta: String?) {
            self.caption = caption
            self.title = title
            self.meta = meta
        }
    }

    public struct View: Equatable, Sendable {
        public let strip: Strip
        /// Every watch (the search placeholder, the sheet header's meta).
        public let total: Int
        public let folded: Bool
        public let sections: [Section]
        /// Not folded: the sheet footer's ghost button.
        public let bulk: Bulk?
    }

    // MARK: The view

    private static let minute: Double = 60_000
    private static let hour: Double = 60 * minute

    static func ms(_ iso: String?) -> Double? {
        guard let iso, let date = DevicesList.parseIso(iso) else { return nil }
        return (date.timeIntervalSince1970 * 1000).rounded()
    }

    static func fill(_ template: String, _ values: [String: String]) -> String {
        var out = template
        for (key, value) in values { out = out.replacingOccurrences(of: "{\(key)}", with: value) }
        return out
    }

    /// `4 min`, `2 h`, `3 d` (at least 1 min).
    public static func duration(_ delta: Double) -> String {
        let d = max(0, delta)
        if d < hour { return fill(Copy.minutes, ["n": String(max(1, Int((d / minute).rounded(.down))))]) }
        if d < 48 * hour { return fill(Copy.hours, ["n": String(Int((d / hour).rounded(.down)))]) }
        return fill(Copy.days, ["n": String(Int((d / (24 * hour)).rounded(.down)))])
    }

    /// `now`, `12m`, `2h`, `3d`.
    public static func age(_ delta: Double) -> String {
        let d = max(0, delta)
        if d < minute { return Copy.ageNow }
        if d < hour { return "\(Int((d / minute).rounded(.down)))m" }
        if d < 48 * hour { return "\(Int((d / hour).rounded(.down)))h" }
        return "\(Int((d / (24 * hour)).rounded(.down)))d"
    }

    private static func plural(_ n: Int, _ forms: (one: String, other: String)) -> String {
        fill(n == 1 ? forms.one : forms.other, ["n": String(n)])
    }

    private static func section(of kind: WatchKind) -> SectionKind {
        switch kind {
        case .session: .sessions
        case .prChecks, .prClosed: .pullRequests
        case .issueStatus: .issues
        case .at: .times
        }
    }

    private static func rank(_ state: SessionState?) -> Int {
        switch state {
        case .needsInput: 0
        case .working: 1
        case .idle: 2
        case .ended: 3
        case nil: 4
        }
    }

    private struct Built {
        let row: Row
        let section: SectionKind
        let rank: Int
        let order: Double
        let state: SessionState?
        let since: Double?
        let search: String
    }

    /// A title derived from the linked issue (`#EXP-12 Title`) reads without the identifier the row already leads with.
    private static func bareTitle(_ title: String, _ identifier: String?) -> String {
        guard let identifier else { return title }
        let prefix = "#\(identifier) "
        return title.hasPrefix(prefix) ? String(title.dropFirst(prefix.count)) : title
    }

    private static func capitalize(_ text: String) -> String {
        guard let first = text.first else { return text }
        return first.uppercased() + text.dropFirst().replacingOccurrences(of: "_", with: " ")
    }

    private static func menu(_ target: Target?) -> [MenuItem] {
        let stop = MenuItem(value: "stop", label: Copy.stop)
        guard let target else { return [stop] }
        return [MenuItem(value: "open", label: Copy.open[target.kind] ?? ""), stop]
    }

    private static func build(_ watch: Watch, _ input: Input) -> Built {
        let created = ms(watch.createdAt)
        let meta = created.map { age(input.now - $0) }
        let sectionKind = section(of: watch.kind)
        func done(
            icon: String, identifier: String?, title: String?, at: String? = nil, subtitle: String, target: Target?,
            rank: Int = 0, order: Double? = nil, state: SessionState? = nil, since: Double? = nil
        ) -> Built {
            let row = Row(
                id: watch.id, kind: watch.kind, icon: icon, identifier: identifier, title: title, at: at,
                subtitle: subtitle, meta: meta, target: target, menu: menu(target)
            )
            return Built(
                row: row, section: sectionKind, rank: rank, order: order ?? created ?? 0, state: state, since: since,
                search: "\(identifier ?? "") \(title ?? "") \(watch.label)".lowercased()
            )
        }
        switch watch.kind {
        case .session:
            guard let session = input.sessions.first(where: { $0.id == watch.subjectId }) else {
                return done(icon: Icons.unknownSession, identifier: nil, title: watch.label, subtitle: Copy.session, target: nil, rank: rank(nil))
            }
            let since = ms(session.since)
            let forHow = since.map { " · \(duration(input.now - $0))" } ?? ""
            let subtitle = switch session.state {
            case .needsInput: Copy.needsInput
            case .working: "\(Copy.working)\(forHow)"
            case .idle: "\(Copy.idle)\(forHow)"
            case .ended: Copy.ended
            }
            return done(
                icon: Icons.session[session.state] ?? "", identifier: session.identifier,
                title: bareTitle(session.title, session.identifier), subtitle: subtitle,
                target: Target(kind: .session, id: session.id), rank: rank(session.state), state: session.state, since: since
            )
        case .prChecks, .prClosed:
            guard let pr = input.pullRequests.first(where: { $0.id == watch.subjectId }) else {
                return done(icon: Icons.pullRequest, identifier: nil, title: watch.label, subtitle: Copy.pullRequest, target: nil)
            }
            let target = Target(kind: .pr, id: pr.id)
            let identifier = "#\(pr.number)"
            let state = Copy.pr[pr.state] ?? ""
            if pr.state == .merged || pr.state == .closed {
                return done(icon: Icons.pr[pr.state] ?? "", identifier: identifier, title: pr.title, subtitle: state, target: target)
            }
            if watch.kind == .prChecks {
                let checks = pr.checks ?? .pending
                return done(
                    icon: Icons.checks[checks] ?? "", identifier: identifier, title: pr.title,
                    subtitle: "\(Copy.checks[checks] ?? "") · \(Copy.wakesOnChecks)", target: target
                )
            }
            return done(icon: Icons.pr[pr.state] ?? "", identifier: identifier, title: pr.title, subtitle: "\(state) · \(Copy.wakesOnClose)", target: target)
        case .issueStatus:
            let wakes = watch.status.map { fill(Copy.wakesOnStatus, ["status": capitalize($0)]) } ?? Copy.wakesOnAnyMove
            guard let issue = input.issues.first(where: { $0.id == watch.subjectId }) else {
                return done(icon: Icons.issue, identifier: nil, title: watch.label, subtitle: wakes, target: nil)
            }
            return done(
                icon: "status-\(issue.category.replacingOccurrences(of: "_", with: "-"))", identifier: issue.identifier,
                title: issue.title, subtitle: "\(issue.status) · \(wakes)", target: Target(kind: .issue, id: issue.id)
            )
        case .at:
            let at = ms(watch.at)
            let subtitle = at.flatMap { $0 > input.now ? fill(Copy.wakesIn, ["duration": duration($0 - input.now)]) : nil } ?? Copy.due
            return done(icon: Icons.time, identifier: nil, title: nil, at: watch.at, subtitle: subtitle, target: nil, order: at ?? 0)
        }
    }

    /// The strip's name for a row: its identifier, else its title, else its subtitle (a time).
    private static func rowName(_ row: Row) -> String { row.identifier ?? row.title ?? row.subtitle }

    /// The strip's last resort: the row's whole line, else its subtitle (a time).
    private static func rowLine(_ row: Row) -> String {
        let line = [row.identifier, row.title].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " ")
        return line.isEmpty ? row.subtitle : line
    }

    /// THE view, or nil when the session waits on nothing (no strip, the sheet closes).
    public static func view(_ input: Input) -> View? {
        guard !input.watches.isEmpty else { return nil }
        let built = input.watches.map { build($0, input) }
        var byKind: [SectionKind: [Built]] = [:]
        for entry in built { byKind[entry.section, default: []].append(entry) }
        for (kind, list) in byKind {
            byKind[kind] = list.sorted { a, b in
                if a.rank != b.rank { return a.rank < b.rank }
                if a.order != b.order { return a.order < b.order }
                return a.row.id < b.row.id
            }
        }

        // The strip (always over every watch, whatever the search).
        func count(_ kind: SectionKind) -> Int { byKind[kind]?.count ?? 0 }
        let caption = SectionKind.allCases.filter { count($0) > 0 }
            .map { plural(count($0), Copy.counts[$0] ?? ("", "")) }
            .joined(separator: " · ")
        let sessions = byKind[.sessions] ?? []
        let needs = sessions.filter { $0.state == .needsInput }
        let soon = (byKind[.times] ?? []).first { entry in
            guard let at = ms(entry.row.at) else { return false }
            return at > input.now && at - input.now <= Double(Rules.soonMinutes) * minute
        }
        let working = sessions.first { $0.state == .working }
        let first = SectionKind.allCases.flatMap { byKind[$0] ?? [] }[0]
        let title: String
        if needs.count == 1 {
            title = fill(Copy.stripNeedsOne, ["name": rowName(needs[0].row)])
        } else if needs.count > 1 {
            title = fill(Copy.stripNeedsMany, ["n": String(needs.count), "name": rowName(needs[0].row)])
        } else if let soon {
            title = soon.row.subtitle
        } else if let working {
            title = fill(Copy.stripWorking, ["name": rowName(working.row)])
        } else {
            title = rowLine(first.row)
        }
        let strip = Strip(caption: caption, title: title, meta: built.count > 1 ? String(built.count) : nil)

        // Idle ≥ Rules.idleMinutes: the bulk stop.
        let idle = sessions.filter { entry in
            guard entry.state == .idle, let since = entry.since else { return false }
            return input.now - since >= Double(Rules.idleMinutes) * minute
        }.map(\.row.id)
        let folded = built.count > Rules.foldAbove
        let query = folded ? input.query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() : ""
        let expanded = Set(input.expanded)
        var sections: [Section] = []
        for kind in SectionKind.allCases {
            let all = (byKind[kind] ?? []).filter { query.isEmpty || $0.search.contains(query) }
            guard !all.isEmpty else { continue }
            let limit = folded && query.isEmpty && !expanded.contains(kind) ? Rules.foldRows : all.count
            let shown = min(limit, all.count)
            let more = all.count - shown
            sections.append(Section(
                kind: kind,
                title: Copy.sections[kind] ?? "",
                count: all.count,
                open: !folded || !query.isEmpty || sections.isEmpty || expanded.contains(kind),
                rows: all.prefix(shown).map(\.row),
                more: more,
                moreLabel: more > 0 ? fill(Copy.showMore, ["n": String(more)]) : nil,
                bulk: folded && kind == .sessions && !idle.isEmpty
                    ? Bulk(label: fill(Copy.bulkFolded, ["n": String(idle.count)]), ids: idle) : nil
            ))
        }
        return View(
            strip: strip, total: built.count, folded: folded, sections: sections,
            bulk: !folded && !idle.isEmpty ? Bulk(label: fill(Copy.bulk, ["n": String(idle.count)]), ids: idle) : nil
        )
    }

    /// Every bulk id the view offers (the footer's, else the Sessions band's).
    public static func bulkIds(_ view: View) -> [String] {
        (view.bulk ?? view.sections.lazy.compactMap(\.bulk).first)?.ids ?? []
    }

    // MARK: The surface

    public struct SurfaceOptions: Equatable, Sendable {
        /// The floating Assistant widget: compact rows, no meta.
        public var compact: Bool
        /// A time row's title by watch id: `at` in the viewer's local time.
        public var times: [String: String]
        /// The search field's text (folded only).
        public var query: String

        public init(compact: Bool = false, times: [String: String] = [:], query: String = "") {
            self.compact = compact
            self.times = times
            self.query = query
        }
    }

    public struct Surface: Equatable, Sendable {
        public let body: CardJSON
        public let footer: CardJSON?
    }

    private static func nodeId(_ prefix: String, _ id: String) -> String {
        let safe = String(id.unicodeScalars.map { scalar -> Character in
            scalar.isASCII && (CharacterSet.alphanumerics.contains(scalar)) ? Character(scalar) : "_"
        })
        return "\(prefix)_\(safe)"
    }

    private static func event(_ name: String, _ context: [String: CardJSON]? = nil) -> CardJSON {
        var inner: [String: CardJSON] = ["name": .string(name)]
        if let context { inner["context"] = .object(context) }
        return .object(["event": .object(inner)])
    }

    private static func node(
        _ id: String, _ component: String, props: [String: CardJSON], children: [CardJSON]? = nil,
        slots: [String: CardJSON]? = nil, on: [String: CardJSON]? = nil
    ) -> CardJSON {
        var out: [String: CardJSON] = ["id": .string(id), "component": .string(component), "props": .object(props)]
        if let children { out["children"] = .array(children) }
        if let slots { out["slots"] = .object(slots) }
        if let on { out["on"] = .object(on) }
        return .object(out)
    }

    /// THE sheet as ONE genUI surface (body + the pinned footer), painted by the app's genUI renderer.
    public static func surface(_ view: View, options: SurfaceOptions) -> Surface {
        func row(_ r: Row) -> CardJSON {
            let items: [CardJSON] = r.menu.map { item in
                .object([
                    "label": .string(item.label), "value": .string(item.value),
                    "icon": .string(item.value == "open" ? Icons.open : Icons.stop),
                ])
            }
            var props: [String: CardJSON] = [
                "title": .string(r.title ?? options.times[r.id] ?? r.subtitle),
                "subtitle": .string(r.subtitle),
                "icon": .string(r.icon),
                "chevron": .string("none"),
                "pressable": .bool(r.target != nil),
            ]
            if let identifier = r.identifier, !identifier.isEmpty { props["identifier"] = .string(identifier) }
            if options.compact { props["density"] = .string("compact") } else if let meta = r.meta, !meta.isEmpty { props["meta"] = .string(meta) }
            let menu = node(
                nodeId("wait_menu", r.id), "Menu",
                props: ["label": .string(Copy.more), "items": .array(items)],
                children: [node(nodeId("wait_more", r.id), "Button", props: [
                    "icon": .string(Icons.menu), "variant": .string("ghost"), "size": .string("icon-xs"), "label": .string(Copy.more),
                ])],
                on: ["select": event(Events.menu, ["id": .string(r.id)])]
            )
            return node(
                nodeId("wait", r.id), "Row", props: props, slots: ["trailing": menu],
                on: r.target != nil ? ["press": event(Events.open, ["id": .string(r.id)])] : nil
            )
        }
        var children: [CardJSON] = []
        if view.folded {
            children.append(node("waits_search", "Input", props: [
                "label": .string(Copy.searchLabel), "name": .string("waits_search"), "type": .string("search"),
                "variant": .string("box"), "size": .string("sm"),
                "placeholder": .string(fill(Copy.search, ["n": String(view.total)])), "value": .string(options.query),
            ], on: ["change": event(Events.search)]))
        }
        for section in view.sections {
            var rows = section.rows.map(row)
            if let moreLabel = section.moreLabel {
                rows.append(node(
                    nodeId("waits_show_more", section.kind.rawValue), "Row",
                    props: ["title": .string(moreLabel), "chevron": .string("none"), "pressable": .bool(true), "density": .string("compact")],
                    on: ["press": event(Events.more, ["kind": .string(section.kind.rawValue)])]
                ))
            }
            var props: [String: CardJSON] = ["title": .string(section.title), "count": .number(Double(section.count))]
            if view.folded {
                props["collapsible"] = .bool(true)
                props["open"] = .bool(section.open)
            }
            if let bulk = section.bulk { props["actionLabel"] = .string(bulk.label) }
            var on: [String: CardJSON] = [:]
            if section.bulk != nil { on["action"] = event(Events.bulk) }
            if view.folded { on["change"] = event(Events.toggle, ["kind": .string(section.kind.rawValue)]) }
            children.append(node(
                nodeId("waits_section", section.kind.rawValue), "Section", props: props, children: rows,
                on: on.isEmpty ? nil : on
            ))
        }
        if view.sections.isEmpty {
            children.append(node("waits_empty", "EmptyState", props: [
                "icon": .string(Icons.noMatch), "title": .string(Copy.noMatch), "size": .string("list"),
            ]))
        }
        let body = node("waits", "Stack", props: [
            "direction": .string("vertical"), "gap": .string(options.compact ? "xs" : "sm"),
        ], children: children)
        let footer = view.bulk.map { bulk in
            node("waits_footer", "Stack", props: ["direction": .string("horizontal"), "justify": .string("end")], children: [
                node("waits_bulk", "Button", props: [
                    "label": .string(bulk.label), "icon": .string(Icons.stop), "variant": .string("ghost"), "size": .string("sm"),
                ], on: ["press": event(Events.bulk)]),
            ])
        }
        return Surface(body: body, footer: footer)
    }
}

// MARK: JSON (the fixture's shape)

extension Waits.View {
    /// The fixture's `expected` shape (every key, nulls included).
    public var json: CardJSON {
        func opt(_ value: String?) -> CardJSON { value.map(CardJSON.string) ?? .null }
        func bulkJSON(_ value: Waits.Bulk?) -> CardJSON {
            value.map { .object(["label": .string($0.label), "ids": .array($0.ids.map(CardJSON.string))]) } ?? .null
        }
        func row(_ r: Waits.Row) -> CardJSON {
            .object([
                "id": .string(r.id), "kind": .string(r.kind.rawValue), "icon": .string(r.icon),
                "identifier": opt(r.identifier), "title": opt(r.title), "at": opt(r.at), "subtitle": .string(r.subtitle),
                "meta": opt(r.meta),
                "target": r.target.map { .object(["kind": .string($0.kind.rawValue), "id": .string($0.id)]) } ?? .null,
                "menu": .array(r.menu.map { .object(["value": .string($0.value), "label": .string($0.label)]) }),
            ])
        }
        return .object([
            "strip": .object(["caption": .string(strip.caption), "title": .string(strip.title), "meta": opt(strip.meta)]),
            "total": .number(Double(total)),
            "folded": .bool(folded),
            "sections": .array(sections.map { s in
                .object([
                    "kind": .string(s.kind.rawValue), "title": .string(s.title), "count": .number(Double(s.count)),
                    "open": .bool(s.open), "rows": .array(s.rows.map(row)), "more": .number(Double(s.more)),
                    "moreLabel": opt(s.moreLabel), "bulk": bulkJSON(s.bulk),
                ])
            }),
            "bulk": bulkJSON(bulk),
        ])
    }
}
