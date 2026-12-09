import Foundation

/// #EXP-2172 (fixtures/ci-page.json, pinned by fixtures/ci-page-view.json):
/// THE CI page as ONE genUI tree, painted by `ExponentialSurface` like web's
/// `<ExponentialSurface>`. A line-for-line port of web
/// `apps/web/src/lib/ci-page-view.ts` `ciRunsTree`: the same node ids, props
/// and child order (`CiPageTests` replays `runsCases`). #EXP-2665 (Danny
/// 2026-12-09, "just like in github"): ONE Toolbar of pickers (Status,
/// Repository, Branch, Event) over ONE windowed `List` of run rows; no tabs,
/// no Needs you, no buttons. Every rule comes from `CiPage`; this only lays
/// the page out. The platform adds its own chrome.
public enum CiPageView {
    /// Events the page's tree fires. A row carries `run`; the pickers carry
    /// the control's own `value` (`all` = none).
    public enum Events {
        public static let status = "ci-filter-status"
        public static let repository = "ci-filter-repo"
        public static let branch = "ci-filter-branch"
        public static let event = "ci-filter-event"
        public static let openRun = "ci-open-run"
    }

    public struct State: Equatable, Sendable {
        public var filter: CiPage.RunsFilter
        public var phone: Bool
        /// The repo page: its one repository (no Repository picker).
        public var repositoryId: String?

        public init(filter: CiPage.RunsFilter = .all, phone: Bool, repositoryId: String? = nil) {
            self.filter = filter
            self.phone = phone
            self.repositoryId = repositoryId
        }
    }

    private typealias On = (event: String, name: String, context: [String: CardJSON]?)

    private static func node(
        _ id: String,
        _ component: String,
        props: [String: CardJSON]? = nil,
        children: [CardJSON]? = nil,
        slots: [String: CardJSON]? = nil,
        on: On? = nil
    ) -> CardJSON {
        var out: [String: CardJSON] = ["id": .string(id), "component": .string(component)]
        if let props { out["props"] = .object(props) }
        if let children { out["children"] = .array(children) }
        if let slots { out["slots"] = .object(slots) }
        if let on {
            var inner: [String: CardJSON] = ["name": .string(on.name)]
            if let context = on.context { inner["context"] = .object(context) }
            out["on"] = .object([on.event: .object(["event": .object(inner)])])
        }
        return .object(out)
    }

    private static func call(_ name: String, _ args: [String: CardJSON]) -> CardJSON {
        .object(["@call": .string(name), "args": .object(args)])
    }

    private static func fill(_ template: String, _ params: [String: CardJSON]) -> CardJSON {
        call("fill", ["template": .string(template), "params": .object(params)])
    }

    private static func option(_ label: String, _ value: String) -> CardJSON {
        .object(["label": .string(label), "value": .string(value)])
    }

    /// One run: the status glyph, the title, `repo · ref · trigger ·
    /// workflow` and `duration · age` trailing; phones `repo · ref · age`
    /// with the duration as the Row's meta.
    private static func runsRow(_ runs: CiPage.RunsRow, phone: Bool) -> CardJSON {
        let row = runs.row
        let id = "\(CiPage.TestIds.runsRow).\(row.id)"
        let leading = node("\(id).glyph", "Icon", props: [
            "name": .string(row.glyph.rawValue), "tone": .string(row.tone), "size": .string("sm"),
        ])
        let age = call("formatRelativeTime", ["value": .string(row.at)])
        let open: On = ("press", Events.openRun, ["run": .string(row.id)])
        if phone {
            return node(id, "Row", props: [
                "title": .string(row.title),
                "subtitle": fill("{detail} · {age}", ["detail": .string(runs.phoneDetail), "age": age]),
                "meta": .string(runs.meta),
                "pressable": .bool(true),
            ], slots: ["leading": leading], on: open)
        }
        return node(id, "Row", props: [
            "title": .string(row.title), "subtitle": .string(runs.detail), "pressable": .bool(true),
        ], slots: [
            "leading": leading,
            "trailing": node("\(id).meta", "Text", props: [
                "text": fill("{meta} · {age}", ["meta": .string(runs.meta), "age": age]), "variant": .string("muted"),
            ]),
        ], on: open)
    }

    /// The pickers: Status, Repository (not on the repo page), Branch, Event.
    private static func filters(_ snap: CiPage.RunsSnapshot, _ state: State) -> CardJSON {
        let ids = CiPage.TestIds.self
        let copy = CiPage.Copy.Runs.self
        func picker(_ id: String, _ label: String, _ value: String, _ options: [CardJSON], _ event: String) -> CardJSON {
            node(id, "Select", props: [
                "name": .string(id),
                "label": .string(label),
                "triggerVariant": .string("button"),
                "value": .string(value),
                "options": .array(options),
            ], on: ("change", event, nil))
        }
        var children = [picker(
            ids.statusFilter, copy.filterLabels["status"] ?? "", state.filter.status.rawValue,
            CiPage.RunsStatus.allCases.map { option(copy.statuses[$0.rawValue] ?? $0.rawValue, $0.rawValue) }, Events.status
        )]
        if state.repositoryId == nil {
            children.append(picker(
                ids.repoFilter, copy.filterLabels["repository"] ?? "", state.filter.repositoryId ?? "all",
                snap.repoOptions.map { option($0.label, $0.value) }, Events.repository
            ))
        }
        children.append(picker(
            ids.branchFilter, copy.filterLabels["branch"] ?? "", state.filter.branch ?? "all",
            snap.branchOptions.map { option($0.label, $0.value) }, Events.branch
        ))
        children.append(picker(
            ids.eventFilter, copy.filterLabels["event"] ?? "", state.filter.event.rawValue,
            CiPage.KindFilter.allCases.map { option(copy.events[$0.rawValue] ?? $0.rawValue, $0.rawValue) }, Events.event
        ))
        return node(ids.runsFilters, "Toolbar", children: children)
    }

    // MARK: - The page

    /// THE CI page (and the repo page's Runs tab, `state.repositoryId`): the
    /// pickers over the runs. #EXP-2453: what the tree reads comes from ONE
    /// core call, `index`'s (the screen's, holding the rows across
    /// recomputes) or a one-shot.
    public static func ciRunsTree(_ input: CiPage.Input, state: State, index: CiPage.Index? = nil) -> CardJSON {
        ciRunsTree(state: state, snapshot: snapshot(input, state: state, index: index))
    }

    /// The tree over a snapshot the host already has.
    public static func ciRunsTree(state: State, snapshot snap: CiPage.RunsSnapshot) -> CardJSON {
        let ids = CiPage.TestIds.self
        var narrowed = state.filter
        // The repo page's repository is no pick of the viewer's.
        if state.repositoryId != nil { narrowed.repositoryId = nil }
        let list = snap.rows.isEmpty
            ? node(ids.runsList, "EmptyState", props: [
                "icon": .string("nav-ci"),
                "title": .string(narrowed.narrowed ? CiPage.Copy.Runs.filtered : CiPage.Copy.Runs.empty),
                "size": .string("list"),
            ])
            : node(ids.runsList, "List", props: ["divided": .bool(true)], children: snap.rows.map { runsRow($0, phone: state.phone) })
        return node(ids.page, "Stack", props: [
            "direction": .string("vertical"), "gap": .string("md"), "align": .string("stretch"),
        ], children: [filters(snap, state), list])
    }

    /// What `state` reads (`index` = the screen's, else a one-shot).
    public static func snapshot(_ input: CiPage.Input, state: State, index: CiPage.Index? = nil) -> CiPage.RunsSnapshot {
        index?.runs(input, filter: state.filter, repositoryId: state.repositoryId)
            ?? CiPage.runsSnapshot(input, filter: state.filter, repositoryId: state.repositoryId)
    }

    /// A picker's next state (each carries the control's `value`; `all` = no
    /// filter); nil = not a picker event. A new repository drops the branch
    /// (its options are that repository's).
    public static func stateAfter(_ state: State, event: String, payload: [String: CardJSON]?) -> State? {
        guard case let .string(value)? = payload?["value"] else { return nil }
        let picked = value == "all" || value.isEmpty ? nil : value
        var next = state
        switch event {
        case Events.status:
            guard let status = CiPage.RunsStatus(rawValue: value) else { return nil }
            next.filter.status = status
        case Events.repository:
            if picked != state.filter.repositoryId { next.filter.branch = nil }
            next.filter.repositoryId = picked
        case Events.branch:
            next.filter.branch = picked
        case Events.event:
            guard let kind = CiPage.KindFilter(rawValue: value) else { return nil }
            next.filter.event = kind
        default:
            return nil
        }
        return next
    }
}
