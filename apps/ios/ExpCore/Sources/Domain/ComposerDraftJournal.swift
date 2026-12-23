import CryptoKit
import Foundation

/// #ERR-59 (fixtures/composer-draft.json ON THE DEVICE): what the person typed
/// and the server has not taken yet, one small file per key in the account's
/// own folder, so a crash or a kill never loses it. Deliberately NOT a
/// database: it must work while SQLite cannot allocate. Every change reaches
/// the disk `delay` later (keystrokes in between are one write), off the
/// caller's thread and atomically. A blank text is kept too: it is a delete
/// the server still has to hear.
public final class ComposerDraftJournal: @unchecked Sendable {
    public struct Record: Codable, Equatable, Sendable {
        public let key: String
        /// Empty = typed before the target's team was known.
        public let teamId: String
        public let text: String
        public let state: String?
        public let hasContent: Bool?
    }

    private let directory: URL
    private let delay: DispatchTimeInterval
    private let queue = DispatchQueue(label: "at.exponential.composer-drafts", qos: .userInitiated)
    private let lock = NSLock()
    /// Not on disk yet; a nil value = the file goes. Guarded by `lock`.
    private var pending: [String: Record?] = [:]

    /// `Application Support/ComposerDrafts/<account>`, out of the backups.
    public convenience init(accountId: String) {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        self.init(directory: base.appendingPathComponent("ComposerDrafts", isDirectory: true)
            .appendingPathComponent(Self.hash(accountId), isDirectory: true))
    }

    public init(directory: URL, delay: DispatchTimeInterval = .milliseconds(100)) {
        self.directory = directory
        self.delay = delay
    }

    public func put(_ record: Record) { change(record.key, record) }

    public func remove(_ key: String) { change(key, nil) }

    private func change(_ key: String, _ record: Record?) {
        lock.lock()
        let first = pending.isEmpty
        pending.updateValue(record, forKey: key)
        lock.unlock()
        if first { queue.asyncAfter(deadline: .now() + delay) { self.drain() } }
    }

    /// Everything pending is on disk when this returns (the app backgrounds).
    public func flush() async {
        await withCheckedContinuation { done in
            queue.async {
                self.drain()
                done.resume()
            }
        }
    }

    /// Every record a former process left behind; an unreadable file is skipped.
    public func load() async -> [Record] {
        await withCheckedContinuation { done in
            queue.async {
                let files = (try? FileManager.default.contentsOfDirectory(at: self.directory, includingPropertiesForKeys: nil)) ?? []
                done.resume(returning: files.filter { $0.pathExtension == "json" }.compactMap { file in
                    (try? Data(contentsOf: file)).flatMap { try? JSONDecoder().decode(Record.self, from: $0) }
                })
            }
        }
    }

    /// A deliberate sign-out: the account's folder goes.
    public func deleteAll() {
        lock.lock()
        pending.removeAll()
        lock.unlock()
        queue.async { try? FileManager.default.removeItem(at: self.directory) }
    }

    private func drain() {
        lock.lock()
        let batch = pending
        pending.removeAll()
        lock.unlock()
        for (key, record) in batch {
            let file = directory.appendingPathComponent(Self.hash(key)).appendingPathExtension("json")
            guard let record else {
                try? FileManager.default.removeItem(at: file)
                continue
            }
            prepare()
            guard let data = try? JSONEncoder().encode(record) else { continue }
            try? data.write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        }
    }

    private func prepare() {
        guard !FileManager.default.fileExists(atPath: directory.path) else { return }
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var folder = directory
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
    }

    private static func hash(_ text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }
}
