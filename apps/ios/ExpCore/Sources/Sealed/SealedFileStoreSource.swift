import Foundation
import GRDB

/// #EXP-2969: the files of encrypted messages from this account's own
/// database and its own server.
public struct SealedFileStoreSource: SealedFileSource {
    private let db: DatabaseManager
    private let auth: AuthRepository
    private let httpClient: HTTPClient
    private let trpc: TrpcClient

    public init(db: DatabaseManager, auth: AuthRepository, httpClient: HTTPClient, trpc: TrpcClient) {
        self.db = db
        self.auth = auth
        self.httpClient = httpClient
        self.trpc = trpc
    }

    public func messages(accountId: String, naming attachmentId: String, hint: String?) async -> [SealedFileMessage] {
        guard UUID(uuidString: attachmentId) != nil, let pool = try? db.pool(forAccountId: accountId) else { return [] }
        let rows = try? await pool.read { db -> [MessageEntity] in
            if let hint, let row = try MessageEntity.fetchOne(db, key: hint), row.attachmentIds.contains(attachmentId) { return [row] }
            return try MessageEntity.filter(Column("attachment_ids").like("%\(attachmentId)%")).fetchAll(db)
        }
        return (rows ?? []).filter { $0.attachmentIds.contains(attachmentId) }.map(Self.message)
    }

    public func mirrors(accountId: String, of messageId: String) async -> [SealedFileMessage] {
        guard let pool = try? db.pool(forAccountId: accountId) else { return [] }
        let rows = try? await pool.read { db in
            try MessageEntity
                .filter(Column("card").like("%\"sealedCard\"%") && Column("card").like("%\(messageId)%"))
                .fetchAll(db)
        }
        return (rows ?? []).filter { SessionTree.jsonObject($0.card)?["messageId"] as? String == messageId }.map(Self.message)
    }

    private static func message(_ row: MessageEntity) -> SealedFileMessage {
        SealedFileMessage(id: row.id, row: row.sealedRow, body: row.body, card: row.card)
    }

    private struct IdInput: Encodable { let id: String }

    private struct Carrier: Decodable {
        let messageId: String
        let rootId: String
        let authorKind: String
        let authorId: String?
        let authorSessionId: String?
        let body: String?
        let card: CardJSON?
        let attachmentIds: [String]?
    }

    public func lookUp(accountId: String, attachmentId: String) async throws -> SealedFileMessage? {
        let carrier: Carrier
        do {
            carrier = try await trpc.query(accountId: accountId, path: "attachments.sealedMessage", input: IdInput(id: attachmentId))
        } catch {
            if Task.isCancelled { throw SealedFileError.stopped }
            if case let TrpcError.httpError(_, body) = error, TrpcErrorBody.parse(body)?.code == "NOT_FOUND" { return nil }
            throw SealedFileError.failed
        }
        let card = (carrier.card?.any as? [String: Any])
            .flatMap { try? JSONSerialization.data(withJSONObject: $0, options: [.sortedKeys]) }
            .flatMap { String(data: $0, encoding: .utf8) }
        return SealedFileMessage(
            id: carrier.messageId,
            row: SealedRow(
                rootId: carrier.rootId, authorKind: carrier.authorKind, authorId: carrier.authorId,
                authorSessionId: carrier.authorSessionId, attachmentIds: carrier.attachmentIds ?? []
            ),
            body: carrier.body ?? "", card: card
        )
    }

    public func download(accountId: String, attachmentId: String, to target: URL) async throws {
        guard let base = auth.instanceBaseURL(forAccountId: accountId),
              let url = AttachmentsApi.resolve("/api/attachments/\(attachmentId)?sealed=1", baseURL: base)
        else { throw SealedFileError.failed }
        var request = httpClient.request(url, accountId: accountId, contentType: nil)
        request.timeoutInterval = 300
        do {
            let (file, response) = try await httpClient.download(request, accountId: accountId)
            defer { try? FileManager.default.removeItem(at: file) }
            guard (200..<300).contains(response.statusCode) else {
                throw response.statusCode == 404 ? SealedFileError.gone : SealedFileError.failed
            }
            try FileManager.default.moveItem(at: file, to: target)
        } catch let error as SealedFileError {
            throw error
        } catch {
            throw Task.isCancelled ? SealedFileError.stopped : SealedFileError.failed
        }
    }
}
