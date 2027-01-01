import ExpCore
import ExpUI
#if canImport(ExponentialUI)
import ExponentialUI
#endif
import Foundation
import GRDB

/// #EXP-1674: where a link resolved to; `MainNavigator.openLinkLanding` lands
/// it (switching account first).
struct LinkLanding: Equatable {
    enum Destination: Equatable {
        /// The screen the app lands on (no access).
        case home
        /// A bar destination's root.
        case tab(MainTab)
        /// A page pushed over the current stack, or `over` a tab's root.
        case push(AppRoute, over: MainTab?)
    }

    let accountId: String
    let destination: Destination
}

/// #EXP-1674: THE link opener (app-link.json): markdown links, app surfaces'
/// links and universal links all come through here. `AppLink.classify` names
/// the link, `AppLink.linkOpenOutcome` decides, and every in-app kind lands on
/// its native screen. A page the phone has no screen for = the in-app Safari
/// sheet, never UIApplication.open: the app is entitled for the link and would
/// re-open itself.
@MainActor
enum LinkOpener {
    // MARK: - Entries

    /// A read-only markdown render's link tap. `accountId` nil = the active
    /// account at tap time; `teamId` nil = its first team.
    static func surfaceHandler(
        accountId: String?, baseURL: URL?, teamId: String?, deps: AppDependencies
    ) -> MarkdownLinkHandler {
        return { url in
            let account = accountId ?? deps.auth.activeAccountId ?? ""
            let base = baseURL ?? deps.auth.instanceBaseURL(forAccountId: account)
            return LinkOpener.tapAction(
                url, origin: base?.absoluteString ?? "", accountId: account, teamId: teamId, deps: deps
            )
        }
    }

    /// What a tapped link runs; nil = keep the system's own open (`mailto:`).
    /// `teamId` = the surface's team (nil = the account's first team), for `~/`.
    static func tapAction(
        _ tapped: URL, origin: String, accountId: String, teamId: String?, deps: AppDependencies
    ) -> (() -> Void)? {
        let written = tapped.absoluteString
        guard written.hasPrefix("~") else {
            return action(written, team: nil, origin: origin, accountId: accountId, deps: deps)
        }
        // #PERF-5: `~/` names the team; its slug loads off main at tap time.
        return {
            Task { @MainActor in
                let team = await loadTeamSlug(teamId: teamId, accountId: accountId, deps: deps)
                action(written, team: team, origin: origin, accountId: accountId, deps: deps)?()
            }
        }
    }

    private static func action(
        _ written: String, team: String?, origin: String, accountId: String, deps: AppDependencies
    ) -> (() -> Void)? {
        // #EXP-2969: a browser can't open an encrypted file.
        if let file = SealedFileRef.of(written, baseURL: URL(string: origin)) {
            return { Task { await SealedFilePresenter.open(file.id, accountId: accountId, deps: deps) } }
        }
        let link = AppLink.classify(written, origin: origin, team: team)
        switch link {
        case .ignore:
            return {}
        case let .external(href):
            // A web source opens in the in-app Safari sheet, like Android's
            // Custom Tab; mailto keeps the system handler.
            guard let url = URL(string: href),
                  let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https"
            else { return nil }
            return { deps.deepLinkBus.openExternal(url) }
        default:
            break
        }
        // F37: a relative link means nothing without the account's instance.
        guard let url = absoluteURL(written, team: team, origin: origin) else { return {} }
        return {
            LinkOpener.open(link, url: url, accountIds: [accountId], waitsForSync: false, deps: deps)
        }
    }

    /// A universal link (EXP-92): under the signed-in account on its host that
    /// can open it, active account first. A foreign host = the Safari sheet.
    static func openWebLink(_ url: URL, deps: AppDependencies) {
        if case let .invite(token) = WebLinks.parse(url) {
            deps.deepLinkBus.navigateToInvite(token)
            return
        }
        let accountIds = accountsOnHost(of: url, deps: deps).map(\.id)
        guard !accountIds.isEmpty, let origin = ownOrigin(of: url) else {
            deps.deepLinkBus.openExternal(url)
            return
        }
        let link = AppLink.classify(url.absoluteString, origin: origin)
        switch link {
        case .external, .ignore:
            // Never swallow a link the user tapped.
            deps.deepLinkBus.openExternal(url)
        default:
            open(link, url: url, accountIds: accountIds, waitsForSync: true, deps: deps)
        }
    }

    /// #EXP-1674 (plan-card.json): a chat card's link, in-app and https only,
    /// with the card's team for `~/` (nil = the account's first team).
    static func openCardLink(_ url: String, origin: String, accountId: String, teamId: String?, deps: AppDependencies) {
        Task { @MainActor in
            let team = await loadTeamSlug(teamId: teamId, accountId: accountId, deps: deps)
            guard AppLink.cardLinkOpens(url, origin: origin, team: team), let tapped = URL(string: url) else { return }
            let written = tapped.absoluteString
            action(written, team: written.hasPrefix("~") ? team : nil, origin: origin, accountId: accountId, deps: deps)?()
        }
    }

    #if canImport(ExponentialUI)
    /// #EXP-1674: a host's `textLinks` for a `hostLinks` Text (the Row subtitle):
    /// #EXP-2742 THE tokenizer's tokens as plain links (`InlineRefs.textLinks`),
    /// a `#IDENT` that resolves on its short issue route under its OWN team
    /// (#EXP-2664), an unresolved one text. nil = no link. #PERF-5: memory
    /// only (a render asks); an unknown slug or ref loads off main and
    /// re-renders. #EXP-2079 (agent-settings.json `assistant.chatTeams`):
    /// `teamIds` = the chat's teams (more than one in the Assistant's chat
    /// alone): a ref resolves in them in order.
    static func issueTextLinks(
        _ text: String, accountId: String, teamId: String?, teamIds: [String] = [], deps: AppDependencies
    ) -> [TextLinkSegment]? {
        let team = teamSlug(teamId: teamId, accountId: accountId, deps: deps)
        let id = teamId ?? teamIds.first
        let origin = deps.auth.instanceBaseURL(forAccountId: accountId).flatMap { WebLinks.normalizedBase($0.absoluteString) } ?? ""
        let links = InlineRefs.textLinks(text, origin: origin, team: team) { identifier in
            guard let id else { return nil }
            let scope: IssueRefLookup.Scope = teamIds.count > 1 ? .teams(ids: teamIds) : .team(id: id)
            guard let chip = IssueRefChipCache.chip(identifier.uppercased(), scope: scope, db: deps.db, accountId: accountId) else { return nil }
            return chip.teamId == id ? team : teamSlug(teamId: chip.teamId, accountId: accountId, deps: deps)
        }
        return links?.map { TextLinkSegment(text: $0.text, href: $0.href) }
    }
    #endif

    /// The slug of `teamId`, else of the account's first team.
    /// #EXP-1674: `~/x`'s base in a surface's URL policy (`/t/<team>/`).
    static func linkBase(teamId: String?, accountId: String, deps: AppDependencies) -> String? {
        AppLink.expandTeamLink("~/", team: teamSlug(teamId: teamId, accountId: accountId, deps: deps))
    }

    /// #PERF-5: memory only, for a render (`linkBase`, `issueTextLinks`): a
    /// miss is nil and loads off main (`StoreMemoLoads` re-renders). A tap
    /// awaits `loadTeamSlug`.
    static func teamSlug(teamId: String?, accountId: String, deps: AppDependencies) -> String? {
        let db = deps.db
        return slugs.peek(SlugKey(accountId: accountId, teamId: teamId)) {
            await fetchTeamSlug(teamId, accountId: accountId, db: db)
        }
    }

    private struct SlugKey: Hashable, Sendable {
        let accountId: String
        let teamId: String?
    }

    /// Slugs barely change: a long TTL keeps renders off the store.
    private static let slugs = StoreMemo<SlugKey, String>(ttl: 60)

    static func loadTeamSlug(teamId: String?, accountId: String, deps: AppDependencies) async -> String? {
        await fetchTeamSlug(teamId, accountId: accountId, db: deps.db)
    }

    private nonisolated static func fetchTeamSlug(_ id: String?, accountId: String, db: DatabaseManager) async -> String? {
        guard let pool = try? db.pool(forAccountId: accountId) else { return nil }
        return (try? await pool.read { db -> String? in
            if let id, let slug = try String.fetchOne(
                db, sql: #"SELECT "slug" FROM "teams" WHERE "id" = ? LIMIT 1"#, arguments: [id]
            ) {
                return slug
            }
            return TeamGroups.ordered(try TeamEntity.fetchAll(db)).first?.slug
        }) ?? nil
    }

    // MARK: - Opening

    /// One account's answer for a link.
    private struct Resolution {
        let outcome: LinkOpenOutcome
        /// nil on `notFound` = no screen to show it on: the toast.
        var landing: LinkLanding?

        /// Which account's answer wins on a multi-account device.
        var rank: Int {
            switch outcome {
            case .open: 3
            case .browser: 2
            case .notFound: 1
            case .noAccess: 0
            }
        }
    }

    private struct Target {
        var found = true
        var webOnly = false
        var teamId: String
        var destination: LinkLanding.Destination?
    }

    /// `waitsForSync`: a cold launch's link may name what has not synced yet:
    /// one sync pass, then (a target with no not-found screen) a bounded poll
    /// before giving up; opening the link has just restarted the pipelines.
    /// #PERF-5: resolves off main (async reads), then lands.
    private static func open(
        _ link: AppLink, url: URL, accountIds: [String], waitsForSync: Bool, deps: AppDependencies
    ) {
        // waiting-cards.json DEEP LINKS: `?card=` names a card of the session.
        let card = URLComponents(url: url, resolvingAgainstBaseURL: false)?
            .queryItems?.first { $0.name == "card" }?.value.flatMap { $0.isEmpty ? nil : $0 }
        Task { @MainActor in
            let first = await bestResolution(link, card: card, accountIds: accountIds, deps: deps)
            let missed = first.outcome == .noAccess || (first.outcome == .notFound && first.landing == nil)
            guard waitsForSync, missed else {
                apply(first, url: url, deps: deps)
                return
            }
            await deps.syncManager.initialSync()
            var result = await bestResolution(link, card: card, accountIds: accountIds, deps: deps)
            if result.outcome == .notFound, result.landing == nil {
                for _ in 0..<8 {
                    try? await Task.sleep(for: .milliseconds(500))
                    result = await bestResolution(link, card: card, accountIds: accountIds, deps: deps)
                    if result.outcome != .notFound { break }
                }
            }
            apply(result, url: url, deps: deps)
        }
    }

    private static func apply(_ resolution: Resolution, url: URL, deps: AppDependencies) {
        let bus = deps.deepLinkBus
        switch resolution.outcome {
        case .open:
            if let landing = resolution.landing { bus.navigateToLink(landing) }
        case .browser:
            bus.openExternal(url)
        case .notFound:
            if let landing = resolution.landing {
                bus.navigateToLink(landing)
            } else {
                Toaster.shared.error(AppLink.noAccessCopy)
            }
        case .noAccess:
            Toaster.shared.error(AppLink.noAccessCopy)
            // Home where the viewer is: a refused link never switches account.
            bus.navigateToLink(LinkLanding(
                accountId: deps.auth.activeAccountId ?? "", destination: .home
            ))
        }
    }

    private static func bestResolution(
        _ link: AppLink, card: String? = nil, accountIds: [String], deps: AppDependencies
    ) async -> Resolution {
        var best: Resolution?
        for accountId in accountIds {
            let resolution = await resolve(link, card: card, accountId: accountId, deps: deps)
            if let current = best, current.rank >= resolution.rank { continue }
            best = resolution
        }
        return best ?? Resolution(outcome: .noAccess, landing: nil)
    }

    private static func resolve(_ link: AppLink, card: String?, accountId: String, deps: AppDependencies) async -> Resolution {
        // #EXP-2172 (ci-page.json): `/ci` = THE CI page, across every team.
        if case let .app(path) = link, CiPage.isPagePath(path) {
            let outcome = AppLink.linkOpenOutcome(member: true, found: true, webOnly: false)
            return Resolution(outcome: outcome, landing: LinkLanding(accountId: accountId, destination: .push(.ci(accountId: accountId), over: nil)))
        }
        // #EXP-2549 (settings-nav.json `dialog.links`): every settings URL
        // opens the settings layer on its page.
        if let path = settingsPath(link) {
            return await settingsResolution(path, accountId: accountId, deps: deps)
        }
        guard let slug = link.teamSlug else {
            // No team to be a member of (`/admin`, the root): a web page.
            let outcome = AppLink.linkOpenOutcome(member: true, found: true, webOnly: true)
            return Resolution(outcome: outcome, landing: nil)
        }
        let pool = try? deps.db.pool(forAccountId: accountId)
        // #EXP-2516 (app-link.json `teamSlugCases`): a renamed team's old
        // slug still names it; the team holding the slug now wins.
        let linkTeamRow: TeamEntity? = (try? await pool?.read { db -> TeamEntity? in
            let teams = try TeamEntity.fetchAll(db)
            let id = AppLink.linkTeamId(
                slug: slug,
                teams: teams.map { AppLink.SlugTeam(id: $0.id, slug: $0.slug, previousSlugs: $0.previousSlugs) }
            )
            return teams.first { $0.id == id }
        }) ?? nil
        let linkTeam = linkTeamRow?.id
        // #EXP-2079: a link under a team not synced here that names the
        // viewer's own Assistant chat (its member's personal team) opens
        // through the first team.
        var ownTeam: String?
        if linkTeam == nil, let pool {
            ownTeam = await ownChatTeam(of: link, accountId: accountId, pool: pool, deps: deps)
        }
        // #EXP-2270: a moved issue opens where it is now, also under a team
        // this account is not in.
        if linkTeam == nil, ownTeam == nil, let pool, let moved = await movedIssue(link, teamId: nil, pool: pool) {
            let outcome = AppLink.linkOpenOutcome(member: true, found: true, webOnly: false)
            return Resolution(outcome: outcome, landing: LinkLanding(
                accountId: accountId, destination: .push(.issue(accountId: accountId, id: moved), over: nil)
            ))
        }
        guard let pool, let teamId = linkTeam ?? ownTeam else {
            let outcome = AppLink.linkOpenOutcome(member: false, found: false, webOnly: false)
            return Resolution(outcome: outcome, landing: nil)
        }
        let resolved = await target(
            of: link, card: card, teamId: teamId, teamSlug: linkTeamRow?.slug ?? slug, accountId: accountId, pool: pool, deps: deps
        )
        let outcome = AppLink.linkOpenOutcome(
            member: true,
            found: resolved.found,
            webOnly: resolved.webOnly
        )
        let landing = resolved.destination.map {
            LinkLanding(accountId: accountId, destination: $0)
        }
        return Resolution(outcome: outcome, landing: landing)
    }

    private static func movedIssue(_ link: AppLink, teamId: String?, pool: DatabasePool) async -> String? {
        switch link {
        case let .issue(slug, _, identifier), let .issueRef(slug, identifier):
            return await IssueRefLookup.resolveMoved(
                identifier: identifier, teamSlug: slug, teamId: teamId, pool: pool
            )
        default:
            return nil
        }
    }

    /// The kind → screen map, for a member of the link's team. A destination
    /// with `found: false` = a screen that says not found by itself (chat,
    /// plan page, agent page).
    private static func target(
        of link: AppLink, card: String?, teamId: String, teamSlug: String, accountId: String, pool: DatabasePool,
        deps: AppDependencies
    ) async -> Target {
        switch link {
        case let .issue(_, _, identifier), let .issueRef(_, identifier):
            var id = await IssueRefLookup.resolve(
                identifier: identifier, teamSlug: teamSlug, db: deps.db, accountId: accountId
            )
            if id == nil { id = await movedIssue(link, teamId: teamId, pool: pool) }
            guard let id else { return Target(found: false, teamId: teamId) }
            return Target(teamId: teamId, destination: .push(.issue(accountId: accountId, id: id), over: nil))
        case let .board(_, boardSlug):
            // #EXP-2767 (renames.json `boardSlugCases`): a renamed board's
            // old slug still names it; the board holding the slug now wins.
            let id = (try? await pool.read { db -> String? in
                let boards = try BoardEntity.filter(Column("team_id") == teamId).fetchAll(db)
                return Renames.boardForSlug(
                    boardSlug,
                    boards: boards.map { Renames.SlugHolder(id: $0.id, slug: $0.slug, previousSlugs: $0.previousSlugs) }
                )
            }) ?? nil
            guard let id else { return Target(found: false, teamId: teamId) }
            return Target(teamId: teamId, destination: .push(.board(accountId: accountId, id: id), over: .teams))
        case let .session(_, sessionId):
            // EXP-1291: a root (or an id not synced here: the chat screen
            // resolves or says not found) opens its chat, a child its session.
            let row = await session(sessionId, accountId: accountId, pool: pool)
            let landing = await sessionLanding(row, linkTeam: teamId, accountId: accountId, pool: pool, deps: deps)
            let route: AppRoute = if let card {
                // `?card=`: its chat at that card (THE pending deep link).
                AppRoute.chat(accountId: accountId, chatId: row.map { $0.rootId.isEmpty ? $0.id : $0.rootId } ?? sessionId, child: .card(card))
            } else if let row, !row.isRoot {
                await AppRoute.openingInbox(sessionId, accountId: accountId, deps: deps)
            } else {
                AppRoute.chat(accountId: accountId, chatId: sessionId, child: nil)
            }
            return Target(
                found: landing != nil, teamId: landing ?? teamId,
                destination: .push(route, over: nil)
            )
        case let .plan(_, sessionId, messageId):
            let row = await session(sessionId, accountId: accountId, pool: pool)
            let landing = await sessionLanding(row, linkTeam: teamId, accountId: accountId, pool: pool, deps: deps)
            return Target(
                found: landing != nil, teamId: landing ?? teamId,
                destination: .push(await AppRoute.openingPlan(sessionId, messageId: messageId, accountId: accountId, deps: deps), over: nil)
            )
        case .chats:
            return Target(teamId: teamId, destination: .tab(.chats))
        case let .agent(_, agentId):
            // #EXP-1987: the viewer's own Assistant opens whatever its team
            // (their personal team after the move).
            let me = deps.auth.accounts.first(where: { $0.id == accountId })?.userId ?? ""
            let id = await rowId(
                #"SELECT "id" FROM "agents" WHERE "id" = ? AND ("team_id" = ? OR ("role" = 'assistant' AND "owner_id" = ?)) LIMIT 1"#,
                agentId, teamId, me, pool: pool
            )
            return Target(
                found: id != nil, teamId: teamId,
                destination: .push(.agentChannel(accountId: accountId, agentId: agentId), over: nil)
            )
        case .agentHome:
            return Target(teamId: teamId, destination: .push(.agent(accountId: accountId, seed: .empty), over: .chats))
        case .inbox:
            // EXP-1373: the Inbox is a page pushed over the Chats tab.
            return Target(teamId: teamId, destination: .push(.myWork, over: .chats))
        case .devices:
            return Target(teamId: teamId, destination: .tab(.devices))
        case .settings:
            // Resolved before the team (`settingsResolution`).
            return Target(teamId: teamId, destination: .push(.teamSettings(accountId: accountId, teamId: teamId), over: .settings))
        case let .appHome(_, appSlug):
            return await appTarget(appSlug, screen: nil, teamId: teamId, accountId: accountId, pool: pool)
        case let .appScreen(_, appSlug, screen, params):
            return await appTarget(
                appSlug, screen: Apps.ScreenRequest(screen: screen, params: params),
                teamId: teamId, accountId: accountId, pool: pool
            )
        case let .repo(_, name, tab):
            return await repoTarget(
                name, byFullName: false, tab: tab.flatMap(RepoPage.Tab.init(rawValue:)), focus: nil,
                teamId: teamId, teamSlug: teamSlug, accountId: accountId, pool: pool, deps: deps
            )
        case let .pull(_, name, number):
            return await repoTarget(
                name, byFullName: true, tab: nil, focus: .pull(number),
                teamId: teamId, teamSlug: teamSlug, accountId: accountId, pool: pool, deps: deps
            )
        case let .branch(_, name, ref):
            return await repoTarget(
                name, byFullName: false, tab: nil, focus: .branch(ref),
                teamId: teamId, teamSlug: teamSlug, accountId: accountId, pool: pool, deps: deps
            )
        case let .commit(_, name, sha):
            return await repoTarget(
                name, byFullName: false, tab: nil, focus: .commit(sha),
                teamId: teamId, teamSlug: teamSlug, accountId: accountId, pool: pool, deps: deps
            )
        case let .ciRun(_, runId, jobId):
            // #EXP-1804 (ci-run.json): THE run page, the job selected.
            let id = await rowId(
                #"SELECT "id" FROM "ci_runs" WHERE "team_id" = ? AND "id" = ? LIMIT 1"#, teamId, runId, pool: pool
            )
            guard let id else { return Target(found: false, teamId: teamId) }
            return Target(teamId: teamId, destination: .push(.ciRun(accountId: accountId, runId: id, job: jobId), over: nil))
        case .designSystems:
            return Target(teamId: teamId, destination: .push(.designSystems(accountId: accountId, teamId: teamId), over: .teams))
        case let .designSystem(_, designSystemId):
            // #EXP-3001: a missing one opens too, the page says not found.
            let id = await rowId(
                #"SELECT "id" FROM "design_systems" WHERE "team_id" = ? AND "id" = ? LIMIT 1"#, teamId, designSystemId, pool: pool
            )
            return Target(found: id != nil, teamId: teamId, destination: .push(
                .designSystem(accountId: accountId, teamId: teamId, id: designSystemId), over: .teams
            ))
        case let .app(path):
            // #EXP-1804 (ci-run.json): a run of our own CI synced for this
            // team opens THE run page; every other `app` path is web-only.
            guard let ci = CiRun.parsePath(path) else { return Target(webOnly: true, teamId: teamId) }
            let id = await rowId(
                #"SELECT "id" FROM "ci_runs" WHERE "team_id" = ? AND "id" = ? LIMIT 1"#, teamId, ci.runId, pool: pool
            )
            guard let id else { return Target(found: false, teamId: teamId) }
            return Target(teamId: teamId, destination: .push(
                .ciRun(accountId: accountId, runId: id, job: CiRun.jobParam(path)), over: nil
            ))
        case .external, .ignore:
            return Target(found: false, teamId: teamId)
        }
    }

    /// #EXP-2742 (app-link.json): THE repo page of a synced repository of
    /// the team, on the link's tab or focus. A PR link names its repository
    /// by `pullLinkRepo` (#EXP-2738), a repo, branch or commit link by
    /// `repoLinkRepo` (the slug first). Unresolved = not found.
    private static func repoTarget(
        _ name: String, byFullName: Bool, tab: RepoPage.Tab?, focus: RepoPage.Focus?,
        teamId: String, teamSlug: String, accountId: String, pool: DatabasePool, deps: AppDependencies
    ) async -> Target {
        let userId = deps.auth.accounts.first(where: { $0.id == accountId })?.userId
        let found = (try? await pool.read { db -> (id: String, owner: Bool)? in
            let repos = try RepositoryEntity.filter(Column("team_id") == teamId).fetchAll(db).map {
                RepoPage.LinkRepo(id: $0.id, slug: $0.slug, fullName: $0.fullName, provider: $0.provider)
            }
            let repo = byFullName
                ? RepoPage.pullLinkRepo(repos, teamSlug: teamSlug, name: name)
                : RepoPage.repoLinkRepo(repos, teamSlug: teamSlug, name: name)
            guard let id = repo?.id else { return nil }
            return (id, try TeamPageQueries.isOwner(db, teamId: teamId, userId: userId))
        }) ?? nil
        guard let found else { return Target(found: false, teamId: teamId) }
        return Target(teamId: teamId, destination: .push(
            .repo(accountId: accountId, teamId: teamId, repositoryId: found.id, isOwner: found.owner, tab: tab, focus: focus), over: nil
        ))
    }

    // MARK: - Settings (#EXP-2549)

    /// The settings URL a link is (`/settings[/<id>]`,
    /// `/t/<team>/settings[/<id>[/<sub>]]`, `/devices/<id>/settings`); nil =
    /// none. `/t/<team>/settings/devices` stays the Devices page.
    private static func settingsPath(_ link: AppLink) -> String? {
        switch link {
        case let .settings(team, section):
            return section.isEmpty ? "/t/\(team)/settings" : "/t/\(team)/settings/\(section)"
        case let .app(path):
            let target = SettingsDialog.linkTarget(path, platform: .ios, isOwner: true, isCloud: false, currentTeam: nil)
            return target == nil ? nil : path
        default:
            return nil
        }
    }

    /// `SettingsDialog.linkTarget` → the layer's list or page, over the
    /// Settings root: the link's team (else the first) in the switcher.
    private static func settingsResolution(_ path: String, accountId: String, deps: AppDependencies) async -> Resolution {
        let open = { (destination: LinkLanding.Destination?, webOnly: Bool) -> Resolution in
            Resolution(
                outcome: AppLink.linkOpenOutcome(member: true, found: true, webOnly: webOnly),
                landing: destination.map { LinkLanding(accountId: accountId, destination: $0) }
            )
        }
        let segments = path.prefix(while: { $0 != "?" && $0 != "#" }).split(separator: "/")
        if segments.last == "devices" { return open(.tab(.devices), false) }
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return open(.tab(.settings), false) }
        let teams = TeamGroups.ordered((try? await pool.read { db in try TeamEntity.fetchAll(db) }) ?? [])
        let probe = SettingsDialog.linkTarget(path, platform: .ios, isOwner: false, isCloud: false, currentTeam: nil)
        var team = teams.first
        if let slug = probe?.team {
            let id = AppLink.linkTeamId(
                slug: slug,
                teams: teams.map { AppLink.SlugTeam(id: $0.id, slug: $0.slug, previousSlugs: $0.previousSlugs) }
            )
            guard let id else {
                let outcome = AppLink.linkOpenOutcome(member: false, found: false, webOnly: false)
                return Resolution(outcome: outcome, landing: nil)
            }
            team = teams.first { $0.id == id }
        }
        let userId = deps.auth.accounts.first(where: { $0.id == accountId })?.userId
        var isOwner = false
        if let teamId = team?.id {
            isOwner = (try? await pool.read { db in try TeamPageQueries.isOwner(db, teamId: teamId, userId: userId) }) ?? false
        }
        guard let target = SettingsDialog.linkTarget(
            path, platform: .ios, isOwner: isOwner, isCloud: false, currentTeam: team?.slug
        ) else { return open(.tab(.settings), false) }
        guard let page = target.page else {
            if let teamId = team?.id { return open(.push(.teamSettings(accountId: accountId, teamId: teamId), over: .settings), false) }
            return open(.tab(.settings), false)
        }
        if let deviceId = SettingsDialog.devicePageDevice(page) {
            return open(.push(.deviceSettings(accountId: accountId, deviceId: deviceId), over: .settings), false)
        }
        let personal: AppRoute? = switch page {
        case "account": .serverDetail(accountId: accountId)
        case "assistant": .assistantSettings(accountId: accountId)
        case "model-jobs": .modelJobsSettings(accountId: accountId)
        case "notifications": .notificationSettings(accountId: accountId)
        case "security": .securitySettings(accountId: accountId)
        case "about": .about
        default: nil
        }
        if let personal { return open(.push(personal, over: .settings), false) }
        // A team page with no phone page (Issues, Statuses…) is web-only.
        guard let teamId = team?.id, let section = TeamSettingsSection(rawValue: page) else { return open(nil, true) }
        let route: AppRoute = switch (section, target.sub) {
        case let (.prompts, sub?): .prompt(accountId: accountId, teamId: teamId, id: sub == "new" ? nil : sub)
        case let (.skills, sub?) where sub != "new": .skill(accountId: accountId, teamId: teamId, id: sub)
        case (.mcp, "activity"?): .mcpActivity(accountId: accountId, teamId: teamId)
        case let (.agents, sub?) where sub != "new": .agentChannel(accountId: accountId, agentId: sub, settings: true)
        default: .teamSettingsSection(accountId: accountId, teamId: teamId, section: section)
        }
        return open(.push(route, over: .settings), false)
    }

    /// VAPP-242 (apps.json `screens`): THE RUN VIEW over the Teams tab.
    private static func appTarget(
        _ appSlug: String, screen: Apps.ScreenRequest?, teamId: String, accountId: String, pool: DatabasePool
    ) async -> Target {
        let id = await rowId(
            #"SELECT "id" FROM "apps" WHERE "team_id" = ? AND "slug" = ? AND "deleted_at" IS NULL LIMIT 1"#,
            teamId, appSlug, pool: pool
        )
        guard let id else { return Target(found: false, teamId: teamId) }
        return Target(teamId: teamId, destination: .push(
            .appRun(accountId: accountId, appId: id, screen: screen), over: .teams
        ))
    }

    private static func rowId(_ sql: String, _ first: String, _ second: String, pool: DatabasePool) async -> String? {
        (try? await pool.read { db -> String? in
            try String.fetchOne(db, sql: sql, arguments: [first, second])
        }) ?? nil
    }

    private static func rowId(_ sql: String, _ first: String, _ second: String, _ third: String, pool: DatabasePool) async -> String? {
        (try? await pool.read { db -> String? in
            try String.fetchOne(db, sql: sql, arguments: [first, second, third])
        }) ?? nil
    }

    /// #EXP-2282 (app-link.json `sessionTeamCases`): a session lands in its
    /// own synced team; the viewer's own in a team not synced here (#EXP-1987:
    /// the Assistant's chat in the personal team) in the link's team. Nil =
    /// not found.
    private static func sessionLanding(
        _ row: SessionEntity?, linkTeam: String, accountId: String, pool: DatabasePool, deps: AppDependencies
    ) async -> String? {
        let me = deps.auth.accounts.first(where: { $0.id == accountId })?.userId
        let synced = (try? await pool.read { db in try TeamEntity.fetchAll(db).map(\.id) }) ?? []
        let rowTeam = row.flatMap { $0.teamId.isEmpty ? nil : $0.teamId }
        return AppLink.sessionLinkTeam(
            linkTeam: linkTeam, rowFound: row != nil, rowTeam: rowTeam, mine: me != nil && row?.userId == me, synced: synced
        )
    }

    /// #EXP-2079 (the #EXP-1987 rule for a link with no synced team): the
    /// team a link lands in when its own is not synced here and it names
    /// the viewer's OWN session, plan or Assistant in a team not synced
    /// either (the Assistant's chat in the personal team): the
    /// first synced one. nil = any other link: no access, as ever.
    private static func ownChatTeam(
        of link: AppLink, accountId: String, pool: DatabasePool, deps: AppDependencies
    ) async -> String? {
        guard let me = deps.auth.accounts.first(where: { $0.id == accountId })?.userId else { return nil }
        return (try? await pool.read { db -> String? in
            let rowTeam: String?
            switch link {
            case let .session(_, sessionId), let .plan(_, sessionId, _):
                let row = try SessionQueries.session(db: db, id: sessionId)
                rowTeam = row?.userId == me ? row?.teamId : nil
            case let .agent(_, agentId):
                let row = try AgentDefinitionEntity.fetchOne(db, key: agentId)
                rowTeam = AgentSettings.isMyAssistant(row, me: me) ? row?.teamId : nil
            default:
                rowTeam = nil
            }
            guard let rowTeam, try TeamEntity.fetchOne(db, key: rowTeam) == nil else { return nil }
            return TeamGroups.ordered(try TeamEntity.fetchAll(db)).first?.id
        }) ?? nil
    }

    /// #EXP-2744: a child this install does not hold loads first.
    private static func session(_ id: String, accountId: String, pool: DatabasePool) async -> SessionEntity? {
        await SessionChildren.shared.ensure(accountId: accountId, ids: [id])
        return (try? await pool.read { db in
            try SessionQueries.session(db: db, id: id)
        }) ?? nil
    }

    // MARK: - Hrefs

    /// The URL a web-only page opens at; nil = a relative link with no instance.
    private static func absoluteURL(_ written: String, team: String?, origin: String) -> URL? {
        let href = written.trimmingCharacters(in: .whitespacesAndNewlines)
        let path = AppLink.expandTeamLink(href, team: team) ?? href
        guard path.hasPrefix("/") else { return URL(string: path) }
        guard let base = WebLinks.normalizedBase(origin) else { return nil }
        return URL(string: base + path)
    }

    /// `scheme://host[:port]` of a link already matched to an account's host.
    private static func ownOrigin(of url: URL) -> String? {
        guard let scheme = url.scheme, let host = url.host else { return nil }
        let port = url.port.map { ":\($0)" } ?? ""
        return "\(scheme)://\(host)\(port)"
    }

    /// Signed-in accounts on the link's instance: active account first, then
    /// most recently used (a device can hold several accounts on one host).
    private static func accountsOnHost(of url: URL, deps: AppDependencies) -> [ServerAccount] {
        let host = url.host
        let activeId = deps.auth.activeAccountId
        return deps.auth.accounts
            .filter { $0.token != nil && URL(string: $0.instanceUrl)?.host == host }
            .sorted { a, b in
                if a.id == activeId { return true }
                if b.id == activeId { return false }
                return a.lastUsedAt > b.lastUsedAt
            }
    }
}
