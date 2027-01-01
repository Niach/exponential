import Foundation
import GRDB
import Observation
import os

private let logger = Logger(subsystem: "at.exponential", category: "PhoneRunner")

// #EXP-2746 (fixtures/phone-runner.json): THE phone runner of this install.
// While the owner's switch is on it registers the phone as a `devices` row
// (kind phone, the local agent once a model is downloaded), binds the eNet
// install to it, heartbeats every `heartbeatSeconds`, and takes the sessions
// targeted at the phone one turn at a time (`plan_pickup`): claim / consume,
// report running, `LocalRunner.send`, the reply SEALED (`sessions.reply`),
// report idle. The limits hold new turns (`hold_reason`). The app keeps it
// while open; a BGProcessingTask runs it in the background.

/// A model download in progress.
public struct PhoneModelDownload: Equatable, Sendable {
    public let modelId: String
    public var received: UInt64
}

@MainActor
@Observable
public final class PhoneRunnerHost {
    public private(set) var settings: PhoneRunnerSettings
    /// The catalog with this phone's state (`LocalRunner.models`).
    public private(set) var models: [LocalModelInfo] = []
    public private(set) var downloading: PhoneModelDownload?
    public private(set) var runningSessionId: String?
    public private(set) var conditions: PhoneConditions

    private let server: PhoneRunnerServer
    private let db: DatabaseManager
    private let store: PhoneRunnerSettingsStore
    private let installNode: InstallNodeCoordinator?
    private let activeAccountId: @Sendable () -> String?
    private let sealer: @Sendable () -> SessionSealer?
    private let opener: SealedOpener
    private let readConditions: @MainActor () -> PhoneConditions
    private let label: String
    private let version: String
    public let runner: LocalRunner
    private let ramBytes = ProcessInfo.processInfo.physicalMemory

    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var ticking = false
    @ObservationIgnored private var lastBeat: [String: ContinuousClock.Instant] = [:]
    /// Per account: whether the last register advertised the agent.
    @ObservationIgnored private var registeredWithAgent: [String: Bool] = [:]
    /// The accounts whose install registered bound to the row in this process.
    @ObservationIgnored private var bound: Set<String>
    @ObservationIgnored private var launched: Set<String> = []

    public init(
        server: PhoneRunnerServer,
        db: DatabaseManager,
        installNode: InstallNodeCoordinator?,
        activeAccountId: @escaping @Sendable () -> String?,
        sealer: @escaping @Sendable () -> SessionSealer?,
        opener: SealedOpener = .shared,
        label: String,
        version: String,
        dataDir: URL,
        store: PhoneRunnerSettingsStore = .shared,
        conditions: @escaping @MainActor () -> PhoneConditions = { PhoneConditionsReader.read() }
    ) {
        self.server = server
        self.db = db
        self.installNode = installNode
        self.activeAccountId = activeAccountId
        self.sealer = sealer
        self.opener = opener
        self.label = label
        self.version = version
        self.store = store
        self.readConditions = conditions
        try? FileManager.default.createDirectory(at: dataDir, withIntermediateDirectories: true)
        self.runner = LocalRunner(dataDir: dataDir.path)
        let settings = store.value
        self.settings = settings
        self.conditions = conditions()
        // The install registered at launch with the binding of the stored
        // settings (`PhoneRunnerSettings.boundDeviceId`).
        self.bound = settings.enabled ? Set(settings.registeredAccounts) : []
        installNode?.setDeviceBinding { accountId in store.value.boundDeviceId(accountId: accountId) }
        refreshModels()
    }

    // MARK: - What the views read

    public var readyModels: [String] {
        models.filter { $0.status == .ready }.map(\.id)
    }

    public var hasModel: Bool { !readyModels.isEmpty }

    /// The active model as reported: the picked one when downloaded, else
    /// the first downloaded.
    public var activeModel: String? {
        PhoneRunnerSpec.pickModel(session: nil, active: settings.activeModel, ready: readyModels)
    }

    public var limits: RunnerLimits {
        RunnerLimits(
            enabled: settings.enabled,
            onlyWhileCharging: settings.onlyWhileCharging,
            minBatteryPercent: UInt8(clamping: settings.minBatteryPercent),
            pauseWhenHot: settings.pauseWhenHot
        )
    }

    public var hold: String? {
        holdReason(limits: limits, conditions: conditions).map(Self.holdKey)
    }

    public var status: PhoneRunnerSpec.Status {
        PhoneRunnerSpec.status(enabled: settings.enabled, hasModel: hasModel, hold: hold, running: runningSessionId != nil)
    }

    /// `models_report(...)` (the devices row's `models`, the Models section).
    public var modelsJson: String {
        modelsReport(
            models: models,
            downloading: downloading?.modelId,
            received: downloading?.received ?? 0,
            active: activeModel,
            ramBytes: ramBytes,
            freeBytes: Self.freeBytes()
        )
    }

    public var report: DeviceModels.Report? { DeviceModels.Report.decode(json: modelsJson) }

    public nonisolated static func holdKey(_ reason: HoldReason) -> String {
        switch reason {
        case .off: return "off"
        case .notCharging: return "notCharging"
        case .lowBattery: return "lowBattery"
        case .lowPower: return "lowPower"
        case .tooHot: return "tooHot"
        }
    }

    // MARK: - The owner's settings

    /// Launch: runs when the switch was left on.
    public func start() {
        if settings.enabled { startLoop() }
    }

    public func setEnabled(_ on: Bool) {
        update { $0.enabled = on }
        if on {
            startLoop()
        } else {
            // The row goes offline (no heartbeat); nothing is deleted.
            loop?.cancel()
            loop = nil
            registeredWithAgent = [:]
        }
    }

    public func setOnlyWhileCharging(_ on: Bool) { update { $0.onlyWhileCharging = on } }
    public func setPauseWhenHot(_ on: Bool) { update { $0.pauseWhenHot = on } }
    public func setStopBelow(_ percent: Int) { update { $0.minBatteryPercent = percent } }

    private func update(_ change: (inout PhoneRunnerSettings) -> Void) {
        settings = store.update(change)
        conditions = readConditions()
    }

    // MARK: - Models (device-models.json actions, on the device itself)

    public func refreshModels() {
        models = runner.models(ramBytes: ramBytes)
    }

    public func info(modelId: String) -> LocalModelInfo? { models.first { $0.id == modelId } }

    /// The consent dialog's Download: `accept`, then the download with
    /// progress (blocking, off the main thread). Throws the core's refusal.
    public func download(modelId: String) async throws {
        guard downloading == nil else { return }
        let runner = runner
        try await Task.detached { try runner.accept(modelId: modelId) }.value
        downloading = PhoneModelDownload(modelId: modelId, received: 0)
        let observer = DownloadProgress { done in
            Task { @MainActor in self.progressed(modelId: modelId, received: done) }
        }
        defer {
            downloading = nil
            refreshModels()
            Task { await self.beatNow() }
        }
        try await Task.detached { try runner.download(modelId: modelId, observer: observer) }.value
        if settings.activeModel == nil { update { $0.activeModel = modelId } }
    }

    private func progressed(modelId: String, received: UInt64) {
        guard downloading?.modelId == modelId else { return }
        downloading?.received = received
    }

    public func activate(modelId: String) {
        update { $0.activeModel = modelId }
        Task { await beatNow() }
    }

    public func remove(modelId: String) async throws {
        let runner = runner
        try await Task.detached { try runner.remove(modelId: modelId) }.value
        if settings.activeModel == modelId { update { $0.activeModel = nil } }
        refreshModels()
        await beatNow()
    }

    // MARK: - The loop

    private func startLoop() {
        guard loop == nil else { return }
        loop = Task { [weak self] in
            while !Task.isCancelled {
                guard let self, self.settings.enabled else { return }
                await self.tick()
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    /// The background window (BGProcessingTask): ticks until the system
    /// ends it (the task is cancelled).
    public func runInBackground() async {
        while !Task.isCancelled, settings.enabled {
            await tick()
            try? await Task.sleep(for: .seconds(5))
        }
    }

    /// One pass: register when due, heartbeat when due, then a turn when
    /// the phone is free and not held.
    public func tick() async {
        guard !ticking, settings.enabled, let accountId = activeAccountId() else { return }
        ticking = true
        defer { ticking = false }
        conditions = readConditions()
        guard await registerIfDue(accountId: accountId) else { return }
        let now = ContinuousClock.now
        if let last = lastBeat[accountId], now - last < .seconds(PhoneRunnerSpec.heartbeatSeconds) {
            // Not due.
        } else {
            await heartbeat(accountId: accountId)
        }
        if runningSessionId == nil, hasModel, hold == nil {
            await pickup(accountId: accountId)
        }
    }

    /// The doctor and models changed: register (agents moved) or beat now.
    private func beatNow() async {
        guard settings.enabled, let accountId = activeAccountId() else { return }
        conditions = readConditions()
        guard await registerIfDue(accountId: accountId) else { return }
        await heartbeat(accountId: accountId)
    }

    /// Registers on `accountId` once per launch and whenever the agents it
    /// advertises changed; binds the install to the row the first time.
    private func registerIfDue(accountId: String) async -> Bool {
        if registeredWithAgent[accountId] == hasModel { return true }
        let launch = !launched.contains(accountId)
        let input = PhoneRunnerSpec.registerInput(
            deviceId: settings.deviceId, label: label, version: version, launch: launch, hasModel: hasModel,
            status: status, modelsJson: modelsJson, at: Date()
        )
        do {
            try await server.register(accountId: accountId, input)
        } catch {
            logger.error("devices.register failed: \(error.localizedDescription, privacy: .public)")
            return false
        }
        launched.insert(accountId)
        registeredWithAgent[accountId] = hasModel
        lastBeat[accountId] = .now
        if !settings.registeredAccounts.contains(accountId) {
            update { $0.registeredAccounts.append(accountId) }
        }
        if !bound.contains(accountId) {
            bound.insert(accountId)
            await installNode?.rebind(accountId: accountId)
        }
        return true
    }

    private func heartbeat(accountId: String) async {
        let live = runningSessionId.map { [$0] } ?? []
        let input = PhoneHeartbeatInput(
            deviceId: settings.deviceId, activeSessions: live.count, liveSessionIds: live,
            doctor: PhoneRunnerSpec.doctor(status, at: Date()), models: WireJSON(json: modelsJson)
        )
        do {
            try await server.heartbeat(accountId: accountId, input)
            lastBeat[accountId] = .now
        } catch {
            logger.error("devices.heartbeat failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    // MARK: - Pickup

    private struct Snapshot: Sendable {
        var sessions: [PickupSession] = []
        var messages: [PickupMessage] = []
        var models: [String: String] = [:]
    }

    private func pickup(accountId: String) async {
        guard let pool = try? db.pool(forAccountId: accountId) else { return }
        let deviceId = settings.deviceId
        let snapshot: Snapshot
        do {
            snapshot = try await pool.read { db in
                let rows = try SessionEntity.fetchAll(db, sql: """
                    SELECT * FROM "sessions" WHERE "device_id" = ? AND "cli" = ? AND "status" <> 'ended'
                    """, arguments: [deviceId, PhoneRunnerSpec.agent])
                guard !rows.isEmpty else { return Snapshot() }
                let marks = Array(repeating: "?", count: rows.count).joined(separator: ", ")
                let lines = try MessageEntity.fetchAll(db, sql: """
                    SELECT * FROM "messages" WHERE "session_id" IN (\(marks)) AND "consumed_at" IS NULL
                    ORDER BY "created_at", "id"
                    """, arguments: StatementArguments(rows.map(\.id)))
                return Snapshot(
                    sessions: rows.map {
                        PickupSession(
                            id: $0.id, rootId: $0.rootId, parentId: $0.parentId, deviceId: $0.deviceId,
                            cli: $0.cli, model: $0.model, status: $0.status
                        )
                    },
                    messages: lines.compactMap { line in
                        line.sessionId.map {
                            PickupMessage(
                                id: line.id, sessionId: $0, authorKind: line.authorKind,
                                cardKind: Self.cardKind(line.card), consumedAt: line.consumedAt
                            )
                        }
                    }
                )
            }
        } catch {
            logger.error("pickup read failed: \(error.localizedDescription, privacy: .public)")
            return
        }
        guard !snapshot.sessions.isEmpty else { return }
        let plan = planPickup(
            deviceId: deviceId, sessions: snapshot.sessions, messages: snapshot.messages, running: [],
            limits: limits, conditions: conditions
        )
        guard let step = plan.step else { return }
        switch step {
        case let .start(sessionId, model):
            await start(accountId: accountId, sessionId: sessionId, model: model)
        case let .continue(sessionId, model, messageIds):
            await proceed(accountId: accountId, sessionId: sessionId, model: model, messageIds: messageIds)
        }
    }

    /// A card's kind (its clear part); nil = a plain line.
    nonisolated static func cardKind(_ json: String?) -> String? {
        guard let json, !json.isEmpty, json != "null" else { return nil }
        let object = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any]
        return object?["kind"] as? String ?? "card"
    }

    /// `start`: claim, then the session's first input is the turn.
    private func start(accountId: String, sessionId: String, model: String?) async {
        do {
            try await server.claim(accountId: accountId, sessionId: sessionId, deviceId: settings.deviceId)
        } catch {
            logger.error("sessions.claim failed: \(error.localizedDescription, privacy: .public)")
            return
        }
        let lines = await readLines(accountId: accountId, sessionId: sessionId) { lines in
            lines.first { $0.card == nil && ($0.authorKind == "user" || ($0.authorSessionId.map { $0 != sessionId } ?? false)) }
                .map { [$0] } ?? []
        }
        await turn(accountId: accountId, sessionId: sessionId, model: model, lines: lines, inputIds: Set(lines.map(\.id)))
    }

    /// `continue`: consume the queued lines first; they are the turn.
    private func proceed(accountId: String, sessionId: String, model: String?, messageIds: [String]) async {
        do {
            try await server.consume(accountId: accountId, sessionId: sessionId, messageIds: messageIds)
        } catch {
            logger.error("sessions.consume failed: \(error.localizedDescription, privacy: .public)")
            return
        }
        let ids = Set(messageIds)
        let lines = await readLines(accountId: accountId, sessionId: sessionId) { lines in lines.filter { ids.contains($0.id) } }
        await turn(accountId: accountId, sessionId: sessionId, model: model, lines: lines, inputIds: ids)
    }

    private struct Line: Sendable {
        let id: String
        let authorKind: String
        let authorSessionId: String?
        let card: String?
        let body: String
        let row: SealedRow
    }

    @ObservationIgnored private var earlierLines: [Line] = []

    /// The session's lines in order: `pick` chooses the turn's; the rest
    /// before them are its earlier conversation (kept for `send`).
    private func readLines(accountId: String, sessionId: String, pick: @Sendable ([Line]) -> [Line]) async -> [Line] {
        guard let pool = try? db.pool(forAccountId: accountId) else { return [] }
        let lines = (try? await pool.read { db in
            try MessageEntity.fetchAll(db, sql: """
                SELECT * FROM "messages" WHERE "session_id" = ? ORDER BY "created_at", "id"
                """, arguments: [sessionId]).map {
                Line(id: $0.id, authorKind: $0.authorKind, authorSessionId: $0.authorSessionId, card: $0.card, body: $0.body, row: $0.sealedRow)
            }
        }) ?? []
        let picked = pick(lines)
        let first = picked.first.flatMap { line in lines.firstIndex { $0.id == line.id } } ?? lines.count
        earlierLines = Array(lines[..<first].filter { $0.card == nil }.suffix(20))
        return picked
    }

    /// The person's lines opened with the tree key (asked for when missing,
    /// waited for a little).
    private func open(_ lines: [Line]) async -> [String]? {
        for attempt in 0..<10 {
            let opened = lines.map { opener.body($0.body, row: $0.row).content }
            if opened.allSatisfy({ $0 != nil }) { return opened.compactMap { $0 } }
            if attempt < 9 { try? await Task.sleep(for: .seconds(2)) }
        }
        return nil
    }

    /// One turn: report running, the model, `send`, the sealed reply,
    /// report idle.
    private func turn(accountId: String, sessionId: String, model: String?, lines: [Line], inputIds: Set<String>) async {
        guard !lines.isEmpty else { return }
        let deviceId = settings.deviceId
        runningSessionId = sessionId
        defer { runningSessionId = nil }
        try? await server.report(accountId: accountId, PhoneReportInput(sessionId: sessionId, deviceId: deviceId, status: "running", busy: true))
        // A line this install cannot open (no tree key yet) is no turn.
        guard let texts = await open(lines) else {
            logger.error("the input of \(sessionId, privacy: .public) stays locked")
            try? await server.report(accountId: accountId, PhoneReportInput(sessionId: sessionId, deviceId: deviceId, status: "idle", busy: false))
            return
        }
        let earlier = earlierLines.compactMap { line -> EarlierLine? in
            opener.body(line.body, row: line.row).content.map { EarlierLine(fromPerson: line.authorKind == "user", text: $0) }
        }
        let reply = await run(sessionId: sessionId, model: model, earlier: earlier, text: PhoneRunnerSpec.turnText(texts))
        if !reply.isEmpty {
            await sendReply(accountId: accountId, sessionId: sessionId, text: reply)
        }
        try? await server.report(accountId: accountId, PhoneReportInput(sessionId: sessionId, deviceId: deviceId, status: "idle", busy: false))
    }

    /// The model's answer, or `copy.failed` + the error.
    private func run(sessionId: String, model: String?, earlier: [EarlierLine], text: String) async -> String {
        guard let modelId = PhoneRunnerSpec.pickModel(session: model, active: settings.activeModel, ready: readyModels) else {
            return PhoneRunnerSpec.Copy.failed + PhoneRunnerSpec.line(.noModel)
        }
        let runner = runner
        do {
            try await Task.detached(priority: .userInitiated) { try runner.load(modelId: modelId) }.value
        } catch {
            return PhoneRunnerSpec.Copy.failed + Self.reason(error)
        }
        let outcome: TurnOutcome = await withCheckedContinuation { continuation in
            let observer = TurnCollector { continuation.resume(returning: $0) }
            Task.detached(priority: .userInitiated) {
                do {
                    try runner.send(sessionId: sessionId, system: phoneSystem(), earlier: earlier, text: text, observer: observer)
                } catch {
                    observer.finish(TurnOutcome(reply: "", error: Self.reason(error)))
                }
            }
        }
        if let error = outcome.error { return PhoneRunnerSpec.Copy.failed + error }
        return outcome.reply
    }

    public nonisolated static func reason(_ error: Error) -> String {
        if case let RunnerError.Failed(reason) = error { return reason }
        return error.localizedDescription
    }

    /// `sessions.reply`, sealed through the app's sealer (the key holder
    /// may need a moment for a tree it just joined).
    private func sendReply(accountId: String, sessionId: String, text: String) async {
        for attempt in 0..<3 {
            if let body = await sealer()?.replyBody(accountId: accountId, sessionId: sessionId, text: text) {
                do {
                    try await server.reply(accountId: accountId, sessionId: sessionId, body: body)
                } catch {
                    logger.error("sessions.reply failed: \(error.localizedDescription, privacy: .public)")
                }
                return
            }
            if attempt < 2 { try? await Task.sleep(for: .seconds(3)) }
        }
        logger.error("the reply of \(sessionId, privacy: .public) could not be sealed")
    }

    // MARK: - Helpers

    nonisolated static func freeBytes() -> UInt64? {
        let url = URL(fileURLWithPath: NSHomeDirectory())
        let values = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return values?.volumeAvailableCapacityForImportantUsage.map { UInt64(max(0, $0)) }
    }
}

/// A turn's end: the reply, or the error the core reported.
struct TurnOutcome: Sendable {
    let reply: String
    let error: String?
}

/// Collects a turn's events and resumes once on `Ended` (an `Error`
/// comes before it).
final class TurnCollector: TurnObserver, @unchecked Sendable {
    private let lock = NSLock()
    private var error: String?
    private var done: (@Sendable (TurnOutcome) -> Void)?

    init(_ done: @escaping @Sendable (TurnOutcome) -> Void) {
        self.done = done
    }

    func onEvent(event: TurnEvent) {
        switch event {
        case let .error(message):
            lock.withLock { if error == nil { error = message } }
        case let .ended(reply):
            let error = lock.withLock { self.error }
            finish(TurnOutcome(reply: reply, error: error))
        default:
            break
        }
    }

    func finish(_ outcome: TurnOutcome) {
        let done = lock.withLock { () -> (@Sendable (TurnOutcome) -> Void)? in
            defer { self.done = nil }
            return self.done
        }
        done?(outcome)
    }
}

/// A download's progress to the host (never cancels).
final class DownloadProgress: DownloadObserver, @unchecked Sendable {
    private let progress: @Sendable (UInt64) -> Void
    private var last = Date.distantPast

    init(_ progress: @escaping @Sendable (UInt64) -> Void) {
        self.progress = progress
    }

    func onProgress(done: UInt64, total: UInt64) -> Bool {
        let now = Date()
        if now.timeIntervalSince(last) >= 0.25 || done >= total {
            last = now
            progress(done)
        }
        return true
    }
}
