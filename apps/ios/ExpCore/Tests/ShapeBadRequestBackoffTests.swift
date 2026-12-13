import Foundation
import GRDB
import XCTest
@testable import ExpCore

/// #EXP-2399 (desktop: #EXP-2394): a server that KEEPS answering 400 (a bad
/// column, a deploy in progress) must not be hammered. Each 400 still
/// resnapshots (marker set, stale rows stay), but the loop waits out the
/// transport backoff (500ms → 1s → 2s …, capped at 30s) instead of the flat
/// 500ms pause, which sent ~120 requests a minute per shape per phone.
final class ShapeBadRequestBackoffTests: XCTestCase {
    private struct Row: Codable, Sendable { let id: String }

    /// Answers every shape request with a 400 and records when it came.
    private final class BadRequestServer: URLProtocol {
        static let requests = Locked<[Date]>([])

        override class func canInit(with request: URLRequest) -> Bool { true }
        override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

        override func startLoading() {
            Self.requests.mutate { $0.append(Date()) }
            let response = HTTPURLResponse(
                url: request.url!, statusCode: 400, httpVersion: nil,
                headerFields: ["electric-handle": "h-400"]
            )!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(#"{"message":"bad request"}"#.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }

        override func stopLoading() {}
    }

    func testRepeated400sBackOffExponentially() async throws {
        let accountId = "bad-request-\(UUID().uuidString)"
        let manager = DatabaseManager()
        defer {
            manager.closePool(forAccountId: accountId)
            DatabaseManager.deleteFiles(forAccountId: accountId)
        }
        let pool = try manager.pool(forAccountId: accountId)
        try await pool.write { db in
            try ElectricOffset(shape: "issues", handle: "h-1", offset: "12_3", isLive: true).save(db)
        }
        BadRequestServer.requests.mutate { $0 = [] }
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [BadRequestServer.self]
        let client = ShapeClient<Row>(
            shapeName: "issues", urlPath: "/api/shapes/issues", accountId: accountId,
            baseUrlProvider: { "https://shape.test" }, tokenProvider: { "token" },
            pool: pool, session: URLSession(configuration: config),
            applyMessages: { _, _ in }
        )

        let loop = Task { try await client.run() }
        try await Task.sleep(for: .milliseconds(3_200))
        loop.cancel()
        _ = try? await loop.value

        // Requests at 0, 0.5s, 1.5s (next at 3.5s) with the backoff; the flat
        // 500ms pause fits ~7 into the same window.
        let requests = BadRequestServer.requests.value
        XCTAssertGreaterThanOrEqual(requests.count, 2, "the loop kept retrying")
        XCTAssertLessThanOrEqual(requests.count, 4, "400s retried without backoff: \(requests.count) requests")
        // …and the gaps grow.
        let gaps = zip(requests.dropFirst(), requests).map { $0.timeIntervalSince($1) }
        for (earlier, later) in zip(gaps, gaps.dropFirst()) {
            XCTAssertGreaterThan(later, earlier * 1.5, "backoff gaps must grow: \(gaps)")
        }
        // The 400 still resnapshots: the marker is set, the cursor dropped.
        let saved = try await pool.read { try ElectricOffset.fetchOne($0, key: "issues") }
        XCTAssertEqual(saved?.needsRefetch, true)
        XCTAssertEqual(saved?.offset, "-1")
        XCTAssertEqual(saved?.isLive, false)
    }
}
