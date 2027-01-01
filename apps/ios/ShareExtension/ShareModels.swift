#if !SHARE_EXTENSION
import ExpCore
#endif
import Foundation

/// A single image to attach, already normalized to a server-accepted format.
struct SharedImage: Sendable {
    let data: Data
    let filename: String
    let contentType: String
}

/// A non-image file to attach (EXP-1635), any type.
struct SharedFile: Sendable {
    let data: Data
    let filename: String
    let contentType: String
}

/// The content extracted from a share invocation, pre-filled into the compose UI.
struct SharedPayload: Sendable {
    var title: String
    var descriptionText: String
    var images: [SharedImage]
    var files: [SharedFile] = []
    /// #EXP-3045: what stays out of the share, named (too large, unreadable,
    /// over the cap): toasted once, before anything is made of it.
    var refusals: [AttachmentRefusal] = []
    /// EXP-1635: the raw share, what `ShareTargets.shareChatText` reads.
    var text: String = ""
    var subject: String?
    var url: String?
}

/// A pending attachment of the extension's composer.
struct ShareAttachment: Identifiable, Sendable {
    let id = UUID()
    let data: Data
    let filename: String
    let contentType: String
    let isImage: Bool
}

extension ShareAttachment: NamedAttachment {}

extension SharedPayload {
    /// The share as a composer's picks: its images, then its files.
    var attachments: [ShareAttachment] {
        images.map { ShareAttachment(data: $0.data, filename: $0.filename, contentType: $0.contentType, isImage: true) }
            + files.map { ShareAttachment(data: $0.data, filename: $0.filename, contentType: $0.contentType, isImage: false) }
    }
}

/// Where a chat send goes.
enum ShareChatDestination: Equatable, Sendable {
    /// The viewer's conversation with an agent (`conversation` nil = none
    /// yet, the send creates it).
    case agent(id: String, teamId: String, conversation: MirroredSealRoot?)
    /// An existing chat (direct share).
    case chat(MirroredSealRoot)
    /// A Temporary session on a device.
    case newChat(teamId: String, deviceId: String, rowIds: [String])
}
