import CryptoKit
import Foundation
import Security

public struct ServerAccount: Codable, Identifiable, Equatable, Hashable, Sendable {
    public var id: String
    public var instanceUrl: String
    public var token: String?
    public var userEmail: String?
    public var userName: String?
    public var userId: String?
    public var isAdmin: Bool
    // ISO timestamp the user finished onboarding, or nil if they haven't. Read
    // from the better-auth session at login (the same source the web app gates
    // on) and persisted so the onboarding gate resolves synchronously at startup.
    public var onboardingCompletedAt: String?
    // True once onboardingCompletedAt was actually read from the server. Optional
    // (not Bool) so accounts persisted by builds before the onboarding field
    // existed still decode — they come back nil and are treated as already
    // onboarded; only a session read that explicitly reported "not completed"
    // should start the wizard.
    public var onboardingKnown: Bool?
    public var lastUsedAt: Date
    // #EXP-2873: the server ended this account's session (never a sign-out by
    // hand); true until somebody signs in. Optional so older records decode.
    public var sessionEnded: Bool?

    public init(
        id: String,
        instanceUrl: String,
        token: String?,
        userEmail: String?,
        userName: String?,
        userId: String?,
        isAdmin: Bool,
        onboardingCompletedAt: String? = nil,
        onboardingKnown: Bool? = nil,
        lastUsedAt: Date
    ) {
        self.id = id
        self.instanceUrl = instanceUrl
        self.token = token
        self.userEmail = userEmail
        self.userName = userName
        self.userId = userId
        self.isAdmin = isAdmin
        self.onboardingCompletedAt = onboardingCompletedAt
        self.onboardingKnown = onboardingKnown
        self.lastUsedAt = lastUsedAt
    }

    // The nav gate: show the first-run wizard only when the server told us
    // onboarding isn't done. Legacy accounts (onboardingKnown == nil) never bounce.
    public var needsOnboarding: Bool {
        onboardingKnown == true && onboardingCompletedAt == nil
    }

    /// Pre-login ("pending") id — keyed by instance URL only, used before a
    /// session resolves the user. Two users on the same server would collide
    /// here; that's why a resolved login switches to the per-user id below.
    /// 8 bytes (16 hex): this id doubles as the local DB filename, so the wider
    /// space keeps a hash collision (which would SHARE a DB file) astronomically
    /// unlikely.
    public static func makeId(for instanceUrl: String) -> String {
        let digest = SHA256.hash(data: Data(instanceUrl.utf8))
        return digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    /// Per-user account id — keyed by instance URL AND userId, so two users on
    /// the same server get distinct ids (hence distinct local DB files, offsets,
    /// and team selection). The `\n` separator keeps URL/userId boundaries
    /// unambiguous. Same 8-byte hex width as the pending id.
    public static func makeId(instanceUrl: String, userId: String) -> String {
        let digest = SHA256.hash(data: Data("\(instanceUrl)\n\(userId)".utf8))
        return digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    public var displayHost: String {
        URL(string: instanceUrl)?.host ?? instanceUrl
    }

    public var displayName: String {
        if instanceUrl == AppConstants.publicCloudUrl { return "Exponential Cloud" }
        if instanceUrl == AppConstants.stagingCloudUrl { return "Staging Cloud" }
        return displayHost
    }
}

extension ServerAccount {
    /// The keychain item every account lives in (`AccountStore` writes it).
    static let storageKey = "accounts"

    /// The stored accounts. Throws when the keychain is unreadable: state
    /// unknown, never empty. Also read by the widget extension (#VAPP-358).
    static func stored(in keychain: any KeychainStoring) throws -> [ServerAccount] {
        guard let json = try keychain.get(storageKey) else { return [] }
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
