import GRDB
import XCTest
@testable import ExpCore

// #EXP-2369: the cloud-device seam's data off the synced rows — the device
// joins by `device_row_id`, the caller's own by `user_id`, and busy sessions
// count like the server scheduler.
final class CloudDeviceRowsTests: XCTestCase {
    private var tempDir: URL!
    private var pool: DatabasePool!

    override func setUpWithError() throws {
        tempDir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        pool = try DatabasePool(path: tempDir.appendingPathComponent("t.sqlite").path)
        try DatabaseManager.runMigrations(on: pool)
    }

    override func tearDownWithError() throws {
        try? pool.close()
        pool = nil
        try? FileManager.default.removeItem(at: tempDir)
    }

    func testSnapshotJoinsRowsDevicesAndBusySessions() throws {
        let at = "2026-12-01T00:00:00Z"
        try pool.write { db in
            try DeviceEntity(id: "row-1", userId: "me", deviceId: "dev-cloud", label: "Cloud", kind: "desktop").save(db)
            try CloudDeviceEntity(
                id: "cd-1", userId: "me", deviceRowId: "row-1", tier: "m", state: "running",
                periodStart: "2026-11-15T00:00:00Z", activeSeconds: 9000, diskBytes: 3_200_000_000
            ).save(db)
            try CloudDeviceEntity(id: "cd-2", userId: "mate", state: "creating", step: "booting", periodStart: at).save(db)
            try SessionEntity(id: "s-busy", teamId: "t", userId: "me", deviceId: "dev-cloud", status: "running", busy: true, createdAt: at, updatedAt: at).save(db)
            try SessionEntity(id: "s-bg", teamId: "t", userId: "me", deviceId: "dev-cloud", status: "idle", background: true, createdAt: at, updatedAt: at).save(db)
            try SessionEntity(id: "s-idle", teamId: "t", userId: "me", deviceId: "dev-cloud", status: "idle", createdAt: at, updatedAt: at).save(db)
            try SessionEntity(id: "s-ended", teamId: "t", userId: "me", deviceId: "dev-cloud", status: "ended", busy: true, createdAt: at, updatedAt: at).save(db)
            try SessionEntity(id: "s-other", teamId: "t", userId: "me", deviceId: "dev-other", status: "running", busy: true, createdAt: at, updatedAt: at).save(db)
        }
        let snapshot = try pool.read { db in try CloudDeviceRows.fetch(db, me: "me") }
        let want = CloudDevice.View(
            tier: "m", state: "running", queued: false, step: nil, activeSeconds: 9000,
            diskBytes: 3_200_000_000, busySessions: 2, periodEnd: CloudDevice.periodEnd("2026-11-15T00:00:00Z")
        )
        XCTAssertEqual(snapshot.mine, CloudDeviceRows.Entry(id: "cd-1", view: want, deviceId: "dev-cloud", sessions: 4))
        // A session ran (ended ones count): no first prompt.
        XCTAssertEqual(snapshot.mine?.firstPrompt, false)
        // The kind never decides: the row's `device_row_id` does.
        XCTAssertEqual(snapshot.byDeviceRow["row-1"]?.view, want)
        XCTAssertEqual(snapshot.byDeviceRow.count, 1)

        let mate = try pool.read { db in try CloudDeviceRows.fetch(db, me: "mate") }
        XCTAssertEqual(mate.mine?.id, "cd-2")
        XCTAssertEqual(mate.mine?.view.step, "booting")
        XCTAssertNil(try pool.read { db in try CloudDeviceRows.fetch(db, me: "nobody") }.mine)
    }

    /// #EXP-2372: the starter repository (its synced row's team and
    /// remote) and the first prompt until a session exists on the machine.
    func testStarterRepositoryAndFirstPrompt() throws {
        let at = "2026-12-01T00:00:00Z"
        try pool.write { db in
            try DeviceEntity(id: "row-1", userId: "me", deviceId: "dev-cloud", label: "Cloud", kind: "cloud").save(db)
            try RepositoryEntity(id: "r-hello", teamId: "t-acme", provider: "ecode", fullName: "acme/hello").save(db)
            try CloudDeviceEntity(
                id: "cd-1", userId: "me", deviceRowId: "row-1", state: "running", starterRepositoryId: "r-hello", periodStart: at
            ).save(db)
        }
        let before = try XCTUnwrap(try pool.read { db in try CloudDeviceRows.fetch(db, me: "me") }.mine)
        XCTAssertEqual(before.deviceId, "dev-cloud")
        XCTAssertEqual(before.starterRepositoryId, "r-hello")
        XCTAssertEqual(before.starterTeamId, "t-acme")
        XCTAssertEqual(before.starterRemote, CloudDevice.starterRemote(teamSlug: "acme"))
        XCTAssertTrue(before.firstPrompt)
        XCTAssertEqual(CloudDevice.createCard(state: before.view.state, step: before.view.step, firstPrompt: before.firstPrompt), "firstPrompt")

        try pool.write { db in
            try SessionEntity(id: "s-1", teamId: "t-acme", userId: "me", deviceId: "dev-cloud", status: "ended", createdAt: at, updatedAt: at).save(db)
        }
        let after = try XCTUnwrap(try pool.read { db in try CloudDeviceRows.fetch(db, me: "me") }.mine)
        XCTAssertEqual(after.sessions, 1)
        XCTAssertFalse(after.firstPrompt)
    }

    func testPostgresPeriodStartReadsLikeRfc3339() {
        // The shape delivers Postgres text, not RFC 3339.
        XCTAssertEqual(CloudDevice.periodEnd("2026-11-29 17:59:18.729658+00"), "2026-12-29T17:59:18Z")
        XCTAssertEqual(CloudDevice.resetsLabel(CloudDevice.periodEnd("2026-11-29 17:59:18.729658+00")), "Dec 29")
    }

    func testDeletedRowIsNoDevice() {
        let row = CloudDeviceEntity(id: "cd", userId: "me", deviceRowId: "row", state: "deleted")
        XCTAssertEqual(CloudDeviceRows.snapshot(rows: [row], deviceIds: [:], busy: [:], me: "me"), .empty)
    }
}
