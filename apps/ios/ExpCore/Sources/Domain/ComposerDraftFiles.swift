import Foundation
import Observation

/// #EXP-3045 (composer-draft.json `state.attachmentIds`): the files a saved
/// draft names that are not in the strip: not loaded yet, or the load got no
/// answer. They stay in every state the composer writes until the server says
/// a file is gone or the person discards the draft.
@MainActor @Observable
public final class ComposerDraftFiles {
    public enum Answer<File> {
        case file(File)
        /// No answer now: the file is still there.
        case later(any Error)
        case gone
    }

    public private(set) var missing: [String] = []
    /// Why the last load left some out.
    @ObservationIgnored public private(set) var lastError: (any Error)?
    /// Every id this composer heard of: a synced copy of its own row brings
    /// nothing back that was removed here.
    @ObservationIgnored private var seen: Set<String> = []
    @ObservationIgnored private let turns = Turns()

    public init() {}

    /// The ids to save: what landed for the strip, then what is missing.
    public func saved(landed: [String]) -> [String] {
        var out: [String] = []
        for id in landed + missing where !out.contains(id) { out.append(id) }
        return out
    }

    /// Uploaded from here: no synced row brings it back.
    public func know(_ ids: [String]) { seen.formUnion(ids) }

    /// A row names `ids`: the ones new here are missing from now on (true =
    /// there were some).
    @discardableResult
    public func expect(_ ids: [String]) -> Bool {
        let new = ids.filter { seen.insert($0).inserted }
        missing += new
        return !new.isEmpty
    }

    /// The composer shows a row as it is: what the strip has not landed of it
    /// is missing.
    public func show(_ ids: [String], landed: [String]) {
        seen.formUnion(ids)
        missing = ids.filter { !landed.contains($0) }
    }

    /// A discard: nothing comes back.
    public func drop() { missing = [] }

    /// Ask for every missing file once; `take` puts what came back into the
    /// strip, in the same step in which it stops being missing. One dropped
    /// meanwhile stays dropped. Answers how many the server no longer has.
    public func load<File>(
        _ fetch: (String) async -> Answer<File>, take: ([(id: String, file: File)]) -> Void
    ) async -> Int {
        await turns.enter()
        defer { turns.leave() }
        var files: [(id: String, file: File)] = []
        var gone: Set<String> = []
        for id in missing {
            guard missing.contains(id) else { continue }
            switch await fetch(id) {
            case let .file(file): files.append((id, file))
            case let .later(error): lastError = error
            case .gone: gone.insert(id)
            }
        }
        files.removeAll { !missing.contains($0.id) }
        gone.formIntersection(missing)
        if !files.isEmpty { take(files) }
        missing.removeAll { id in gone.contains(id) || files.contains { $0.id == id } }
        return gone.count
    }

    /// Whether a failed download means the file is gone: the server refused
    /// it. No answer, a server error, a limit or a signed-out account do not.
    public static func isGone(_ error: any Error) -> Bool {
        guard case let AttachmentsError.httpError(status, _) = error else { return false }
        return (400 ..< 500).contains(status) && ![401, 408, 429].contains(status)
    }

    /// What a synced row does to an open composer (fixture `fields`): it shows
    /// while the person has not edited the draft; one that arrives before the
    /// person's own first write still brings its files.
    public enum Arrival: Equatable, Sendable { case ignore, show, adopt }

    public static func arrival(edited: Bool, writePending: Bool) -> Arrival {
        if writePending { return .adopt }
        return edited ? .ignore : .show
    }
}

/// The team a composer's upload landed in, remembered on this device so a
/// reopened draft sends it as is (`sessions.send` claims an upload only in its
/// own team). The newest 50; unknown = it uploads again at the send.
public enum UploadTeams {
    static let key = "composer.uploadTeams"

    public static func remember(_ id: String, teamId: String, defaults: UserDefaults = .standard) {
        var entries = (defaults.array(forKey: key) as? [[String]] ?? []).filter { $0.first != id }
        entries.append([id, teamId])
        defaults.set(Array(entries.suffix(50)), forKey: key)
    }

    public static func team(of id: String, defaults: UserDefaults = .standard) -> String? {
        (defaults.array(forKey: key) as? [[String]] ?? []).first { $0.count == 2 && $0[0] == id }?[1]
    }
}
