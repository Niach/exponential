import ExpCore
import ExpPush
import FirebaseMessaging
import Foundation
import GRDB
import os
import UIKit

private let logger = Logger(subsystem: "at.exponential", category: "AppDependencies")

@Observable
final class AppDependencies: @unchecked Sendable {
    let keychain: KeychainStore
    let accountStore: AccountStore
    let auth: AuthRepository
    let httpClient: HTTPClient
    let trpc: TrpcClient
    let db: DatabaseManager
    let syncManager: SyncManager
    // Kicks the shape pipelines when connectivity comes back (EXP-264) — the
    // connectivity half of the wake kick the scene phase drives.
    let networkPathWatcher: NetworkPathWatcher
    let deepLinkBus: DeepLinkBus
    // Live steer sessions outlive the screen showing them (EXP-621): their
    // sockets, feeds and composer drafts are app-scoped, so navigating away and
    // back costs no reconnect and loses no draft.
    let steerSessions = SteerSessionStore()

    // API services
    let authApi: AuthApi
    let issuesApi: IssuesApi
    let labelsApi: LabelsApi
    let teamsApi: TeamsApi
    let boardsApi: BoardsApi
    let sidebarLayoutApi: SidebarLayoutApi
    let teamMembersApi: TeamMembersApi
    let teamInvitesApi: TeamInvitesApi
    let pushTokensApi: PushTokensApi
    let integrationsApi: IntegrationsApi
    // Any-content-type issue attachments (EXP-297): upload/delete/download for
    // the Files section AND the inline-image pipeline (EXP-613 — one route).
    let attachmentsApi: AttachmentsApi
    let commentsApi: CommentsApi
    let usersApi: UsersApi
    let notificationsApi: NotificationsApi
    /// NEW-67: Settings → Voice (`voice.get` / `voice.update`).
    let voiceApi: VoiceApi
    // EXP-736: typed issue relations (blocks / parent / duplicate /
    // related) — writes go through tRPC, the rows arrive over the shape.
    let relationsApi: RelationsApi
    // EXP-878: issue drafts — rows sync (22nd shape), the three writes
    // (upsert / delete / listAttachments) are tRPC.
    let issueDraftsApi: IssueDraftsApi
    /// #FEED-219: every composer's synced draft (the writes; rows sync).
    let composerDrafts: ComposerDrafts
    // EXP-1291: the session tree — chat roots, team agents and their
    // children sync (`sessions`, `session-issues`, `messages`); every start
    // and every message is ONE `sessions.send`, plus the stop/end/title/
    // link/answer/agent writes.
    let sessionsApi: SessionsApi
    // EXP-1291: the synced `pull_requests` rows' merge / close / files.
    let pullRequestsApi: PullRequestsApi
    let onboardingApi: OnboardingApi
    // Server-only repositories registry (not a synced shape) — read + link
    // management in team settings (masterplan §7a).
    let repositoriesApi: RepositoriesApi
    // The caller's registered machines (EXP-403) — polled, never synced.
    let devicesApi: DevicesApi
    let modelJobsApi: ModelJobsApi
    let cloudApi: CloudApi
    /// #EXP-1804: the CI run page's log tail + actions, the runner section's write.
    let ciApi: CiApi
    // Team actions (EXP-253) = saved prompts — synced for reads; tRPC for
    // the prompt body and the owner-gated writes.
    let promptsApi: PromptsApi
    /// #EXP-1661: a skill's SKILL.md body (`skills.get`); the rest syncs.
    let skillsApi: SkillsApi
    /// #EXP-2329: the Design systems pages.
    let designSystemsApi: DesignSystemsApi
    /// VAPP-110: the team's apps (create, rename, delete, restore, a version's package).
    let appsApi: AppsApi
    /// VAPP-235: the app hosts' offline outbox of record writes (per
    /// account, flushed on enqueue, when the network comes back and at launch).
    let recordOutbox: AppRecordOutbox
    let agentsApi: AgentsApi
    // Widget/agent submission metadata (EXP-496) — tRPC-only.
    let widgetsApi: WidgetsApi
    /// #EXP-1528: the sealed relay fallback's ticket + the connection
    /// analytics buffer every steer viewer records into.
    let steerTunnelApi: SteerTunnelApi
    let connStats: SteerConnStatsRecorder

    // Push
    let pushTokenManager: PushTokenManager
    /// EXP-1457: this install's eNet node + its registry entry; nil when the
    /// build does not link eNet.
    let installNode: InstallNodeCoordinator?
    /// EXP-1459: the session-tree keys this install holds (opens sealed
    /// content, answers other readers' key requests, seals what we write).
    let treeKeyHolder: TreeKeyHolder
    let treeKeys: TreeKeyCoordinator
    /// #EXP-1950: this install's approval state per account (the rows of
    /// Needs you and the phone's Devices, the waiting state).
    let installTrust: InstallTrustModel
    let notificationDelegate: NotificationDelegate

    // EXP-452: best-effort per-account timezone claim (digest send hour).
    let timezoneClaimer: TimezoneClaimer
    /// #EXP-2746: this phone as a device that runs sessions (Settings ›
    /// This phone; phone-runner.json).
    let phoneRunner: PhoneRunnerHost

    init() {
        let keychain = KeychainStore()
        let accountStore = AccountStore(keychain: keychain)
        #if DEBUG
        // EXP-1267: screenshot runs start from a fresh-install state without
        // erasing the simulator (capture-only, `-uiTesting` + DEBUG).
        UITestingSession.resetIfRequested(accountStore: accountStore)
        UITestingSession.installEndEditingHook()
        UITestingSession.registerPushActions()
        #endif
        let auth = AuthRepository(accountStore: accountStore)
        let httpClient = HTTPClient(auth: auth)
        let trpc = TrpcClient(httpClient: httpClient, auth: auth)
        let db = DatabaseManager()
        // Teardown for records the auth layer drops on its own (the duplicate
        // signed-out server rows): same sequence as the Settings remove-server
        // path, so no DB file or picker mirror entry outlives its account.
        auth.reclaimLocalCache = { accountId in
            db.closePool(forAccountId: accountId)
            DatabaseManager.deleteFiles(forAccountId: accountId)
            SharedBoardMirror.remove(accountId: accountId)
        }
        #if DEBUG
        // EXP-1267: the session the UI test minted, persisted like a login.
        UITestingSession.injectIfProvided(into: auth)
        #endif
        // Open a pool for every signed-in account so SyncManager can launch
        // parallel shape pipelines on first tick and the UI can bind
        // ValueObservations to any account's pool without a race. The order is
        // active-first so the transitional `dbPool` getter resolves to the
        // active account during the Phase A transition.
        let activeId = auth.activeAccountId
        let orderedAccounts: [ServerAccount] = {
            var result = auth.accounts
            result.sort { a, b in
                if a.id == activeId { return true }
                if b.id == activeId { return false }
                return a.lastUsedAt > b.lastUsedAt
            }
            return result
        }()
        for account in orderedAccounts where account.token != nil {
            do {
                try db.pool(forAccountId: account.id)
            } catch {
                logger.error(
                    "Failed to open DB for account \(account.id): \(error.localizedDescription)"
                )
            }
        }
        let syncManager = SyncManager(auth: auth, db: db)
        let networkPathWatcher = NetworkPathWatcher(syncManager: syncManager)
        let deepLinkBus = DeepLinkBus()

        self.keychain = keychain
        self.accountStore = accountStore
        self.auth = auth
        self.httpClient = httpClient
        self.trpc = trpc
        self.db = db
        self.syncManager = syncManager
        self.networkPathWatcher = networkPathWatcher
        self.deepLinkBus = deepLinkBus

        // API services
        self.authApi = AuthApi(httpClient: httpClient, auth: auth)
        self.issuesApi = IssuesApi(trpc: trpc)
        self.labelsApi = LabelsApi(trpc: trpc)
        self.teamsApi = TeamsApi(trpc: trpc)
        self.boardsApi = BoardsApi(trpc: trpc)
        self.sidebarLayoutApi = SidebarLayoutApi(trpc: trpc)
        self.teamMembersApi = TeamMembersApi(trpc: trpc)
        self.teamInvitesApi = TeamInvitesApi(trpc: trpc)
        self.pushTokensApi = PushTokensApi(trpc: trpc)
        self.integrationsApi = IntegrationsApi(trpc: trpc)
        self.attachmentsApi = AttachmentsApi(httpClient: httpClient, trpc: trpc, auth: auth)
        self.commentsApi = CommentsApi(trpc: trpc)
        self.usersApi = UsersApi(trpc: trpc)
        self.notificationsApi = NotificationsApi(trpc: trpc)
        self.voiceApi = VoiceApi(trpc: trpc)
        self.relationsApi = RelationsApi(trpc: trpc)
        self.issueDraftsApi = IssueDraftsApi(trpc: trpc)
        self.composerDrafts = ComposerDrafts(db: db, api: ComposerDraftsApi(trpc: trpc))
        self.sessionsApi = SessionsApi(trpc: trpc)
        self.pullRequestsApi = PullRequestsApi(trpc: trpc)
        self.onboardingApi = OnboardingApi(trpc: trpc)
        self.repositoriesApi = RepositoriesApi(trpc: trpc)
        self.devicesApi = DevicesApi(trpc: trpc)
        self.modelJobsApi = ModelJobsApi(trpc: trpc)
        self.cloudApi = CloudApi(trpc: trpc)
        self.ciApi = CiApi(trpc: trpc)
        self.promptsApi = PromptsApi(trpc: trpc)
        self.skillsApi = SkillsApi(trpc: trpc)
        self.designSystemsApi = DesignSystemsApi(trpc: trpc)
        let appsApi = AppsApi(trpc: trpc)
        self.appsApi = appsApi
        let recordOutbox = AppRecordOutbox(db: db, api: appsApi, auth: auth)
        self.recordOutbox = recordOutbox
        self.agentsApi = AgentsApi(trpc: trpc)
        self.widgetsApi = WidgetsApi(trpc: trpc)
        self.steerTunnelApi = SteerTunnelApi(trpc: trpc)
        self.connStats = SteerConnStatsRecorder(sink: SteerConnStatsApi(trpc: trpc))

        // Push notifications
        // EXP-1435: the APNs device token for the relay install comes from
        // Firebase (it receives it through its app-delegate proxy before it
        // mints the FCM token); Firebase stays for the legacy FCM path.
        let pushTokenManager = PushTokenManager(
            pushTokensApi: pushTokensApi,
            auth: auth,
            keychain: keychain,
            apnsToken: { Messaging.messaging().apnsToken }
        )
        self.pushTokenManager = pushTokenManager
        // EXP-1457 step 1: one eNet identity per install, in the shared
        // keychain group; the push key derives from it, so a rotated identity
        // re-registers the push key too.
        let identityStore = InstallIdentityStore()
        // Built by ExponentialApp's @State on the main thread.
        let (deviceLabel, devicePlatform) = MainActor.assumeIsolated {
            (UIDevice.current.name, "\(UIDevice.current.systemName) \(UIDevice.current.systemVersion)")
        }
        // EXP-1459: tree secrets in the shared keychain group (the NSE opens
        // sealed pushes with them later); the views open through `shared`.
        let treeKeyStore = TreeKeyStore()
        let keyRing = SealedKeyRing(persistence: TreeKeyPersistence(
            load: { try treeKeyStore.load() },
            save: { treeKeyStore.save(rootId: $0, epoch: $1, secret: $2) },
            removeAll: { treeKeyStore.removeAll() },
            readNote: { try treeKeyStore.readNote($0.rawValue) },
            writeNote: { treeKeyStore.writeNote($0.rawValue, $1) }
        ))
        let opener = SealedOpener(crypto: SealedCryptoFactory.make(), ring: keyRing)
        SealedOpener.shared = opener
        // #EXP-1950: the pin store (the app's own keychain group); decision
        // (e): an account signed in under this build, and every account of an
        // identity this build mints, gets its empty store BEFORE the install
        // registers for it (an account without one existed before).
        let pinStore = InstallTrustPinStore()
        let trustPersistence = TrustStorePersistence(
            load: { try pinStore.load(account: $0) },
            save: { pinStore.save(account: $0, data: $1) },
            removeAll: { pinStore.removeAll() }
        )
        let trustCrypto = TrustCryptoFactory.make()
        auth.onNewAccount = { accountId in
            guard let trustCrypto, let identity = identityStore.load() else { return }
            InstallTrustKeeper.markNew(accountId: accountId, identity: identity, crypto: trustCrypto, persistence: trustPersistence)
        }
        let installNode = InstallNodeCoordinator.make(
            trpc: trpc,
            auth: auth,
            db: db,
            identity: InstallIdentitySource(
                loadOrMint: { identityStore.loadOrMint() },
                rotate: { identityStore.rotate() },
                minted: { identity, accountIds in
                    if let trustCrypto {
                        for accountId in Set(accountIds).union(auth.authenticatedAccountIds) {
                            InstallTrustKeeper.markNew(accountId: accountId, identity: identity, crypto: trustCrypto, persistence: trustPersistence)
                        }
                    }
                    identityStore.clearMinted()
                }
            ),
            label: deviceLabel,
            platform: devicePlatform,
            lockKeys: { removed, lost in
                let trustOf: @Sendable (String) -> TrustStore? = { accountId in
                    guard auth.authenticatedAccountIds.contains(accountId), let data = try? trustPersistence.load(accountId) else { return nil }
                    return try? JSONDecoder().decode(TrustStore.self, from: data)
                }
                return keyRing.lockAll(
                    removed: removed,
                    lost: lost,
                    trustOf: trustOf,
                    accountsOf: { ChatOwners.read(db, rootIds: $0) }
                )
            },
            oldInstalls: OldInstalls(
                read: { try treeKeyStore.readNote(TreeKeyPersistence.Note.installs.rawValue) },
                write: { treeKeyStore.writeNote(TreeKeyPersistence.Note.installs.rawValue, $0) }
            ),
            onIdentityReplaced: { old, new in
                guard let trustCrypto else { return }
                keyRing.keepApprovals {
                    KeptTrust.approval(old: old, new: new, store: $0, trust: trustCrypto, sealed: opener.crypto)
                }
            },
            onSignedOut: { keyRing.signedOut(accountId: $0) },
            onIdentityRotated: { why in
                pushTokenManager.resetRegistrations()
                // A server's answer never deletes chat keys: they stay, locked.
                if why == .signedOut { keyRing.removeAll() }
            }
        )
        self.installNode = installNode
        // #EXP-1950: the four rules, record-only in this release (`TrustMode.build`).
        let installsApi = InstallsApi(trpc: trpc)
        let installTrust = trustCrypto.map { trustCrypto in
            InstallTrustKeeper(
                api: installsApi,
                crypto: trustCrypto,
                persistence: trustPersistence,
                identity: { identityStore.load() },
                // #EXP-2161: the one root a member space takes part in.
                see: { accountId, rootId in
                    guard let me = auth.accounts.first(where: { $0.id == accountId })?.userId,
                          let pool = try? db.pool(forAccountId: accountId) else { return .unknown }
                    let sight = try? pool.read { db -> RootSight in
                        guard let root = try SessionEntity.fetchOne(db, key: rootId) else { return .unknown }
                        let agent = try root.agentId.flatMap { try AgentDefinitionEntity.fetchOne(db, key: $0) }
                        return sightOfRoot(
                            parentId: root.parentId, userId: root.userId, agentId: root.agentId,
                            agentIsOwnAssistant: agent.map { $0.isAssistant && $0.ownerId == me }, me: me
                        )
                    }
                    return sight ?? .unknown
                },
                onApproved: { accountId, state in
                    keyRing.approve(accountId: accountId, signedIn: Set(auth.authenticatedAccountIds))
                    if state == .trusted { Task { await installNode?.approved(accountId: accountId) } }
                }
            )
        }
        let treeKeyHolder = TreeKeyHolder(
            keys: SessionKeysApi(trpc: trpc),
            installs: installsApi,
            crypto: opener.crypto,
            signer: WrapSignerFactory.make(),
            trust: installTrust,
            ring: keyRing,
            identity: { identityStore.load() },
            installId: { accountId in await installNode?.installId(accountId: accountId) },
            register: { _ in installNode?.wake() }
        )
        self.treeKeyHolder = treeKeyHolder
        self.treeKeys = TreeKeyCoordinator(holder: treeKeyHolder, opener: opener, auth: auth, db: db)
        self.installTrust = MainActor.assumeIsolated { InstallTrustModel(keeper: installTrust) }
        sessionsApi.sealing.sealer = SessionSealer(
            holder: treeKeyHolder,
            opener: opener,
            db: db,
            userId: { accountId in auth.accounts.first { $0.id == accountId }?.userId }
        )
        self.notificationDelegate = NotificationDelegate(
            pushTokenManager: pushTokenManager,
            deepLinkBus: deepLinkBus,
            actions: NotificationActionRunner(
                auth: auth, db: db, sessionsApi: sessionsApi, notificationsApi: notificationsApi
            )
        )

        self.timezoneClaimer = TimezoneClaimer(usersApi: usersApi, auth: auth)

        // #EXP-2746: built before the install node starts, so its first
        // `installs.register` already carries the phone's devices row.
        let sealing = sessionsApi.sealing
        let phoneRunner = MainActor.assumeIsolated {
            PhoneRunnerHost(
                server: PhoneRunnerApi(trpc: trpc),
                db: db,
                installNode: installNode,
                activeAccountId: { auth.activeAccountId },
                sealer: { sealing.sealer },
                label: deviceLabel,
                version: AppConstants.appVersion,
                dataDir: URL.applicationSupportDirectory.appendingPathComponent("phone-runner", isDirectory: true)
            )
        }
        self.phoneRunner = phoneRunner

        // Start services — SyncManager observes auth state and swaps the DB pool to
        // the active account's file before relaunching shapes, so writes never land
        // on the previous account's database.
        syncManager.start()
        // The steer sockets die in the same gaps the shapes do (EXP-625), and
        // nothing but foregrounding used to wake them, so a viewer that lost
        // the network while on screen never came back on its own. Captured, not
        // reached through `self`: this runs before init returns.
        let steerSessions = self.steerSessions
        // EXP-1531: the eNet node re-probes the network alongside.
        networkPathWatcher.onRegained = { reason in
            installNode?.networkChange()
            Task { @MainActor in steerSessions.reconnectAll(reason: reason) }
            // VAPP-235: the queued app record writes replay on the same edge.
            Task { @MainActor in recordOutbox.flushAll() }
            // #EXP-2937: and the kept answers.
            Task { @MainActor in AnswerOutbox.shared.kick() }
        }
        // #EDE-114: the chat store's foreground walk runs only on an
        // unmetered network.
        networkPathWatcher.onUnmetered = { ChatStoreHub.shared.setForeground(unmetered: $0) }
        // Watches for the offline → online edge and restarts the pipelines
        // there, so a recovered connection doesn't wait out a 30s backoff.
        networkPathWatcher.start()
        notificationDelegate.setup()
        // Reconcile loop: registers the FCM token for every signed-in account,
        // so logins/switches after the Messaging callback still get pushes.
        pushTokenManager.start()
        // Lazy and off the main thread: the node starts on the coordinator's
        // own task once an account is signed in.
        installNode?.start()
        MainActor.assumeIsolated { phoneRunner.start() }
        // #EDE-114 (chat-store.json S3): every signed-in account's chat
        // store, fed by what the phone receives; the walk rides the node.
        ChatStoreHub.shared.configure(db: db, opener: opener)
        if let installNode { ChatStoreHub.shared.attach(node: installNode) }
        ChatStoreHub.shared.sync(accounts: Self.chatStoreAccounts(auth))
        treeKeys.start()
        // #EXP-2937: THE answer path of every waiting card; what an earlier
        // run could not send goes again.
        let sessionsApi = self.sessionsApi
        MainActor.assumeIsolated {
            AnswerOutbox.shared.configure(AnswerOutboxHost.make(auth: auth, db: db, sessionsApi: sessionsApi))
        }
        // VAPP-235: what the app hosts queued last time replays at launch.
        Task { @MainActor in recordOutbox.flushAll() }
        // Claim-once loop: stamps the device timezone on accounts that never
        // had one captured (EXP-452 — mobile-only accounts digested in UTC).
        timezoneClaimer.start()
        // UI-test/screenshot runs (fastlane snapshot launches with -uiTesting)
        // must never trigger the system push-permission alert — it would sit on
        // top of every capture.
        if !ProcessInfo.processInfo.arguments.contains("-uiTesting") {
            notificationDelegate.requestPermission()
        }
    }
}

extension AppDependencies {
    /// #EDE-114: the signed-in accounts the chat store serves (id → user).
    static func chatStoreAccounts(_ auth: AuthRepository) -> [String: String] {
        Dictionary(
            auth.accounts.compactMap { account in
                guard account.token != nil, let userId = account.userId else { return nil }
                return (account.id, userId)
            },
            uniquingKeysWith: { first, _ in first }
        )
    }

    /// #EDE-120 SIGN-OUT (a DELIBERATE one: the person's Sign out, Remove
    /// server, Delete account): the account's chat store stops and its files
    /// go. A session expiry never comes here (its store stays).
    func signOutChatStore(accountId: String) {
        ChatStoreHub.shared.signOut(accountId: accountId)
        // #ERR-59: the unsent composer drafts on this device, too.
        let composerDrafts = composerDrafts
        Task { @MainActor in composerDrafts.signOut(accountId: accountId) }
    }
}
