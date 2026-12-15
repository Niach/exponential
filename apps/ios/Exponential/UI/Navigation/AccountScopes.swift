import ExpCore
import ExpUI
import GRDB
import SwiftUI

// #EXP-2782 (owner 2026-12-15: 'we dont want any account switchers anywhere.
// NO ACTIVE TEAM.'): every signed-in server shows TOGETHER. There is no
// switch: a row opens in its own account (its route names it), and a screen
// works in the account its route names. The navigator's own models serve the
// home account (the one the sign-in flow last used); every OTHER signed-in
// account gets the same models here, bound to its own database, and
// `accountScope` hands a view the models of the account it shows.

/// One account's synced models: its teams and boards, the session tree's
/// lists and the Teams tree.
@MainActor @Observable
final class AccountModels {
    let accountId: String
    let teamState = TeamState()
    let sessionLists = SessionListsModel()
    let sidebarTree = SidebarTreeModel()
    @ObservationIgnored private var tasks: [Task<Void, Never>] = []

    init(accountId: String) {
        self.accountId = accountId
    }

    func bind(userId: String?, db: DatabaseManager) {
        stop()
        guard let pool = try? db.pool(forAccountId: accountId) else { return }
        let teamState = teamState
        let teams = ValueObservation.tracking { try TeamEntity.fetchAll($0) }.removeDuplicates()
        let boards = ValueObservation.tracking { try BoardEntity.fetchAll($0) }.removeDuplicates()
        tasks = [
            Task { @MainActor in
                do { for try await next in teams.values(in: pool) { teamState.teams = next } } catch {}
            },
            Task { @MainActor in
                do { for try await next in boards.values(in: pool) { teamState.boards = next } } catch {}
            },
        ]
        sessionLists.bind(accountId: accountId, userId: userId, db: db)
        sidebarTree.bind(accountId: accountId, userId: userId, db: db)
    }

    func stop() {
        for task in tasks { task.cancel() }
        tasks = []
        sessionLists.stop()
        sidebarTree.stop()
    }
}

/// The OTHER signed-in accounts' models (the home account's are the
/// navigator's own), kept in step with the signed-in accounts.
@MainActor @Observable
final class AccountScopes {
    /// The other signed-in accounts, in the stored order.
    private(set) var others: [AccountModels] = []

    /// Binds a model set for every signed-in account but `homeId`, drops the
    /// ones no longer signed in. A kept account is rebound only when its user
    /// changed (a re-login as someone else).
    func sync(auth: AuthRepository, db: DatabaseManager) {
        let homeId = auth.activeAccountId
        let wanted = auth.signedInAccounts.filter { $0.id != homeId }
        var next: [AccountModels] = []
        for account in wanted {
            if let kept = others.first(where: { $0.accountId == account.id }), boundUsers[account.id] == account.userId {
                next.append(kept)
                continue
            }
            others.first { $0.accountId == account.id }?.stop()
            let models = AccountModels(accountId: account.id)
            models.bind(userId: account.userId, db: db)
            boundUsers[account.id] = .some(account.userId)
            next.append(models)
        }
        for gone in others where !next.contains(where: { $0 === gone }) {
            gone.stop()
            if !wanted.contains(where: { $0.id == gone.accountId }) { boundUsers[gone.accountId] = nil }
        }
        others = next
    }

    func models(_ accountId: String) -> AccountModels? {
        others.first { $0.accountId == accountId }
    }

    func stopAll() {
        for models in others { models.stop() }
        others = []
        boundUsers = [:]
    }

    @ObservationIgnored private var boundUsers: [String: String?] = [:]
}

private struct AccountScopesKey: EnvironmentKey {
    static let defaultValue: AccountScopes? = nil
}

extension EnvironmentValues {
    /// #EXP-2782: the other signed-in accounts' models (set by the navigator).
    var accountScopes: AccountScopes? {
        get { self[AccountScopesKey.self] }
        set { self[AccountScopesKey.self] = newValue }
    }
}

/// Hands `content` the account it shows: `\.accountId` and, for an account
/// other than the home one, that account's models (the home account's are
/// inherited from the navigator).
private struct AccountScopeModifier: ViewModifier {
    let accountId: String
    @Environment(\.accountScopes) private var scopes

    func body(content: Content) -> some View {
        if let models = scopes?.models(accountId) {
            content
                .environment(\.accountId, accountId)
                .environment(models.teamState)
                .environment(models.sessionLists)
                .environment(models.sidebarTree)
                // #EXP-2369: the cloud device seam of THAT account.
                .liveCloudDevices(accountId: accountId)
        } else {
            content.environment(\.accountId, accountId)
        }
    }
}

extension View {
    /// #EXP-2782: this view works in `accountId` (its models included).
    func accountScope(_ accountId: String) -> some View {
        modifier(AccountScopeModifier(accountId: accountId))
    }
}

/// The small server line a list puts over another server's rows (the
/// Teams page's server name, `ServerTeamRow`).
struct ServerSectionHeader: View {
    let accountId: String
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        let account = deps.auth.accounts.first { $0.id == accountId }
        Text(account?.displayName ?? "")
            .font(.expCaption)
            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, 20)
            .padding(.bottom, 4)
            .accessibilityIdentifier("server-section-\(accountId)")
    }
}
