import Foundation

@Observable
public final class AuthRepository: @unchecked Sendable {
    private let accountStore: AccountStore

    // Mirrored from accountStore.activeAccount so @Observable can publish changes.
    public private(set) var accounts: [ServerAccount]
    public private(set) var activeAccountId: String?
    public private(set) var instanceUrl: String?
    public private(set) var token: String?
    public private(set) var userEmail: String?
    public private(set) var userName: String?
    public private(set) var userId: String?
    public private(set) var isAdmin: Bool
    public private(set) var needsOnboarding: Bool

    public var isAuthenticated: Bool { token != nil }
    public var hasInstance: Bool { instanceUrl != nil }

    /// True when ANY account still holds a token — the app's nav-gate rule
    /// (login is shown only once every account is tokenless). Surfaces that work
    /// per account (the Share Extension) must gate on this, never on
    /// `isAuthenticated`: a per-server sign-out re-adds the URL as a TOKENLESS
    /// active account, which says nothing about the other signed-in accounts.
    public var hasAuthenticatedAccount: Bool {
        accounts.contains { $0.token != nil }
    }

    /// Ids of the accounts that still hold a token, for callers that resolve
    /// their target account themselves (HTTPClient picks the bearer by
    /// accountId, so a tokenless account can only produce unauthenticated calls).
    public var authenticatedAccountIds: Set<String> {
        Set(accounts.lazy.filter { $0.token != nil }.map(\.id))
    }

    /// Reclaims one dropped account's local cache: the app sets this to close the
    /// account's DB pool, delete its SQLite files and scrub its share-extension
    /// board mirror — the same teardown the Settings remove / sign-out paths run.
    /// Injected because the pool registry is app-side state the auth layer must
    /// not own; the Share Extension and the unit tests have no per-account
    /// database, so nil there is correct.
    public var reclaimLocalCache: ((String) -> Void)?

    /// #EXP-1950 decision (e): an account this install never held signed in
    /// (its pin store is written before the install registers for it).
    /// Called synchronously, with the signed-in account's id.
    public var onNewAccount: ((String) -> Void)?

    /// #EXP-2969: after every change of `accounts` (a sign-in, and each way an
    /// account leaves). Called synchronously.
    public var onAccountsChanged: (() -> Void)?

    public init(accountStore: AccountStore) {
        self.accountStore = accountStore
        self.accounts = accountStore.accounts
        self.activeAccountId = accountStore.activeAccountId
        let active = accountStore.activeAccount
        self.instanceUrl = active?.instanceUrl
        self.token = active?.token
        self.userEmail = active?.userEmail
        self.userName = active?.userName
        self.userId = active?.userId
        self.isAdmin = active?.isAdmin ?? false
        self.needsOnboarding = active?.needsOnboarding ?? false
    }

    // MARK: - Instance URL

    public func setInstanceUrl(_ url: String) {
        let normalized = normalizeBaseUrl(url)
        accountStore.upsertAndActivate(instanceUrl: normalized)
        republish()
    }

    public func clearInstanceUrl() {
        // Used by the legacy "change instance" flow — equivalent to removing the active account.
        if let id = accountStore.activeAccountId {
            accountStore.remove(id: id)
        }
        republish()
    }

    /// Resolves the API base URL for an account, falling back to the active
    /// instance URL. Shared by the issue detail and create-issue screens.
    public func instanceBaseURL(forAccountId accountId: String) -> URL? {
        let urlString =
            accounts.first(where: { $0.id == accountId })?.instanceUrl ?? instanceUrl
        return urlString.flatMap { URL(string: $0) }
    }

    /// #EXP-2782 (no active account): every signed-in server shows together and
    /// a screen works in the account its route names, so identity is read per
    /// account. An empty or unknown id falls back to the home account (the one
    /// the sign-in flow last used) — the only account a caller without a route
    /// can mean.
    public func account(forId accountId: String) -> ServerAccount? {
        accounts.first { $0.id == accountId } ?? accounts.first { $0.id == activeAccountId }
    }

    /// The signed-in user's id on `accountId`'s server (see `account(forId:)`).
    public func userId(forAccountId accountId: String) -> String? {
        account(forId: accountId)?.userId
    }

    /// The signed-in user's email on `accountId`'s server.
    public func userEmail(forAccountId accountId: String) -> String? {
        account(forId: accountId)?.userEmail
    }

    /// The signed-in user's name on `accountId`'s server.
    public func userName(forAccountId accountId: String) -> String? {
        account(forId: accountId)?.userName
    }

    /// Whether the signed-in user is an instance admin on `accountId`'s server.
    public func isAdmin(forAccountId accountId: String) -> Bool {
        account(forId: accountId)?.isAdmin ?? false
    }

    /// The signed-in accounts (a token held), in the stored order: the
    /// servers every list shows together.
    public var signedInAccounts: [ServerAccount] {
        accounts.filter { $0.token != nil }
    }

    /// The signed-in accounts, the home account first: the order a list over
    /// every server reads them in (a tie goes to the home account).
    public var signedInHomeFirst: [ServerAccount] {
        let signedIn = signedInAccounts
        return signedIn.filter { $0.id == activeAccountId } + signedIn.filter { $0.id != activeAccountId }
    }

    // MARK: - Token

    public func setToken(
        _ token: String,
        email: String?,
        name: String? = nil,
        userId: String,
        isAdmin: Bool = false,
        onboardingCompletedAt: String? = nil,
        onboardingKnown: Bool = false
    ) {
        // Per-user account resolution owns onboarding-flag preservation against
        // the *target* account (which may differ from the currently-active one
        // when switching users), so no prior-merge is needed here. The caller
        // guarantees a resolved userId — a login with none never reaches here.
        let held = accounts.contains { $0.userId == userId && $0.instanceUrl == instanceUrl }
        accountStore.resolveActiveAccount(
            token: token,
            email: email,
            name: name,
            userId: userId,
            isAdmin: isAdmin,
            onboardingCompletedAt: onboardingCompletedAt,
            onboardingKnown: onboardingKnown
        )
        // A server must appear at most ONCE in the server list: the record we
        // just signed in from may be a stale signed-out record of the same
        // instance (a deleted-and-recreated server account mints a new userId,
        // so it can never be re-keyed in place). Runs for every login path
        // because they all persist their token here.
        pruneDuplicateSignedOutAccounts()
        republish()
        if !held, let accountId = activeAccountId { onNewAccount?(accountId) }
    }

    /// Drops signed-out records for instances that already have a signed-in one.
    /// Called after every login and once at startup (`SyncManager.start`), so a
    /// device that already carries the duplicate heals without a fresh login.
    /// See `AccountStore.duplicateSignedOutAccountIds` for the exact rule.
    /// Reclaims each cache BEFORE persisting the removal: if the process dies
    /// mid-prune, a row whose id is already gone leaves its DB files orphaned
    /// forever (nothing sweeps them), while a tokenless row whose cache was
    /// reclaimed is harmless — it is re-pruned (cache recreated empty) next
    /// launch.
    @discardableResult
    public func pruneDuplicateSignedOutAccounts() -> [String] {
        let removed = accountStore.duplicateSignedOutAccountIds()
        for accountId in removed {
            reclaimLocalCache?(accountId)
        }
        accountStore.removeAccounts(ids: removed)
        republish()
        return removed
    }

    /// Marks the active account onboarded (after onboarding.complete succeeds)
    /// so the nav gate stops showing the wizard.
    public func markOnboardingCompleted(_ completedAtIso: String) {
        guard let id = accountStore.activeAccountId else { return }
        accountStore.setOnboardingCompleted(id: id, completedAtIso: completedAtIso)
        republish()
    }

    /// EXP-1126: persist a changed email/name for ONE account (any account,
    /// not only the active one) and republish so every identity surface
    /// re-renders.
    public func updateIdentity(accountId: String, email: String, name: String?) {
        accountStore.updateIdentity(id: accountId, email: email, name: name)
        republish()
    }

    // MARK: - Multi-account

    /// #EXP-2782: there is no account switch. The home account (the one the
    /// sign-in flow works on) is restored only when an Add server is
    /// cancelled before its sign-in finished; no screen ever moves it.
    public func restoreHomeAccount(id: String) {
        accountStore.setActive(id: id)
        republish()
    }

    public func removeAccount(id: String) {
        accountStore.remove(id: id)
        republish()
    }

    /// Sign ONE account out locally, keeping its record and its local cache.
    /// Dropping the token is enough: SyncManager cancels the account's
    /// pipeline and the nav gate falls through to LoginView.
    public func signOutLocally(accountId: String) {
        accountStore.clearToken(id: accountId)
        republish()
    }

    /// The dead-session teardown (`SessionGate`): `signOutLocally`, and the
    /// sign-in page says why (`sessionHasEnded`). The server-side session is
    /// already gone, so there is nothing to revoke — calling `authApi.signOut`
    /// or the push unregister here would just 401 and re-trip the gate.
    public func endSession(accountId: String) {
        accountStore.clearToken(id: accountId, ended: true)
        republish()
    }

    /// #EXP-2873 (devices-list.json `signedOut.copy.session`): the server
    /// ended a session on the instance the sign-in page is for, and nobody
    /// signed in since. Matched by instance: Reauthenticate signs in through
    /// a pending record of the same server.
    public var sessionHasEnded: Bool {
        accounts.contains { $0.token == nil && $0.sessionEnded == true && $0.instanceUrl == instanceUrl }
    }

    // MARK: - Internals

    private func republish() {
        accounts = accountStore.accounts
        activeAccountId = accountStore.activeAccountId
        let active = accountStore.activeAccount
        instanceUrl = active?.instanceUrl
        token = active?.token
        userEmail = active?.userEmail
        userName = active?.userName
        userId = active?.userId
        isAdmin = active?.isAdmin ?? false
        needsOnboarding = active?.needsOnboarding ?? false
        onAccountsChanged?()
    }

    private func normalizeBaseUrl(_ input: String) -> String {
        var trimmed = input.trimmingCharacters(in: .whitespacesAndNewlines)
        while trimmed.hasSuffix("/") {
            trimmed.removeLast()
        }
        if !trimmed.hasPrefix("http://") && !trimmed.hasPrefix("https://") {
            trimmed = "https://\(trimmed)"
        }
        return trimmed
    }
}
