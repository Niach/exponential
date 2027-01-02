import Foundation

// #EXP-2969: the files of encrypted messages on this phone. A view asks for
// one by its attachment id, under ITS account: the message that names it is
// read from that account's own database (else asked of its server), opened,
// and the stored bytes are downloaded and opened into a private folder. A
// copy has its name only once the whole file verified, and it is deleted when
// the last view lets go of it.
//
// What opens files (keys, names) lives in memory, per signed-in account.
// An account that leaves is closed: nothing new starts, what runs is stopped
// and waited for, then everything of it is deleted. A new process deletes
// whatever an earlier one left.

/// Which messages in memory name which encrypted files: where to look first,
/// and how much room a picture or a video takes. No key and no name, and it opens
/// nothing: `SealedFiles` reads the message itself, under its account.
public final class SealedFileHints: @unchecked Sendable {
    public static let shared = SealedFileHints()

    public struct Hint: Equatable, Sendable {
        public let messageId: String
        public let width: Int?
        public let height: Int?
        /// A video with a first picture, drawn as one.
        public let hasPoster: Bool
        public let durationMs: Int?
    }

    private static let limit = 20_000
    private let lock = NSLock()
    private var hints: [String: Hint] = [:]

    public init() {}

    public func note(_ files: [SealedFile], messageId: String, crypto: SealedCrypto = SealedOpener.shared.crypto) {
        guard !files.isEmpty else { return }
        let videos = Set(files.filter { $0.poster != nil && crypto.fileDisplay($0.contentType).kind == .video }.map(\.id))
        lock.withLock {
            if hints.count > Self.limit { hints = [:] }
            for file in files where hints[file.id] == nil {
                hints[file.id] = Hint(
                    messageId: messageId, width: file.width, height: file.height,
                    hasPoster: videos.contains(file.id), durationMs: file.durationMs
                )
            }
        }
    }

    public func hint(_ attachmentId: String) -> Hint? { lock.withLock { hints[attachmentId] } }
}

/// A row that may name encrypted files, from the database or the server.
public struct SealedFileMessage: Sendable {
    public let id: String
    public let row: SealedRow
    public let body: String
    public let card: String?

    public init(id: String, row: SealedRow, body: String, card: String?) {
        self.id = id
        self.row = row
        self.body = body
        self.card = card
    }
}

/// Where the files and their messages come from.
public protocol SealedFileSource: Sendable {
    /// The synced messages of this account whose row names the attachment;
    /// `hint` = the one to read first.
    func messages(accountId: String, naming attachmentId: String, hint: String?) async -> [SealedFileMessage]
    /// The `ask` mirrors of this account that carry `messageId`'s card.
    func mirrors(accountId: String, of messageId: String) async -> [SealedFileMessage]
    /// The message the server says carries the attachment, nil = there is
    /// none. Throws `SealedFileError` when it can't be asked.
    func lookUp(accountId: String, attachmentId: String) async throws -> SealedFileMessage?
    /// The stored bytes into `target`. Throws `SealedFileError`.
    func download(accountId: String, attachmentId: String, to target: URL) async throws
}

/// What a view may know of an encrypted file.
public struct SealedFileInfo: Equatable, Sendable {
    public let id: String
    /// The cleaned name.
    public let name: String
    public let display: SealedFileDisplay
    public let width: Int?
    public let height: Int?
    public let durationMs: Int?
    public let hasPoster: Bool
}

/// An opened copy. It is deleted once nobody holds it any more.
public final class SealedFileCopy: Sendable {
    public let url: URL
    public let info: SealedFileInfo
    private let account: SealedFileAccount

    init(url: URL, info: SealedFileInfo, account: SealedFileAccount) {
        self.url = url
        self.info = info
        self.account = account
    }

    /// The account it belongs to is still signed in.
    public var isOpen: Bool { !account.isClosed }

    deinit { account.discard(url.deletingLastPathComponent()) }
}

/// One signed-in account's files. Closed once, never opened again: a later
/// sign-in gets a new one, so nothing begun before can reach it.
final class SealedFileAccount: @unchecked Sendable {
    let id: String
    let folder: URL
    /// Decoded pictures (the app's), gone with the account.
    let pictures = NSCache<NSString, AnyObject>()
    private let lock = NSLock()
    private var closed = false
    private var files: [String: SealedFile] = [:]
    private var copies: [String: Held] = [:]
    private var opening: [String: Opening] = [:]
    /// Everything that writes into `folder`.
    private let writing = DispatchGroup()
    private let trash: SealedFileTrash

    private struct Held { weak var copy: SealedFileCopy? }
    private struct Opening {
        let task: Task<SealedFileCopy, Error>
        var waiting: Int
    }

    init(id: String, folder: URL, trash: SealedFileTrash) {
        self.id = id
        self.folder = folder
        self.trash = trash
        pictures.totalCostLimit = 64 * 1024 * 1024
    }

    var isClosed: Bool { lock.withLock { closed } }

    func file(_ attachmentId: String) -> SealedFile? { lock.withLock { files[attachmentId] } }

    /// Keeps what opens a file. The first one stays; `replacing` = the server
    /// named another message for a file that did not open.
    func keep(_ file: SealedFile, replacing: Bool = false) throws -> SealedFile {
        try lock.withLock {
            if closed { throw SealedFileError.stopped }
            if !replacing, let known = files[file.id] { return known }
            files[file.id] = file
            return file
        }
    }

    func picture(_ key: String) -> AnyObject? { pictures.object(forKey: key as NSString) }

    func keepPicture(_ picture: AnyObject, _ key: String, cost: Int) {
        lock.withLock { if !closed { pictures.setObject(picture, forKey: key as NSString, cost: cost) } }
    }

    /// One folder of this account, for one file. The caller is inside `write`.
    func makeFolder() throws -> URL {
        let url = folder.appendingPathComponent(UUID().uuidString, isDirectory: true)
        do {
            for url in [folder, url] {
                try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true, attributes: SealedFiles.protection)
            }
        } catch {
            throw SealedFileError.failed
        }
        return url
    }

    /// Runs what writes into the folder: closing waits for its end.
    func write<T>(_ work: () async throws -> T) async throws -> T {
        try lock.withLock {
            if closed { throw SealedFileError.stopped }
            writing.enter()
        }
        defer { writing.leave() }
        return try await work()
    }

    /// The one copy of `key`, opened once for all who ask; stopped when
    /// nobody waits for it any more.
    func copy(_ key: String, open: @escaping @Sendable () async throws -> SealedFileCopy) async throws -> SealedFileCopy {
        let ready: Result<SealedFileCopy, Error>? = lock.withLock {
            if closed { return .failure(SealedFileError.stopped) }
            if let held = copies[key]?.copy { return .success(held) }
            if opening[key] != nil { opening[key]!.waiting += 1 } else { opening[key] = Opening(task: Task(operation: open), waiting: 1) }
            return nil
        }
        if let ready { return try ready.get() }
        guard let task = lock.withLock({ opening[key]?.task }) else { throw SealedFileError.stopped }
        return try await withTaskCancellationHandler {
            let result = await task.result
            return try lock.withLock {
                if opening[key]?.task == task { opening[key] = nil }
                if closed { throw SealedFileError.stopped }
                let copy = try result.get()
                if copies[key]?.copy == nil { copies[key] = Held(copy: copy) }
                return copy
            }
        } onCancel: {
            lock.withLock {
                guard opening[key]?.task == task else { return }
                opening[key]!.waiting -= 1
                if opening[key]!.waiting <= 0 {
                    opening[key] = nil
                    task.cancel()
                }
            }
        }
    }

    func discard(_ url: URL) { trash.delete(url) }

    /// Stops everything, then deletes it. `done` once the files are gone.
    func close(done: @escaping @Sendable () -> Void = {}) {
        let running = lock.withLock { () -> [Task<SealedFileCopy, Error>] in
            closed = true
            files = [:]
            copies = [:]
            defer { opening = [:] }
            return opening.values.map(\.task)
        }
        pictures.removeAllObjects()
        running.forEach { $0.cancel() }
        writing.notify(queue: trash.queue) { [folder, trash] in
            trash.deleteNow(folder)
            done()
        }
    }
}

/// Deletes opened files; what can't be deleted now is tried again.
final class SealedFileTrash: @unchecked Sendable {
    let queue = DispatchQueue(label: "at.exponential.sealed-files.trash", qos: .utility)
    /// Only on `queue`.
    private var left: [URL] = []

    func delete(_ url: URL) { queue.async { self.deleteNow(url) } }

    /// On `queue`.
    func deleteNow(_ url: URL) {
        left = (left + [url]).filter { !Self.remove($0) }
    }

    func retry() { queue.async { self.left = self.left.filter { !Self.remove($0) } } }

    /// Everything below `url` that can go, whatever else stays.
    private static func remove(_ url: URL) -> Bool {
        let fm = FileManager.default
        if (try? fm.removeItem(at: url)) != nil { return true }
        guard (try? fm.attributesOfItem(atPath: url.path)) != nil else { return true }
        for child in (try? fm.contentsOfDirectory(at: url, includingPropertiesForKeys: nil)) ?? [] { _ = remove(child) }
        return (try? fm.removeItem(at: url)) != nil
    }
}

public final class SealedFiles: @unchecked Sendable {
    /// The app's (set once at launch); nil = nothing opens.
    nonisolated(unsafe) public static var shared: SealedFiles?

    /// Opened files can be read only while the phone is unlocked.
    static var protection: [FileAttributeKey: Any] { [.protectionKey: FileProtectionType.complete] }

    private let root: URL
    private let run = UUID().uuidString
    private let source: SealedFileSource
    private let opener: SealedOpener
    private let hints: SealedFileHints
    private let isSignedIn: @Sendable (String) -> Bool
    /// Returns once the phone is unlocked (its files can be written) or the
    /// task is cancelled; true = it was locked.
    private let unlocked: @Sendable () async -> Bool
    private let trash = SealedFileTrash()
    private let lock = NSLock()
    private var accounts: [String: SealedFileAccount] = [:]
    /// Opening blocks: never on a thread others wait for, and few at a time.
    private let work: OperationQueue = {
        let queue = OperationQueue()
        queue.name = "at.exponential.sealed-files"
        queue.qualityOfService = .userInitiated
        queue.maxConcurrentOperationCount = 3
        return queue
    }()

    public init(
        root: URL, source: SealedFileSource, opener: SealedOpener, hints: SealedFileHints = .shared,
        isSignedIn: @escaping @Sendable (String) -> Bool, unlocked: @escaping @Sendable () async -> Bool = { false }
    ) {
        self.root = root
        self.source = source
        self.opener = opener
        self.hints = hints
        self.isSignedIn = isSignedIn
        self.unlocked = unlocked
    }

    /// The app's private folder for opened files: no backup holds it.
    public static var defaultRoot: URL {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("opened-files", isDirectory: true)
    }

    // MARK: - Accounts

    /// At the app's start, whoever is signed in: deletes what an earlier run
    /// left. Opened files never outlive the run that opened them.
    public func start() {
        trash.queue.async { [self] in
            let fm = FileManager.default
            try? fm.createDirectory(at: root, withIntermediateDirectories: true, attributes: Self.protection)
            var folder = root
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            try? folder.setResourceValues(values)
            for child in (try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? [] where child.lastPathComponent != run {
                trash.deleteNow(child)
            }
        }
    }

    /// Tries again to delete what could not be deleted.
    public func retryDeleting() { trash.retry() }

    /// After every change of the accounts: closes those that left; false =
    /// none did.
    @discardableResult
    public func accountsChanged(done: @escaping @Sendable () -> Void = {}) -> Bool {
        let gone = lock.withLock { () -> [SealedFileAccount] in
            let gone = accounts.filter { !isSignedIn($0.key) }
            gone.keys.forEach { accounts[$0] = nil }
            return Array(gone.values)
        }
        guard !gone.isEmpty else {
            done()
            return false
        }
        let all = DispatchGroup()
        for account in gone {
            all.enter()
            account.close { all.leave() }
        }
        all.notify(queue: trash.queue, execute: done)
        return true
    }

    private func account(_ id: String) throws -> SealedFileAccount {
        // Under the lock `accountsChanged` takes: an account that is leaving
        // is either not signed in here any more, or closed right after.
        try lock.withLock {
            guard !id.isEmpty, isSignedIn(id) else { throw SealedFileError.stopped }
            if let known = accounts[id] { return known }
            let folder = root.appendingPathComponent(run, isDirectory: true).appendingPathComponent(UUID().uuidString, isDirectory: true)
            let made = SealedFileAccount(id: id, folder: folder, trash: trash)
            accounts[id] = made
            return made
        }
    }

    // MARK: - What the views ask

    /// Whether a message here names this attachment as an encrypted file.
    public func isKnown(_ attachmentId: String) -> Bool { hints.hint(attachmentId) != nil }

    /// What a file is, without opening it.
    public func info(accountId: String, attachmentId: String) async throws -> SealedFileInfo {
        info(try await find(attachmentId, in: try account(accountId)))
    }

    /// The opened file, or its poster.
    public func open(accountId: String, attachmentId: String, poster: Bool = false) async throws -> SealedFileCopy {
        let account = try account(accountId)
        return try await account.copy(poster ? "\(attachmentId)/poster" : attachmentId) { [self] in
            let file = try await find(attachmentId, in: account)
            do {
                return try await openOnce(file, poster: poster, in: account)
            } catch SealedFileError.refused {
                // Another message may hold what opens it: asked once.
                guard let message = try? await source.lookUp(accountId: account.id, attachmentId: attachmentId),
                      let other = files(of: message).first(where: { $0.id == attachmentId }), other != file
                else { throw SealedFileError.refused }
                return try await openOnce(try account.keep(other, replacing: true), poster: poster, in: account)
            }
        }
    }

    /// A file made from an opened one (a shared picture), in a folder of its
    /// own, deleted with the account's others; `discard` the folder when it is
    /// no longer needed.
    public func write(_ data: Data, name: String, accountId: String) async throws -> URL {
        let account = try account(accountId)
        return try await account.write { [opener] in
            let folder = try account.makeFolder()
            let url = folder.appendingPathComponent(opener.crypto.cleanFileName(name))
            do {
                try data.write(to: url, options: .completeFileProtection)
            } catch {
                account.discard(folder)
                throw SealedFileError.failed
            }
            return url
        }
    }

    public func discard(_ folder: URL) { trash.delete(folder) }

    /// A decoded picture of an account that is signed in.
    public func picture(accountId: String, key: String) -> AnyObject? { (try? account(accountId))?.picture(key) }

    /// Keeps a decoded picture as long as the copy's account stays.
    public func keep(_ picture: AnyObject, of copy: SealedFileCopy, accountId: String, key: String, cost: Int) {
        guard copy.isOpen else { return }
        (try? account(accountId))?.keepPicture(picture, key, cost: cost)
    }

    /// Names the account's sign-in to what keeps pictures under a key (the
    /// SDK's loader): another one after every sign-in. nil = not signed in.
    public func tag(accountId: String) -> String? { (try? account(accountId))?.folder.lastPathComponent }

    // MARK: - Finding

    private func info(_ file: SealedFile) -> SealedFileInfo {
        SealedFileInfo(
            id: file.id, name: opener.crypto.cleanFileName(file.name), display: opener.crypto.fileDisplay(file.contentType),
            width: file.width, height: file.height, durationMs: file.durationMs, hasPoster: file.poster != nil
        )
    }

    /// The file as the message that names it lists it. Only ever from a row of
    /// this account that still names the attachment.
    private func find(_ attachmentId: String, in account: SealedFileAccount) async throws -> SealedFile {
        if account.isClosed { throw SealedFileError.stopped }
        if attachmentId == SealedFileText.goneId { throw SealedFileError.gone }
        if let known = account.file(attachmentId) { return known }
        func named(_ files: [SealedFile]) -> SealedFile? { files.first { $0.id == attachmentId } }
        let hint = hints.hint(attachmentId)?.messageId
        var listed = false
        for message in await source.messages(accountId: account.id, naming: attachmentId, hint: hint) {
            if let file = named(files(of: message)) { return try account.keep(file) }
            listed = true
            // A card of another tree: its mirror here holds a copy of it, and
            // its own row still says what is stored.
            for mirror in await source.mirrors(accountId: account.id, of: message.id) {
                let stored = Set(message.row.attachmentIds ?? [])
                let copied = SealedMessage.escalated(mirror.card, rootId: mirror.row.rootId, opener: opener)?.files ?? []
                if let file = named(copied), stored.contains(attachmentId) { return try account.keep(file) }
            }
        }
        if let message = try await source.lookUp(accountId: account.id, attachmentId: attachmentId) {
            if let file = named(files(of: message)) { return try account.keep(file) }
            listed = true
        }
        if account.isClosed || Task.isCancelled { throw SealedFileError.stopped }
        // A message that doesn't open here (yet) names it, or nothing does.
        throw listed ? SealedFileError.failed : SealedFileError.gone
    }

    /// The files a message names and its row still does.
    private func files(of message: SealedFileMessage) -> [SealedFile] {
        SealedMessage.open(body: message.body, card: message.card, row: message.row, opener: opener).files
    }

    // MARK: - Opening

    private func openOnce(_ file: SealedFile, poster: Bool, in account: SealedFileAccount) async throws -> SealedFileCopy {
        guard let object = poster ? file.poster : file.object else { throw SealedFileError.gone }
        let info = info(file)
        return try await account.write { [self] in
            let folder = try account.makeFolder()
            var opened = false
            defer { if !opened { account.discard(folder) } }
            // The stored bytes, still encrypted, beside the folder a view gets.
            let stored = account.folder.appendingPathComponent("\(UUID().uuidString).stored")
            defer { try? FileManager.default.removeItem(at: stored) }
            try await source.download(accountId: account.id, attachmentId: object.attachmentId, to: stored)
            let length = (try? FileManager.default.attributesOfItem(atPath: stored.path))?[.size] as? NSNumber
            guard length?.uint64Value == opener.crypto.storedBytes(object) else { throw SealedFileError.refused }
            let target = folder.appendingPathComponent(poster ? "poster" : Self.fileName(info))
            _ = await unlocked()
            let open: @Sendable () throws -> Void = { [crypto = opener.crypto] in
                if account.isClosed { throw SealedFileError.stopped }
                try crypto.openFile(object, source: stored, target: target)
                try? FileManager.default.setAttributes(Self.protection, ofItemAtPath: target.path)
            }
            do {
                try await blocking(open)
            } catch SealedFileError.failed {
                // The phone was locked meanwhile: again once it is not.
                guard await unlocked() else { throw SealedFileError.failed }
                try await blocking(open)
            }
            if account.isClosed || Task.isCancelled { throw SealedFileError.stopped }
            opened = true
            return SealedFileCopy(url: target, info: info, account: account)
        }
    }

    private func blocking(_ work: @escaping @Sendable () throws -> Void) async throws {
        try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, Error>) in
            self.work.addOperation { done.resume(with: Result(catching: work)) }
        }
    }

    /// What the system picks a player by is the listed type's extension, never
    /// the sender's alone; any other file keeps its cleaned name.
    static func fileName(_ info: SealedFileInfo) -> String {
        guard info.display.kind == .video || info.display.kind == .audio else { return info.name }
        let extensions: [String] = switch info.display.type {
        case "video/mp4": ["mp4", "m4v"]
        case "video/quicktime": ["mov"]
        case "video/webm", "audio/webm": ["webm"]
        case "audio/mpeg": ["mp3"]
        case "audio/mp4", "audio/x-m4a": ["m4a"]
        case "audio/aac": ["aac"]
        case "audio/ogg": ["ogg", "oga", "opus"]
        case "audio/wav": ["wav"]
        case "audio/flac": ["flac"]
        default: ["bin"]
        }
        let own = (info.name as NSString).pathExtension.lowercased()
        return extensions.contains(own) ? info.name : "\(info.name).\(extensions[0])"
    }
}

/// Waiting until the phone's files can be read.
public enum PhoneUnlock {
    /// Returns once `readable` says they can (true = they could not at first)
    /// or the task is cancelled. Asks again after every `pause`, so it needs
    /// no message from the system.
    public static func wait(readable: @Sendable () async -> Bool, pause: @Sendable () async -> Void) async -> Bool {
        if await readable() { return false }
        while true {
            await pause()
            if Task.isCancelled { return true }
            if await readable() { return true }
        }
    }

    /// Returns after `seconds`, or sooner with the next `name` or when the
    /// task is cancelled.
    public static func pause(seconds: Double, orUntil name: Notification.Name) async {
        await withTaskGroup(of: Void.self) { group in
            group.addTask { try? await Task.sleep(for: .seconds(seconds)) }
            group.addTask { for await _ in NotificationCenter.default.notifications(named: name).map({ _ in () }) { break } }
            await group.next()
            group.cancelAll()
        }
    }
}

/// What the first bytes say a picture is. Only these go to the system's
/// decoders, whatever type the message claims.
public enum SealedPicture {
    public static func isListed(_ data: Data) -> Bool {
        let head = [UInt8](data.prefix(64))
        func has(_ text: String, at start: Int = 0) -> Bool { head.dropFirst(start).starts(with: Array(text.utf8)) }
        if head.starts(with: [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) { return true }
        if head.starts(with: [0xFF, 0xD8, 0xFF]) { return true }
        if has("GIF87a") || has("GIF89a") { return true }
        if has("RIFF"), has("WEBP", at: 8) { return true }
        guard has("ftyp", at: 4), head.count >= 16 else { return false }
        // AVIF: the major brand, or one of the compatible ones in the box.
        let length = head.prefix(4).reduce(0) { $0 << 8 | Int($1) }
        return stride(from: 8, to: min(length, head.count) - 3, by: 4).contains { $0 != 12 && (has("avif", at: $0) || has("avis", at: $0)) }
    }
}
