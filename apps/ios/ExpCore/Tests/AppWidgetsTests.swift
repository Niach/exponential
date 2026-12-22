import Foundation
import XCTest
@testable import ExpCore

// #VAPP-358 (home-widgets.json APP): the last card of a placed widget, its
// refresh and the calls' wire.
final class AppWidgetsTests: XCTestCase {
    private let pick = AppWidgets.Pick(accountId: "a1", appId: "app-1", name: "walk")

    private func answer(_ value: String) -> AppWidgets.Answer {
        AppWidgets.Answer(
            appId: "app-1", name: "walk", appName: "Habits", screen: "today", params: ["habit": "walk"],
            card: HomeWidgets.AppCard(
                title: "Walk", icon: "check", color: nil, value: value, unit: nil, label: nil, done: false,
                actions: [HomeWidgets.AppCard.Action(title: "Done", input: nil)]
            )
        )
    }

    func testPickRoundTrips() {
        XCTAssertEqual(AppWidgets.Pick(id: pick.id), pick)
        XCTAssertNil(AppWidgets.Pick(id: "a1|app-1"))
        XCTAssertNil(AppWidgets.Pick(id: "a1||walk"))
    }

    func testATapsCardIsNotReadAgainNorOverwritten() {
        let now = Date(timeIntervalSince1970: 1_000)
        let tapped = AppWidgets.Stored(answer: answer("4"), at: now)
        XCTAssertTrue(AppWidgets.isStale(nil, now: now))
        XCTAssertFalse(AppWidgets.isStale(tapped, now: now.addingTimeInterval(1)))
        XCTAssertTrue(AppWidgets.isStale(tapped, now: now.addingTimeInterval(AppWidgets.settle)))
        // A read begun before the tap answers late: the tap's card stays.
        XCTAssertEqual(
            AppWidgets.merged(tapped, answer: answer("3"), began: now.addingTimeInterval(-1), now: now), tapped
        )
        let later = now.addingTimeInterval(60)
        XCTAssertEqual(AppWidgets.merged(tapped, answer: answer("5"), began: later, now: later).answer, answer("5"))
        XCTAssertTrue(AppWidgets.merged(tapped, answer: nil, began: later, now: later).gone)
    }

    func testRefreshIsHourlyAndAfterMidnight() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "Europe/Vienna"))
        func at(_ hour: Int, _ minute: Int) throws -> Date {
            try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: 12, day: 21, hour: hour, minute: minute)))
        }
        XCTAssertEqual(AppWidgets.nextRefresh(after: try at(9, 0), calendar: calendar), try at(10, 0))
        XCTAssertEqual(
            AppWidgets.nextRefresh(after: try at(23, 40), calendar: calendar), try at(24, 0).addingTimeInterval(5)
        )
    }

    func testStoreKeepsOnlySignedInAccounts() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let store = AppWidgets.Store(directory: directory)
        let other = AppWidgets.Pick(accountId: "a2", appId: "app-1", name: "walk")
        let stored = AppWidgets.Stored(answer: answer("3"), failed: true, at: Date(timeIntervalSince1970: 5))
        store.save(stored, for: pick)
        store.save(stored, for: other)
        XCTAssertEqual(store.load(pick), stored)
        store.keep(accountIds: ["a1"])
        XCTAssertEqual(store.load(pick), stored)
        XCTAssertNil(store.load(other))
    }

    func testLinkIsThePushesAppTarget() throws {
        let url = HomeWidgets.Links.app("app-1", screen: "today", params: ["habit": "a&b"], userId: "u1")
        let items = try XCTUnwrap(URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems)
        var data: [AnyHashable: Any] = [InboxRoute.PushAppKeys.appId: url.lastPathComponent]
        for item in items { data[item.name] = item.value }
        XCTAssertEqual(
            InboxRoute.pushAppTarget(data), InboxRoute.AppTarget(appId: "app-1", screen: "today", params: ["habit": "a&b"])
        )
        XCTAssertEqual(data[HomeWidgets.Links.userId] as? String, "u1")
    }

    func testClientReadsRunsAndRefuses() async throws {
        let account = ServerAccount(
            id: "a1", instanceUrl: "https://widgets.test", token: "t", userEmail: nil, userName: nil, userId: "u1",
            isAdmin: false, lastUsedAt: Date()
        )
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [WidgetServer.self]
        let client = try XCTUnwrap(AppWidgets.Client(account: account, session: URLSession(configuration: config)))
        let read = try await client.read(pick)
        XCTAssertEqual(read?.card.value, "3")
        let gone = try await client.read(AppWidgets.Pick(accountId: "a1", appId: "app-1", name: "gone"))
        XCTAssertNil(gone)
        let run = try await client.run(pick, action: 0, title: "Done", value: "72,5")
        XCTAssertEqual(run.card.value, "72,5")
        do {
            _ = try await client.run(pick, action: 9, title: "Done", value: nil)
            XCTFail("a refusal is not a card")
        } catch {}
    }
}

/// A stand-in for `apps.widgets.*`.
private final class WidgetServer: URLProtocol {
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}

    override func startLoading() {
        let url = request.url!
        var status = request.value(forHTTPHeaderField: "Authorization") == "Bearer t" ? 200 : 401
        func answer(_ value: String) -> [String: Any] {
            ["appId": "app-1", "name": "walk", "appName": "Habits", "teamId": "t1", "screen": NSNull(), "params": [:],
             "card": ["title": "Walk", "icon": NSNull(), "color": NSNull(), "value": value, "unit": NSNull(),
                      "label": NSNull(), "done": false, "actions": []] as [String: Any]]
        }
        var data: [String: Any] = [:]
        if url.path.hasSuffix("apps.widgets.read") {
            let input = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first?.value ?? ""
            data = ["widgets": [input.contains("gone") ? NSNull() : answer("3") as Any]]
        } else {
            let input = body()
            if input["action"] as? Int != 0 || UUID(uuidString: input["writeId"] as? String ?? "") == nil { status = 412 }
            data = ["widget": answer(input["value"] as? String ?? "")]
        }
        let payload = try! JSONSerialization.data(withJSONObject: ["result": ["data": data]])
        client?.urlProtocol(self, didReceive: HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: nil)!, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: payload)
        client?.urlProtocolDidFinishLoading(self)
    }

    private func body() -> [String: Any] {
        var data = request.httpBody ?? Data()
        if let stream = request.httpBodyStream {
            stream.open()
            defer { stream.close() }
            var buffer = [UInt8](repeating: 0, count: 4096)
            while case let count = stream.read(&buffer, maxLength: buffer.count), count > 0 { data.append(buffer, count: count) }
        }
        return (try? JSONSerialization.jsonObject(with: data) as? [String: Any]) ?? [:]
    }
}
