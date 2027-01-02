@testable import ExpCore
import Foundation
import XCTest

/// Chat keys after a server removed this install: kept and locked, never
/// deleted, never passed on.
final class TreeKeyLocksTests: XCTestCase {
    /// The store on disk, across ring instances (launches).
    private final class Disk: @unchecked Sendable {
        let keys = Locked<[String: [UInt32: Data]]>([:])
        let notes = Locked<[String: Data]>([:])
        let unreadable = Locked(false)
        let refusesWrites = Locked(false)
        let wipes = Locked(0)
        struct Unreadable: Error {}

        func ring() -> SealedKeyRing {
            SealedKeyRing(persistence: TreeKeyPersistence(
                load: {
                    if self.unreadable.value { throw Unreadable() }
                    return self.keys.value
                },
                save: { root, epoch, secret in self.keys.mutate { $0[root, default: [:]][epoch] = secret } },
                removeAll: { self.wipes.mutate { $0 += 1 }; self.keys.mutate { $0 = [:] }; self.notes.mutate { $0 = [:] } },
                readNote: { note in
                    if self.unreadable.value { throw Unreadable() }
                    return self.notes.value[note.rawValue]
                },
                writeNote: { note, data in
                    if self.refusesWrites.value { return false }
                    self.notes.mutate { $0[note.rawValue] = data }
                    return true
                }
            ))
        }
    }

    private func secret(_ byte: UInt8) -> Data { Data(repeating: byte, count: 32) }

    func testTwoAccountsBothLockedNothingDeletedAndEachOpensWhenItIsApproved() {
        let disk = Disk()
        let ring = disk.ring()
        ring.add([("a-root", 1, secret(1)), ("a-root", 2, secret(2))], accountId: "a")
        ring.add([("b-root", 1, secret(3))], accountId: "b")
        XCTAssertTrue(ring.lockAll(accountsOf: { _ in [:] }))
        for ring in [ring, disk.ring()] {
            XCTAssertEqual(ring.keys(rootId: "a-root"), [:])
            XCTAssertEqual(ring.keys(rootId: "b-root"), [:])
            XCTAssertTrue(ring.holds(rootId: "a-root", epoch: 1))
            XCTAssertEqual(ring.highestEpoch(rootId: "A-root"), 2)
            XCTAssertTrue(ring.hasLocks)
        }
        XCTAssertEqual(disk.keys.value["a-root"]?.count, 2)
        XCTAssertEqual(disk.wipes.value, 0)

        ring.approve(accountId: "a", signedIn: ["a", "b"])
        for ring in [ring, disk.ring()] {
            XCTAssertEqual(ring.keys(rootId: "A-root"), [1: secret(1), 2: secret(2)])
            XCTAssertEqual(ring.keys(rootId: "b-root"), [:])
            XCTAssertEqual(ring.usable(rootId: "a-root"), [:], "approval lifts no lock")
            XCTAssertTrue(ring.isLocked(rootId: "a-root", epoch: 2))
        }
        ring.approve(accountId: "b", signedIn: ["a", "b"])
        XCTAssertEqual(ring.keys(rootId: "b-root"), [1: secret(3)])
        XCTAssertEqual(ring.usable(rootId: "b-root"), [:])

        // Removed once more: everything closes again.
        XCTAssertTrue(ring.lockAll(accountsOf: { _ in [:] }))
        XCTAssertEqual(ring.keys(rootId: "a-root"), [:])
    }

    func testTheSameKeyAgainStaysLockedANewOneIsNot() {
        let disk = Disk()
        let ring = disk.ring()
        ring.add([("r", 1, secret(1))], accountId: "a")
        XCTAssertTrue(ring.lockAll(accountsOf: { _ in [:] }))
        ring.add([("R", 1, secret(1)), ("r", 2, secret(2))], accountId: "a")
        XCTAssertEqual(ring.usable(rootId: "r"), [2: secret(2)])
        XCTAssertEqual(ring.keys(rootId: "r"), [2: secret(2)])
        XCTAssertTrue(ring.waits(rootId: "r"), "its stored text holds what the old key opened")
        ring.approve(accountId: "a", signedIn: ["a"])
        ring.add([("r", 1, secret(1))], accountId: "a")
        XCTAssertEqual(ring.usable(rootId: "r"), [2: secret(2)])
        XCTAssertEqual(ring.keys(rootId: "r").count, 2)
    }

    func testUnreadableLocksLockEverything() {
        let disk = Disk()
        disk.ring().add([("r", 1, secret(1))], accountId: "a")
        disk.unreadable.mutate { $0 = true }
        let ring = disk.ring()
        XCTAssertEqual(ring.keys(rootId: "r"), [:])
        XCTAssertEqual(ring.usable(rootId: "r"), [:])
        XCTAssertTrue(ring.isLocked(rootId: "r", epoch: 1))
        XCTAssertTrue(ring.hasLocks)
        XCTAssertFalse(ring.lockAll(accountsOf: { _ in [:] }))
        ring.approve(accountId: "a", signedIn: ["a"])
        XCTAssertEqual(ring.keys(rootId: "r"), [:])
        // Readable again (after the first unlock): no lock was there.
        disk.unreadable.mutate { $0 = false }
        XCTAssertEqual(ring.usable(rootId: "r"), [1: secret(1)])
    }

    /// Keys read as none once (before the first unlock) are locked all the same.
    func testKeysThatCouldNotBeReadDoNotEscapeTheLock() {
        let disk = Disk()
        disk.ring().add([("r", 1, secret(1))], accountId: "b")
        disk.unreadable.mutate { $0 = true }
        let ring = disk.ring()
        XCTAssertEqual(ring.usable(rootId: "r"), [:])
        XCTAssertFalse(ring.lockAll(removed: ["a"], accountsOf: { _ in [:] }))
        disk.unreadable.mutate { $0 = false }
        XCTAssertTrue(ring.lockAll(removed: ["a"], accountsOf: { _ in [:] }))
        XCTAssertEqual(disk.ring().usable(rootId: "r"), [:])
        XCTAssertTrue(disk.ring().holds(rootId: "r", epoch: 1))
    }

    /// Removed while it held no key: no stored text goes out any more. A new
    /// install's first identity is no loss.
    func testAnInstallThatLostItsPlaceWithoutKeysIsMarkedToo() {
        let disk = Disk()
        XCTAssertFalse(disk.ring().hasLocks)
        XCTAssertTrue(disk.ring().lockAll(accountsOf: { _ in [:] }))
        XCTAssertFalse(disk.ring().hasLocks)
        XCTAssertTrue(disk.ring().lockAll(removed: ["a"], accountsOf: { _ in [:] }))
        XCTAssertTrue(disk.ring().hasLocks)
        XCTAssertTrue(disk.ring().lockAll(accountsOf: { _ in [:] }))
        XCTAssertTrue(disk.ring().hasLocks)
    }

    func testALockThatCannotBeSavedSaysSoAndHoldsMeanwhile() {
        let disk = Disk()
        let ring = disk.ring()
        ring.add([("r", 1, secret(1))], accountId: "a")
        disk.refusesWrites.mutate { $0 = true }
        XCTAssertFalse(ring.lockAll(accountsOf: { _ in [:] }))
        XCTAssertEqual(ring.usable(rootId: "r"), [:])
        disk.refusesWrites.mutate { $0 = false }
        XCTAssertTrue(ring.lockAll(accountsOf: { _ in [:] }))
        XCTAssertEqual(disk.ring().keys(rootId: "r"), [:])
    }

    /// Keys kept before they were stored with their account.
    func testAKeyWithoutAnAccountIsFoundInTheChatListsOrWaitsForEveryAccount() {
        let disk = Disk()
        disk.keys.mutate { $0 = ["listed": [1: secret(1)], "nobody": [1: secret(2)]] }
        let ring = disk.ring()
        XCTAssertTrue(ring.lockAll(accountsOf: { roots in
            XCTAssertEqual(roots, ["listed", "nobody"])
            return ["listed": ["a"]]
        }))
        ring.approve(accountId: "a", signedIn: ["a", "b"])
        XCTAssertEqual(ring.keys(rootId: "listed").count, 1)
        XCTAssertEqual(ring.keys(rootId: "nobody"), [:])
        ring.approve(accountId: "b", signedIn: ["a", "b"])
        XCTAssertEqual(ring.keys(rootId: "nobody").count, 1)
    }

    /// The Notification Service Extension reads this very text (ExpPush
    /// `QuestionPushFixtureTests.testALockedKeyOpensNoPush`).
    func testTheStoredFormIsTheExtensions() throws {
        let data = Data(#"{"keys":{"abc:1":["a"]},"open":["b"],"later":["abc:1"],"lost":true}"#.utf8)
        let locks = try JSONDecoder().decode(TreeKeyLocks.self, from: data)
        XCTAssertTrue(locks.isHidden(rootId: "ABC", epoch: 1))
        XCTAssertFalse(locks.isLocked(rootId: "abc", epoch: 2))
        XCTAssertEqual(try JSONDecoder().decode(TreeKeyLocks.self, from: JSONEncoder().encode(locks)), locks)
    }

    func testSigningTheLastAccountOutForgetsKeysAndLocks() {
        let disk = Disk()
        let ring = disk.ring()
        ring.add([("r", 1, secret(1))], accountId: "a")
        XCTAssertTrue(ring.lockAll(accountsOf: { _ in [:] }))
        ring.removeAll()
        XCTAssertEqual(disk.wipes.value, 1)
        ring.add([("r", 1, secret(1))], accountId: "a")
        XCTAssertEqual(ring.usable(rootId: "r"), [1: secret(1)])
    }

    private func store(_ endpoint: String, joined: Bool = true) -> TrustStore {
        var store = TrustStore(selfEndpointId: endpoint, userId: "user-b")
        store.joined = joined
        store.declined = ["declined"]
        return store
    }

    private func kept(_ disk: Disk) throws -> KeptTrust {
        try disk.notes.value["trust"].map { try JSONDecoder().decode(KeptTrust.self, from: $0) } ?? KeptTrust()
    }

    private func locks(_ disk: Disk) throws -> TreeKeyLocks {
        try JSONDecoder().decode(TreeKeyLocks.self, from: XCTUnwrap(disk.notes.value["locks"]))
    }

    func testTheOtherAccountsTrustIsKeptTheRemovedOnesIsNot() throws {
        let disk = Disk()
        let ring = disk.ring()
        ring.add([("a-root", 1, secret(1)), ("shared", 1, secret(2))], accountId: "a")
        ring.add([("b-root", 1, secret(3)), ("shared", 1, secret(2))], accountId: "b")
        let before = store("old")
        // Twice, as the service does around the change of the key.
        for _ in 0..<2 {
            XCTAssertTrue(ring.lockAll(removed: ["a"], trustOf: { _ in before }, accountsOf: { _ in [:] }))
        }
        XCTAssertEqual(try kept(disk).accounts.keys.sorted(), ["b"])
        XCTAssertEqual(try kept(disk).accounts["b"]?.map(\.store), [before])
        XCTAssertEqual(try kept(disk).accounts["b"]?.first?.keys, ["b-root:1", "shared:1"])
        XCTAssertEqual(try locks(disk).later, ["b-root:1"])
        // It changes nothing in this version.
        ring.approve(accountId: "b", signedIn: ["a", "b"])
        XCTAssertEqual(ring.keys(rootId: "b-root").count, 1)
        XCTAssertEqual(ring.usable(rootId: "b-root"), [:])
        // Signed out, or removed there too: gone, and the lock is for good.
        let ends: [(SealedKeyRing) -> Void] = [
            { $0.signedOut(accountId: "b") },
            { _ = $0.lockAll(removed: ["b"], trustOf: { _ in before }, accountsOf: { _ in [:] }) },
        ]
        for end in ends {
            let copy = Disk()
            copy.keys.mutate { $0 = disk.keys.value }
            copy.notes.mutate { $0 = disk.notes.value }
            end(copy.ring())
            XCTAssertEqual(try kept(copy).accounts, [:])
            XCTAssertEqual(try locks(copy).later, [])
            XCTAssertEqual(copy.ring().usable(rootId: "b-root"), [:])
        }
    }

    func testTheOlderTrustStaysWhileTheAccountStillWaits() throws {
        let disk = Disk()
        let ring = disk.ring()
        ring.add([("r", 1, secret(1))], accountId: "b")
        XCTAssertTrue(ring.lockAll(removed: ["a"], trustOf: { _ in self.store("one") }, accountsOf: { _ in [:] }))
        ring.add([("r", 2, secret(2))], accountId: "b")
        XCTAssertTrue(ring.lockAll(removed: ["a"], trustOf: { _ in self.store("two", joined: false) }, accountsOf: { _ in [:] }))
        XCTAssertEqual(try kept(disk).accounts["b"]?.map(\.store.selfEndpointId), ["one"])
        // Approved in between: its new trust is kept beside the old one.
        ring.add([("r", 3, secret(3))], accountId: "b")
        XCTAssertTrue(ring.lockAll(removed: ["a"], trustOf: { _ in self.store("three") }, accountsOf: { _ in [:] }))
        XCTAssertEqual(try kept(disk).accounts["b"]?.map(\.store.selfEndpointId), ["one", "three"])
        XCTAssertEqual(try kept(disk).accounts["b"]?.map(\.keys), [["r:1", "r:2"], ["r:3"]])
    }

    func testUnreadableKeptTrustChangesNothingElse() throws {
        let disk = Disk()
        disk.notes.mutate { $0["trust"] = Data("broken".utf8) }
        let ring = disk.ring()
        ring.add([("r", 1, secret(1))], accountId: "b")
        XCTAssertTrue(ring.lockAll(removed: ["a"], trustOf: { _ in self.store("old") }, accountsOf: { _ in [:] }))
        XCTAssertEqual(disk.notes.value["trust"], Data("broken".utf8))
        XCTAssertEqual(try locks(disk).later, [])
        ring.keepApprovals { _ in nil }
        ring.approve(accountId: "b", signedIn: ["b"])
        XCTAssertEqual(ring.keys(rootId: "r").count, 1)
        XCTAssertEqual(ring.usable(rootId: "r"), [:])
        ring.signedOut(accountId: "b")
        XCTAssertEqual(ring.usable(rootId: "r"), [:])
    }

    func testALockSavedOnTheSecondTryKeepsTheTrustToo() throws {
        let disk = Disk()
        let ring = disk.ring()
        ring.add([("r", 1, secret(1))], accountId: "b")
        disk.refusesWrites.mutate { $0 = true }
        XCTAssertFalse(ring.lockAll(removed: ["a"], trustOf: { _ in self.store("old") }, accountsOf: { _ in [:] }))
        disk.refusesWrites.mutate { $0 = false }
        XCTAssertTrue(ring.lockAll(removed: ["a"], trustOf: { _ in self.store("old") }, accountsOf: { _ in [:] }))
        XCTAssertEqual(try locks(disk).later, ["r:1"])
        XCTAssertEqual(try kept(disk).accounts["b"]?.count, 1)
    }

    /// The old key's approval of the new one is the ordinary one.
    func testTheOldKeysApprovalIsKept() throws {
        #if ENET_NODE
        let trust = EnetTrustCrypto(), sealed = EnetSealedCrypto()
        let old = Data(repeating: 9, count: 32), new = Data(repeating: 8, count: 32)
        let disk = Disk()
        let ring = disk.ring()
        ring.add([("r", 1, secret(1))], accountId: "b")
        XCTAssertTrue(ring.lockAll(removed: ["a"], trustOf: { _ in self.store("old") }, accountsOf: { _ in [:] }))
        ring.keepApprovals { KeptTrust.approval(old: old, new: new, store: $0, trust: trust, sealed: sealed) }
        let approval = try XCTUnwrap(kept(disk).accounts["b"]?.last?.approvals.first)
        XCTAssertEqual(approval.approverEndpointId, try trust.endpointId(identity: old))
        let message = try XCTUnwrap(InstallApproval.message(
            .approve, userId: "user-b", endpointId: trust.endpointId(identity: new), x25519Public: sealed.installKey(identity: new).publicKey
        ))
        XCTAssertTrue(trust.verify(signature: approval.signature, message: message, endpointId: approval.approverEndpointId))
        #else
        throw XCTSkip("the full ExponentialNetFFI.xcframework was not built (build-ios.sh)")
        #endif
    }

    /// A key this phone made while its own key changed is kept, locked.
    func testAKeyMadeUnderTheKeyBeforeIsLocked() {
        let disk = Disk()
        let ring = disk.ring()
        XCTAssertTrue(ring.lockAll(removed: ["a"], accountsOf: { _ in [:] }))
        ring.add([("r", 1, secret(1))], accountId: "a", late: true)
        ring.add([("r", 2, secret(2))], accountId: "a")
        XCTAssertEqual(ring.usable(rootId: "r"), [2: secret(2)])
        XCTAssertEqual(disk.ring().usable(rootId: "r"), [2: secret(2)])
        ring.approve(accountId: "a", signedIn: ["a"])
        XCTAssertEqual(ring.keys(rootId: "r").count, 2)
    }

    private struct NoServer: InstallTrustApi {
        func trust(accountId: String, installId: String) async throws -> TrustAnswer { throw URLError(.notConnectedToInternet) }
        func claimRoot(accountId: String, installId: String, signature: String, approvals: [RootClaimApproval]?) async throws {}
        func approve(accountId: String, installId: String, subjectInstallId: String, kind: ApprovalKind, signature: String) async throws {}
        func requestApproval(accountId: String, installId: String) async throws {}
        func revoke(accountId: String, installId: String) async throws {}
    }

    /// The phone's own key changes while a fetched key is being checked.
    func testAKeyFetchedForTheKeyBeforeIsNotAdded() async throws {
        #if ENET_NODE
        let crypto = EnetSealedCrypto()
        let old = Data(repeating: 9, count: 32), new = Data(repeating: 8, count: 32)
        let tree = crypto.generateTreeKey()
        let root = "01234567-89ab-4def-8123-456789abcdef"
        let wrap = HeldTreeKey(rootId: root, epoch: 1, wrapped: try crypto.wrap(installPublic: crypto.installKey(identity: old).publicKey, treeSecret: tree.secret))
        for changes in [false, true] {
            let identity = Locked(old)
            let api = TreeKeyHolderTests.FakeKeys()
            api.held.mutate { $0 = [wrap] }
            let ring = Disk().ring()
            let keeper = InstallTrustKeeper(
                api: NoServer(), crypto: EnetTrustCrypto(), persistence: .memory(), identity: { identity.value },
                see: { _, _ in
                    if changes { identity.mutate { $0 = new } }
                    return .unknown
                }
            )
            let holder = TreeKeyHolder(
                keys: api, installs: nil, crypto: crypto, trust: keeper, ring: ring, identity: { identity.value }, installId: { _ in "install-me" }
            )
            let fetched = await holder.fetch(accountId: "a", installId: "install-me", rootIds: [root])
            XCTAssertEqual(fetched, !changes)
            XCTAssertEqual(identity.value, changes ? new : old)
            XCTAssertEqual(ring.holds(rootId: root, epoch: 1), !changes)
        }
        #else
        throw XCTSkip("the full ExponentialNetFFI.xcframework was not built (build-ios.sh)")
        #endif
    }

    /// The holder: a locked key is never wrapped for another install, sealed
    /// to or used in a call, also once the account is approved again.
    func testALockedKeyNeverLeavesTheHolder() async throws {
        #if ENET_NODE
        let crypto = EnetSealedCrypto()
        let identity = Data(repeating: 9, count: 32)
        let own = try crypto.installKey(identity: identity), other = try crypto.installKey(identity: Data(repeating: 8, count: 32))
        let old = crypto.generateTreeKey(), new = crypto.generateTreeKey()
        let api = TreeKeyHolderTests.FakeKeys()
        let ring = Disk().ring()
        ring.add([("r", 1, old.secret)], accountId: "a")
        XCTAssertTrue(ring.lockAll(accountsOf: { _ in [:] }))
        ring.approve(accountId: "a", signedIn: ["a"])
        // The server hands the old key over again, and a new one.
        let wraps = [
            HeldTreeKey(rootId: "r", epoch: 1, wrapped: try crypto.wrap(installPublic: own.publicKey, treeSecret: old.secret)),
            HeldTreeKey(rootId: "r", epoch: 2, wrapped: try crypto.wrap(installPublic: own.publicKey, treeSecret: new.secret)),
        ]
        api.held.mutate { $0 = wraps }
        api.pendingPairs.mutate {
            $0 = [(UInt32(1), old.publicKey), (2, new.publicKey)].map {
                PendingTreeKey(rootId: "r", epoch: $0.0, publicKey: $0.1, targetInstallId: "other", targetX25519Public: other.publicKey)
            }
        }
        let holder = TreeKeyHolder(
            keys: api, installs: nil, crypto: crypto, ring: ring, identity: { identity }, installId: { _ in "install-me" }
        )
        await holder.sync(accountId: "a")
        XCTAssertEqual(api.wrapped.value.map(\.epoch), [2])
        XCTAssertEqual(holder.held(rootId: "r").count, 2, "it opens here")
        let oldAllowed = await holder.sealAllowed(accountId: "a", rootId: "r", key: TreeSealKey(publicKey: old.publicKey, epoch: 1))
        let newAllowed = await holder.sealAllowed(accountId: "a", rootId: "r", key: TreeSealKey(publicKey: new.publicKey, epoch: 2))
        XCTAssertFalse(oldAllowed)
        XCTAssertTrue(newAllowed)
        let oldCall = await holder.callSecret(accountId: "a", rootId: "r", epoch: 1)
        let newCall = await holder.callSecret(accountId: "a", rootId: "r", epoch: 2)
        XCTAssertNil(oldCall)
        XCTAssertEqual(newCall, new.secret)
        XCTAssertNil(SteerTreeSealer(crypto: crypto, ring: ring, rootId: "r", key: TreeSealKey(publicKey: old.publicKey, epoch: 1)))
        XCTAssertNotNil(SteerTreeSealer(crypto: crypto, ring: ring, rootId: "r", key: TreeSealKey(publicKey: new.publicKey, epoch: 2)))
        #else
        throw XCTSkip("the full ExponentialNetFFI.xcframework was not built (build-ios.sh)")
        #endif
    }
}
