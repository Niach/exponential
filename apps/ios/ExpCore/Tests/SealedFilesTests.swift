#if ENET_NODE
@testable import ExpCore
import Foundation
import GRDB
import XCTest

// #EXP-2969: whose files open, and what is left of them afterwards.
final class SealedFilesTests: XCTestCase {
    private static let root = "11111111-1111-4111-8111-111111111111"

    /// Messages and stored files by account, as two servers and two databases.
    private final class Source: SealedFileSource, @unchecked Sendable {
        let local = Locked<[String: [SealedFileMessage]]>([:])
        let mirrored = Locked<[String: [SealedFileMessage]]>([:])
        let server = Locked<[String: [SealedFileMessage]]>([:])
        let stored = Locked<[String: Data]>([:])
        let downloads = Locked<[String]>([])
        let lookUps = Locked<Int>(0)
        /// Holds a download back until it is opened.
        let gate = Locked<(@Sendable () async throws -> Void)?>(nil)

        func messages(accountId: String, naming id: String, hint: String?) async -> [SealedFileMessage] {
            (local.value[accountId] ?? []).filter { $0.row.attachmentIds?.contains(id) == true }
        }
        func mirrors(accountId: String, of messageId: String) async -> [SealedFileMessage] { mirrored.value[accountId] ?? [] }
        func lookUp(accountId: String, attachmentId: String) async throws -> SealedFileMessage? {
            lookUps.mutate { $0 += 1 }
            return server.value[accountId]?.first { $0.row.attachmentIds?.contains(attachmentId) == true }
        }
        func download(accountId: String, attachmentId: String, to target: URL) async throws {
            downloads.mutate { $0.append(attachmentId) }
            try await gate.value?()
            guard let data = stored.value[attachmentId] else { throw SealedFileError.gone }
            try data.write(to: target)
        }
    }

    private final class World: @unchecked Sendable {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("sealed-files-\(UUID().uuidString)")
        let source = Source()
        let ring = SealedKeyRing(persistence: .memory)
        let signedIn = Locked<Set<String>>(["A", "B"])
        let publicKey: String
        var files: SealedFiles!

        init() throws {
            let fixture = try SealedFileFixtureTests.fixture("sealed-content")
            publicKey = (fixture["tree"] as! [String: Any])["publicKey"] as! String
            ring.add(try SealedFileFixtureTests.keys().map { (SealedFilesTests.root, $0.key, $0.value) })
            files = make()
        }

        func make(unlocked: @escaping @Sendable () async -> Bool = { false }) -> SealedFiles {
            SealedFiles(
                root: folder, source: source, opener: SealedOpener(crypto: EnetSealedCrypto(), ring: ring), hints: SealedFileHints(),
                isSignedIn: { [signedIn] in signedIn.value.contains($0) }, unlocked: unlocked
            )
        }

        /// Seals `content` and a message that names it.
        func file(_ content: Data, name: String = "note.txt", type: String = "text/plain", poster: Data? = nil) throws -> SealedFile {
            func object(_ content: Data) throws -> SealedFileObject {
                let dir = FileManager.default.temporaryDirectory
                let plain = dir.appendingPathComponent(UUID().uuidString), sealed = dir.appendingPathComponent(UUID().uuidString)
                defer { [plain, sealed].forEach { try? FileManager.default.removeItem(at: $0) } }
                try content.write(to: plain)
                let entry = try sealFile(source: plain.path, target: sealed.path)
                let id = UUID().uuidString.lowercased()
                source.stored.mutate { $0[id] = try! Data(contentsOf: sealed) }
                return SealedFileObject(attachmentId: id, fileId: entry.fileId, key: entry.key, size: entry.size)
            }
            return SealedFile(object: try object(content), name: name, contentType: type, poster: try poster.map(object))
        }

        func message(_ files: [SealedFile], stored: [String]? = nil, author: String = "me", sender: String = "me") throws -> SealedFileMessage {
            let body = try sealMessage(
                treePublicKey: publicKey, epoch: 1, rootId: SealedFilesTests.root, sender: sender, text: "Here", files: files.map(\.enet)
            )
            return SealedFileMessage(
                id: UUID().uuidString,
                row: SealedRow(
                    rootId: SealedFilesTests.root, authorKind: "user", authorId: author, authorSessionId: nil,
                    attachmentIds: stored ?? files.map(\.id)
                ),
                body: body, card: nil
            )
        }

        /// Every file below the folder.
        func left() -> [String] {
            let all = FileManager.default.enumerator(at: folder, includingPropertiesForKeys: [.isRegularFileKey])?.allObjects as? [URL] ?? []
            return all.filter { (try? $0.resourceValues(forKeys: [.isRegularFileKey]))?.isRegularFile == true }.map(\.lastPathComponent)
        }

        func close() async {
            await withCheckedContinuation { done in files.accountsChanged { done.resume() } }
        }

        deinit { try? FileManager.default.removeItem(at: folder) }
    }

    private func refusal(_ work: () async throws -> Void) async -> SealedFileError? {
        do {
            try await work()
            return nil
        } catch { return error as? SealedFileError }
    }

    /// Waits for what runs on other queues.
    private func eventually(_ condition: () -> Bool, _ text: String = "", line: UInt = #line) async throws {
        for _ in 0..<300 where !condition() { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertTrue(condition(), text, line: line)
    }

    func testAFileOpensAndGoesWithItsLastHolder() async throws {
        let world = try World()
        let content = SealedFileFixtureTests.content(200_000)
        let file = try world.file(content, name: "../Plan: 1.txt")
        world.source.local.mutate { $0["A"] = [try! world.message([file])] }
        var copy: SealedFileCopy? = try await world.files.open(accountId: "A", attachmentId: file.id)
        XCTAssertEqual(try Data(contentsOf: XCTUnwrap(copy).url), content)
        XCTAssertEqual(copy?.url.lastPathComponent, "Plan_ 1.txt")
        XCTAssertEqual(copy?.info.display, .download)
        // Shared while it is held: no second download, and only the copy is there.
        var second: SealedFileCopy? = try await world.files.open(accountId: "A", attachmentId: file.id)
        XCTAssertEqual(second?.url, copy?.url)
        XCTAssertEqual(world.source.downloads.value.count, 1)
        XCTAssertEqual(world.left(), ["Plan_ 1.txt"])
        second = nil
        XCTAssertEqual(world.left().count, 1)
        copy = nil
        try await eventually { world.left().isEmpty }
    }

    func testAPosterIsAFileOfItsOwn() async throws {
        let world = try World()
        let file = try world.file(Data("film".utf8), name: "clip", type: "video/mp4", poster: Data("still".utf8))
        world.source.local.mutate { $0["A"] = [try! world.message([file])] }
        let info = try await world.files.info(accountId: "A", attachmentId: file.id)
        XCTAssertTrue(info.hasPoster)
        let poster = try await world.files.open(accountId: "A", attachmentId: file.id, poster: true)
        XCTAssertEqual(try Data(contentsOf: poster.url), Data("still".utf8))
        let film = try await world.files.open(accountId: "A", attachmentId: file.id)
        XCTAssertEqual(film.url.lastPathComponent, "clip.mp4")
    }

    func testChangedCutAndSwappedBytesAreRefusedAndLeaveNothing() async throws {
        let world = try World()
        let file = try world.file(SealedFileFixtureTests.content(200_000))
        world.source.local.mutate { $0["A"] = [try! world.message([file])] }
        let stored = try XCTUnwrap(world.source.stored.value[file.id])
        let header = 25, block = 65536 + 16
        var flipped = stored
        flipped[header + block + 10] ^= 3
        var swapped = stored
        swapped.replaceSubrange(header..<header + block, with: stored[header + block..<header + 2 * block])
        swapped.replaceSubrange(header + block..<header + 2 * block, with: stored[header..<header + block])
        for broken in [flipped, swapped, stored.dropLast(1), stored.prefix(header + block), Data(), Data("not sealed".utf8)] {
            world.source.stored.mutate { $0[file.id] = Data(broken) }
            let error = await refusal { _ = try await world.files.open(accountId: "A", attachmentId: file.id) }
            XCTAssertEqual(error, .refused)
            try await eventually { world.left().isEmpty }
        }
        // The right bytes open afterwards.
        world.source.stored.mutate { $0[file.id] = stored }
        _ = try await world.files.open(accountId: "A", attachmentId: file.id)
    }

    func testOnlyARowOfTheAccountThatNamesItOpensAFile() async throws {
        let world = try World()
        let file = try world.file(Data("secret".utf8))
        // Another account's message.
        world.source.local.mutate { $0["A"] = [try! world.message([file])] }
        let other = await refusal { _ = try await world.files.open(accountId: "B", attachmentId: file.id) }
        XCTAssertEqual(other, .gone)
        // A row that no longer names it, here and on the server.
        world.source.local.mutate { $0["A"] = [try! world.message([file], stored: [])] }
        world.source.server.mutate { $0["A"] = [try! world.message([file], stored: [])] }
        let gone = await refusal { _ = try await world.files.open(accountId: "A", attachmentId: file.id) }
        XCTAssertEqual(gone, .gone)
        // Somebody else's message under this row.
        world.source.server.mutate { $0["A"] = [try! world.message([file], author: "someone")] }
        let wrong = await refusal { _ = try await world.files.open(accountId: "A", attachmentId: file.id) }
        XCTAssertEqual(wrong, .failed)
        XCTAssertTrue(world.source.downloads.value.isEmpty)
        // Nothing was remembered: it opens as soon as a message names it.
        world.source.server.mutate { $0["A"] = [try! world.message([file])] }
        _ = try await world.files.open(accountId: "A", attachmentId: file.id)
    }

    func testAnotherMessageChangesNothingOfAKnownFile() async throws {
        let world = try World()
        let file = try world.file(Data("first".utf8), name: "first.txt")
        world.source.local.mutate { $0["A"] = [try! world.message([file])] }
        _ = try await world.files.open(accountId: "A", attachmentId: file.id)
        let claim = SealedFile(object: file.object, name: "other.png", contentType: "image/png")
        world.source.local.mutate { $0["A"] = [try! world.message([claim])] }
        let info = try await world.files.info(accountId: "A", attachmentId: file.id)
        XCTAssertEqual(info.name, "first.txt")
        XCTAssertEqual(info.display, .download)
    }

    func testAFileThatDoesNotOpenIsAskedForOnce() async throws {
        let world = try World()
        let file = try world.file(Data("new bytes".utf8))
        let stale = SealedFile(object: try world.file(Data("new bytes".utf8)).object.named(file.id), name: "a", contentType: "text/plain")
        world.source.local.mutate { $0["A"] = [try! world.message([stale])] }
        world.source.server.mutate { $0["A"] = [try! world.message([file])] }
        let copy = try await world.files.open(accountId: "A", attachmentId: file.id)
        XCTAssertEqual(try Data(contentsOf: copy.url), Data("new bytes".utf8))
        XCTAssertEqual(world.source.lookUps.value, 1)
    }

    func testAMirrorStandsInForALockedCard() async throws {
        let world = try World()
        let picture = try world.file(Data("png".utf8), name: "a.png", type: "image/png")
        let sealed = try sealFileCard(
            treePublicKey: world.publicKey, epoch: 1, rootId: Self.root,
            cardJson: #"{"kind":"question","question":"Which?"}"#, files: [picture.enet], answerFiles: []
        )
        let origin = { (stored: [String]) in
            SealedFileMessage(
                id: "origin", row: SealedRow(rootId: "elsewhere", authorKind: "agent", authorId: nil, authorSessionId: nil, attachmentIds: stored),
                body: "", card: sealed
            )
        }
        let object = try JSONSerialization.jsonObject(with: Data(sealed.utf8))
        let mirror = try SealedContentFixtureTests.json(["kind": "ask", "messageId": "origin", "sealedCard": object])
        world.source.mirrored.mutate {
            $0["A"] = [SealedFileMessage(
                id: "mirror", row: SealedRow(rootId: Self.root, authorKind: "agent", authorId: nil, authorSessionId: nil, attachmentIds: []),
                body: "", card: mirror
            )]
        }
        world.source.local.mutate { $0["A"] = [origin([picture.id])] }
        let copy = try await world.files.open(accountId: "A", attachmentId: picture.id)
        XCTAssertEqual(copy.info.display.kind, .picture)
    }

    // MARK: - Leaving an account

    func testASignOutDeletesEverythingOfThatAccountAlone() async throws {
        let world = try World()
        let a = try world.file(Data("a".utf8)), b = try world.file(Data("b".utf8), name: "b.txt")
        world.source.local.mutate { $0 = ["A": [try! world.message([a])], "B": [try! world.message([b])]] }
        let copyA = try await world.files.open(accountId: "A", attachmentId: a.id)
        let copyB = try await world.files.open(accountId: "B", attachmentId: b.id)
        let shared = try await world.files.write(Data("png".utf8), name: "../image.png", accountId: "A")
        XCTAssertEqual(try String(contentsOf: shared, encoding: .utf8), "png")
        XCTAssertEqual(shared.lastPathComponent, "image.png")
        world.files.keep(NSString("picture"), of: copyA, accountId: "A", key: "k", cost: 1)
        XCTAssertNotNil(world.files.picture(accountId: "A", key: "k"))

        world.signedIn.mutate { $0 = ["B"] }
        await world.close()
        XCTAssertEqual(world.left(), ["b.txt"], "a copy still in a view's hands is deleted too")
        XCTAssertFalse(copyA.isOpen)
        XCTAssertTrue(copyB.isOpen)
        let out = await refusal { _ = try await world.files.open(accountId: "A", attachmentId: a.id) }
        XCTAssertEqual(out, .stopped)
        let share = await refusal { _ = try await world.files.write(Data("png".utf8), name: "image.png", accountId: "A") }
        XCTAssertEqual(share, .stopped)
        XCTAssertEqual(world.left(), ["b.txt"])

        // The same account again: nothing of before is known.
        world.signedIn.mutate { $0 = ["A", "B"] }
        XCTAssertNil(world.files.picture(accountId: "A", key: "k"))
        world.files.keep(NSString("picture"), of: copyA, accountId: "A", key: "k", cost: 1)
        XCTAssertNil(world.files.picture(accountId: "A", key: "k"))
        world.source.local.mutate { $0["A"] = [] }
        let again = await refusal { _ = try await world.files.open(accountId: "A", attachmentId: a.id) }
        XCTAssertEqual(again, .gone)
    }

    func testASignOutStopsARunningOpen() async throws {
        let world = try World()
        let file = try world.file(SealedFileFixtureTests.content(100_000))
        world.source.local.mutate { $0["A"] = [try! world.message([file])] }
        // One download that hears the stop, one that ends as if it had not.
        for deaf in [false, true] {
            world.signedIn.mutate { $0 = ["A", "B"] }
            let release = Locked(false)
            world.source.gate.mutate { $0 = {
                while !release.value {
                    if !deaf { try Task.checkCancellation() }
                    try? await Task.sleep(nanoseconds: 2_000_000)
                }
            } }
            let before = world.source.downloads.value.count
            let open = Task { try await world.files.open(accountId: "A", attachmentId: file.id) }
            try await eventually { world.source.downloads.value.count > before }
            world.signedIn.mutate { $0 = ["B"] }
            let closed = Locked(false)
            world.files.accountsChanged { closed.mutate { $0 = true } }
            if deaf {
                try await Task.sleep(nanoseconds: 50_000_000)
                XCTAssertFalse(closed.value, "deleting waits for the open")
                release.mutate { $0 = true }
            }
            let error = await refusal { _ = try await open.value }
            XCTAssertEqual(error, .stopped)
            try await eventually { closed.value }
            XCTAssertTrue(world.left().isEmpty)
        }
    }

    func testAnOpenThatWaitsForTheUnlockStopsWithTheSignOut() async throws {
        let world = try World()
        let file = try world.file(Data("a".utf8))
        world.source.local.mutate { $0["A"] = [try! world.message([file])] }
        let waiting = Locked(false)
        world.files = world.make {
            waiting.mutate { $0 = true }
            while !Task.isCancelled { try? await Task.sleep(nanoseconds: 2_000_000) }
            return true
        }
        let open = Task { try await world.files.open(accountId: "A", attachmentId: file.id) }
        try await eventually { waiting.value }
        world.signedIn.mutate { $0 = [] }
        await world.close()
        let error = await refusal { _ = try await open.value }
        XCTAssertEqual(error, .stopped)
        XCTAssertTrue(world.left().isEmpty)
    }

    /// No message from the system comes: the value alone turns.
    func testAnOpenGoesOnOnceTheFilesCanBeRead() async throws {
        let world = try World()
        let file = try world.file(Data("a".utf8))
        world.source.local.mutate { $0["A"] = [try! world.message([file])] }
        let readable = Locked(false), asked = Locked(0)
        world.files = world.make {
            await PhoneUnlock.wait(
                readable: { asked.mutate { $0 += 1 }; return readable.value },
                pause: { await PhoneUnlock.pause(seconds: 0.01, orUntil: Notification.Name("never \(UUID())")) }
            )
        }
        let done = Locked(false)
        let open = Task { let copy = try await world.files.open(accountId: "A", attachmentId: file.id); done.mutate { $0 = true }; return copy }
        try await eventually { asked.value >= 3 }
        XCTAssertFalse(done.value)
        readable.mutate { $0 = true }
        let copy = try await open.value
        XCTAssertEqual(try Data(contentsOf: copy.url), Data("a".utf8))
    }

    func testTheWaitForTheUnlock() async throws {
        let open = await PhoneUnlock.wait(readable: { true }, pause: { XCTFail("nothing to wait for") })
        XCTAssertFalse(open)

        // Cancelled: it returns, and asks no more.
        let asked = Locked(0), never = Notification.Name("never \(UUID())")
        let wait = Task {
            await PhoneUnlock.wait(readable: { asked.mutate { $0 += 1 }; return false }, pause: { await PhoneUnlock.pause(seconds: 60, orUntil: never) })
        }
        try await eventually { asked.value == 1 }
        try await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertEqual(asked.value, 1, "it asks once a pause")
        wait.cancel()
        let locked = await wait.value
        XCTAssertTrue(locked)
        XCTAssertEqual(asked.value, 1)

        // The pause ends early with the message.
        let active = Notification.Name("active \(UUID())"), woken = Locked(false)
        let pause = Task { await PhoneUnlock.pause(seconds: 60, orUntil: active); woken.mutate { $0 = true } }
        try await eventually { NotificationCenter.default.post(name: active, object: nil); return woken.value }
        await pause.value
    }

    func testNobodyWaitingStopsTheOpen() async throws {
        let world = try World()
        let file = try world.file(Data("a".utf8))
        world.source.local.mutate { $0["A"] = [try! world.message([file])] }
        let stopped = Locked(false)
        world.source.gate.mutate { $0 = {
            while !Task.isCancelled { try? await Task.sleep(nanoseconds: 2_000_000) }
            stopped.mutate { $0 = true }
            throw SealedFileError.stopped
        } }
        let first = Task { try await world.files.open(accountId: "A", attachmentId: file.id) }
        let second = Task { try await world.files.open(accountId: "A", attachmentId: file.id) }
        try await eventually { !world.source.downloads.value.isEmpty }
        try await Task.sleep(nanoseconds: 50_000_000)
        first.cancel()
        try await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertFalse(stopped.value, "the second one still waits")
        second.cancel()
        try await eventually { stopped.value }
        XCTAssertEqual(world.source.downloads.value.count, 1)
        world.source.gate.mutate { $0 = nil }
        _ = try await world.files.open(accountId: "A", attachmentId: file.id)
    }

    // MARK: - The next start

    func testTheNextStartDeletesWhatAKilledRunLeft() async throws {
        let world = try World()
        let old = world.folder.appendingPathComponent("earlier-run/account/file")
        try FileManager.default.createDirectory(at: old, withIntermediateDirectories: true)
        for name in ["plan.pdf", ".x1.exp-part"] { try Data("x".utf8).write(to: old.appendingPathComponent(name)) }
        world.signedIn.mutate { $0 = [] }
        world.files.start()
        try await eventually { world.left().isEmpty }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: world.folder.path), [])
        XCTAssertEqual(try world.folder.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)
    }

    func testDeletingCarriesOnPastAFileThatStaysAndTriesAgain() async throws {
        let world = try World()
        let old = world.folder.appendingPathComponent("earlier-run")
        for name in ["a", "b", "c"] {
            try FileManager.default.createDirectory(at: old.appendingPathComponent(name), withIntermediateDirectories: true)
            try Data("x".utf8).write(to: old.appendingPathComponent(name).appendingPathComponent("\(name).txt"))
        }
        let stuck = old.appendingPathComponent("b")
        try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: stuck.path)
        world.files.start()
        try await eventually { world.left() == ["b.txt"] }
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: stuck.path)
        world.files.retryDeleting()
        try await eventually { world.left().isEmpty }
    }

    // MARK: - Answering a card with files

    private final class NoKeys: SessionKeysRegistry, @unchecked Sendable {
        func sendTarget(accountId: String, agentId: String?, appId: String?) async throws -> ServerSendTarget {
            ServerSendTarget(rootId: nil, epoch: nil, publicKey: nil)
        }
        func create(accountId: String, input: CreateTreeKeyInput) async throws { throw SealedCryptoError.unavailable }
        func mine(accountId: String, installId: String, rootIds: [String]?) async throws -> [HeldTreeKey] { [] }
        func pending(accountId: String, installId: String) async throws -> [PendingTreeKey] { [] }
        func wrap(accountId: String, installId: String, wraps: [PendingTreeKeyWrap]) async throws {}
        func publicKeys(accountId: String, rootIds: [String]) async throws -> [TreePublicKey] { [] }
        func requestKey(accountId: String, rootId: String) async throws -> RequestKeyResult { RequestKeyResult(state: "noHost") }
    }

    func testAnAnswerKeepsTheCardsFiles() async throws {
        let world = try World()
        let accountId = "sealed-answer-\(UUID().uuidString)"
        let db = DatabaseManager()
        defer {
            db.closePool(forAccountId: accountId)
            DatabaseManager.deleteFiles(forAccountId: accountId)
        }
        let pool = try db.pool(forAccountId: accountId)
        try DatabaseManager.runMigrations(on: pool)
        let root = try JSONSerialization.data(withJSONObject: [
            "id": Self.root, "team_id": "t", "user_id": "u", "device_id": "d", "created_at": "x", "updated_at": "x",
            "seal_public_key": world.publicKey, "seal_epoch": 1,
        ] as [String: Any])
        try await pool.write { conn in
            try JSONDecoder().decode(SessionEntity.self, from: root).save(conn)
        }
        let crypto = EnetSealedCrypto()
        let sealer = SessionSealer(
            holder: TreeKeyHolder(
                keys: NoKeys(), installs: nil, crypto: crypto, ring: world.ring,
                identity: { Data(repeating: 3, count: 32) }, installId: { _ in "install" }
            ),
            opener: SealedOpener(crypto: crypto, ring: world.ring), db: db, userId: { _ in "u" }
        )
        let one = try world.file(Data("1".utf8), name: "a.png", type: "image/png")
        let two = try world.file(Data("2".utf8), name: "b.pdf", type: "application/pdf")
        let card = try SealedContentFixtureTests.json([
            "kind": "question", "question": "Which?", "options": ["A", "B"],
            "pictures": [["label": "a", "attachmentId": one.id]], "optionPictures": ["a", NSNull()],
        ])
        let sealed = try sealFileCard(
            treePublicKey: world.publicKey, epoch: 1, rootId: Self.root, cardJson: card, files: [one.enet, two.enet], answerFiles: []
        )
        let input = { (ids: [String]?) in AnswerMessageInput(messageId: "m", answer: "A", decision: nil, fresh: nil, feedback: nil, attachmentIds: ids) }
        let answer = try await sealer.sealAnswer(accountId: accountId, input(nil), card: sealed, rootId: Self.root)
        let given = try SealedContentFixtureTests.json(XCTUnwrap(answer?.sealedCard.any))
        XCTAssertTrue(SealedEnvelope.isFileCard(given))
        let opened = crypto.openFileCard(given, rootId: Self.root, keys: world.ring.keys(rootId: Self.root))
        XCTAssertEqual(opened.files, [one, two])
        XCTAssertEqual(opened.answerFiles, [])
        let read = try XCTUnwrap(TreeMessageCard.parse(opened.json))
        XCTAssertEqual(read.answer, "A")
        XCTAssertEqual(read.question, "Which?")
        XCTAssertEqual(read.options.first?.attachmentId, one.id)

        // Files of the answer's own would be stored readable: nothing leaves.
        do {
            _ = try await sealer.sealAnswer(accountId: accountId, input([UUID().uuidString]), card: sealed, rootId: Self.root)
            XCTFail("answered with a file")
        } catch { XCTAssertEqual(error as? SealedOnlyError, SealedOnlyError()) }
        // Files that don't open are never dropped by an answer.
        let broken = try XCTUnwrap(try SealedFileFixtureTests.fixture()["cardCases"] as? [[String: Any]])
            .first { $0["name"] as? String == "a card without its files: one is not valid" }
        do {
            let json = try SealedContentFixtureTests.json(XCTUnwrap(broken?["card"]))
            _ = try await sealer.sealAnswer(accountId: accountId, input(nil), card: json, rootId: Self.root)
            XCTFail("answered without its files")
        } catch { XCTAssertEqual(error as? SealedFileError, .refused) }
    }

    // MARK: - 50 MB

    func testAFiftyMegabyteFile() async throws {
        let world = try World()
        let size = 50 * 1024 * 1024
        let file = try world.file(Data(count: size))
        world.source.local.mutate { $0["A"] = [try! world.message([file])] }
        let begin = Date()
        let copy = try await world.files.open(accountId: "A", attachmentId: file.id)
        print("50 MB opened in \(Int(Date().timeIntervalSince(begin) * 1000)) ms")
        XCTAssertEqual(try FileManager.default.attributesOfItem(atPath: copy.url.path)[.size] as? Int, size)
    }

    // MARK: - The account's database

    func testTheStoreFindsAMessageByItsRow() async throws {
        let accountId = "sealed-files-\(UUID().uuidString)"
        let db = DatabaseManager()
        defer {
            db.closePool(forAccountId: accountId)
            DatabaseManager.deleteFiles(forAccountId: accountId)
        }
        let pool = try db.pool(forAccountId: accountId)
        try DatabaseManager.runMigrations(on: pool)
        let id = "aaaaaaaa-0000-4000-8000-000000000001"
        try await pool.write { conn in
            for (name, ids, card) in [("m1", [id], nil), ("m2", [], #"{"kind":"ask","messageId":"m1","sealedCard":{"sealed":"v2:1:x"}}"#)] as [(String, [String], String?)] {
                try MessageEntity(
                    id: name, rootId: "r", teamId: "t", authorKind: "user", authorId: "me", body: "", card: card,
                    createdAt: "x", updatedAt: "x", attachmentIds: ids, sessionId: "r"
                ).save(conn)
            }
        }
        let auth = AuthRepository(accountStore: AccountStore(keychain: NoKeychain()))
        let http = HTTPClient(auth: auth)
        let source = SealedFileStoreSource(db: db, auth: auth, httpClient: http, trpc: TrpcClient(httpClient: http, auth: auth))
        let found = await source.messages(accountId: accountId, naming: id, hint: nil)
        XCTAssertEqual(found.map(\.id), ["m1"])
        XCTAssertEqual(found.first?.row.attachmentIds, [id])
        let hinted = await source.messages(accountId: accountId, naming: id, hint: "m2")
        XCTAssertEqual(hinted.map(\.id), ["m1"], "a hint that does not name it is no answer")
        let nothing = await source.messages(accountId: accountId, naming: "%", hint: nil)
        XCTAssertTrue(nothing.isEmpty)
        let mirrors = await source.mirrors(accountId: accountId, of: "m1")
        XCTAssertEqual(mirrors.map(\.id), ["m2"])
    }

    private struct NoKeychain: KeychainStoring {
        func get(_ key: String) throws -> String? { nil }
        func set(_ key: String, value: String?) -> Bool { true }
        func delete(_ key: String) {}
    }
}

private extension SealedFileObject {
    func named(_ id: String) -> SealedFileObject { SealedFileObject(attachmentId: id, fileId: fileId, key: key, size: size) }
}
#endif
