import ExpCore
import ExpUI
import GRDB
import SwiftUI

// #EXP-2172 (fixtures/ci-page.json, view `ci`): THE CI page, a root
// destination across every member team (the phones' More › CI, the iPad
// sidebar's CI row), as the genUI tree web builds (`CiPageView.ciRunsTree`,
// phone: true) painted by the core catalog. Everything is synced.
// #EXP-2665 ("just like in github"): ONE runs list under Status /
// Repository / Branch / Event pickers; a row opens the run page. The iPad
// (regular width) draws the wide tree (`duration · age` trailing).

/// The route's screen: the synced rows and the pickers.
struct CiPageScreen: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.horizontalSizeClass) private var sizeClass

    @State private var input: CiPage.Input?
    @State private var state = CiPageView.State(phone: true)
    @State private var now = Date()
    /// #EXP-2453: the rows the domain core holds across recomputes.
    @State private var index = CiPage.Index()

    private var running: Bool { input?.runs.contains { $0.state == "pending" } ?? false }

    var body: some View {
        ZStack {
            AppBackground()
            if let input {
                CiEvents { onEvent in
                    CiPagePage(input: CiPage.withClock(input, now), state: drawn, index: index, onState: { state = $0 }, onEvent: onEvent)
                }
            } else {
                SkeletonRows(rows: 4)
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
        }
        .pageHeader(CiPage.Copy.title, pushed: true)
        .task { input = await CiPage.observeRows(deps: deps, accountId: accountId) { input = $0 } }
        .task(id: running) {
            // Running durations tick each second, the rest each minute.
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(running ? 1 : 60))
                now = Date()
            }
        }
    }

    private var drawn: CiPageView.State {
        var next = state
        next.phone = sizeClass != .regular
        return next
    }
}

extension CiPage {
    /// The input at the viewer's clock (`now`, the UTC offset).
    static func withClock(_ input: Input, _ now: Date) -> Input {
        var next = input
        next.utcOffsetMinutes = TimeZone.current.secondsFromGMT(for: now) / 60
        let iso = ISO8601DateFormatter()
        iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        next.now = iso.string(from: now)
        return next
    }

    /// The synced rows (`fetchRows`: runs, jobs, PRs, repositories, the
    /// merge queue's batches) as they change; an unreadable store = an empty page.
    @MainActor
    static func observeRows(deps: AppDependencies, accountId: String, onChange: (Input) -> Void) async -> Input? {
        let viewer = deps.auth.userId ?? ""
        let empty = Input(runs: [], jobs: [], repos: [], pullRequests: [], sessions: [], runners: [], viewerId: viewer, now: "")
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return empty }
        let values = ValueObservation.tracking { db in try fetchRows(db, viewerId: viewer) }
        var last: Input?
        do {
            for try await next in values.values(in: pool) {
                last = next
                onChange(next)
            }
        } catch {
            return last ?? empty
        }
        return last
    }
}

/// What the CI trees' presses do, on the CI page and the repo page's Runs
/// tab alike (web `ci-page.tsx` / `repo-ci.tsx`): #EXP-2665 a run opens its
/// run page (the pickers are the page's own state).
struct CiEvents<Content: View>: View {
    @ViewBuilder let content: (_ onEvent: @escaping (String, [String: CardJSON]?, [String: CardJSON]?) -> Void) -> Content

    @Environment(\.accountId) private var accountId
    @Environment(\.pushRoute) private var pushRoute

    var body: some View {
        content(handle)
    }

    private func handle(_ name: String, _ context: [String: CardJSON]?, _ payload: [String: CardJSON]?) {
        guard name == CiPageView.Events.openRun, case let .string(run)? = context?["run"], !run.isEmpty else { return }
        pushRoute(.ciRun(accountId: accountId, runId: run))
    }
}

/// The stateless page (also the `ci` specimen). `onEvent` = every press
/// that is not a picker change (`CiEvents`).
struct CiPagePage: View {
    let input: CiPage.Input
    let state: CiPageView.State
    /// #EXP-2453: the screen's (nil = a one-shot read, the specimen).
    var index: CiPage.Index?
    var onState: (CiPageView.State) -> Void = { _ in }
    var onEvent: (String, [String: CardJSON]?, [String: CardJSON]?) -> Void = { _, _, _ in }

    var body: some View {
        ScrollView {
            CiRunsSurface(surfaceId: "ci-page", input: input, state: state, index: index, onState: onState, onEvent: onEvent)
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .padding(.bottom, 24)
        }
        .accessibilityIdentifier(CiPage.TestIds.page)
    }
}

/// #EXP-2665: THE runs tree (`CiPageView.ciRunsTree`) over ONE core read,
/// its pickers' changes as the next state; the host scrolls.
struct CiRunsSurface: View {
    let surfaceId: String
    let input: CiPage.Input
    let state: CiPageView.State
    var index: CiPage.Index?
    var onState: (CiPageView.State) -> Void = { _ in }
    var onEvent: (String, [String: CardJSON]?, [String: CardJSON]?) -> Void = { _, _, _ in }

    var body: some View {
        CiSurface(surfaceId: surfaceId, tree: CiPageView.ciRunsTree(input, state: state, index: index)) { name, context, payload in
            if let next = CiPageView.stateAfter(state, event: name, payload: payload) {
                if next != state { onState(next) }
                return
            }
            onEvent(name, context, payload)
        }
    }
}

/// #EXP-2665 (ci-page-view.json `runsCases` with a `repositoryId`): THE repo
/// page's Runs tab = the CI page's runs list of ONE repository (no
/// Repository picker). Stateless (also the `repo-runs` specimen); the host
/// scrolls.
struct RepoRunsView: View {
    let input: CiPage.Input
    let repositoryId: String
    var filter: CiPage.RunsFilter = .all
    var phone = true
    /// #EXP-2453: the host's (nil = a one-shot read, the specimen).
    var index: CiPage.Index?
    var onFilter: (CiPage.RunsFilter) -> Void = { _ in }
    var onEvent: (String, [String: CardJSON]?, [String: CardJSON]?) -> Void = { _, _, _ in }

    var body: some View {
        CiRunsSurface(
            surfaceId: "repo-runs", input: input,
            state: CiPageView.State(filter: filter, phone: phone, repositoryId: repositoryId), index: index,
            onState: { onFilter($0.filter) }, onEvent: onEvent
        )
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(RepoCi.TestIds.runs)
    }
}

/// The Runs tab over the synced CI rows (the CI page's `fetchRows`), the
/// clock ticking each second while one of this repository's runs runs.
struct RepoRunsLive: View {
    let repositoryId: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var input: CiPage.Input?
    @State private var filter = CiPage.RunsFilter.all
    @State private var now = Date()
    @State private var index = CiPage.Index()

    private var running: Bool {
        input?.runs.contains { $0.repositoryId == repositoryId && $0.state == "pending" } ?? false
    }

    var body: some View {
        Group {
            if let input {
                CiEvents { onEvent in
                    RepoRunsView(
                        input: CiPage.withClock(input, now), repositoryId: repositoryId, filter: filter,
                        phone: sizeClass != .regular, index: index, onFilter: { filter = $0 }, onEvent: onEvent
                    )
                }
            } else {
                SkeletonRows(rowHeight: 52)
            }
        }
        .task(id: "\(accountId)/\(repositoryId)") { input = await CiPage.observeRows(deps: deps, accountId: accountId) { input = $0 } }
        .task(id: running) {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(running ? 1 : 60))
                now = Date()
            }
        }
    }
}
