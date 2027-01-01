import Foundation
import Observation

// #EXP-3045: what a person hears about a file that did not go along, the same
// wherever files are picked. Two cases: the upload failed (the file stays,
// Retry uploads it again), or the file cannot come along at all (too large,
// unreadable, over the cap: named before anything is created). Compiled into
// the share extension too.

/// One file whose upload failed, with the reason.
public struct UploadFailure: Equatable, Sendable {
    public let name: String
    public let reason: String

    public init(name: String, reason: String) {
        self.name = name
        self.reason = reason
    }

    /// `Couldn't upload <file>`, for several their number.
    public static func title(_ failures: [UploadFailure]) -> String {
        FeedbackStates.Errors.title(verb: "upload", thing: UploadWords.thing(failures.map(\.name)))
    }

    /// The reason; for several a line per file.
    public static func description(_ failures: [UploadFailure]) -> String {
        failures.count == 1 ? failures[0].reason : failures.map { "\($0.name): \($0.reason)" }.joined(separator: "\n")
    }
}

/// Picks that stay behind, all for one reason: one toast.
public struct AttachmentRefusal: Equatable, Sendable {
    /// nil = a pick without a name (a photo).
    public let names: [String?]
    public let why: String

    public init(names: [String?], why: String) {
        self.names = names
        self.why = why
    }

    /// `Couldn't attach <file>`, for several their number.
    public var title: String {
        FeedbackStates.Errors.title(verb: "attach", thing: UploadWords.thing(names))
    }

    public var description: String {
        let known = names.compactMap(\.self)
        return names.count == 1 || known.isEmpty ? why : "\(known.joined(separator: ", ")): \(why)"
    }

    /// The toasts one pick owes, in `ComposerAttachments.toasts`' order:
    /// refused for size or type, images over the cap, files over the cap.
    /// With `kindCaps` any overflow is that strip's own copy, once.
    public static func list(
        rejected: [String?], images: [String?], files: [String?], kindCaps: ComposerAttachments.KindCaps? = nil
    ) -> [AttachmentRefusal] {
        let groups: [AttachmentRefusal] = [
            AttachmentRefusal(names: rejected, why: ComposerAttachments.rejectedToast),
        ] + (kindCaps.map { [AttachmentRefusal(names: images + files, why: $0.toast)] } ?? [
            AttachmentRefusal(names: images, why: ComposerAttachments.imageCapToast),
            AttachmentRefusal(names: files, why: ComposerAttachments.fileCapToast),
        ])
        return groups.filter { !$0.names.isEmpty }
    }
}

private enum UploadWords {
    static func thing(_ names: [String?]) -> String {
        names.count == 1 ? names[0] ?? "the file" : "\(names.count) files"
    }
}

/// One at a time, first come first served.
@MainActor
final class Turns {
    private var busy = false
    private var waiting: [CheckedContinuation<Void, Never>] = []

    func enter() async {
        guard busy else {
            busy = true
            return
        }
        await withCheckedContinuation { waiting.append($0) }
    }

    func leave() {
        if waiting.isEmpty { busy = false } else { waiting.removeFirst().resume() }
    }
}

/// What landed where: a file is uploaded ONCE per place (a team, a draft),
/// every file is tried, and a failure never stops the rest. Uploads take
/// turns, so two callers never send the same file at once.
@MainActor @Observable
public final class UploadLedger<Uploaded: Sendable> {
    public struct Item: Sendable {
        public let id: String
        public let name: String

        public init(id: String, name: String) {
            self.id = id
            self.name = name
        }
    }

    private struct Key: Hashable {
        let place: String
        let id: String
    }

    private var landed: [Key: Uploaded] = [:]
    private var newest: [String: Uploaded] = [:]
    @ObservationIgnored private let turns = Turns()

    public init() {}

    /// Its newest upload, in any place.
    public func uploaded(_ id: String) -> Uploaded? { newest[id] }

    /// It is in `place` already (a saved draft's file).
    public func record(_ uploaded: Uploaded, for id: String, in place: String) {
        landed[Key(place: place, id: id)] = uploaded
        newest[id] = uploaded
    }

    /// Everything `other` knows, too.
    public func adopt(_ other: UploadLedger) {
        guard other !== self else { return }
        landed.merge(other.landed) { mine, _ in mine }
        newest.merge(other.newest) { mine, _ in mine }
    }

    public func uploaded(_ id: String, in place: String) -> Uploaded? {
        landed[Key(place: place, id: id)]
    }

    /// What landed in `place` and is not among `kept` (removed since).
    public func leftovers(in place: String, kept: Set<String>) -> [String: Uploaded] {
        var out: [String: Uploaded] = [:]
        for (key, value) in landed where key.place == place && !kept.contains(key.id) { out[key.id] = value }
        return out
    }

    public func forget(_ id: String, in place: String) {
        landed[Key(place: place, id: id)] = nil
        newest[id] = landed.first { $0.key.id == id }?.value
    }

    /// Uploads the items of `place` that did not land yet; answers the ones
    /// that failed.
    public func upload(
        _ items: [Item], to place: String, reason: (any Error) -> String,
        send: (String) async throws -> Uploaded
    ) async -> [UploadFailure] {
        var failures: [UploadFailure] = []
        for item in items where uploaded(item.id, in: place) == nil {
            await turns.enter()
            defer { turns.leave() }
            guard uploaded(item.id, in: place) == nil else { continue }
            do {
                record(try await send(item.id), for: item.id, in: place)
            } catch {
                failures.append(UploadFailure(name: item.name, reason: reason(error)))
            }
        }
        return failures
    }
}

/// Files an issue with files: they upload onto a draft first, and the create
/// turns the draft into the issue, so there is never an issue without one of
/// them. ONE filing lives as long as the page: a retry uploads only what is
/// missing, and a create whose answer got lost never files a second issue.
@MainActor
public final class IssueFiling {
    public enum Outcome: Equatable, Sendable {
        case filed
        /// Nothing was created.
        case uploadsFailed([UploadFailure])
    }

    /// A file on the draft.
    public struct File: Equatable, Sendable {
        public let id: String
        public let url: String

        public init(id: String, url: String) {
            self.id = id
            self.url = url
        }
    }

    public typealias Item = UploadLedger<File>.Item

    /// The server's side, as the page's calls.
    public struct Steps {
        /// Write the draft row (create or replace).
        public var saveDraft: (_ draftId: String) async throws -> Void
        /// Upload one file onto the draft.
        public var upload: (_ draftId: String, _ itemId: String) async throws -> File
        /// Delete a file that was removed after it landed.
        public var remove: (_ attachmentId: String) async throws -> Void
        /// Create the issue (nil = no files, no draft).
        public var create: (_ draftId: String?, _ urls: [String: String]) async throws -> Void
        /// The server has no such file (any more).
        public var isGone: (any Error) -> Bool
        /// The server says this draft became an issue already.
        public var isFiled: (any Error) -> Bool
        /// The request got no answer: it may have gone through.
        public var isUnanswered: (any Error) -> Bool
        public var reason: (any Error) -> String

        public init(
            saveDraft: @escaping (_ draftId: String) async throws -> Void,
            upload: @escaping (_ draftId: String, _ itemId: String) async throws -> File,
            remove: @escaping (_ attachmentId: String) async throws -> Void,
            create: @escaping (_ draftId: String?, _ urls: [String: String]) async throws -> Void,
            isGone: @escaping (any Error) -> Bool,
            isFiled: @escaping (any Error) -> Bool,
            isUnanswered: @escaping (any Error) -> Bool,
            reason: @escaping (any Error) -> String
        ) {
            self.saveDraft = saveDraft
            self.upload = upload
            self.remove = remove
            self.create = create
            self.isGone = isGone
            self.isFiled = isFiled
            self.isUnanswered = isUnanswered
            self.reason = reason
        }
    }

    public let draftId: String
    /// The draft may exist server-side and is no issue yet.
    public private(set) var draftWritten = false
    private var unanswered = false
    private let ledger = UploadLedger<File>()

    public init(draftId: String = UUID().uuidString.lowercased()) {
        self.draftId = draftId
    }

    /// Whether a create that got no answer went through: the draft row says.
    /// Asked before the share goes anywhere else.
    public func becameIssue(steps: Steps) async throws -> Bool {
        guard draftWritten, unanswered else { return false }
        do {
            try await steps.saveDraft(draftId)
            unanswered = false
            return false
        } catch where steps.isFiled(error) {
            draftWritten = false
            return true
        }
    }

    public func file(_ items: [Item], steps: Steps) async throws -> Outcome {
        guard !items.isEmpty || draftWritten else {
            try await steps.create(nil, [:])
            return .filed
        }
        let missing = items.filter { ledger.uploaded($0.id, in: draftId) == nil }
        // A lost answer: the draft row says whether the issue is there.
        if !missing.isEmpty || unanswered {
            do {
                draftWritten = true
                try await steps.saveDraft(draftId)
                unanswered = false
            } catch where unanswered && steps.isFiled(error) {
                draftWritten = false
                return .filed
            }
        }
        let failures = await ledger.upload(missing, to: draftId, reason: steps.reason) {
            try await steps.upload(self.draftId, $0)
        }
        guard failures.isEmpty else { return .uploadsFailed(failures) }
        // The draft hands EVERY file it holds to the issue.
        for (id, file) in ledger.leftovers(in: draftId, kept: Set(items.map(\.id))) {
            do { try await steps.remove(file.id) } catch where steps.isGone(error) {}
            ledger.forget(id, in: draftId)
        }
        var urls: [String: String] = [:]
        for item in items { urls[item.id] = ledger.uploaded(item.id, in: draftId)?.url }
        do {
            try await steps.create(draftId, urls)
        } catch {
            unanswered = steps.isUnanswered(error)
            throw error
        }
        draftWritten = false
        return .filed
    }
}
