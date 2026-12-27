import Foundation

/// #VAPP-358 (home-widgets.json APP): one of the widgets the member's
/// Exponential apps offer, on the home screen. The server computes the card;
/// this file holds its wire types, the last card of each placed widget (the
/// app group, so offline draws it) and the calls. Foundation only, like
/// `HomeWidgets.swift`: the widget extension compiles it on its own.
public enum AppWidgets {
    // MARK: - The wire (apps/web `lib/apps/app-widgets.ts`)

    /// A placed widget: the app and the name of its declaration, on an account.
    public struct Pick: Codable, Hashable, Sendable {
        public let accountId: String
        public let appId: String
        public let name: String

        public init(accountId: String, appId: String, name: String) {
            self.accountId = accountId
            self.appId = appId
            self.name = name
        }

        /// The edit sheet's id (`accountId|appId|name`).
        public init?(id: String) {
            let parts = id.split(separator: "|", omittingEmptySubsequences: false).map(String.init)
            guard parts.count == 3, parts.allSatisfy({ !$0.isEmpty }) else { return nil }
            self.init(accountId: parts[0], appId: parts[1], name: parts[2])
        }

        public var id: String { "\(accountId)|\(appId)|\(name)" }
    }

    /// One row of `apps.widgets.list`.
    public struct Offer: Codable, Equatable, Sendable {
        public let appId: String
        public let name: String
        public let appName: String
        public let title: String

        public init(appId: String, name: String, appName: String, title: String) {
            self.appId = appId
            self.name = name
            self.appName = appName
            self.title = title
        }
    }

    /// One answer of `apps.widgets.read` / `.run`.
    public struct Answer: Codable, Equatable, Sendable {
        public let appId: String
        public let name: String
        public let appName: String
        public let screen: String?
        public let params: [String: String]
        public let card: HomeWidgets.AppCard

        public init(
            appId: String, name: String, appName: String, screen: String?, params: [String: String],
            card: HomeWidgets.AppCard
        ) {
            self.appId = appId
            self.name = name
            self.appName = appName
            self.screen = screen
            self.params = params
            self.card = card
        }
    }

    // MARK: - The last card

    /// What a placed widget shows until the next answer.
    public struct Stored: Codable, Equatable, Sendable {
        public var answer: Answer?
        /// The app no longer offers it, or the member lost the app.
        public var gone: Bool
        /// The last tap was not saved (`copy.failed`).
        public var failed: Bool
        /// When it was written (seconds since 1970).
        public var at: Double

        public init(answer: Answer?, gone: Bool = false, failed: Bool = false, at: Date) {
            self.answer = answer
            self.gone = gone
            self.failed = failed
            self.at = at.timeIntervalSince1970
        }
    }

    /// A tap reloads the timeline: its own answer (or its failure) is drawn,
    /// not read again.
    public static let settle: TimeInterval = 5

    /// Read again now? Not right after a tap wrote `stored`.
    public static func isStale(_ stored: Stored?, now: Date) -> Bool {
        guard let stored else { return true }
        let age = now.timeIntervalSince1970 - stored.at
        return age < 0 || age >= settle
    }

    /// The card after a read begun at `began`: `answer` (nil = gone), unless
    /// a tap wrote a newer one meanwhile.
    public static func merged(_ stored: Stored?, answer: Answer?, began: Date, now: Date) -> Stored {
        if let stored, stored.at > began.timeIntervalSince1970 { return stored }
        return Stored(answer: answer, gone: answer == nil, at: now)
    }

    /// The next read without a tap or a sync: the hourly one, or midnight
    /// (today's log is empty again).
    public static func nextRefresh(after now: Date, calendar: Calendar = .current) -> Date {
        let hourly = now.addingTimeInterval(3600)
        guard let midnight = calendar.nextDate(
            after: now, matching: DateComponents(hour: 0, minute: 0, second: 5), matchingPolicy: .nextTime
        ) else { return hourly }
        return min(hourly, midnight)
    }

    /// The cards in the app group, one file per placed widget: readable only
    /// after the first unlock, like the widgets' snapshot.
    public struct Store: Sendable {
        private let directory: URL?

        public init(directory: URL? = nil) {
            self.directory = directory ?? FileManager.default
                .containerURL(forSecurityApplicationGroupIdentifier: SharedAppGroup.suiteName)?
                .appendingPathComponent("app-widgets", isDirectory: true)
        }

        private func url(_ pick: Pick) -> URL? {
            let name = "\(pick.accountId)_\(pick.appId)_\(pick.name)".addingPercentEncoding(
                withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_"))
            )
            return name.flatMap { directory?.appendingPathComponent("\($0).json") }
        }

        public func load(_ pick: Pick) -> Stored? {
            guard let url = url(pick), let data = try? Data(contentsOf: url) else { return nil }
            return try? JSONDecoder().decode(Stored.self, from: data)
        }

        public func save(_ stored: Stored, for pick: Pick) {
            guard let directory, let url = url(pick), let data = try? JSONEncoder().encode(stored) else { return }
            try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            try? data.write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        }

        /// Drops the cards of every account but `accountIds` (a sign-out).
        public func keep(accountIds: Set<String>) {
            guard let directory,
                  let names = try? FileManager.default.contentsOfDirectory(atPath: directory.path) else { return }
            for name in names where !accountIds.contains(String(name.prefix { $0 != "_" })) {
                try? FileManager.default.removeItem(at: directory.appendingPathComponent(name))
            }
        }
    }

    // MARK: - The calls

    /// `apps.widgets.*` as one signed-in account. The app and the widget
    /// extension both use it: the token is read where the app already keeps
    /// it (the shared keychain group the extension is entitled to), never
    /// copied. A refusal only leaves the last card: signing out is the app's.
    public struct Client: Sendable {
        private let instanceUrl: String
        private let token: String
        private let session: URLSession

        public init?(account: ServerAccount, session: URLSession? = nil) {
            guard let token = account.token else { return nil }
            self.instanceUrl = account.instanceUrl
            self.token = token
            self.session = session ?? Self.defaultSession
        }

        private static let defaultSession: URLSession = {
            let config = URLSessionConfiguration.ephemeral
            config.timeoutIntervalForRequest = 12
            config.timeoutIntervalForResource = 20
            config.httpShouldSetCookies = false
            config.httpCookieStorage = nil
            config.urlCache = nil
            return URLSession(configuration: config)
        }()

        public func list() async throws -> [Offer] {
            struct Output: Decodable { let widgets: [Offer] }
            let output: Output = try await send("apps.widgets.list")
            return output.widgets
        }

        /// nil = gone, or not the member's.
        public func read(_ pick: Pick) async throws -> Answer? {
            struct Ref: Encodable { let appId: String; let name: String }
            struct Input: Encodable { let widgets: [Ref] }
            struct Output: Decodable { let widgets: [Answer?] }
            let input = try JSONEncoder().encode(Input(widgets: [Ref(appId: pick.appId, name: pick.name)]))
            let output: Output = try await send("apps.widgets.read", query: input)
            return output.widgets.first ?? nil
        }

        /// One tap. The write id makes its retry (a lost answer) write once.
        public func run(_ pick: Pick, action: Int, title: String, value: String?) async throws -> Answer {
            struct Input: Encodable {
                let appId: String
                let name: String
                let action: Int
                let title: String
                let writeId: String
                let value: String?
            }
            struct Output: Decodable { let widget: Answer }
            let body = try JSONEncoder().encode(Input(
                appId: pick.appId, name: pick.name, action: action, title: title,
                writeId: UUID().uuidString.lowercased(), value: value
            ))
            do {
                let output: Output = try await send("apps.widgets.run", body: body)
                return output.widget
            } catch let error as URLError where error.code == .networkConnectionLost || error.code == .timedOut {
                let output: Output = try await send("apps.widgets.run", body: body)
                return output.widget
            }
        }

        private struct Envelope<T: Decodable>: Decodable {
            struct Result: Decodable { let data: T }
            let result: Result
        }

        private func send<T: Decodable>(_ path: String, query: Data? = nil, body: Data? = nil) async throws -> T {
            var link = "\(instanceUrl)/api/trpc/\(path)"
            if let query {
                let unreserved = CharacterSet(
                    charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~"
                )
                link += "?input=\(String(decoding: query, as: UTF8.self).addingPercentEncoding(withAllowedCharacters: unreserved) ?? "")"
            }
            guard let url = URL(string: link) else { throw URLError(.badURL) }
            var request = URLRequest(url: url)
            request.httpMethod = body == nil ? "GET" : "POST"
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Accept")
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.setValue(AppConstants.clientVersionHeaderValue, forHTTPHeaderField: "x-client-version")
            request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            let (data, response) = try await session.data(for: request)
            guard let status = (response as? HTTPURLResponse)?.statusCode, (200...299).contains(status) else {
                throw URLError(.badServerResponse)
            }
            return try JSONDecoder().decode(Envelope<T>.self, from: data).result.data
        }
    }

    /// One tap, start to end: the new card, or the failed line, is stored.
    /// False = not saved.
    public static func run(
        _ pick: Pick, action: Int, title: String, value: String?, account: ServerAccount?, store: Store = Store()
    ) async -> Bool {
        do {
            guard let client = account.flatMap({ Client(account: $0) }) else { throw URLError(.userAuthenticationRequired) }
            let answer = try await client.run(pick, action: action, title: title, value: value)
            store.save(Stored(answer: answer, at: Date()), for: pick)
            return true
        } catch {
            var stored = store.load(pick) ?? Stored(answer: nil, at: Date())
            stored.failed = true
            stored.at = Date().timeIntervalSince1970
            store.save(stored, for: pick)
            return false
        }
    }
}
