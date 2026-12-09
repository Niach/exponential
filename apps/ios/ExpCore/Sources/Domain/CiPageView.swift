import Foundation

/// #EXP-2172 (fixtures/ci-page.json, pinned by fixtures/ci-page-view.json):
/// THE CI page as ONE genUI tree, painted by `ExponentialSurface` like web's
/// `<ExponentialSurface>`. A line-for-line port of web
/// `apps/web/src/lib/ci-page-view.ts`: the same node ids, props and child
/// order (`CiPageTests` replays the fixture). #EXP-2247: three tabs:
/// OVERVIEW (Needs you, Running now, one filter bar, the finished runs by
/// day), MERGE QUEUE (a Section per busy repository, the quiet ones folded),
/// RUNNERS. #EXP-2580: the Merge queue's Flaky checks Section. Every rule comes from `CiPage`; this only lays the page out. The
/// platform adds its own chrome and the tab switcher.
public enum CiPageView {
    /// Events the page's tree fires. Context keys: `run`, `job`, `pr`,
    /// `device`, `url`; the pickers, tabs and menus carry the control's own
    /// `value`.
    public enum Events {
        public static let tab = "ci-tab"
        /// #EXP-2247: the Kind picker (`value` = all | pull_request | train |
        /// release | branch).
        public static let kind = "ci-filter-kind"
        public static let status = "ci-filter-status"
        public static let repository = "ci-filter-repo"
        public static let source = "ci-filter-source"
        public static let openRun = "ci-open-run"
        public static let openJob = "ci-open-job"
        public static let openUrl = "ci-open-url"
        public static let openPr = "ci-open-pr"
        public static let openRunner = "ci-open-runner"
        public static let runners = "ci-open-runners"
        /// The Up next ⋯ menu: `value` = merge-now | hold, context `pr`.
        public static let queueMenu = "ci-queue-menu"
        public static let resume = "ci-resume"
    }

    public struct State: Equatable, Sendable {
        public var tab: CiPage.Tab
        public var filter: CiPage.RunFilter
        /// #EXP-2247: the overview's Kind picker.
        public var kind: CiPage.KindFilter
        public var phone: Bool

        public init(tab: CiPage.Tab = .overview, filter: CiPage.RunFilter = .all, kind: CiPage.KindFilter = .all, phone: Bool) {
            self.tab = tab
            self.filter = filter
            self.kind = kind
            self.phone = phone
        }
    }

    /// The repo page's Runs tab's own switch (#EXP-2247): Overview · Merge
    /// queue.
    public static let repoTabs: [CiPage.Tab] = [.overview, .train]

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

    private static func vstack(_ id: String, _ children: [CardJSON], gap: String = "md") -> CardJSON {
        node(id, "Stack", props: ["direction": .string("vertical"), "gap": .string(gap), "align": .string("stretch")], children: children)
    }

    private static func hstack(_ id: String, _ children: [CardJSON]) -> CardJSON {
        node(id, "Stack", props: ["direction": .string("horizontal"), "gap": .string("sm"), "align": .string("center")], children: children)
    }

    private static func call(_ name: String, _ args: [String: CardJSON]) -> CardJSON {
        .object(["@call": .string(name), "args": .object(args)])
    }

    private static func relative(_ value: String) -> CardJSON {
        call("formatRelativeTime", ["value": .string(value)])
    }

    private static func option(_ label: String, _ value: String) -> CardJSON {
        .object(["label": .string(label), "value": .string(value)])
    }

    private static func glyph(_ id: String, _ name: String, _ tone: String) -> CardJSON {
        node(id, "Icon", props: ["name": .string(name), "tone": .string(tone), "size": .string("sm")])
    }

    private static func avatar(_ id: String, _ user: CiPage.User) -> CardJSON {
        var props: [String: CardJSON] = ["name": .string(user.name), "seed": .string(user.id), "size": .string("sm")]
        if let image = user.image, !image.isEmpty { props["src"] = .string(image) }
        return node(id, "Avatar", props: props)
    }

    private static func openRun(_ run: String) -> On { ("press", Events.openRun, ["run": .string(run)]) }
    private static func openPr(_ pr: String) -> On { ("press", Events.openPr, ["pr": .string(pr)]) }

    /// The filter bar (#EXP-2169 "one look"): ONE Toolbar of `Select{button}`
    /// pickers. #EXP-2247: Kind (copy.kindFilters), status (Any status,
    /// Failed, Mine: the live runs are Running now) and, wide, repository;
    /// wide adds the runner Chip at its end.
    private static func filters(_ snap: CiPage.Snapshot, _ state: State) -> CardJSON {
        let ids = CiPage.TestIds.self
        let copy = CiPage.Copy.self
        func picker(_ id: String, _ label: String, _ value: String, _ options: [CardJSON], _ event: String) -> CardJSON {
            node(id, "Select", props: [
                "name": .string(id),
                "label": .string(label),
                "triggerVariant": .string("button"),
                "value": .string(value),
                "options": .array(options),
            ], on: ("change", event, nil))
        }
        let kind = picker(
            ids.kindFilter, copy.filterLabels["kind"] ?? "", state.kind.rawValue,
            CiPage.KindFilter.allCases.map { option(copy.kindFilters[$0.rawValue] ?? $0.rawValue, $0.rawValue) }, Events.kind
        )
        let status = picker(
            ids.statusFilter, copy.filterLabels["status"] ?? "", state.filter.status.rawValue,
            [CiPage.Filter.all, .failed, .mine].map { option(copy.filters[$0.rawValue] ?? $0.rawValue, $0.rawValue) }, Events.status
        )
        let repository = picker(
            ids.repoFilter, copy.filterLabels["repository"] ?? "", state.filter.repositoryId ?? "all",
            snap.repoOptions.map { option($0.label, $0.value) }, Events.repository
        )
        let chip = state.phone ? nil : snap.runnerChip
        let runners = chip.map { chip in
            node(ids.runnerChip, "Chip", props: [
                "label": .string(chip.label),
                "dot": .string(chip.online ? "$color.success" : "$color.mutedForeground"),
                "pressable": .bool(true),
            ], on: ("press", Events.runners, nil))
        }
        return node(ids.filters, "Toolbar", children: state.phone ? [kind, status] : [kind, status, repository], slots: runners.map { ["trailing": $0] })
    }

    /// #EXP-2247: one finished run's row: title, `#n · repo · kind ·
    /// workflow` and, wide, `duration · age` trailing; phones fold the
    /// duration into the subtitle and draw no trailing text.
    private static func runRow(_ row: CiPage.RunListRow, phone: Bool) -> CardJSON {
        let id = "\(CiPage.TestIds.runRow).\(row.id)"
        let leading = glyph("\(id).glyph", row.glyph.rawValue, row.tone)
        if phone {
            return node(id, "Row", props: [
                "title": .string(row.title), "subtitle": .string(row.phoneSubtitle), "pressable": .bool(true),
            ], slots: ["leading": leading], on: openRun(row.id))
        }
        let age = relative(row.at)
        let meta = row.duration.map {
            call("fill", ["template": .string("{duration} · {age}"), "params": .object(["duration": .string($0), "age": age])])
        } ?? call("fill", ["template": .string("{queued} · {age}"), "params": .object(["queued": .string(CiPage.Copy.waitingForRunner), "age": age])])
        return node(id, "Row", props: [
            "title": .string(row.title), "subtitle": .string(row.subtitle), "pressable": .bool(true),
        ], slots: [
            "leading": leading,
            "trailing": node("\(id).meta", "Text", props: ["text": meta, "variant": .string("muted")]),
        ], on: openRun(row.id))
    }

    /// The finished runs as day Sections, or the EmptyState.
    private static func runSections(
        _ id: String, _ snap: CiPage.Snapshot, phone: Bool, empty: String
    ) -> CardJSON {
        let groups = snap.runGroups
        if groups.isEmpty {
            return node(id, "EmptyState", props: ["icon": .string("nav-ci"), "title": .string(empty), "size": .string("list")])
        }
        return vstack(id, groups.map { group in
            node("\(id).\(group.id)", "Section", props: [
                "title": .string(group.title), "count": .number(Double(group.rows.count)),
            ], children: group.rows.map { runRow($0, phone: phone) })
        })
    }

    private static func filtered(_ state: State) -> Bool {
        state.filter.status != .all || state.filter.repositoryId != nil || state.kind != .all
    }

    /// A row's action button: Open log (our job, else the forge's page) or
    /// Resume; phones draw Open log as its icon alone.
    private static func actionButton(
        _ id: String, _ action: CiPage.QueueAction?, runId: String?, jobId: String?, url: String?, pullRequestId: String?, phone: Bool
    ) -> CardJSON? {
        let copy = CiPage.Copy.Queue.self
        switch action {
        case .openLog:
            let press: On = jobId.map { job in
                ("press", Events.openJob, ["run": runId.map(CardJSON.string) ?? .null, "job": .string(job)])
            } ?? ("press", Events.openUrl, ["url": url.map(CardJSON.string) ?? .null])
            return node("\(id).log", "Button", props: [
                "label": .string(copy.openLog), "icon": .string("file-text"), "variant": .string("outline"),
                "size": .string(phone ? "icon-xs" : "sm"),
            ], on: press)
        case .resume:
            return node("\(id).resume", "Button", props: [
                "label": .string(copy.resume), "variant": .string("outline"), "size": .string("sm"),
            ], on: ("press", Events.resume, ["pr": pullRequestId.map(CardJSON.string) ?? .null]))
        case nil:
            return nil
        }
    }

    // MARK: - Overview

    /// A Needs you row: glyph, title, `#n · repo · what`, its one action; a
    /// press opens the run, else the PR.
    private static func needsRow(_ row: CiPage.NeedsRow, phone: Bool) -> CardJSON {
        let id = "\(CiPage.TestIds.needsRow).\(row.id)"
        var slots: [String: CardJSON] = ["leading": glyph("\(id).glyph", row.glyph, row.tone)]
        if let action = actionButton(id, row.action, runId: row.runId, jobId: row.jobId, url: row.url, pullRequestId: row.pullRequestId, phone: phone) {
            slots["trailing"] = action
        }
        return node(id, "Row", props: [
            "title": .string(row.title), "subtitle": .string(phone ? row.phoneSubtitle : row.subtitle), "pressable": .bool(true),
        ], slots: slots, on: row.runId.map(openRun) ?? openPr(row.pullRequestId ?? ""))
    }

    private static func ring(_ id: String, _ progress: Int?) -> CardJSON? {
        progress.map { node(id, "Ring", props: ["value": .number(Double($0) / 100), "size": .string("sm"), "tone": .string("info")]) }
    }

    /// A Running now row: a merge queue batch (wide: its progress Ring and
    /// the ETA) or a live run (wide: its duration).
    private static func liveRow(_ row: CiPage.LiveRow, phone: Bool) -> CardJSON {
        let id = "\(CiPage.TestIds.liveRow).\(row.id)"
        let ring = ring("\(id).ring", row.progress)
        let text = node("\(id).meta", "Text", props: ["text": .string(row.meta), "variant": .string("muted")])
        let trailing: CardJSON? = phone ? ring : ring.map { hstack("\(id).trailing", [$0, text]) } ?? text
        var slots: [String: CardJSON] = ["leading": glyph("\(id).glyph", row.glyph.rawValue, row.tone)]
        if let trailing { slots["trailing"] = trailing }
        return node(id, "Row", props: [
            "title": .string(row.title), "subtitle": .string(phone ? row.phoneSubtitle : row.subtitle), "pressable": .bool(true),
        ], slots: slots, on: row.runId.map(openRun))
    }

    /// The repository a Needs you row belongs to (its PR's, else its run's).
    private static func needsRepo(_ input: CiPage.Input, _ row: CiPage.NeedsRow) -> String? {
        if let pr = row.pullRequestId { return input.pullRequests.first { $0.id == pr }?.repositoryId }
        return input.runs.first { $0.id == row.runId }?.repositoryId
    }

    /// Needs you (danger tint) and Running now, each only when it has rows.
    private static func nowSections(_ input: CiPage.Input, _ snap: CiPage.Snapshot, repositoryId: String?, phone: Bool) -> [CardJSON] {
        let ids = CiPage.TestIds.self
        let needs = snap.needsYou.filter { repositoryId == nil || needsRepo(input, $0) == repositoryId }
        let live = snap.runningNow
        var out: [CardJSON] = []
        if !needs.isEmpty {
            out.append(node(ids.needs, "Section", props: [
                "title": .string(CiPage.Copy.needsYou), "count": .number(Double(needs.count)), "tint": .string("danger"),
            ], children: needs.map { needsRow($0, phone: phone) }))
        }
        if !live.isEmpty {
            out.append(node(ids.running, "Section", props: [
                "title": .string(CiPage.Copy.runningNow), "count": .number(Double(live.count)),
            ], children: live.map { liveRow($0, phone: phone) }))
        }
        return out
    }

    /// THE OVERVIEW: Needs you, Running now, the filter bar, the finished
    /// runs by day (the filters apply to these only).
    private static func overviewPanel(_ input: CiPage.Input, _ snap: CiPage.Snapshot, _ state: State) -> CardJSON {
        let copy = CiPage.Copy.self
        return vstack(CiPage.TestIds.overview, nowSections(input, snap, repositoryId: nil, phone: state.phone) + [
            filters(snap, state),
            runSections(
                CiPage.TestIds.runs, snap, phone: state.phone,
                empty: filtered(state) ? copy.Empty.filtered : copy.Empty.runs
            ),
        ], gap: "lg")
    }

    // MARK: - Merge queue

    /// #EXP-2247: the batch testing now, ONE foldable Row (no Card): glyph,
    /// title, `base @ sha …` (phones: the ETA, else the elapsed time), wide
    /// trailing the progress Ring, the ETA (else elapsed) and Open run; its
    /// PRs fold under it (compact rows, a press opens the PR).
    private static func nowRow(_ now: CiPage.QueueNow, _ id: String, phone: Bool) -> CardJSON {
        let copy = CiPage.Copy.Queue.self
        let glyphName = now.status == .failed ? "ci-failed" : now.status == .queued ? "ci-queued" : "ci-running"
        let tone = now.status == .failed ? "danger" : now.status == .queued ? "neutral" : "info"
        var trailing: [CardJSON] = []
        if let ring = ring("\(id).ring", now.progress) { trailing.append(ring) }
        if !phone {
            trailing.append(node("\(id).meta", "Text", props: ["text": .string(now.eta ?? now.elapsed), "variant": .string("muted")]))
            if let runId = now.runId {
                trailing.append(node("\(id).open", "Button", props: [
                    "label": .string(copy.openRun), "icon": .string("external-link"), "variant": .string("ghost"), "size": .string("sm"),
                ], on: openRun(runId)))
            }
        }
        var slots: [String: CardJSON] = ["leading": glyph("\(id).glyph", glyphName, tone)]
        if !trailing.isEmpty { slots["trailing"] = trailing.count == 1 ? trailing[0] : hstack("\(id).trailing", trailing) }
        return node(id, "Row", props: [
            "title": .string(now.title), "subtitle": .string(phone ? (now.eta ?? now.elapsed) : now.subtitle),
            "pressable": .bool(true), "open": .bool(false),
        ], children: now.members.map { m in
            node("\(id).member.\(m.pullRequestId)", "Row", props: [
                "title": .string(m.title), "subtitle": .string(m.identifier), "density": .string("compact"), "pressable": .bool(true),
            ], on: openPr(m.pullRequestId))
        }, slots: slots, on: now.runId.map(openRun))
    }

    private static func queueRow(_ row: CiPage.QueueRow, _ id: String, phone: Bool) -> CardJSON {
        let copy = CiPage.Copy.Queue.self
        var trailing: [CardJSON] = []
        if let at = row.at, !phone { trailing.append(node("\(id).at", "Text", props: ["text": relative(at), "variant": .string("muted")])) }
        if let action = actionButton(id, row.action, runId: row.runId, jobId: row.jobId, url: row.url, pullRequestId: row.pullRequestId, phone: phone) {
            trailing.append(action)
        }
        if row.menu {
            trailing.append(node("\(id).menu", "Menu", props: [
                "label": .string(copy.more),
                "items": .array([option(copy.menu["mergeNow"]!, "merge-now"), option(copy.menu["hold"]!, "hold")]),
            ], children: [
                node("\(id).menu.button", "Button", props: [
                    "icon": .string("ellipsis"), "variant": .string("ghost"), "size": .string("icon-xs"), "label": .string(copy.more),
                ]),
            ], on: ("select", Events.queueMenu, ["pr": .string(row.pullRequestId)])))
        }
        var slots: [String: CardJSON] = ["leading": glyph("\(id).glyph", row.glyph, row.tone)]
        if !trailing.isEmpty { slots["trailing"] = trailing.count == 1 ? trailing[0] : hstack("\(id).trailing", trailing) }
        return node(id, "Row", props: [
            "title": .string(row.title), "subtitle": .string(row.subtitle), "pressable": .bool(true),
        ], slots: slots, on: openPr(row.pullRequestId))
    }

    private enum Fold { case no, open, closed }

    private static func queueSection(_ id: String, _ title: String, _ rows: [CiPage.QueueRow], phone: Bool, fold: Fold = .no) -> CardJSON? {
        guard !rows.isEmpty else { return nil }
        var props: [String: CardJSON] = ["title": .string(title), "count": .number(Double(rows.count))]
        if fold != .no {
            props["collapsible"] = .bool(true)
            props["open"] = .bool(fold == .open && rows.count <= 5)
        }
        return node(id, "Section", props: props, children: rows.map { queueRow($0, "\(CiPage.TestIds.queueRow).\($0.id)", phone: phone) })
    }

    /// One busy repository: its Section (title = the repository, caption)
    /// over the batch testing now and Up next; then Not ready yet (folded
    /// past 5), Sent back and Landed (folded). The repo page draws no
    /// repository Section title.
    private static func queueRepo(_ repo: CiPage.QueueRepo, phone: Bool, header: Bool) -> CardJSON {
        let copy = CiPage.Copy.Queue.self
        let ids = CiPage.TestIds.self
        let id = "\(ids.queueRepo).\(repo.repositoryId)"
        let head = repo.testing.map { nowRow($0, "\(ids.queueNow).\($0.trainId)", phone: phone) }
            + repo.upNext.map { queueRow($0, "\(ids.queueRow).\($0.id)", phone: phone) }
        var children: [CardJSON] = []
        if header || !head.isEmpty {
            children.append(node("\(id).head", "Section", props: [
                "title": .string(header ? repo.title : copy.upNext), "caption": .string(phone ? repo.phoneCaption : repo.caption),
            ], children: head))
        }
        children += [
            queueSection("\(id).waiting", copy.notReady, repo.waiting, phone: phone, fold: .open),
            queueSection("\(id).sent", copy.sentBack, repo.sentBack, phone: phone),
            queueSection("\(id).landed", copy.landed, repo.landed, phone: phone, fold: .closed),
        ].compactMap { $0 }
        return vstack(id, children, gap: "md")
    }

    /// The quiet repositories (nothing testing, up next, not ready or sent
    /// back): ONE Section, a foldable Row each (`Nothing queued · n landed
    /// today`), its Landed rows under it.
    private static func quietSection(_ repos: [CiPage.QueueRepo], phone: Bool) -> CardJSON? {
        guard !repos.isEmpty else { return nil }
        let ids = CiPage.TestIds.self
        return node(ids.queueQuiet, "Section", props: [
            "title": .string(CiPage.Copy.Queue.quietTitle), "count": .number(Double(repos.count)),
        ], children: repos.map { repo in
            let id = "\(ids.queueQuiet).\(repo.repositoryId)"
            var props: [String: CardJSON] = ["title": .string(repo.title), "subtitle": .string(repo.quietCaption)]
            if !repo.landed.isEmpty { props["open"] = .bool(false) }
            return node(id, "Row", props: props, children: repo.landed.isEmpty ? nil : repo.landed.map { queueRow($0, "\(id).\($0.id)", phone: phone) })
        })
    }

    /// #EXP-2580 (ci-page.json FLAKY CHECKS): the flake registry under the
    /// queue, compact rows (check, repository, last seen, the count's
    /// Badge); none = no Section.
    private static func flakesSection(_ input: CiPage.Input, repositoryId: String?) -> CardJSON? {
        let ids = CiPage.TestIds.self
        let rows = CiPage.flakeRows(input, repositoryId: repositoryId)
        guard !rows.isEmpty else { return nil }
        return node(ids.queueFlakes, "Section", props: [
            "title": .string(CiPage.Copy.Flakes.title), "count": .number(Double(rows.count)),
        ], children: rows.map { row in
            let id = "\(ids.flakeRow).\(row.id)"
            var props: [String: CardJSON] = ["title": .string(row.title), "meta": relative(row.lastSeenAt), "density": .string("compact")]
            if let repo = row.repo, !repo.isEmpty { props["subtitle"] = .string(repo) }
            return node(id, "Row", props: props, slots: [
                "trailing": node("\(id).count", "Badge", props: ["text": .string(row.badge), "variant": .string("outline")]),
            ])
        })
    }

    private static func queuePanel(_ input: CiPage.Input, _ snap: CiPage.Snapshot, phone: Bool, repositoryId: String?) -> CardJSON {
        let ids = CiPage.TestIds.self
        let flakes = flakesSection(input, repositoryId: repositoryId)
        let withFlakes = { (panel: CardJSON) -> CardJSON in flakes.map { vstack("\(ids.queue).flaky", [panel, $0], gap: "xl") } ?? panel }
        let repos = snap.queue.filter { repositoryId == nil || $0.repositoryId == repositoryId }
        if repos.isEmpty {
            return withFlakes(node(ids.queue, "EmptyState", props: [
                "icon": .string("pr-batch"), "title": .string(CiPage.Copy.Empty.train), "size": .string("list"),
            ]))
        }
        if repositoryId != nil { return withFlakes(vstack(ids.queue, repos.map { queueRepo($0, phone: phone, header: false) }, gap: "xl")) }
        let quiet = quietSection(repos.filter(\.quiet), phone: phone)
        return withFlakes(vstack(
            ids.queue, repos.filter { !$0.quiet }.map { queueRepo($0, phone: phone, header: true) } + [quiet].compactMap { $0 }, gap: "xl"
        ))
    }

    // MARK: - Runners

    private static func runnersPanel(_ snap: CiPage.Snapshot) -> CardJSON {
        let ids = CiPage.TestIds.self
        let copy = CiPage.Copy.Runners.self
        let rows = snap.runnerRows
        if rows.isEmpty {
            return node(ids.runners, "EmptyState", props: [
                "icon": .string("server"), "title": .string(CiPage.Copy.Empty.runners), "size": .string("list"),
            ])
        }
        return node(ids.runners, "Section", props: [:], children: rows.map { row in
            var props: [String: CardJSON] = [
                "icon": .string("server"), "title": .string(row.title), "subtitle": .string(row.subtitle), "pressable": .bool(true),
            ]
            if let busy = row.busy, !busy.isEmpty {
                props["meta"] = .string(busy)
            } else if let since = row.offlineSince, !since.isEmpty {
                props["meta"] = call("fill", ["template": .string(copy.offlineSince), "params": .object(["time": relative(since)])])
            }
            let slots: [String: CardJSON]? = row.queue.map {
                ["trailing": node("\(ids.runnerRow).\(row.id).queue", "Badge", props: ["text": .string($0), "variant": .string("outline")])]
            }
            return node("\(ids.runnerRow).\(row.id)", "Row", props: props, slots: slots, on: ("press", Events.openRunner, ["device": .string(row.id)]))
        })
    }

    // MARK: - The page

    /// The CI page's body (ci-page.json LAYOUT): the CURRENT tab's panel.
    /// The tab switcher is the platform's own segmented control (labels
    /// copy.tabs, phones copy.phoneTabs; counts from `CiPage.tabCounts`),
    /// drawn by the host above this tree.
    /// #EXP-2453: what the tree reads comes from ONE core call, `index`'s
    /// (the screen's, holding the rows across recomputes) or a one-shot.
    public static func ciPageTree(_ input: CiPage.Input, state: State, index: CiPage.Index? = nil) -> CardJSON {
        ciPageTree(input, state: state, snapshot: snapshot(input, state: state, index: index))
    }

    /// The tree over a snapshot the host already has (it reads the tab counts too).
    public static func ciPageTree(_ input: CiPage.Input, state: State, snapshot snap: CiPage.Snapshot) -> CardJSON {
        switch state.tab {
        case .overview: overviewPanel(input, snap, state)
        case .train: queuePanel(input, snap, phone: state.phone, repositoryId: nil)
        case .runners: runnersPanel(snap)
        }
    }

    /// What `state`'s tab reads (`index` = the screen's, else a one-shot).
    public static func snapshot(_ input: CiPage.Input, state: State, index: CiPage.Index? = nil) -> CiPage.Snapshot {
        let kinds = state.kind.kinds
        return index?.snapshot(input, tab: state.tab, filter: state.filter, kinds: kinds)
            ?? CiPage.snapshot(input, tab: state.tab, filter: state.filter, kinds: kinds)
    }

    /// THE REPO PAGE'S RUNS TAB (#EXP-2247): a `Segmented` of Overview ·
    /// Merge queue (copy.tabs, phones copy.phoneTabs; `ci-tab` carries the
    /// value), then that panel for ONE repository: its Needs you, Running now
    /// and finished runs (no filter bar), or its merge queue (no repository
    /// title).
    public static func ciRepoRunsTree(
        _ input: CiPage.Input, repositoryId: String, tab: CiPage.Tab, phone: Bool, index: CiPage.Index? = nil
    ) -> CardJSON {
        let ids = CiPage.TestIds.self
        let copy = CiPage.Copy.self
        let labels = phone ? copy.phoneTabs : copy.tabs
        let filter = CiPage.RunFilter(status: .all, repositoryId: repositoryId, source: nil)
        let kinds = CiPage.KindFilter.all.kinds
        let snap = index?.snapshot(input, tab: tab, filter: filter, kinds: kinds, repositoryId: repositoryId)
            ?? CiPage.snapshot(input, tab: tab, filter: filter, kinds: kinds, repositoryId: repositoryId)
        let panel: CardJSON = tab == .train
            ? queuePanel(input, snap, phone: phone, repositoryId: repositoryId)
            : vstack(ids.overview, nowSections(input, snap, repositoryId: repositoryId, phone: phone) + [
                runSections("\(ids.runs).history", snap, phone: phone, empty: copy.Empty.runs),
            ], gap: "lg")
        return vstack(ids.runs, [
            node(ids.tabs, "Segmented", props: [
                "value": .string(tab == .train ? "train" : "overview"),
                "size": .string("sm"),
                "items": .array(repoTabs.map { option(labels[$0.rawValue] ?? $0.rawValue, $0.rawValue) }),
            ], on: ("change", Events.tab, nil)),
            panel,
        ])
    }

    /// A control event's next state (`ci-tab` and the filters carry the
    /// control's `value`; `all` = no filter; `ci-open-runners` = the Runners
    /// tab); nil = not a state event.
    public static func stateAfter(_ state: State, event: String, payload: [String: CardJSON]?) -> State? {
        var next = state
        if event == Events.runners {
            // The runner Chip opens the Runners tab.
            next.tab = .runners
            return next
        }
        guard case let .string(value)? = payload?["value"] else { return nil }
        switch event {
        case Events.tab:
            guard let tab = CiPage.Tab(rawValue: value) else { return nil }
            next.tab = tab
        case Events.kind:
            guard let kind = CiPage.KindFilter(rawValue: value) else { return nil }
            next.kind = kind
        case Events.status:
            guard let status = CiPage.Filter(rawValue: value) else { return nil }
            next.filter.status = status
        case Events.repository:
            next.filter.repositoryId = value == "all" || value.isEmpty ? nil : value
        default:
            return nil
        }
        return next
    }
}
