import Foundation

// #EXP-2969 (packages/domain-contract/fixtures/sealed-file.json, its $comment
// the spec): messages and cards WITH FILES (envelope v2). They open only in
// the shared Rust code, against their row (the tree and the sender inside must
// be the row's). An opened message reads like one that is not encrypted: its
// files follow the text as the attachment lines every view draws
// (`SteerImageMessage`), and `SealedFiles` opens what those lines name.

/// A stored encrypted file and what opens it. Never logged.
public struct SealedFileObject: Equatable, Sendable {
    public let attachmentId: String
    /// base64url, as the message lists them.
    public let fileId: String
    public let key: String
    public let size: UInt64

    public init(attachmentId: String, fileId: String, key: String, size: UInt64) {
        self.attachmentId = attachmentId
        self.fileId = fileId
        self.key = key
        self.size = size
    }
}

extension SealedFileObject: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    public var description: String { "SealedFileObject(\(attachmentId))" }
    public var debugDescription: String { description }
    public var customMirror: Mirror { Mirror(self, children: ["attachmentId": attachmentId]) }
}

/// One file of an encrypted message, as its sender lists it: name and type
/// are claims (`SealedCrypto.cleanFileName`, `fileDisplay`).
public struct SealedFile: Equatable, Sendable {
    public let object: SealedFileObject
    public let name: String
    public let contentType: String
    public let width: Int?
    public let height: Int?
    public let durationMs: Int?
    public let poster: SealedFileObject?

    public var id: String { object.attachmentId }

    public init(
        object: SealedFileObject, name: String, contentType: String,
        width: Int? = nil, height: Int? = nil, durationMs: Int? = nil, poster: SealedFileObject? = nil
    ) {
        self.object = object
        self.name = name
        self.contentType = contentType
        self.width = width
        self.height = height
        self.durationMs = durationMs
        self.poster = poster
    }
}

extension SealedFile: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    public var description: String { "SealedFile(\(id))" }
    public var debugDescription: String { description }
    public var customMirror: Mirror { Mirror(self, children: ["id": id]) }
}

/// How a file is shown: in place only for the listed types, under `type`.
public struct SealedFileDisplay: Equatable, Sendable {
    public enum Kind: String, Equatable, Sendable { case picture, video, audio, download }
    public let kind: Kind
    public let type: String

    public init(kind: Kind, type: String) {
        self.kind = kind
        self.type = type
    }

    public static let download = SealedFileDisplay(kind: .download, type: "application/octet-stream")
}

/// What a row says beside its content: its tree, who wrote it and the
/// attachments it still names (nil = this copy of the message does not say).
public struct SealedRow: Hashable, Sendable {
    public let rootId: String?
    public let authorKind: String
    public let authorId: String?
    public let authorSessionId: String?
    public let attachmentIds: [String]?

    public init(rootId: String?, authorKind: String, authorId: String?, authorSessionId: String?, attachmentIds: [String]?) {
        self.rootId = rootId
        self.authorKind = authorKind
        self.authorId = authorId
        self.authorSessionId = authorSessionId
        self.attachmentIds = attachmentIds
    }
}

/// An opened message body; `files` nil with a text = it has files and they
/// don't open.
public struct OpenedFileBody: Equatable, Sendable {
    public let status: SealStatus
    public let epoch: UInt32?
    public let text: String?
    public let files: [SealedFile]?

    public init(status: SealStatus, epoch: UInt32?, text: String?, files: [SealedFile]?) {
        self.status = status
        self.epoch = epoch
        self.text = text
        self.files = files
    }
}

/// An opened card; `json` = the full card, or its clear part when it did not
/// open. `answerFiles` = the ids of `files` that came with the answer.
public struct OpenedFileCard: Equatable, Sendable {
    public let status: SealStatus
    public let epoch: UInt32?
    public let json: String
    public let files: [SealedFile]?
    public let answerFiles: [String]

    public init(status: SealStatus, epoch: UInt32?, json: String, files: [SealedFile]?, answerFiles: [String]) {
        self.status = status
        self.epoch = epoch
        self.json = json
        self.files = files
        self.answerFiles = answerFiles
    }
}

/// Why a stored file did not open.
public enum SealedFileError: Error, Equatable, Sendable {
    /// The stored bytes are not the ones the message lists.
    case refused
    /// It is no longer stored, or no message here names it.
    case gone
    /// The account it belongs to is not signed in (any more).
    case stopped
    /// It could not be loaded or written.
    case failed
}

extension SealedFileError: LocalizedError {
    public var errorDescription: String? {
        switch self {
        case .refused: SealedFileText.refused
        case .gone: AttachmentFiles.goneMessage
        case .stopped, .failed: nil
        }
    }
}

/// A build that can't open files (the share extension, a build without the
/// binding) treats what has them as content it can't read.
extension SealedCrypto {
    public func openFileBody(_ body: String, row: SealedRow, keys: [UInt32: Data]) -> OpenedFileBody {
        OpenedFileBody(status: .unsupported, epoch: nil, text: nil, files: nil)
    }

    public func openFileCard(_ cardJson: String, rootId: String, keys: [UInt32: Data]) -> OpenedFileCard {
        let clear = UnavailableSealedCrypto().openCard(cardJson, keys: [:]).json
        return OpenedFileCard(status: .unsupported, epoch: nil, json: clear, files: nil, answerFiles: [])
    }

    public func sealFileCard(
        treePublicKey: String, epoch: UInt32, rootId: String, cardJson: String, files: [SealedFile], answerFiles: [String]
    ) throws -> String { throw SealedCryptoError.unavailable }

    public func fileDisplay(_ contentType: String) -> SealedFileDisplay { .download }
    public func cleanFileName(_ name: String) -> String { "file" }
    public func storedBytes(_ object: SealedFileObject) -> UInt64 { 0 }

    /// Opens the stored file at `source` into `target`, which appears only
    /// once the whole file verified. Blocks.
    public func openFile(_ object: SealedFileObject, source: URL, target: URL) throws { throw SealedFileError.refused }
}

extension SealedEnvelope {
    private static let fileVersion = "v2:"

    /// A message with files.
    public static func isFileBody(_ body: String) -> Bool { body.hasPrefix(bodyPrefix + fileVersion) }

    /// A card with files.
    public static func isFileCard(_ json: String) -> Bool {
        guard mayBeSealedCard(json), json.contains(fileVersion),
              let card = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any],
              let sealed = card["sealed"] as? String else { return false }
        return sealed.hasPrefix(fileVersion)
    }
}

#if ENET_NODE
extension EnetSealedCrypto {
    public func openFileBody(_ body: String, row: SealedRow, keys: [UInt32: Data]) -> OpenedFileBody {
        let enetRow = EnetSealedRow(
            rootId: row.rootId ?? "", authorKind: row.authorKind, authorId: row.authorId, authorSessionId: row.authorSessionId
        )
        guard let opened = try? openMessage(body: body, row: enetRow, keys: Self.epochKeys(keys)) else {
            return OpenedFileBody(status: .malformed, epoch: nil, text: nil, files: nil)
        }
        return OpenedFileBody(
            status: SealStatus(opened.status), epoch: opened.epoch, text: opened.text, files: opened.files?.map(SealedFile.init)
        )
    }

    public func openFileCard(_ cardJson: String, rootId: String, keys: [UInt32: Data]) -> OpenedFileCard {
        guard let opened = try? ExpCore.openFileCard(cardJson: cardJson, rootId: rootId, keys: Self.epochKeys(keys)) else {
            let clear = UnavailableSealedCrypto().openCard(cardJson, keys: [:]).json
            return OpenedFileCard(status: .malformed, epoch: nil, json: clear, files: nil, answerFiles: [])
        }
        return OpenedFileCard(
            status: SealStatus(opened.status), epoch: opened.epoch, json: opened.cardJson,
            files: opened.files?.map(SealedFile.init), answerFiles: opened.answerFiles
        )
    }

    public func sealFileCard(
        treePublicKey: String, epoch: UInt32, rootId: String, cardJson: String, files: [SealedFile], answerFiles: [String]
    ) throws -> String {
        try ExpCore.sealFileCard(
            treePublicKey: treePublicKey, epoch: epoch, rootId: rootId, cardJson: cardJson,
            files: files.map(\.enet), answerFiles: answerFiles
        )
    }

    public func fileDisplay(_ contentType: String) -> SealedFileDisplay {
        let shown = ExpCore.fileDisplay(contentType: contentType)
        let kind: SealedFileDisplay.Kind = switch shown.display {
        case .picture: .picture
        case .video: .video
        case .audio: .audio
        case .download: .download
        }
        return SealedFileDisplay(kind: kind, type: shown.contentType)
    }

    public func cleanFileName(_ name: String) -> String { ExpCore.cleanFileName(name: name) }

    public func storedBytes(_ object: SealedFileObject) -> UInt64 { sealedFileBytes(size: object.size) }

    public func openFile(_ object: SealedFileObject, source: URL, target: URL) throws {
        do {
            try openSealedFile(entry: object.enet.entry, source: source.path, target: target.path)
        } catch EnetFileError.Io {
            throw SealedFileError.failed
        } catch {
            throw SealedFileError.refused
        }
    }
}

extension SealStatus {
    /// Another chat's or another sender's message does not open here.
    init(_ status: EnetMessageStatus) {
        switch status {
        case .plain: self = .plain
        case .opened: self = .opened
        case .noKey: self = .noKey
        case .unsupported: self = .unsupported
        case .malformed: self = .malformed
        case .refused, .wrongMessage: self = .refused
        }
    }
}

extension SealedFileObject {
    init(_ object: EnetSealedObject) {
        self.init(attachmentId: object.attachmentId, fileId: object.entry.fileId, key: object.entry.key, size: object.entry.size)
    }

    var enet: EnetSealedObject {
        EnetSealedObject(attachmentId: attachmentId, entry: EnetFileEntry(fileId: fileId, key: key, size: size))
    }
}

extension SealedFile {
    init(_ file: EnetSealedFile) {
        self.init(
            object: SealedFileObject(file.object), name: file.name, contentType: file.contentType,
            width: file.width.map(Int.init), height: file.height.map(Int.init), durationMs: file.durationMs.map(Int.init),
            poster: file.poster.map(SealedFileObject.init)
        )
    }

    var enet: EnetSealedFile {
        EnetSealedFile(
            object: object.enet, name: name, contentType: contentType,
            width: width.map(UInt32.init), height: height.map(UInt32.init), durationMs: durationMs.map(UInt32.init),
            poster: poster?.enet
        )
    }
}
#endif

/// How an opened message or card names its files to the views.
public enum SealedFileText {
    /// Stands in for a file its row no longer names: nothing is stored under
    /// it, so it reads as any file that is gone.
    public static let goneId = "00000000-0000-0000-0000-000000000000"

    /// The line under a message or card whose files don't open.
    public static let refused = DomainContract.sealedFilesRefused

    static func path(_ id: String) -> String { "/api/attachments/\(id)" }

    /// `text` with exactly `files` below it, in their order; one the text
    /// names already is not repeated.
    static func body(_ text: String, files: [SealedFile]?, stored: [String]?, crypto: SealedCrypto) -> String {
        guard let files else {
            let text = trimmedEnd(text)
            return text.isEmpty ? refused : "\(text)\n\n\(refused)"
        }
        var text = text
        var pictures: [String] = []
        var others: [SteerImageMessage.File] = []
        for file in files {
            let gone = !(stored ?? []).contains(file.id)
            let named = text.contains(path(file.id))
            if gone { text = text.replacingOccurrences(of: path(file.id), with: path(goneId)) }
            if named { continue }
            let id = gone ? goneId : file.id
            if crypto.fileDisplay(file.contentType).kind == .picture {
                pictures.append(id)
            } else {
                others.append(.init(id: id, name: crypto.cleanFileName(file.name)))
            }
        }
        if pictures.isEmpty, others.isEmpty { return text }
        return SteerImageMessage.buildMessage(text: text, imageIds: pictures, files: others)
    }

    /// An opened card as the views read it: its answer's files are the ones
    /// the envelope says came with the answer, a file that is gone names
    /// `goneId`.
    static func card(_ opened: OpenedFileCard, stored: [String]?, crypto: SealedCrypto) -> String {
        guard var card = (try? JSONSerialization.jsonObject(with: Data(opened.json.utf8))) as? [String: Any] else { return opened.json }
        card.removeValue(forKey: "answerAttachments")
        guard let files = opened.files else {
            card.removeValue(forKey: "attachmentId")
            return encode(card) ?? opened.json
        }
        let answer = files.filter { opened.answerFiles.contains($0.id) }.map { file -> [String: Any] in
            ["id": file.id, "name": crypto.cleanFileName(file.name), "image": crypto.fileDisplay(file.contentType).kind == .picture]
        }
        if !answer.isEmpty { card["answerAttachments"] = answer }
        if let own = card["attachmentId"] as? String, !files.contains(where: { $0.id == own }) { card["attachmentId"] = goneId }
        let gone = files.map(\.id).filter { !(stored ?? []).contains($0) }
        return encode(gone.isEmpty ? card : replacing(gone, in: card)) ?? opened.json
    }

    /// `text` without the refused line it may end with, and whether it does:
    /// that line is drawn small, below the text.
    public static func splitRefused(_ text: String) -> (text: String, refused: Bool) {
        if text == refused { return ("", true) }
        let tail = "\n\n\(refused)"
        return text.hasSuffix(tail) ? (String(text.dropLast(tail.count)), true) : (text, false)
    }

    private static func replacing(_ ids: [String], in value: Any) -> Any {
        switch value {
        case let text as String: ids.reduce(text) { $0.replacingOccurrences(of: $1, with: goneId) }
        case let list as [Any]: list.map { replacing(ids, in: $0) }
        case let fields as [String: Any]: fields.mapValues { replacing(ids, in: $0) }
        default: value
        }
    }

    private static func encode(_ card: Any) -> String? {
        (try? JSONSerialization.data(withJSONObject: card, options: [.sortedKeys])).flatMap { String(data: $0, encoding: .utf8) }
    }

    private static func trimmedEnd(_ text: String) -> String {
        var rest = Substring(text)
        while let last = rest.last, last.isWhitespace { rest = rest.dropLast() }
        return String(rest)
    }
}
