import Foundation
import Observation

/// One answer, decision or dismiss of a waiting card (`sessions.answer`), as
/// the outbox stores and sends it.
public struct CardAnswer: Codable, Equatable, Sendable {
    public let messageId: String
    /// nil = a dismiss.
    let input: AnswerMessageInput?
    /// The answer never leaves in clear (a sealed push).
    let sealedOnly: Bool

    public init(
        messageId: String, answer: String? = nil, decision: PlanDecision? = nil, fresh: Bool = false,
        feedback: String? = nil, answers: CardAnswers? = nil, surfaceData: CardJSON? = nil,
        attachmentIds: [String]? = nil, annotations: [Annotation] = [], sealedOnly: Bool = false
    ) {
        self.messageId = messageId
        self.input = AnswerMessageInput(
            messageId: messageId, answer: answer, decision: decision,
            fresh: decision == .approved && fresh ? true : nil, feedback: feedback,
            answers: answers, surfaceData: surfaceData,
            attachmentIds: attachmentIds?.isEmpty == false ? attachmentIds : nil,
            annotations: annotations.isEmpty ? nil : annotations.compactMap { CardJSON(any: $0.jsonObject) }
        )
        self.sealedOnly = sealedOnly
    }

    private init(dismissing messageId: String) {
        self.messageId = messageId
        input = nil
        sealedOnly = false
    }

    public static func dismiss(messageId: String) -> CardAnswer { CardAnswer(dismissing: messageId) }

    /// The failed action's words (`Couldn't <verb> <thing>`).
    public var verb: String { input == nil ? "dismiss" : "answer" }
    public var thing: String { input == nil ? "the card" : input?.decision == nil ? "the question" : "the plan" }
}

/// #EXP-2937 (transport-errors.json THE ANSWER OUTBOX): every answer, decision
/// and dismiss of a waiting card goes through here. It is written to `file`
/// BEFORE it is sent and leaves it only when the server took or refused it; the
/// send runs on its own task, so a closed screen cancels nothing.
@MainActor
@Observable
public final class AnswerOutbox {
    /// The app's one; `configure` gives it its server.
    public static let shared = AnswerOutbox()

    public struct Entry: Codable, Equatable, Sendable {
        let id: UUID
        let accountId: String
        let answer: CardAnswer
        /// An earlier try got no answer: it may have landed.
        var tried = false
    }

    public enum Result: Equatable, Sendable {
        case sent
        /// On the device; it goes out by itself.
        case kept(TransportErrors.Kind)
    }

    public enum Notice: Equatable, Sendable {
        case kept(TransportErrors.Kind)
        /// A later try the server refused: the entry is gone.
        case refused(verb: String, thing: String, message: String)
    }

    /// `answered` = an earlier try landed, or somebody else answered.
    public enum Card: Sendable { case waiting, answered, gone }

    public struct Host: Sendable {
        let file: URL
        let send: @Sendable (_ accountId: String, _ answer: CardAnswer) async throws -> Void
        /// The accounts signed in now: another account's entries are dropped.
        let signedIn: @Sendable () -> Set<String>
        /// The card's own row before a LATER try, read from the server when
        /// this device holds none any more (a sealed card's answer is sealed
        /// from it).
        let card: @Sendable (_ accountId: String, _ messageId: String) async throws -> Card
        let notice: @MainActor @Sendable (Notice) -> Void
        /// What stopped an answer while the device had a network.
        let report: @Sendable (_ kind: TransportErrors.Kind, _ error: any Error) -> Void

        public init(
            file: URL,
            send: @escaping @Sendable (String, CardAnswer) async throws -> Void,
            signedIn: @escaping @Sendable () -> Set<String>,
            card: @escaping @Sendable (String, String) async throws -> Card,
            notice: @escaping @MainActor @Sendable (Notice) -> Void,
            report: @escaping @Sendable (TransportErrors.Kind, any Error) -> Void
        ) {
            self.file = file
            self.send = send
            self.signedIn = signedIn
            self.card = card
            self.notice = notice
            self.report = report
        }
    }

    /// The cards (message ids) an answer waits for or was just sent for.
    public private(set) var locked: Set<String> = []

    @ObservationIgnored private var host: Host?
    @ObservationIgnored private var entries: [Entry] = []
    /// Answered from here, their rows not synced yet (this run of the app).
    @ObservationIgnored private var landed: Set<String> = []
    @ObservationIgnored private var inFlight: Set<UUID> = []
    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var round = 0

    public init() {}

    public var isEmpty: Bool { entries.isEmpty }

    /// At launch: what an earlier run left behind goes again.
    public func configure(_ host: Host) {
        self.host = host
        if let data = try? Data(contentsOf: host.file), let stored = try? JSONDecoder().decode([Entry].self, from: data) {
            // An earlier run may have died after sending any of them.
            entries = stored.map { entry in
                var entry = entry
                entry.tried = true
                return entry
            }
        }
        publish()
        kick()
    }

    /// The network is back, or the app is: try now.
    public func kick() {
        guard !entries.isEmpty else { return }
        round = 0
        startLoop(after: nil)
    }

    /// Send `answer`; throws what the server refused, and only that.
    public func answer(accountId: String, _ answer: CardAnswer) async throws -> Result {
        guard let host else { throw TrpcError.noInstanceUrl }
        let entry = Entry(id: UUID(), accountId: accountId, answer: answer)
        let before = entries
        entries.removeAll { $0.accountId == accountId && $0.answer.messageId == answer.messageId }
        entries.append(entry)
        do {
            try save()
        } catch {
            // A device that can't store it still sends it, once.
            entries = before
            try await host.send(accountId, answer)
            return .sent
        }
        inFlight.insert(entry.id)
        publish()
        let out = await Task { await held(entry, host) }.value
        switch out {
        case .done: return .sent
        case let .refused(error): throw error
        case let .kept(kind):
            host.notice(.kept(kind))
            if loop == nil {
                round = 0
                startLoop(after: delay)
            }
            return .kept(kind)
        }
    }

    /// One pass over what waits (also the OS's window); true = nothing is left.
    @discardableResult
    public func flush() async -> Bool {
        guard let host else { return true }
        let accounts = host.signedIn()
        if entries.contains(where: { !accounts.contains($0.accountId) }) {
            entries.removeAll { !accounts.contains($0.accountId) }
            persist()
        }
        publish()
        for entry in entries {
            // Another pass sends it right now: that one settles it.
            guard inFlight.insert(entry.id).inserted else { continue }
            if case let .refused(error) = await held(entry, host) {
                host.notice(.refused(verb: entry.answer.verb, thing: entry.answer.thing, message: error.userFacingMessage))
            }
        }
        return entries.isEmpty
    }

    private enum Attempt {
        case done
        case kept(TransportErrors.Kind)
        case refused(any Error)
    }

    /// One try of an entry this pass holds (`inFlight`).
    private func held(_ entry: Entry, _ host: Host) async -> Attempt {
        defer { inFlight.remove(entry.id) }
        // It may have gone while an earlier entry of this pass was sent.
        guard let now = entries.first(where: { $0.id == entry.id }) else { return .done }
        let messageId = now.answer.messageId
        do {
            switch now.tried ? try await host.card(now.accountId, messageId) : .waiting {
            case .waiting: try await host.send(now.accountId, now.answer)
            case .answered: break
            case .gone: throw CardGoneError()
            }
        } catch {
            let outcome: TransportErrors.Outcome
            let transport = error.transportKind
            if transport != nil {
                outcome = .keep
            } else if case let .httpError(status, _)? = error as? TrpcError {
                outcome = TransportErrors.outcome(status: status, code: error.trpcErrorCode, retry: now.tried)
            } else {
                // Refused here (a locked card), not by a server.
                outcome = .refuse
            }
            switch outcome {
            case .done: break
            case .refuse:
                settle(now, landed: false)
                return .refused(error)
            case .keep:
                let kind = transport ?? .unreachable
                if !now.tried, let index = entries.firstIndex(where: { $0.id == now.id }) {
                    entries[index].tried = true
                    persist()
                    // Offline is no news; with a network the cause is.
                    if kind != .offline { host.report(kind, error) }
                }
                return .kept(kind)
            }
        }
        settle(now, landed: true)
        return .done
    }

    private func settle(_ entry: Entry, landed: Bool) {
        entries.removeAll { $0.id == entry.id }
        if landed { self.landed.insert(entry.answer.messageId) }
        persist()
        publish()
    }

    // MARK: - The retry loop, one while anything waits

    private var delay: Int { TransportErrors.retrySeconds[min(round, TransportErrors.retrySeconds.count - 1)] }

    private func startLoop(after seconds: Int?) {
        loop?.cancel()
        loop = Task { [weak self] in
            var wait = seconds
            while !Task.isCancelled {
                if let wait { try? await Task.sleep(for: .seconds(wait)) }
                guard !Task.isCancelled, let self else { return }
                // A cancelled loop (a kick) never cancels a send under way.
                let empty = await Task { await self.flush() }.value
                guard !Task.isCancelled else { return }
                if empty {
                    self.loop = nil
                    return
                }
                wait = self.delay
                self.round += 1
            }
        }
    }

    // MARK: - The file

    private func persist() { try? save() }

    private func save() throws {
        guard let file = host?.file else { return }
        guard !entries.isEmpty else {
            try? FileManager.default.removeItem(at: file)
            return
        }
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        // Readable after the first unlock: a notification's answer runs behind the lock screen.
        try JSONEncoder().encode(entries).write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        // Never in a backup: another phone must not send it again.
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        var url = file
        try? url.setResourceValues(values)
    }

    private func publish() {
        let ids = landed.union(entries.map(\.answer.messageId))
        if ids != locked { locked = ids }
    }
}

struct CardGoneError: LocalizedError {
    var errorDescription: String? { "The card is no longer there." }
}
