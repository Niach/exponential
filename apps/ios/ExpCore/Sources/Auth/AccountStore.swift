import Foundation

private let keyAccounts = "accounts"
private let keyActiveAccountId = "active_account_id"

public final class AccountStore: @unchecked Sendable {
    private let store: any KeychainStoring
    private let lock = NSLock()
    private var cached: [ServerAccount]
    private var cachedActiveId: String?

    public init(keychain: any KeychainStoring) {
        self.store = keychain
        do {
            self.cached = try AccountStore.loadAccounts(from: keychain)
            self.cachedActiveId = try keychain.get(keyActiveAccountId)
            // Loading never writes: the old unconditional persist rewrote the
            // blob on every process launch (app AND share extension), and after
            // any failed read it overwrote the real accounts with "[]" (EXP-405).
        } catch {
            // The keychain is unreadable (locked, entitlement broken) — state
            // is UNKNOWN, not empty. Start degraded with no accounts in memory
            // and touch nothing on disk; an explicit later login may persist,
            // which is user-intended.
            self.cached = []
            self.cachedActiveId = nil
        }
    }

    public var accounts: [ServerAccount] {
        lock.withLock { cached }
    }

    public var activeAccount: ServerAccount? {
        lock.withLock {
            guard let id = cachedActiveId else { return nil }
            return cached.first { $0.id == id }
        }
    }

    public var activeAccountId: String? {
        lock.withLock { cachedActiveId }
    }

    /// Adds (or merges) an account by instance URL and marks it active.
    /// Returns the resulting account, with a stable id.
    @discardableResult
    public func upsertAndActivate(instanceUrl: String) -> ServerAccount {
        lock.lock()
        defer { lock.unlock() }
        let id = ServerAccount.makeId(for: instanceUrl)
        if let idx = cached.firstIndex(where: { $0.id == id }) {
            cached[idx].instanceUrl = instanceUrl
            cached[idx].lastUsedAt = Date()
        } else {
            cached.append(ServerAccount(
                id: id,
                instanceUrl: instanceUrl,
                token: nil,
                userEmail: nil,
                userName: nil,
                userId: nil,
                isAdmin: false,
                lastUsedAt: Date()
            ))
        }
        cachedActiveId = id
        persistLocked()
        return cached.first { $0.id == id }!
    }

    /// Resolve which account a successful login belongs to (per-user identity)
    /// and persist its token + fields. Implements the account state machine:
    /// - same user on the active server → in-place token refresh (no DB wipe);
    /// - a per-user account that already exists → switch to it (offline cache
    ///   preserved), dropping the tokenless pending record we signed in from;
    /// - a pending (pre-login) record → re-keyed to the per-user id, so the
    ///   fresh DB file triggers a full snapshot sync;
    /// - another user already resolved on this server → a fresh per-user record
    ///   rather than clobbering theirs.
    /// The caller MUST pass a resolved userId (the login VMs fail the login if a
    /// session never resolves one). Returns the resolved account id.
    @discardableResult
    public func resolveActiveAccount(
        token: String,
        email: String?,
        name: String?,
        userId: String,
        isAdmin: Bool,
        onboardingCompletedAt: String?,
        onboardingKnown: Bool
    ) -> String {
        lock.lock()
        defer { lock.unlock() }

        guard let activeId = cachedActiveId,
              let activeIdx = cached.firstIndex(where: { $0.id == activeId }) else {
            return cachedActiveId ?? ""
        }
        let instanceUrl = cached[activeIdx].instanceUrl
        let perUserId = ServerAccount.makeId(instanceUrl: instanceUrl, userId: userId)

        if let existingIdx = cached.firstIndex(where: { $0.id == perUserId }) {
            applyResolvedFields(
                at: existingIdx, token: token, email: email, name: name,
                userId: userId, isAdmin: isAdmin,
                onboardingCompletedAt: onboardingCompletedAt, onboardingKnown: onboardingKnown
            )
            cachedActiveId = perUserId
            // Drop the distinct tokenless/userless pending record we came from.
            if activeId != perUserId, cached[activeIdx].token == nil, cached[activeIdx].userId == nil {
                cached.removeAll { $0.id == activeId }
            }
            persistLocked()
            return perUserId
        }

        if cached[activeIdx].userId == nil {
            // Pending (pre-login) record → re-key to the per-user id.
            cached[activeIdx].id = perUserId
            applyResolvedFields(
                at: activeIdx, token: token, email: email, name: name,
                userId: userId, isAdmin: isAdmin,
                onboardingCompletedAt: onboardingCompletedAt, onboardingKnown: onboardingKnown
            )
            cachedActiveId = perUserId
        } else {
            // Another user is already resolved on this server — create a fresh
            // per-user record instead of clobbering theirs.
            cached.append(ServerAccount(
                id: perUserId,
                instanceUrl: instanceUrl,
                token: token,
                userEmail: email,
                userName: name,
                userId: userId,
                isAdmin: isAdmin,
                onboardingCompletedAt: onboardingCompletedAt,
                onboardingKnown: onboardingKnown ? true : nil,
                lastUsedAt: Date()
            ))
            cachedActiveId = perUserId
        }
        persistLocked()
        return perUserId
    }

    /// Assign the resolved login fields onto `cached[idx]`, preserving a prior
    /// onboarding flag when the incoming session didn't report one (a transient
    /// session read must never bounce a returning user back to the wizard).
    /// Assumes the store lock is already held.
    private func applyResolvedFields(
        at idx: Int, token: String, email: String?, name: String?, userId: String,
        isAdmin: Bool, onboardingCompletedAt: String?, onboardingKnown: Bool
    ) {
        let priorCompleted = cached[idx].onboardingCompletedAt
        let priorKnown = cached[idx].onboardingKnown
        cached[idx].token = token
        cached[idx].userEmail = email
        cached[idx].userName = name
        cached[idx].userId = userId
        cached[idx].isAdmin = isAdmin
        cached[idx].onboardingCompletedAt = onboardingCompletedAt ?? priorCompleted
        cached[idx].onboardingKnown = (onboardingKnown || priorKnown == true) ? true : nil
        cached[idx].lastUsedAt = Date()
    }

    /// Marks an account onboarded (after onboarding.complete succeeds) so the
    /// nav gate stops showing the wizard without waiting for a session re-read.
    public func setOnboardingCompleted(id: String, completedAtIso: String) {
        lock.lock()
        defer { lock.unlock() }
        guard let idx = cached.firstIndex(where: { $0.id == id }) else { return }
        cached[idx].onboardingCompletedAt = completedAtIso
        cached[idx].onboardingKnown = true
        persistLocked()
    }

    /// EXP-1126: refresh one account's displayed identity after an in-app
    /// email change (the session re-read already happened). Touches only the
    /// email/name — never the token, userId or onboarding flags, so the
    /// per-user id (and the DB file keyed on it) stays put. A nil `name`
    /// keeps the stored one.
    public func updateIdentity(id: String, email: String, name: String?) {
        lock.lock()
        defer { lock.unlock() }
        guard let idx = cached.firstIndex(where: { $0.id == id }) else { return }
        cached[idx].userEmail = email
        if let name { cached[idx].userName = name }
        persistLocked()
    }

    /// Drops one account's token, keeping the RECORD (instance URL, email,
    /// userId, onboarding flag). Used by the dead-session sign-out, where the
    /// server has already invalidated the credential: the row is what lets
    /// LoginView name the server the user must re-authenticate against, and
    /// keeping the per-user id keeps the local cache addressable.
    public func clearToken(id: String) {
        lock.lock()
        defer { lock.unlock() }
        guard let idx = cached.firstIndex(where: { $0.id == id }) else { return }
        cached[idx].token = nil
        persistLocked()
    }

    /// The duplicate rows for one instance, i.e. everything that must go so only
    /// the signed-in record survives: every TOKENLESS record whose instance URL
    /// already has a token-holding record. A server-side account deletion makes
    /// the next signup mint a NEW userId, so the re-login resolves a fresh
    /// per-user record and the dead-session record it came from would linger as
    /// a second "Signed out" entry for the same server.
    /// Never reports a record that holds a token (a second USER on the same
    /// server is a supported account, not a duplicate), and never the ACTIVE
    /// record — a tokenless active record is the re-login target of an
    /// in-progress sign-out / add-server flow. A LONE tokenless record also
    /// survives: it is what lets LoginView name the server to re-authenticate
    /// against. Pure: the caller reclaims each id's local cache first, then
    /// drops the rows via `removeAccounts(ids:)` (Android parity —
    /// `duplicateSignedOutAccountIds` + `AccountDeduplicator`).
    public func duplicateSignedOutAccountIds() -> [String] {
        lock.lock()
        defer { lock.unlock() }
        let signedInUrls = Set(
            cached.lazy
                .filter { $0.token != nil }
                .compactMap { WebLinks.normalizedBase($0.instanceUrl) }
        )
        return cached.filter { account in
            guard account.token == nil, account.id != cachedActiveId,
                  let url = WebLinks.normalizedBase(account.instanceUrl)
            else { return false }
            return signedInUrls.contains(url)
        }.map(\.id)
    }

    /// Drops several records in one persisted pass. Like `remove(id:)`, a removed
    /// ACTIVE record hands the active slot to the most-recent survivor (the
    /// duplicate prune never reports the active record, so in practice
    /// `cachedActiveId` stands).
    public func removeAccounts(ids: [String]) {
        guard !ids.isEmpty else { return }
        lock.lock()
        defer { lock.unlock() }
        let ids = Set(ids)
        cached.removeAll { ids.contains($0.id) }
        if let activeId = cachedActiveId, ids.contains(activeId) {
            cachedActiveId = cached.max(by: { $0.lastUsedAt < $1.lastUsedAt })?.id
        }
        persistLocked()
    }

    /// Switches the active account to the given id. No-op if id is unknown.
    public func setActive(id: String) {
        lock.lock()
        defer { lock.unlock() }
        guard cached.contains(where: { $0.id == id }) else { return }
        cachedActiveId = id
        if let idx = cached.firstIndex(where: { $0.id == id }) {
            cached[idx].lastUsedAt = Date()
        }
        persistLocked()
    }

    /// Removes an account. If the removed account was active, picks the most-recent remaining
    /// account as the new active, or nil if none remain.
    public func remove(id: String) {
        lock.lock()
        defer { lock.unlock() }
        cached.removeAll { $0.id == id }
        if cachedActiveId == id {
            cachedActiveId = cached.max(by: { $0.lastUsedAt < $1.lastUsedAt })?.id
        }
        persistLocked()
    }

    // MARK: - Persistence

    private func persist() {
        lock.lock()
        defer { lock.unlock() }
        persistLocked()
    }

    private func persistLocked() {
        if let data = try? JSONEncoder().encode(cached), let json = String(data: data, encoding: .utf8) {
            store.set(keyAccounts, value: json)
        }
        store.set(keyActiveAccountId, value: cachedActiveId)
    }

    private static func loadAccounts(from keychain: any KeychainStoring) throws -> [ServerAccount] {
        guard let json = try keychain.get(keyAccounts) else { return [] }
        guard
            let data = json.data(using: .utf8),
            let accounts = try? JSONDecoder().decode([ServerAccount].self, from: data)
        else {
            // A blob exists but doesn't decode: treat as unreadable, not empty —
            // overwriting it would destroy data a fixed build might still parse.
            throw KeychainReadError(status: errSecDecode)
        }
        return accounts
    }
}
