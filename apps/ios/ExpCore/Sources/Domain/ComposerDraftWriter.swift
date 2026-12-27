import Foundation

/// #FEED-219 (fixtures/composer-draft.json `writes`): the writer every
/// composer's draft goes through, one per account. A field's text is written
/// `ComposerDraft.debounceMs` after the last keystroke, at once when the
/// composer goes away, after a send settles and when the app backgrounds.
/// Until a write has landed, its text stays here as the key's LOCAL copy (the
/// fixture's `local`), so a composer remounting in between never shows an
/// older synced row. A failed write is silent: the copy stays and the next
/// write retries. #ERR-59: that copy is also on disk (`ComposerDraftJournal`)
/// until the write lands, and is back after a crash or a kill (`restored`).
@MainActor
public final class ComposerDraftWriter {
    public struct Transport: Sendable {
        /// #EXP-2696: `state` = a `new:` row's jsonb as JSON text (nil for
        /// every other kind).
        public let upsert: @Sendable (_ teamId: String, _ key: String, _ text: String, _ state: String?) async throws -> Void
        public let delete: @Sendable (_ key: String) async throws -> Void

        public init(
            upsert: @escaping @Sendable (_ teamId: String, _ key: String, _ text: String, _ state: String?) async throws -> Void,
            delete: @escaping @Sendable (_ key: String) async throws -> Void
        ) {
            self.upsert = upsert
            self.delete = delete
        }

        /// A transport for text-only keys.
        public init(
            upsert: @escaping @Sendable (_ teamId: String, _ key: String, _ text: String) async throws -> Void,
            delete: @escaping @Sendable (_ key: String) async throws -> Void
        ) {
            self.upsert = { teamId, key, text, _ in try await upsert(teamId, key, text) }
            self.delete = delete
        }
    }

    private final class Entry {
        var teamId: String
        /// The newest text for the key, written or not.
        var text: String
        /// #EXP-2696: a `new:` row's state (JSON text) and its content
        /// verdict (`NewComposer.composerHasContent`); nil = text-only.
        var state: String?
        var hasContent: Bool?
        var timer: Task<Void, Never>?
        /// A write is in flight; `dirty` = another one is due after it.
        var writing = false
        var dirty = false
        /// Send was pressed and its message is not in the outbox yet: the
        /// disk and the server keep the sent text.
        var held = false

        init(teamId: String, text: String) {
            self.teamId = teamId
            self.text = text
        }
    }

    private let transport: Transport
    private let debounce: Duration
    private let journal: ComposerDraftJournal?
    private var entries: [String: Entry] = [:]
    private var restoring: Task<Void, Never>?

    public init(
        transport: Transport, debounce: Duration = .milliseconds(ComposerDraft.debounceMs),
        journal: ComposerDraftJournal? = nil
    ) {
        self.transport = transport
        self.debounce = debounce
        self.journal = journal
        guard let journal else { return }
        restoring = Task { [weak self] in
            let records = await journal.load()
            self?.restore(records)
        }
    }

    /// Returns once the drafts of a former process are local copies again.
    public func restored() async { await restoring?.value }

    /// They go out now, too. A key typed into since the start wins.
    private func restore(_ records: [ComposerDraftJournal.Record]) {
        for record in records where entries[record.key] == nil {
            let entry = Entry(teamId: record.teamId, text: record.text)
            entry.state = record.state
            entry.hasContent = record.hasContent
            entry.dirty = true
            entries[record.key] = entry
            Task { await flush(record.key) }
        }
    }

    /// The key's team became known: text typed before that can go out now.
    public func team(_ key: String, teamId: String) {
        guard let entry = entries[key], !teamId.isEmpty, entry.teamId != teamId else { return }
        entry.teamId = teamId
        entry.dirty = true
        record(key, entry)
        entry.timer?.cancel()
        schedule(key, entry)
    }

    /// Send was pressed: what the field does next (it empties) reaches neither
    /// the disk nor the server until `sendSettled`.
    public func holdForSend(_ key: String) {
        let entry = entries[key] ?? Entry(teamId: "", text: "")
        // A key with nothing pending: the text is the synced row's, safe there.
        guard entries[key] != nil else {
            entry.held = true
            entries[key] = entry
            return
        }
        entry.held = true
        entry.timer?.cancel()
        entry.timer = nil
    }

    /// The message is in the outbox, or its text is back in the field: the
    /// draft is what the field holds now.
    public func sendSettled(_ key: String) {
        guard let entry = entries[key], entry.held else { return }
        entry.held = false
        guard entry.dirty else {
            if !entry.writing {
                entries[key] = nil
                journal?.remove(key)
            }
            return
        }
        record(key, entry)
        Task { await flush(key) }
    }

    /// A deliberate sign-out: the account's unsent drafts go, on disk too.
    public func forget() {
        for entry in entries.values { entry.timer?.cancel() }
        entries.removeAll()
        journal?.deleteAll()
    }

    private func record(_ key: String, _ entry: Entry) {
        guard !entry.held else { return }
        journal?.put(.init(
            key: key, teamId: entry.teamId, text: entry.text, state: entry.state, hasContent: entry.hasContent
        ))
    }

    private func schedule(_ key: String, _ entry: Entry) {
        let debounce = debounce
        entry.timer = Task { [weak self] in
            try? await Task.sleep(for: debounce)
            guard !Task.isCancelled else { return }
            await self?.flush(key)
        }
    }

    /// The key's own write not yet landed (nil = nothing pending).
    public func local(_ key: String) -> String? {
        entries[key]?.text
    }

    /// The key's own state not yet landed (nil = nothing pending).
    public func localState(_ key: String) -> String? {
        entries[key]?.state
    }

    /// Record the field's text; it is written after the debounce, or at once.
    /// #EXP-2696: a `new:` row passes its `state` and whether the draft has
    /// content (else the row is deleted); other keys judge the text alone.
    public func write(
        key: String, teamId: String, text: String, state: String? = nil, hasContent: Bool? = nil, now: Bool = false
    ) {
        let entry = entries[key] ?? Entry(teamId: teamId, text: text)
        entries[key] = entry
        entry.teamId = teamId
        entry.text = text
        entry.state = state
        entry.hasContent = hasContent
        entry.dirty = true
        record(key, entry)
        entry.timer?.cancel()
        entry.timer = nil
        if now {
            Task { await flush(key) }
            return
        }
        schedule(key, entry)
    }

    /// Write the key's pending text now (no-op when nothing is due).
    public func flush(_ key: String) async {
        guard let entry = entries[key] else { return }
        entry.timer?.cancel()
        entry.timer = nil
        // No team yet: the server would refuse it; `team` sends it later.
        guard !entry.writing, entry.dirty, !entry.held, !entry.teamId.isEmpty else { return }
        let text = entry.text
        let state = entry.state
        entry.dirty = false
        entry.writing = true
        do {
            let write: ComposerDraft.Write = entry.hasContent.map { $0 ? .upsert(text) : .delete } ?? ComposerDraft.write(text)
            switch write {
            case let .upsert(value): try await transport.upsert(entry.teamId, key, value, state)
            case .delete: try await transport.delete(key)
            }
        } catch {
            // Silent: the local copy stays, the next write retries.
            entry.dirty = true
        }
        entry.writing = false
        guard entries[key] === entry else { return }
        if entry.dirty, entry.text != text || entry.state != state {
            // Typed while the write was in flight: write the newer text.
            if entry.timer == nil { await flush(key) }
            return
        }
        if !entry.dirty, entry.timer == nil, !entry.held {
            entries[key] = nil
            journal?.remove(key)
        }
    }

    /// Write every pending draft now (the app is backgrounding).
    public func flushAll() {
        if let journal { Task { await journal.flush() } }
        for key in entries.keys {
            Task { await flush(key) }
        }
    }
}
