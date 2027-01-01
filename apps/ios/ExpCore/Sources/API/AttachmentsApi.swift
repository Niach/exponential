import Foundation

// EXP-297 — issue attachments of every content type, inline images included
// (EXP-613: the legacy /images route's client is gone, this is the one path).
//
// Upload is a plain REST multipart route (tRPC's transport doesn't carry binary
// bodies well): POST /api/issues/{issueId}/files, ONE part named "file". The
// response shape is dictated by apps/web/src/lib/storage/issue-attachment-upload.ts
// (`width`/`height` ride along but are null for non-images, so they're simply
// not decoded here).
//
// Delete and the byte read go through the normal authed paths: the
// `attachments.delete` tRPC mutation and a bearer GET on /api/attachments/{id}.
public struct UploadedAttachment: Decodable, Sendable {
    public let id: String
    public let url: String
    public let filename: String
    public let contentType: String
    public let sizeBytes: Int
    // EXP-824: media rows answer with their probed length, the poster URL
    // (`/api/attachments/{id}?poster=1`, nil without a poster) and the codec
    // pair the server sniffed. All nullable.
    public let durationMs: Int?
    public let posterUrl: String?
    public let videoCodec: String?
    public let audioCodec: String?

    public init(
        id: String,
        url: String,
        filename: String,
        contentType: String,
        sizeBytes: Int,
        durationMs: Int? = nil,
        posterUrl: String? = nil,
        videoCodec: String? = nil,
        audioCodec: String? = nil
    ) {
        self.id = id
        self.url = url
        self.filename = filename
        self.contentType = contentType
        self.sizeBytes = sizeBytes
        self.durationMs = durationMs
        self.posterUrl = posterUrl
        self.videoCodec = videoCodec
        self.audioCodec = audioCodec
    }
}

/// EXP-824 — what a normalised video/audio upload sends beside its bytes:
/// an optional JPEG poster part (≤ `AttachmentFiles.maxPosterUploadBytes`)
/// and the rotation-aware dimensions + length the client probed. The server
/// prefers its own MP4/MOV header probe and falls back to these for anything
/// it cannot parse; every field is optional and only positive ints are sent.
public struct MediaUploadParts: Sendable, Equatable {
    public var poster: Data?
    public var width: Int?
    public var height: Int?
    public var durationMs: Int?

    public init(poster: Data? = nil, width: Int? = nil, height: Int? = nil, durationMs: Int? = nil) {
        self.poster = poster
        self.width = width
        self.height = height
        self.durationMs = durationMs
    }

    public var isEmpty: Bool {
        poster == nil && width == nil && height == nil && durationMs == nil
    }
}

private struct AttachmentIdInput: Encodable {
    let id: String
}

private struct EmptyResult: Decodable {}

public final class AttachmentsApi: Sendable {
    /// A 50 MB body over a phone uplink outlives the shared 30 s request budget
    /// by a wide margin — give upload and download their own five-minute window.
    private static let transferTimeout: TimeInterval = 300

    private let httpClient: HTTPClient
    private let trpc: TrpcClient
    private let auth: AuthRepository

    public init(httpClient: HTTPClient, trpc: TrpcClient, auth: AuthRepository) {
        self.httpClient = httpClient
        self.trpc = trpc
        self.auth = auth
    }

    // MARK: - Upload

    public func upload(
        accountId: String,
        issueId: String,
        data: Data,
        filename: String,
        contentType: String,
        media: MediaUploadParts? = nil,
        asFile: Bool = false
    ) async throws -> UploadedAttachment {
        try await upload(
            accountId: accountId,
            path: Self.withAsFile("/api/issues/\(issueId)/files", asFile),
            data: data,
            filename: filename,
            contentType: contentType,
            media: media
        )
    }

    /// EXP-878: an image or file attached to a DRAFT issue, before the issue
    /// exists. `POST /api/issue-drafts/{draftId}/files` stores it against the
    /// draft row (owner-only); `issues.create({draftId})` later reparents every
    /// one of them onto the issue it files. Same multipart part name and
    /// response contract as the issue route.
    public func uploadDraft(
        accountId: String,
        draftId: String,
        data: Data,
        filename: String,
        contentType: String,
        media: MediaUploadParts? = nil,
        asFile: Bool = false
    ) async throws -> UploadedAttachment {
        try await upload(
            accountId: accountId,
            path: Self.withAsFile(Self.draftFilesPath(draftId: draftId), asFile),
            data: data,
            filename: filename,
            contentType: contentType,
            media: media
        )
    }

    /// EXP-702: a steered image belongs to the SESSION, not to the issue the
    /// run happens to be about — it never shows up in the issue's Files
    /// section, and a batch/action run (which has no issue at all) can carry
    /// images too. Same multipart part name and response contract as the issue
    /// route; the server gates on session ownership. Wave D: ANY content type
    /// (images ≤ 10 MB, files ≤ 50 MB); the answer's sanitized `filename` is
    /// the link text a file line carries.
    public func uploadSessionImage(
        accountId: String,
        sessionId: String,
        data: Data,
        filename: String,
        contentType: String
    ) async throws -> UploadedAttachment {
        let uploaded = try await upload(
            accountId: accountId,
            path: "/api/sessions/\(sessionId)/files",
            data: data,
            filename: filename,
            contentType: contentType
        )
        SealedAttachmentLines.remember(id: uploaded.id, upload: .init(filename: uploaded.filename, contentType: uploaded.contentType))
        return uploaded
    }

    /// EXP-825: a file attached in the composer BEFORE it is sent.
    /// `POST /api/teams/{teamId}/session-files` stores an unbound upload that
    /// `sessions.send({attachmentIds})` claims; an abandoned upload is
    /// reclaimed by the server's orphan sweep. Same multipart part and
    /// response as the session route; the server gates on team membership.
    /// Wave D: any content type, like the session route.
    public func uploadTeamSessionImage(
        accountId: String,
        teamId: String,
        data: Data,
        filename: String,
        contentType: String
    ) async throws -> UploadedAttachment {
        let uploaded = try await upload(
            accountId: accountId,
            path: "/api/teams/\(teamId)/session-files",
            data: data,
            filename: filename,
            contentType: contentType
        )
        SealedAttachmentLines.remember(id: uploaded.id, upload: .init(filename: uploaded.filename, contentType: uploaded.contentType))
        return uploaded
    }

    /// The draft upload route. Internal so the path contract is unit-tested —
    /// it is the ONE thing that distinguishes a draft upload from an issue one
    /// (the multipart body is byte-identical).
    static func draftFilesPath(draftId: String) -> String {
        "/api/issue-drafts/\(draftId)/files"
    }

    /// EXP-1247: a FILE-button upload marks its row `as_file` (`?asFile=1`,
    /// read by both upload routes), so it lists under Files and never inlines.
    static func withAsFile(_ path: String, _ asFile: Bool) -> String {
        asFile ? "\(path)?asFile=1" : path
    }

    /// Internal (not private): `AttachmentsApi+AppFiles.swift` uploads through it.
    func upload(
        accountId: String,
        path: String,
        data: Data,
        filename: String,
        contentType: String,
        media: MediaUploadParts? = nil
    ) async throws -> UploadedAttachment {
        let responseData = try await post(
            accountId: accountId,
            path: path,
            data: data,
            filename: filename,
            contentType: contentType,
            media: media
        )
        return try JSONDecoder().decode(UploadedAttachment.self, from: responseData)
    }

    /// The authed multipart POST every upload route shares; answers the 2xx body.
    /// Internal (not private): `AttachmentsApi+TeamImage.swift` posts through it.
    func post(
        accountId: String,
        path: String,
        data: Data,
        filename: String,
        contentType: String,
        media: MediaUploadParts?
    ) async throws -> Data {
        guard let baseUrl = instanceUrl(for: accountId) else {
            throw AttachmentsError.noInstanceUrl
        }
        guard let url = URL(string: "\(baseUrl)\(path)") else {
            throw AttachmentsError.invalidUrl
        }

        let boundary = "Boundary-\(UUID().uuidString)"
        let body = Self.multipartBody(
            boundary: boundary,
            data: data,
            filename: filename,
            contentType: contentType,
            media: media
        )

        var request = httpClient.request(
            url,
            accountId: accountId,
            method: "POST",
            body: body,
            contentType: "multipart/form-data; boundary=\(boundary)"
        )
        request.setValue("\(body.count)", forHTTPHeaderField: "Content-Length")
        request.timeoutInterval = Self.transferTimeout

        let (responseData, response) = try await httpClient.perform(request, accountId: accountId)
        guard (200...299).contains(response.statusCode) else {
            let text = String(data: responseData, encoding: .utf8) ?? ""
            throw AttachmentsError.httpError(response.statusCode, text)
        }
        return responseData
    }

    /// The multipart body of an upload. Hand-rolled: the quoted `name="file"`
    /// form is the contract the route parses (EXP-61). Quotes/backslashes/CRLF
    /// in the user's filename would break the quoted-string disposition —
    /// replaced like Android's buildImageUploadBody does, regardless of caller
    /// sanitization.
    ///
    /// EXP-824: a media upload may add a `poster` part (image/jpeg) and the
    /// plain string fields `width`/`height`/`durationMs`, in that order after
    /// the file — positive values only, the server ignores anything else.
    /// Internal so the part layout is unit-tested.
    static func multipartBody(
        boundary: String,
        data: Data,
        filename: String,
        contentType: String,
        media: MediaUploadParts?
    ) -> Data {
        let safeFilename = filename.replacingOccurrences(
            of: "[\"\\\\\r\n]",
            with: "_",
            options: .regularExpression
        )
        var body = Data()
        body.append(Data("--\(boundary)\r\n".utf8))
        body.append(Data(
            "Content-Disposition: form-data; name=\"file\"; filename=\"\(safeFilename)\"\r\n".utf8
        ))
        body.append(Data("Content-Type: \(contentType)\r\n\r\n".utf8))
        body.append(data)

        if let media {
            if let poster = media.poster, !poster.isEmpty {
                body.append(Data("\r\n--\(boundary)\r\n".utf8))
                body.append(Data(
                    "Content-Disposition: form-data; name=\"poster\"; filename=\"poster.jpg\"\r\n".utf8
                ))
                body.append(Data("Content-Type: image/jpeg\r\n\r\n".utf8))
                body.append(poster)
            }
            let fields: [(String, Int?)] = [
                ("width", media.width), ("height", media.height), ("durationMs", media.durationMs),
            ]
            for (name, value) in fields {
                guard let value, value > 0 else { continue }
                body.append(Data("\r\n--\(boundary)\r\n".utf8))
                body.append(Data("Content-Disposition: form-data; name=\"\(name)\"\r\n\r\n".utf8))
                body.append(Data("\(value)".utf8))
            }
        }

        body.append(Data("\r\n--\(boundary)--\r\n".utf8))
        return body
    }

    /// A bearer DELETE on an upload route (`AttachmentsApi+AgentVoice.swift`
    /// clears a voice clip through it). Internal (not private).
    func deleteRoute(accountId: String, path: String) async throws {
        guard let baseUrl = instanceUrl(for: accountId) else {
            throw AttachmentsError.noInstanceUrl
        }
        guard let url = URL(string: "\(baseUrl)\(path)") else {
            throw AttachmentsError.invalidUrl
        }
        let request = httpClient.request(url, accountId: accountId, method: "DELETE", body: nil, contentType: nil)
        let (responseData, response) = try await httpClient.perform(request, accountId: accountId)
        guard (200...299).contains(response.statusCode) else {
            let text = String(data: responseData, encoding: .utf8) ?? ""
            throw AttachmentsError.httpError(response.statusCode, text)
        }
    }

    // MARK: - Delete

    /// Member-level delete (apps/web/src/lib/trpc/attachments.ts). The server
    /// also rewrites every markdown reference to the row into a plain-text
    /// placeholder, so nothing is left pointing at a dead URL; the row's removal
    /// arrives here through Electric sync like any other write.
    public func delete(accountId: String, attachmentId: String) async throws {
        let _: EmptyResult = try await trpc.mutation(
            accountId: accountId,
            path: "attachments.delete",
            input: AttachmentIdInput(id: attachmentId)
        )
    }

    // MARK: - Download

    /// Fetch an attachment's bytes. `relativeUrl` is the stored
    /// `/api/attachments/{id}` form; it is resolved against the account's
    /// instance exactly like the markdown image loader does, and the account's
    /// bearer only rides the request when the resolved URL really is on this
    /// instance's origin (a foreign host must never see the session token).
    public func download(accountId: String, relativeUrl: String) async throws -> Data {
        try await fetch(accountId: accountId, relativeUrl: relativeUrl).data
    }

    /// #EXP-3045: an attachment with the name and type the server keeps.
    public func downloadFile(accountId: String, attachmentId: String) async throws -> DownloadedAttachment {
        let (data, response) = try await fetch(accountId: accountId, relativeUrl: "/api/attachments/\(attachmentId)")
        let type = response?.value(forHTTPHeaderField: "Content-Type")?
            .split(separator: ";").first.map { $0.trimmingCharacters(in: .whitespaces).lowercased() }
        let file = DownloadedAttachment(
            data: data,
            filename: AttachmentFiles.dispositionFilename(response?.value(forHTTPHeaderField: "Content-Disposition")) ?? "file",
            contentType: type ?? "application/octet-stream"
        )
        SealedAttachmentLines.remember(id: attachmentId, upload: .init(filename: file.filename, contentType: file.contentType))
        return file
    }

    private func fetch(accountId: String, relativeUrl: String) async throws -> (data: Data, response: HTTPURLResponse?) {
        let base = instanceUrl(for: accountId).flatMap { URL(string: $0) }
        guard let resolved = Self.resolve(relativeUrl, baseURL: base) else {
            throw AttachmentsError.invalidUrl
        }

        let data: Data
        let answer: HTTPURLResponse?
        if Self.isSameOrigin(resolved, as: base) {
            var request = httpClient.request(resolved, accountId: accountId, contentType: nil)
            request.timeoutInterval = Self.transferTimeout
            let (body, response) = try await httpClient.perform(request, accountId: accountId)
            data = body
            answer = response
        } else {
            var request = URLRequest(url: resolved)
            request.timeoutInterval = Self.transferTimeout
            let (body, response) = try await httpClient.session.data(for: request)
            data = body
            answer = response as? HTTPURLResponse
        }
        let statusCode = answer?.statusCode ?? 0

        guard (200...299).contains(statusCode) else {
            throw AttachmentsError.httpError(statusCode, String(data: data, encoding: .utf8) ?? "")
        }
        return (data, answer)
    }

    // MARK: - URL helpers (mirrors the app's AttachmentURL)

    static func resolve(_ urlString: String, baseURL: URL?) -> URL? {
        if let url = URL(string: urlString), url.scheme != nil { return url }
        guard let baseURL else { return URL(string: urlString) }
        let base = baseURL.absoluteString.hasSuffix("/")
            ? String(baseURL.absoluteString.dropLast())
            : baseURL.absoluteString
        return URL(string: base + urlString)
    }

    /// Whether `url` shares the signed-in instance's origin (scheme + host +
    /// effective port), i.e. whether the account's bearer may ride the
    /// request. Mirrors Android's `InstanceUrlInterceptor.resolveToken`: a URL
    /// on any other host, even one whose path contains "/api/", is fetched
    /// anonymously, or the session token leaks to that host. THE one copy:
    /// the downloader, the media headers, the markdown image loader and the
    /// attachment-link parser all ask here.
    public static func isSameOrigin(_ url: URL, as base: URL?) -> Bool {
        guard let base,
              let scheme = url.scheme?.lowercased(),
              scheme == base.scheme?.lowercased(),
              let host = url.host?.lowercased(),
              host == base.host?.lowercased()
        else { return false }
        return effectivePort(of: url) == effectivePort(of: base)
    }

    private static func effectivePort(of url: URL) -> Int? {
        if let port = url.port { return port }
        switch url.scheme?.lowercased() {
        case "https": return 443
        case "http": return 80
        default: return nil
        }
    }

    private func instanceUrl(for accountId: String) -> String? {
        auth.accounts.first(where: { $0.id == accountId })?.instanceUrl
    }
}

/// Storage-full copy shown instead of the upload route's HTTP 412 body (the
/// team's 500 MB, EXP-2259). Mirrors the failed-tile wording in the main editor.
public let storageFullNeutralMessage = "Team storage is full."

public struct DownloadedAttachment: Equatable, Sendable {
    public let data: Data
    public let filename: String
    public let contentType: String
}

public enum AttachmentsError: Error, LocalizedError, Sendable {
    case noInstanceUrl
    case invalidUrl
    case httpError(Int, String)

    public var errorDescription: String? {
        switch self {
        case .noInstanceUrl: "No instance URL configured"
        case .invalidUrl: "Invalid attachment URL"
        // The route's own sentence (`{"error": "…"}`) as it is, a proxy's
        // error page never. A 412 is the team's storage being full. Keep the raw body on the
        // case for debugging and show the short sentence instead.
        case let .httpError(code, message):
            code == 412 ? storageFullNeutralMessage : Self.reason(message) ?? "File transfer failed: HTTP \(code)\(Self.detail(message))"
        }
    }

    private static func reason(_ body: String) -> String? {
        let json = try? JSONSerialization.jsonObject(with: Data(body.utf8)) as? [String: Any]
        guard let text = json?["error"] as? String, !text.isEmpty else { return nil }
        return text
    }

    private static func detail(_ body: String) -> String {
        let text = body.trimmingCharacters(in: .whitespacesAndNewlines)
        return text.isEmpty || text.hasPrefix("<") ? "" : " \(text)"
    }
}
