import Foundation
import GRDB
import os

private let initialOffset = "-1"
private let liveTimeoutSeconds: TimeInterval = 60
private let logger = Logger(subsystem: "at.exponential", category: "ShapeClient")
// EXP-304: flat retry budget for "the network isn't up yet" failures, before
// the exponential ladder takes over. Android uses the same figures.
private let networkUnreadyRetryMs: UInt64 = 750
private let networkUnreadyBurst = 6
/// #EXP-1623: how often a shape the server does not serve (HTTP 404) asks again.
let unknownShapeRetry: Duration = .seconds(300)

/// The session every shape of ONE account shares (EXP-304).
///
/// It used to be one session per shape, which meant 16 separate connections to
/// the same host: app start fired 16 simultaneous cold DNS lookups and TLS
/// handshakes, and that storm — not the volume of data — is what put ~10s
/// between launching the app and seeing current data. One session lets
/// URLSession negotiate HTTP/2 and multiplex all 16 long-polls over a single
/// connection: one lookup, one handshake.
///
/// Per ACCOUNT, never one global session: the cookie-off stance below is a
/// cross-account leak guard and must stay scoped the same way the bearer is.
public func makeShapeSession() -> URLSession {
    let config = URLSessionConfiguration.default
    config.timeoutIntervalForRequest = liveTimeoutSeconds + 30
    // 15 concurrent long-polls share this session, and the HTTP/1.1 fallback
    // default is 6 — which would queue 9 of them behind holds that only end
    // when the server has something to say.
    config.httpMaximumConnectionsPerHost = 32
    // Never let URLCache answer a shape request. Electric snapshots ship
    // `cache-control: public, max-age=604800`, so a cached (possibly empty,
    // anonymously-authed) snapshot replayed on a bare offset=-1 refetch would
    // wipe every local row and re-save a stale handle — the poisoned-cache 409
    // loop. Shape reads must always hit the server.
    config.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
    config.urlCache = nil
    // Bearer auth is the ONLY credential a shape request carries; a cookie jar
    // is not just unnecessary but actively harmful across accounts on the same
    // host. Better Auth sets a signed `__Secure-better-auth.session_data`
    // cookie on every authenticated response (a 5-minute session-cache
    // snapshot) and getSession trusts that cookie OVER the bearer. With the
    // default shared jar, a cookie left over from a previously signed-in user
    // rides along on this account's requests and the server resolves — and
    // syncs — them as the PREVIOUS user (the "Apple login shows the Google
    // account's data" cross-account leak). Kill the jar so shapes are always
    // scoped by the bearer (mirrors HTTPClient's cookie-off stance; the server
    // also ignores the cache on bearer requests, this is defense-in-depth +
    // stops us hoarding it).
    config.httpShouldSetCookies = false
    config.httpCookieStorage = nil
    return URLSession(configuration: config)
}

public final class ShapeClient<T: Codable & Sendable>: Sendable {
    private let shapeName: String
    private let urlPath: String
    // The owning account — reports are keyed by it so the offline banner only
    // reflects the ACTIVE account's health.
    private let accountId: String
    private let baseUrlProvider: @Sendable () -> String?
    private let tokenProvider: @Sendable () -> String?
    private let pool: DatabasePool
    /// Applies one batch of a response inside the response's transaction
    /// (#ERR-54: a response is applied `shapeApplyBatch` messages at a time,
    /// all of them and its offset row in ONE transaction).
    private let applyMessages: @Sendable (Database, [ShapeMessage<T>]) throws -> Void
    /// #EXP-2744: the shape is read `log=changes_only`: no snapshot ever
    /// streams (the rows come from subset snapshots, `SessionChildren`), so
    /// a fresh stream replaces nothing and calls `onFreshStream` instead.
    private let changesOnly: Bool
    private let onFreshStream: (@Sendable () async -> Void)?

    private let session: URLSession

    public init(
        shapeName: String,
        urlPath: String,
        accountId: String,
        baseUrlProvider: @escaping @Sendable () -> String?,
        tokenProvider: @escaping @Sendable () -> String?,
        pool: DatabasePool,
        session: URLSession,
        changesOnly: Bool = false,
        onFreshStream: (@Sendable () async -> Void)? = nil,
        applyMessages: @escaping @Sendable (Database, [ShapeMessage<T>]) throws -> Void
    ) {
        self.shapeName = shapeName
        self.urlPath = urlPath
        self.accountId = accountId
        self.baseUrlProvider = baseUrlProvider
        self.tokenProvider = tokenProvider
        self.pool = pool
        self.session = session
        self.applyMessages = applyMessages
        self.changesOnly = changesOnly
        self.onFreshStream = onFreshStream
    }

    public func run() async throws {
        var backoffMs: UInt64 = 500
        // H2 (§9.1): a nil baseUrl/token provider silently spins here every 2s
        // and looks identical to the migration blackout ("no shape activity, no
        // log entries"). Log the transition into and out of the paused state
        // (once each — not every tick — so the 50-line ring buffer stays useful).
        var loggedMissingCreds = false
        // Auto-recovery: after 3 consecutive schema-class apply errors, mark the
        // shape needs_refetch ONCE per run so the next poll re-fetches
        // atomically (no UI blackout). `didAutoReset` gates the one-shot;
        // `pendingRecoveryReport` flips the diagnostics badge to `.recovered` on
        // the first clean poll after the reset.
        var consecutiveSchemaErrors = 0
        var didAutoReset = false
        var pendingRecoveryReport = false
        // EXP-304: the FIRST poll of this run must come back rather than
        // disappear into a live hold. A resumed shape's cursor is already live,
        // so it would otherwise send `live=true` and Electric would hold the
        // request open by design — nothing observes whether we caught up, and
        // the app sits on stale rows until something unrelated changes on the
        // server. One non-live poll answers in a single round-trip with the
        // pending delta (or a bare up-to-date); after that we go live as usual.
        // Every wake path — scenePhase .active, network regain, pull-to-refresh
        // — restarts the pipeline, so a fresh `run()` is exactly the moment
        // this needs to be true.
        var confirmFreshness = true
        var consecutiveNetworkErrors = 0
        // EXP-656: the `electric-cursor` the last response carried, echoed on
        // the next LIVE request (desktop parity, coding/src/electric/client.rs).
        // Transient per run and never persisted — it is a cache-busting hint,
        // not part of the shape's resumable state.
        var cursor: String?
        while !Task.isCancelled {
            do {
                guard let baseUrl = baseUrlProvider(), let token = tokenProvider() else {
                    if !loggedMissingCreds {
                        SyncDebug.shared.log("[\(shapeName)] paused: awaiting baseUrl/token")
                        loggedMissingCreds = true
                    }
                    try await Task.sleep(for: .seconds(2))
                    continue
                }
                if loggedMissingCreds {
                    SyncDebug.shared.log("[\(shapeName)] resumed: credentials available")
                    loggedMissingCreds = false
                }
                let poll = try await pollOnce(
                    baseUrl: baseUrl, token: token, confirmFreshness: confirmFreshness,
                    cursor: cursor
                )
                cursor = poll.cursor
                // Freshness is established — this poll returned from the current
                // offset — so the next one may take the live hold.
                confirmFreshness = false
                // A clean poll supersedes any pending error: reset the schema
                // escalation counter, clear the per-shape error, and report
                // `recovered` once if we had auto-reset this run.
                consecutiveSchemaErrors = 0
                consecutiveNetworkErrors = 0
                SyncDebug.shared.clearShapeError(name: shapeName)
                if pendingRecoveryReport {
                    pendingRecoveryReport = false
                    SyncDebug.shared.reportRecovery(name: shapeName, .recovered)
                }
                if poll.backOff {
                    // #EXP-2399: a 400 resnapshot climbs the same 500ms→30s
                    // ladder as a transport error; only a real success
                    // resets it.
                    try await Task.sleep(for: .milliseconds(backoffMs))
                    backoffMs = min(backoffMs * 2, 30_000)
                } else {
                    backoffMs = 500
                    if poll.shouldPause {
                        try await Task.sleep(for: .milliseconds(500))
                    }
                }
            } catch is CancellationError {
                throw CancellationError()
            } catch ShapeError.upgradeRequired {
                // Client-version gate (EXP-104): below THIS server's minimum.
                // Stop this loop permanently — no backoff, no retry. Only this
                // account's shapes stop (the gate is keyed by accountId,
                // REV2-43); other signed-in servers keep syncing, and sync here
                // restarts on the next app launch (with, presumably, an updated
                // build). Logged like the other terminal failures so the
                // timeline shows why it stopped.
                logger.warning("[\(self.shapeName)] stopped: client upgrade required")
                SyncDebug.shared.log("[\(shapeName)] STOP: client upgrade required")
                return
            } catch ShapeError.unknownShape {
                logger.info("[\(self.shapeName)] not served by this server yet")
                SyncDebug.shared.log("[\(shapeName)] 404: not served yet, retry in \(Int(unknownShapeRetry.components.seconds))s")
                try await Task.sleep(for: unknownShapeRetry)
                backoffMs = 500
            } catch {
                let message = Self.describe(error)
                let isSchema = Self.isSchemaError(error)
                logger.warning("[\(self.shapeName)] error: \(message)")
                SyncDebug.shared.log("[\(shapeName)] ERR: \(message)")
                SyncDebug.shared.reportApplyError(name: shapeName, message: message, isSchema: isSchema)
                // HTTP-level failures already went through reportShape; this
                // also catches transport errors so the sync banner can react.
                if !(error is ShapeError) {
                    SyncDebug.shared.reportTransportError(name: shapeName, accountId: accountId)
                }
                if isSchema {
                    consecutiveSchemaErrors += 1
                    if consecutiveSchemaErrors >= 3 && !didAutoReset {
                        didAutoReset = true
                        pendingRecoveryReport = true
                        await persistNeedsRefetch()
                        SyncDebug.shared.reportRecovery(name: shapeName, .recovering)
                    }
                }
                // EXP-304: DNS/connect-class failures mean "the network isn't
                // usable yet" — a radio waking, a VPN establishing its tunnel,
                // private DNS resolving — not "the server is unhappy". They
                // clear on their own in a second or two, so the first few
                // retries stay flat and short instead of climbing the
                // 500ms→30s ladder and leaving the shape parked long after
                // connectivity came back. Past the burst the ladder takes over,
                // so a genuine outage still can't be hammered.
                if Self.isNetworkUnready(error) {
                    consecutiveNetworkErrors += 1
                } else {
                    consecutiveNetworkErrors = 0
                }
                if consecutiveNetworkErrors > 0, consecutiveNetworkErrors <= networkUnreadyBurst {
                    // The connection we come back on may be a different one, so
                    // re-prove freshness rather than reopening a live hold.
                    confirmFreshness = true
                    try await Task.sleep(for: .milliseconds(networkUnreadyRetryMs))
                    backoffMs = 500
                } else {
                    try await Task.sleep(for: .milliseconds(backoffMs))
                    backoffMs = min(backoffMs * 2, 30_000)
                }
            }
        }
    }

    /// EXP-1676: whether a response is Electric's: every shape answer carries
    /// its `electric-handle` / `electric-offset` headers (the shape proxy
    /// forwards them); anything else answering is not this server.
    static func isElectricResponse(_ response: HTTPURLResponse) -> Bool {
        response.value(forHTTPHeaderField: "electric-handle") != nil
            || response.value(forHTTPHeaderField: "electric-offset") != nil
    }

    /// Does this failure mean "the network isn't usable yet" rather than "the
    /// server said no"? These all clear by themselves once the radio, the VPN
    /// tunnel or the DNS resolver is up.
    private static func isNetworkUnready(_ error: Error) -> Bool {
        guard let urlError = error as? URLError else { return false }
        switch urlError.code {
        case .cannotFindHost, .dnsLookupFailed, .cannotConnectToHost,
             .notConnectedToInternet, .networkConnectionLost, .timedOut,
             .internationalRoamingOff, .callIsActive, .dataNotAllowed:
            return true
        default:
            return false
        }
    }

    /// Mark the shape needs_refetch so the next poll does the atomic
    /// DELETE+reinsert refetch — identical to the inline must-refetch handler,
    /// so rows stay on screen until replaced (no blackout). No handle: the old
    /// one is presumed dead after a run of schema-class failures.
    private func persistNeedsRefetch() async {
        try? await pool.write { db in
            try ElectricOffset.refetch(shape: self.shapeName).save(db)
        }
    }

    /// The SQLite message for a GRDB failure (its `localizedDescription` is a
    /// generic NSError string that hides the cause), else the plain description.
    private static func describe(_ error: Error) -> String {
        if let dbError = error as? DatabaseError {
            return dbError.message ?? "\(dbError)"
        }
        return error.localizedDescription
    }

    /// A schema-drift failure the tolerant-apply path couldn't absorb — the
    /// signal that triggers a one-shot refetch of the shape.
    ///
    /// CONSTRAINT violations count (REV-7). A partial update carrying a NULL for
    /// a column the local schema still marks NOT NULL — the shape's server
    /// column went nullable, or an ON DELETE SET NULL fired — throws inside the
    /// single applyBatch transaction BEFORE the offset is saved, so the very
    /// same batch comes back on every poll and the shape stalls forever. Naming
    /// it schema drift caps that at three strikes: the refetch replays the rows
    /// as full-row inserts, which the entity decoder either accepts or drops
    /// individually. Losing a row beats losing the shape.
    static func isSchemaError(_ error: Error) -> Bool {
        guard let dbError = error as? DatabaseError, let message = dbError.message?.lowercased() else {
            return false
        }
        return message.contains("no such column")
            || message.contains("no such table")
            || message.contains("has no column")
            || message.contains("constraint failed")
            || message.contains("datatype mismatch")
    }

    /// One poll's outcome: whether the next one should be paced, plus the
    /// cursor to echo on it.
    private struct PollResult {
        /// A refetch is pending (409 / inline must-refetch), or a non-live poll
        /// made no progress — pace the loop so it can't spin-request.
        let shouldPause: Bool
        /// #EXP-2399: the server refused the request (400) and the shape was
        /// marked for a resnapshot. Not a success: the loop waits out the
        /// exponential backoff instead of the flat pause, so a server that
        /// keeps answering 400 isn't hammered.
        var backOff = false
        /// The response's `electric-cursor` header (EXP-656). Nil on every
        /// path that doesn't reach a 2xx body.
        let cursor: String?
    }

    private func pollOnce(
        baseUrl: String, token: String, confirmFreshness: Bool, cursor: String?
    ) async throws -> PollResult {
        let saved = try await pool.read { db in
            try ElectricOffset.fetchOne(db, key: shapeName)
        }
        // A persisted needs_refetch row survives a quit between the 409 and the
        // refetch, so the atomic DELETE+reinsert still happens after relaunch.
        let refetching = saved?.needsRefetch ?? false
        let wasLive = saved?.isLive ?? false
        // A live cursor may still take ONE non-live poll first, so this run's
        // first request comes back with an answer instead of parking in a hold
        // (EXP-304 — see `confirmFreshness` in `run()`).
        let goLive = wasLive && !confirmFreshness

        var components = URLComponents(string: "\(baseUrl)\(urlPath)")!
        components.queryItems = Self.queryItems(
            saved: saved, goLive: goLive, cursor: cursor, changesOnly: changesOnly
        )

        var request = URLRequest(url: components.url!)
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        // Client-version gate (EXP-104): shape reads carry the build version too,
        // so an out-of-date client's sync loop gets 426'd like everything else.
        request.setValue(AppConstants.clientVersionHeaderValue, forHTTPHeaderField: "x-client-version")

        let startedAt = DispatchTime.now().uptimeNanoseconds
        // #ERR-54: downloaded, never read whole into memory. After a handle
        // rotation every shape re-snapshots at once, each response an
        // Electric chunk of up to ~10.5 MB; `data(for:)` held every one of
        // them (and its decoded rows) while it waited for GRDB's single
        // writer. The file is mapped and decoded a batch at a time below.
        let (downloaded, response) = try await session.download(for: request)
        let data = try ShapeSpool.take(downloaded)
        guard let httpResponse = response as? HTTPURLResponse else {
            throw ShapeError.invalidResponse
        }
        // EXP-304: how long the request actually took. A live hold legitimately
        // sits at ~60s, but a snapshot/catch-up/confirm poll that takes seconds
        // is the whole story of "sync is slow" — and without this the debug log
        // could say a shape errored, but never that it was slow.
        let elapsedMs = (DispatchTime.now().uptimeNanoseconds - startedAt) / 1_000_000
        let kind = (saved == nil || refetching) ? "snapshot" : (goLive ? "live" : (wasLive ? "confirm" : "catchup"))

        logger.info("[\(self.shapeName)] HTTP \(httpResponse.statusCode), \(data.count) bytes, \(kind), \(elapsedMs)ms")
        SyncDebug.shared.log("[\(shapeName)] HTTP \(httpResponse.statusCode), \(data.count)B, \(kind) \(elapsedMs)ms")
        // EXP-1676: a 2xx without Electric's headers is not the server (a
        // captive portal, a maintenance or SPA fallback page): no success.
        let fromElectric = Self.isElectricResponse(httpResponse)
        SyncDebug.shared.reportShape(
            name: shapeName, httpStatus: httpResponse.statusCode, isLive: wasLive, accountId: accountId,
            fromElectric: fromElectric
        )

        if httpResponse.statusCode == 409 {
            // The shape rotated. Electric sends the replacement handle in the
            // response header — persist it with a needs_refetch marker instead
            // of deleting the row, so the refetch targets the new handle and a
            // quit before it lands still resumes into the atomic replacement.
            // Don't delete table data yet — leave stale rows visible until the
            // next poll re-fetches and replaces them atomically.
            let newHandle = httpResponse.value(forHTTPHeaderField: "electric-handle") ?? ""
            try await pool.write { db in
                try ElectricOffset(
                    shape: shapeName, handle: newHandle, offset: initialOffset,
                    needsRefetch: true, isLive: false
                ).save(db)
            }
            return PollResult(shouldPause: true, cursor: nil)
        }

        // EXP-624: a 400 is Electric refusing the REQUEST we hold state for —
        // a shape definition or handle it no longer recognises. That is
        // deterministic: retrying the same handle/offset at backoff fails
        // forever (`isSchemaError` only matches SQLite messages, so nothing
        // else rescues it). Treat it exactly like a 409 rotation — drop the
        // handle, mark needs_refetch and resnapshot on the next poll — which
        // costs one extra snapshot in the worst case and unwedges the shape in
        // the expected one. #EXP-2399: but at backoff: a server that keeps
        // answering 400 (a bad column, a deploy in progress) must not get a
        // resnapshot every 500ms from every phone.
        if httpResponse.statusCode == 400 {
            let newHandle = httpResponse.value(forHTTPHeaderField: "electric-handle") ?? ""
            logger.warning("[\(self.shapeName)] HTTP 400 — resnapshotting shape")
            SyncDebug.shared.log("[\(shapeName)] HTTP 400, resnapshot")
            try await pool.write { db in
                try ElectricOffset(
                    shape: shapeName, handle: newHandle, offset: initialOffset,
                    needsRefetch: true, isLive: false
                ).save(db)
            }
            return PollResult(shouldPause: true, backOff: true, cursor: nil)
        }

        // Dead-session gate: shape reads always carry the bearer, so a 401 is
        // the server rejecting this account's credential (deleted user, revoked
        // session). Trip the gate for the owning account only — SyncManager
        // clears its token, which cancels this pipeline and lands the app on
        // LoginView instead of retrying a dead session until the user reinstalls.
        if httpResponse.statusCode == 401 {
            SessionGate.shared.invalidate(accountId: accountId)
            throw ShapeError.unauthorized
        }

        // Client-version gate (EXP-104): this build is below THIS server's
        // minimum. Trip the update gate for the owning account only (REV2-43 —
        // defensive decode, min/latest may be absent) and throw so run() can
        // stop this shape's loop permanently.
        if httpResponse.statusCode == 426 {
            let info = try? JSONDecoder().decode(ClientUpgradeResponse.self, from: data)
            await UpdateGate.shared.trigger(accountId: accountId, min: info?.min, latest: info?.latest)
            throw ShapeError.upgradeRequired
        }

        // #EXP-1623: a 404 is a server OLDER than this build that does not
        // serve the shape yet (a client released ahead of its web deploy).
        // Only this shape waits; it never reads as "can't reach the server".
        if httpResponse.statusCode == 404 {
            throw ShapeError.unknownShape
        }

        guard (200...299).contains(httpResponse.statusCode) else {
            throw ShapeError.httpError(httpResponse.statusCode)
        }
        guard fromElectric else { throw ShapeError.notElectric(httpResponse.statusCode) }

        // EXP-656: a devices poll that came back is this client's own evidence
        // that its presence rows are current — stamped here rather than
        // observed off GRDB because a healthy catch-up answers a bare
        // `up-to-date` and writes no rows at all.
        if shapeName == SyncFreshness.devicesShapeName {
            SyncFreshness.shared.recordDevicesPoll(accountId: accountId)
        }

        let handle = httpResponse.value(forHTTPHeaderField: "electric-handle")
        let offset = httpResponse.value(forHTTPHeaderField: "electric-offset")

        // After a 409 / inline must-refetch, this is the re-fetch with fresh
        // data. A leading .mustRefetch makes the apply DELETE + INSERT in one
        // transaction — ValueObservation never sees an empty table. A first
        // snapshot (no cursor) replaces the table too. #EXP-2744: a
        // changes-only stream holds no snapshot to replace with; its reader
        // reloads its subsets instead.
        let isSnapshot = shapeSnapshotReplacesTable(saved)
        let applied: AppliedBody
        do {
            applied = try await pool.write { db in
                try self.applyBody(
                    data, db: db, wipe: isSnapshot && !self.changesOnly,
                    saved: saved, handle: handle, offset: offset, wasLive: wasLive, refetching: refetching
                )
            }
        } catch is SnapshotRefetch {
            // A must-refetch inside a snapshot's body: its transaction rolled
            // back (the old rows stay) and the marker re-snapshots.
            try await pool.write { db in try ElectricOffset.refetch(shape: self.shapeName).save(db) }
            return PollResult(shouldPause: true, cursor: nil)
        }
        if applied.rows > 0 {
            logger.info("[\(self.shapeName)] \(applied.messages) msgs (\(applied.inserts) ins, \(applied.updates) upd, \(applied.partials) partial)")
            SyncDebug.shared.log("[\(shapeName)] \(applied.inserts) ins, \(applied.updates) upd, \(applied.partials) partial")
        }

        // Handle inline must-refetch control message in the response body:
        // the rows around it were applied, the row is marked needs_refetch (no
        // handle — the old one is dead) in the same transaction, and the next
        // poll replaces all rows atomically.
        if applied.mustRefetch {
            return PollResult(shouldPause: true, cursor: nil)
        }
        if isSnapshot, changesOnly, let onFreshStream { Task { await onFreshStream() } }

        // Pace the loop when a non-live poll made no progress, so a response
        // that never reaches up-to-date can't spin-request.
        // Keyed on goLive, not wasLive: a freshness-confirming poll is non-live
        // too, so if one ever came back empty without up-to-date it must be
        // paced like any other no-progress poll rather than spin-requesting.
        return PollResult(
            shouldPause: !goLive && !applied.upToDate && applied.messages == 0,
            cursor: httpResponse.value(forHTTPHeaderField: "electric-cursor")
        )
    }

    /// What one response's apply did: the controls seen, the messages decoded
    /// and the data ops among them.
    struct AppliedBody {
        var upToDate = false
        var mustRefetch = false
        var messages = 0
        var inserts = 0
        var updates = 0
        var partials = 0
        var deletes = 0
        var rows: Int { inserts + updates + partials + deletes }
    }

    /// A must-refetch inside a snapshot's body: aborts (rolls back) its transaction.
    struct SnapshotRefetch: Error {}

    /// #ERR-54: decodes `body` one message at a time and applies it in
    /// batches of at most `shapeApplyBatch`, inside the caller's ONE
    /// transaction: a response is still an atomic write (a decode error half
    /// way rolls all of it back, a snapshot's wipe and its rows land
    /// together), but at most one batch of decoded rows is alive.
    ///
    /// EXP-1358: the offset row rides the same transaction (one commit per
    /// poll, never two), and a poll that moved nothing — the bare
    /// `up-to-date` every ~20s live hold answers with — writes no offset.
    /// Every write to `electric_offsets` re-fires each observation that reads
    /// a shape's `isLive`, so 26 shapes used to tick the issue list, the inbox
    /// and every open issue once a second while idle.
    func applyBody(
        _ body: Data, db: Database, wipe: Bool, saved: ElectricOffset?,
        handle: String?, offset: String?, wasLive: Bool, refetching: Bool
    ) throws -> AppliedBody {
        var applied = AppliedBody()
        var reader = ShapeBodyReader(body)
        var batch: [ShapeMessage<T>] = []
        batch.reserveCapacity(min(shapeApplyBatch, 64))
        if wipe { batch.append(.mustRefetch) }
        while let element = try reader.next() {
            guard let message = try decodeElement(element) else { continue }
            applied.messages += 1
            switch message {
            case .mustRefetch:
                applied.mustRefetch = true
                if wipe { throw SnapshotRefetch() }
                continue
            case .upToDate: applied.upToDate = true
            case .insert: applied.inserts += 1
            case .update: applied.updates += 1
            case .partialUpdate: applied.partials += 1
            case .delete: applied.deletes += 1
            }
            batch.append(message)
            if batch.count >= shapeApplyBatch {
                try applyMessages(db, batch)
                batch.removeAll(keepingCapacity: true)
            }
        }
        if !batch.isEmpty { try applyMessages(db, batch) }

        if applied.mustRefetch {
            try ElectricOffset(
                shape: shapeName, handle: "", offset: initialOffset,
                needsRefetch: true, isLive: false
            ).save(db)
        } else if let handle, let offset {
            // Only up-to-date flips the shape live — snapshot-end merely closes
            // a snapshot chunk and catch-up polls must stay non-live until
            // Electric says we reached head.
            let live = applied.upToDate || (wasLive && !refetching)
            let next = ElectricOffset(
                shape: shapeName, handle: handle, offset: offset,
                needsRefetch: false, isLive: live
            )
            if !Self.sameOffset(saved, next) { try next.save(db) }
        }
        return applied
    }

    /// One poll's query: an initial snapshot / post-409 refetch from
    /// `offset=-1` (with the replacement handle Electric sent on the 409,
    /// when there is one), else a resume from the saved cursor, live once
    /// the snapshot completed. #EXP-2744: a changes-only reader says so on
    /// every request, and starts at the head of the log.
    static func queryItems(
        saved: ElectricOffset?, goLive: Bool, cursor: String?, changesOnly: Bool
    ) -> [URLQueryItem] {
        var query: [URLQueryItem]
        if let saved, !saved.needsRefetch {
            query = [
                URLQueryItem(name: "offset", value: saved.offset),
                URLQueryItem(name: "handle", value: saved.handle),
            ]
            // Only long-poll live once the snapshot completed (up-to-date
            // seen); catch-up polls stay non-live per the Electric protocol.
            if goLive {
                query.append(URLQueryItem(name: "live", value: "true"))
                // EXP-656: echo back the cursor the previous response handed
                // us, so a live request is never answered from an
                // intermediary's cache (desktop parity). No functional effect
                // behind our own `no-store` shape proxy.
                if let cursor, !cursor.isEmpty {
                    query.append(URLQueryItem(name: "cursor", value: cursor))
                }
            }
        } else {
            // #EXP-2744: a changes-only stream starts at the log's head
            // (`now`): from `-1` it would replay every change the shape's log
            // ever kept (10 MB on a seeded stack of 6k sessions).
            query = [URLQueryItem(name: "offset", value: changesOnly ? "now" : initialOffset)]
            if let handle = saved?.handle, !handle.isEmpty {
                query.append(URLQueryItem(name: "handle", value: handle))
            }
        }
        if changesOnly { query.append(URLQueryItem(name: "log", value: "changes_only")) }
        return query
    }

    /// Whether the persisted offset row already says exactly what the
    /// response did — then the poll persists nothing (EXP-1358).
    static func sameOffset(_ saved: ElectricOffset?, _ next: ElectricOffset) -> Bool {
        guard let saved else { return false }
        return saved.handle == next.handle && saved.offset == next.offset
            && saved.needsRefetch == next.needsRefetch && saved.isLive == next.isLive
    }

    // Internal (not private) so ExpCoreTests can lock the wire-format mapping
    // (controls incl. snapshot-end, type-aware entity decoding, raw partial
    // updates).
    func decodeMessages(_ data: Data) throws -> [ShapeMessage<T>] {
        var reader = ShapeBodyReader(data)
        var out: [ShapeMessage<T>] = []
        while let element = try reader.next() {
            if let message = try decodeElement(element) { out.append(message) }
        }
        return out
    }

    /// One element of a response. Electric sends a JSON array of message
    /// objects: each is parsed with JSONSerialization, then its value
    /// re-encoded for type-aware Codable decoding: every column arrives as a
    /// JSON string, and the entities' wire decoders accept both the string
    /// and native-scalar forms per field (see WireDecoding.swift) — no
    /// whole-row blind coercion. An element that is not a JSON object fails
    /// the poll (REV-15, Android parity): returning no messages let the poll
    /// persist the response's offset and skip every row in it for good.
    private func decodeElement(_ element: Data) throws -> ShapeMessage<T>? {
        // The whole response decodes inside one write closure: drain each
        // message's Foundation temporaries now, not when the response ends.
        try autoreleasepool {
            guard let dict = try? JSONSerialization.jsonObject(with: element) as? [String: Any] else {
                logger.warning("[\(self.shapeName)] message decode failed")
                throw ShapeError.malformedBody
            }
            return mapRawDict(dict)
        }
    }

    private func mapRawDict(_ dict: [String: Any]) -> ShapeMessage<T>? {
        let headers = dict["headers"] as? [String: Any] ?? [:]

        if let control = headers["control"] as? String {
            switch control {
            case "up-to-date": return .upToDate
            case "must-refetch": return .mustRefetch
            // Chunk boundary of a multi-response snapshot — recognized but
            // carries no data; liveness is gated on up-to-date, never on
            // snapshot-end.
            case "snapshot-end": return nil
            default: return nil
            }
        }

        guard let operation = headers["operation"] as? String,
              let key = dict["key"] as? String else {
            return nil
        }

        let rawValue = dict["value"] as? [String: Any]

        let decodedValue: T? = {
            guard let value = rawValue else { return nil }
            guard let jsonData = try? JSONSerialization.data(withJSONObject: value) else { return nil }
            // Single strict decode: the entities' per-field wire decoders accept
            // both string and native-scalar column values, so a well-formed full
            // row always decodes. A failure here is a genuine bad/partial row —
            // surfaced as a loud decode drop (reportDecodeDrop) rather than
            // silently coerced, which matches Android.
            return try? JSONDecoder().decode(T.self, from: jsonData)
        }()

        switch operation {
        case "insert":
            guard let value = decodedValue else {
                // A full-row insert that failed to decode used to vanish
                // silently. Surface it (the row re-arrives on the next refetch).
                if rawValue != nil {
                    SyncDebug.shared.reportDecodeDrop(name: shapeName, key: key)
                }
                return nil
            }
            return .insert(key: key, value: value)
        case "update":
            if let value = decodedValue {
                return .update(key: key, value: value)
            }
            // A partial (changed-columns-only) update can't decode to a full T.
            // Carry the RAW wire dict as the partial payload — the apply side
            // owns type conversion (SQLite affinity for numerics, boolCols for
            // booleans). Coercing here is what used to corrupt TEXT columns
            // (a title "true" stored as the integer 1).
            guard let rawValue else { return nil }
            guard let columnData = try? JSONSerialization.data(withJSONObject: rawValue) else { return nil }
            return .partialUpdate(key: key, columns: columnData)
        case "delete":
            return .delete(key: key, value: decodedValue)
        default:
            return nil
        }
    }
}

public enum ShapeError: Error {
    case invalidResponse
    case unauthorized
    /// The server rejected this client version (HTTP 426, EXP-104). run() stops
    /// the shape loop for good on this case.
    case upgradeRequired
    case httpError(Int)
    /// EXP-1676: a 2xx that is not Electric's (no `electric-*` headers).
    case notElectric(Int)
    /// #EXP-1623: HTTP 404, the server does not serve this shape (yet);
    /// run() re-asks every `unknownShapeRetry`.
    case unknownShape
    /// #ERR-54: a 2xx body that is not a JSON array of message objects
    /// (proxy mangling, a truncated download): a poll error, retried from the
    /// same offset, never an empty batch.
    case malformedBody
}

/// The poll from `saved` is a snapshot that REPLACES the table: a
/// post-409 refetch, or a first snapshot with no cursor at all. Rows the
/// table holds without a cursor (an older build that never stored this
/// shape's, a reset offsets table) would otherwise outlive their deletion
/// on the server: a deleted conversation's messages showed twice next to
/// the new one's (Android `ShapeClient`, the same rule).
func shapeSnapshotReplacesTable(_ saved: ElectricOffset?) -> Bool {
    saved == nil || saved?.needsRefetch == true
}
