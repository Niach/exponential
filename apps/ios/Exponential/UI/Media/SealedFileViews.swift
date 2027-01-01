import AVFoundation
import AVKit
import ExpCore
import ExpUI
#if canImport(ExponentialUI)
import ExponentialUI
#endif
import ImageIO
import SwiftUI
import UIKit

// #EXP-2969: how the views draw and open the files of encrypted messages.
// Every picture goes through `bytes` (the whole file verified, a listed
// picture by its own first bytes), everything else through
// `SealedFilePresenter`. A file that is not encrypted never gets here.

/// An attachment url that names an encrypted file.
struct SealedFileRef: Equatable {
    let id: String
    var poster = false

    /// nil = not encrypted, as far as the messages read so far say.
    static func of(_ src: String, baseURL: URL?) -> SealedFileRef? {
        guard let id = AttachmentLinks.attachmentId(fromUrl: src, baseURL: baseURL), isSealed(id) else { return nil }
        return SealedFileRef(id: id, poster: src.hasSuffix("?poster=1"))
    }

    static func isSealed(_ id: String) -> Bool {
        id == SealedFileText.goneId || SealedFiles.shared?.isKnown(id) == true
    }

    /// The decoded picture's key in `SealedFiles`.
    var key: String { poster ? "\(id)/poster" : id }
}

enum SealedPictures {
    /// The picture's bytes: verified, and one of the listed types.
    static func bytes(_ file: SealedFileRef, accountId: String) async throws -> (Data, SealedFileCopy) {
        guard let files = SealedFiles.shared else { throw SealedFileError.failed }
        let copy = try await files.open(accountId: accountId, attachmentId: file.id, poster: file.poster)
        guard file.poster || copy.info.display.kind == .picture else { throw SealedFileError.failed }
        let data = try await Task.detached(priority: .userInitiated) {
            guard let data = try? Data(contentsOf: copy.url) else { throw SealedFileError.failed }
            return data
        }.value
        guard copy.isOpen else { throw SealedFileError.stopped }
        guard SealedPicture.isListed(data) else { throw SealedFileError.failed }
        return (data, copy)
    }

    /// The decoded picture, kept as long as its account stays signed in.
    static func image(_ file: SealedFileRef, accountId: String) async throws -> UIImage {
        if let kept = SealedFiles.shared?.picture(accountId: accountId, key: file.key) as? UIImage { return kept }
        let (data, copy) = try await bytes(file, accountId: accountId)
        let image = try await Task.detached(priority: .userInitiated) { try decode(data) }.value
        guard copy.isOpen else { throw SealedFileError.stopped }
        keep(image, of: copy, accountId: accountId, key: file.key)
        return image
    }

    /// A tall result's 4:3 top at a tile's width, kept like `image`.
    static func tallTop(_ file: SealedFileRef, accountId: String, maxPixelWidth: Int) async throws -> UIImage? {
        let key = "\(file.key)#tile\(maxPixelWidth)"
        if let kept = SealedFiles.shared?.picture(accountId: accountId, key: key) as? UIImage { return kept }
        let (data, copy) = try await bytes(file, accountId: accountId)
        let tile = await Task.detached(priority: .userInitiated) {
            DownsampledImage.decode(data, maxPixelWidth: maxPixelWidth)?.tallTopTile()
        }.value
        guard copy.isOpen else { throw SealedFileError.stopped }
        if let tile { keep(tile, of: copy, accountId: accountId, key: key) }
        return tile
    }

    private static func keep(_ image: UIImage, of copy: SealedFileCopy, accountId: String, key: String) {
        let cost = Int(image.size.width * image.size.height * image.scale * image.scale * 4)
        SealedFiles.shared?.keep(image, of: copy, accountId: accountId, key: key, cost: max(cost, 1))
    }

    /// At full size up to THE viewer's pixel budget, smaller beyond it.
    private static func decode(_ data: Data) throws -> UIImage {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int,
              let height = properties[kCGImagePropertyPixelHeight] as? Int, width > 0, height > 0
        else { throw SealedFileError.failed }
        let budget = (PictureViewerDecode.pixelBudget / (Double(width) * Double(height))).squareRoot()
        let side = min(Double(max(width, height)) * min(1, budget), PictureViewerDecode.maxSide)
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: max(1, Int(side)),
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { throw SealedFileError.failed }
        return UIImage(cgImage: image)
    }

    #if canImport(ExponentialUI)
    // MARK: - genUI hosts

    /// The scheme a host with encrypted pictures adds to its media policy.
    static let scheme = appFileScheme

    /// The request genUI loads an encrypted picture with: an app file
    /// (`loader` answers it), named for this sign-in alone. nil = not one.
    @MainActor
    static func request(_ src: String, baseURL: URL?, accountId: String) -> URLRequest? {
        guard let file = SealedFileRef.of(src, baseURL: baseURL), !file.poster,
              let tag = SealedFiles.shared?.tag(accountId: accountId) else { return nil }
        return URL(string: "\(scheme):\(tag).\(file.id)").map { URLRequest(url: $0) }
    }

    static func loader(accountId: String) -> AppFileLoader {
        { name in
            let parts = name.split(separator: ".", omittingEmptySubsequences: false).map(String.init)
            guard parts.count == 2, parts[0] == SealedFiles.shared?.tag(accountId: accountId) else { return nil }
            return try? await bytes(SealedFileRef(id: parts[1]), accountId: accountId).0
        }
    }
    #endif

    /// The room an encrypted picture takes, as its message says; nil when it
    /// says nothing (or nothing a picture looks like).
    static func size(_ src: String, baseURL: URL?) -> CGSize? {
        guard let id = AttachmentLinks.attachmentId(fromUrl: src, baseURL: baseURL),
              let hint = SealedFileHints.shared.hint(id), let width = hint.width, let height = hint.height,
              width > 0, height > 0, (0.03...30).contains(Double(width) / Double(height)) else { return nil }
        return CGSize(width: width, height: height)
    }
}

/// Opens an encrypted file on a tap: a video or sound in the system's player,
/// a picture in THE viewer, anything else in THE share sheet under its
/// cleaned name. The opened copy lives as long as what shows it.
@MainActor
enum SealedFilePresenter {
    static func open(_ id: String, accountId: String, deps: AppDependencies, toaster: Toaster = .shared) async {
        do {
            guard let files = SealedFiles.shared else { throw SealedFileError.failed }
            let copy = try await files.open(accountId: accountId, attachmentId: id)
            if Task.isCancelled || !copy.isOpen { return }
            try await show(copy, accountId: accountId, deps: deps)
        } catch is CancellationError {
        } catch SealedFileError.stopped {
        } catch {
            let own = (error as? SealedFileError)?.errorDescription
            toaster.error(own ?? FeedbackStates.Errors.title(verb: "download", thing: "the file"))
        }
    }

    private static func show(_ copy: SealedFileCopy, accountId: String, deps: AppDependencies) async throws {
        switch copy.info.display.kind {
        case .video, .audio:
            guard await playable(copy) else { return present(share(copy), copy) }
            if Task.isCancelled || !copy.isOpen { return }
            let player = SealedFilePlayer(copy)
            track(MediaAssets.presentFullscreen(player: player), copy) { [weak player] in player?.replaceCurrentItem(with: nil) }
        case .picture:
            let item = PictureViewerItem(id: copy.info.id, src: AttachmentLinks.pathPrefix + copy.info.id, label: copy.info.name)
            let page = SealedFileController(copy) { close in
                AnyView(PictureViewer(pictures: PictureViewerSet(items: [item]), onClose: close)
                    .environment(deps).environment(\.accountId, accountId))
            }
            page.modalPresentationStyle = .fullScreen
            present(page, copy)
        case .download:
            present(share(copy), copy)
        }
    }

    private static func share(_ copy: SealedFileCopy) -> UIViewController {
        SealedFileController(copy) { _ in AnyView(ActivityShareSheet(items: [copy.url])) }
    }

    private static func present(_ controller: UIViewController, _ copy: SealedFileCopy) {
        guard let presenter = MediaAssets.topViewController() else { return }
        presenter.present(controller, animated: true)
        track(controller, copy) {}
    }

    /// The system plays this type, and the bytes are no playlist (one could
    /// name files elsewhere).
    private static func playable(_ copy: SealedFileCopy) async -> Bool {
        guard AVURLAsset.isPlayableExtendedMIMEType(copy.info.display.type) else { return false }
        return await Task.detached(priority: .userInitiated) {
            guard let file = try? FileHandle(forReadingFrom: copy.url) else { return false }
            defer { try? file.close() }
            let head = String(decoding: (try? file.read(upToCount: 1024)) ?? Data(), as: UTF8.self)
            return !head.contains("#EXTM3U")
        }.value
    }

    // MARK: - Accounts

    private struct Shown {
        weak var controller: UIViewController?
        weak var copy: SealedFileCopy?
        let stop: () -> Void
    }

    private static var shown: [Shown] = []

    private static func track(_ controller: UIViewController?, _ copy: SealedFileCopy, stop: @escaping () -> Void) {
        shown.removeAll { $0.controller == nil }
        if let controller { shown.append(Shown(controller: controller, copy: copy, stop: stop)) }
    }

    /// What shows a file of an account that left goes too.
    static func accountsChanged() {
        #if canImport(ExponentialUI)
        AppFilePictures.forget()
        #endif
        for entry in shown where entry.copy?.isOpen != true {
            entry.stop()
            entry.controller?.presentingViewController?.dismiss(animated: false)
        }
        shown.removeAll { $0.controller == nil || $0.copy?.isOpen != true }
    }
}

/// The accounts signed in right now, for any thread.
final class SignedInAccounts: @unchecked Sendable {
    private let lock = NSLock()
    private var ids: Set<String>

    init(_ ids: Set<String>) { self.ids = ids }

    func set(_ next: Set<String>) { lock.withLock { ids = next } }
    func has(_ id: String) -> Bool { lock.withLock { ids.contains(id) } }
}

/// Opened files can be written and read only while the phone is unlocked.
@MainActor
enum PhoneLock {
    /// Returns once it is (true = it was locked), or the task is cancelled.
    static func opened() async -> Bool {
        if UIApplication.shared.isProtectedDataAvailable { return false }
        for await _ in NotificationCenter.default.notifications(named: UIApplication.protectedDataDidBecomeAvailableNotification) { break }
        return true
    }
}

/// A player that keeps its file until it is gone itself.
private final class SealedFilePlayer: AVPlayer, @unchecked Sendable {
    private let copy: SealedFileCopy

    @MainActor
    init(_ copy: SealedFileCopy) {
        self.copy = copy
        super.init()
        // Only this file, as the listed type: it can name no other.
        let asset = AVURLAsset(url: copy.url, options: [
            AVURLAssetReferenceRestrictionsKey: AVAssetReferenceRestrictions.forbidAll.rawValue,
            AVURLAssetOverrideMIMETypeKey: copy.info.display.type,
        ])
        replaceCurrentItem(with: AVPlayerItem(asset: asset))
    }
}

/// A presented page that keeps its file until it is gone itself.
private final class SealedFileController: UIHostingController<AnyView> {
    private let copy: SealedFileCopy

    init(_ copy: SealedFileCopy, page: (@escaping () -> Void) -> AnyView) {
        self.copy = copy
        super.init(rootView: AnyView(EmptyView()))
        rootView = page { [weak self] in self?.dismiss(animated: true) }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }
}

/// `SealedFileText.refused` under a message or in a card.
struct SealedFilesRefusedLine: View {
    var body: some View {
        Text(SealedFileText.refused)
            .font(.expCaption)
            .foregroundStyle(.ink(TextOpacity.secondary))
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("sealed-files-refused")
    }
}
