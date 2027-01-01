import SwiftUI
import ImageIO
import ExponentialUICore
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
typealias PlatformImage = UIImage
#elseif canImport(AppKit)
import AppKit
typealias PlatformImage = NSImage
#endif

/// The painter's media loader (VAPP-91): every Image / Avatar / Video poster
/// (and a Video / AudioPlayer `src`, `playable`) loads through the host's
/// `mediaRequest` (a `URLRequest` that may carry auth headers, e.g.
/// `/api/attachments`), never `AsyncImage`. Decoded images are cached per
/// url + headers. VAPP-103: every picture load fits the contract's
/// `media.limits` (read once from the core): a Content-Length over
/// `maxBytes` is refused up front and the body is capped as it streams,
/// `timeoutMs` bounds the whole request, and width × height come from the
/// image header BEFORE anything decodes; a load over a limit fails like a
/// 404 (the fallback paints). Every redirect hop passes the media policy
/// again (`policeRedirect`: schemes, hosts, no https→http downgrade, the
/// headers rebuilt from the rules the new url matches).
@MainActor
final class MediaLoader {
    static let shared = MediaLoader()
    private let cache = NSCache<NSString, PlatformImage>()
    /// The decoded `app-file:` pictures (`AppFilePictures.forget`).
    private let appFiles = NSCache<NSString, PlatformImage>()
    /// Counts the `forgetAppFiles`: a load begun before one keeps nothing.
    private var forgotten = 0
    private var inflight: [String: Task<PlatformImage?, Never>] = [:]
    /// The fetched `data:` media files, least recently used first.
    private var files: [(key: String, url: URL)] = []
    private var fileUsers: [String: Int] = [:]
    private var fileLoads: [String: Task<URL?, Never>] = [:]
    /// The media directory was emptied (once per process, on the first fetch).
    var clearedDirectory = false
    /// How many fetched media files stay on disk (the oldest unused one is
    /// deleted past it).
    var maxFiles = 8
    var session: URLSession = .shared
    var limits: MediaLimits = .contract

    /// Why a load failed (tests; the painter only sees nil).
    enum Failure: Error, Equatable {
        case http(Int)
        case tooLarge(Int64)
        case tooManyPixels(Int, Int)
        case undecodable
        case timedOut
        /// A redirect the media policy refused.
        case denied
    }

    static func key(_ request: URLRequest) -> String {
        let headers = (request.allHTTPHeaderFields ?? [:]).sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: "&")
        return "\(request.url?.absoluteString ?? "")|\(headers)"
    }

    private func store(_ request: URLRequest) -> NSCache<NSString, PlatformImage> {
        Self.appFileOf(request) == nil ? cache : appFiles
    }

    func cached(_ request: URLRequest) -> PlatformImage? {
        store(request).object(forKey: Self.key(request) as NSString)
    }

    func forgetAppFiles() {
        forgotten += 1
        appFiles.removeAllObjects()
    }

    /// `appFile` answers an `app-file:` request (VAPP-271); without it such
    /// a request loads nothing.
    func load(_ request: URLRequest, options: MediaOptions?, appFile: AppFileLoader? = nil) async -> PlatformImage? {
        let key = Self.key(request)
        if let hit = cached(request) { return hit }
        if let running = inflight[key] { return await running.value }
        let session = self.session
        let limits = self.limits
        let fileId = Self.appFileOf(request)
        let begun = forgotten
        if fileId != nil, appFile == nil { return nil }
        let task = Task<PlatformImage?, Never>.detached {
            if let fileId, let appFile { return try? await Self.fetchAppFile(fileId, appFile, limits: limits).get() }
            return try? await Self.fetch(request, session: session, limits: limits, options: options).get()
        }
        inflight[key] = task
        let image = await task.value
        inflight[key] = nil
        if let image, fileId == nil || begun == forgotten { store(request).setObject(image, forKey: key as NSString) }
        return image
    }

    /// One picture load under `limits`: the bytes (`fetchData`), then the
    /// header-checked decode.
    nonisolated static func fetch(_ request: URLRequest, session: URLSession, limits: MediaLimits, options: MediaOptions? = nil) async -> Result<PlatformImage, Failure> {
        switch await fetchData(request, session: session, limits: limits, options: options) {
        case .success(let (data, _)): return decode(data, limits: limits)
        case .failure(let f): return .failure(f)
        }
    }

    // MARK: - App files (VAPP-271, catalog/host.json media.appFile)

    /// The request an `app-file:<fileId>` src loads with (never sent: the
    /// loader asks the host's `appFile`). Cached per file id.
    nonisolated static func appFileRequest(_ fileId: String) -> URLRequest? {
        URL(string: "\(appFileScheme):\(fileId)").map { URLRequest(url: $0) }
    }

    /// The file id an `app-file:` request names, else nil.
    nonisolated static func appFileOf(_ request: URLRequest) -> String? {
        request.url.flatMap { appFileId($0.absoluteString) }
    }

    /// One app file as a picture under `limits`: the host's bytes within
    /// `timeoutMs`, at most `maxBytes`, then the header-checked decode. A
    /// missing file fails like a 404 (the fallback paints).
    nonisolated static func fetchAppFile(_ fileId: String, _ appFile: @escaping AppFileLoader, limits: MediaLimits) async -> Result<PlatformImage, Failure> {
        let got = await bounded(max(limits.timeoutMs, 1) / 1000) { await appFile(fileId) }
        switch got {
        case .success(nil): return .failure(.http(404))
        case .success(let data?): return decode(data, limits: limits)
        case .failure(let f): return .failure(f)
        }
    }

    /// The bytes (and MIME type) of one request under `limits`: the whole
    /// request races `timeoutMs`, the body is capped at `maxBytes`, every
    /// redirect hop is policed under `options`.
    nonisolated static func fetchData(_ request: URLRequest, session: URLSession, limits: MediaLimits, options: MediaOptions? = nil) async -> Result<(Data, String?), Failure> {
        let timeout = max(limits.timeoutMs, 1) / 1000
        return await bounded(timeout) {
            var request = request
            request.timeoutInterval = timeout
            return try await body(request, session: session, maxBytes: limits.maxBytes, options: options)
        }
    }

    /// `work` raced against `timeout` seconds.
    nonisolated static func bounded<T: Sendable>(_ timeout: Double, _ work: @escaping @Sendable () async throws -> T) async -> Result<T, Failure> {
        do {
            let got = try await withThrowingTaskGroup(of: T.self) { group in
                group.addTask { try await work() }
                group.addTask {
                    try await Task.sleep(nanoseconds: UInt64(timeout * 1_000_000_000))
                    throw Failure.timedOut
                }
                defer { group.cancelAll() }
                guard let first = try await group.next() else { throw Failure.timedOut }
                return first
            }
            return .success(got)
        } catch let f as Failure {
            return .failure(f)
        } catch {
            return .failure(.timedOut)
        }
    }

    /// The body and its MIME type, refused up front when its Content-Length
    /// is over `maxBytes` and cut off as soon as it streams past it.
    nonisolated static func body(_ request: URLRequest, session: URLSession, maxBytes: Int64, options: MediaOptions? = nil) async throws -> (Data, String?) {
        let police = RedirectPolice(request, options: options)
        let (bytes, response) = try await police.bytes(session, request)
        if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) { throw Failure.http(http.statusCode) }
        if response.expectedContentLength > maxBytes { throw Failure.tooLarge(response.expectedContentLength) }
        var data = Data()
        if response.expectedContentLength > 0 { data.reserveCapacity(Int(response.expectedContentLength)) }
        var chunk = [UInt8]()
        chunk.reserveCapacity(64 * 1024)
        for try await byte in bytes {
            chunk.append(byte)
            if chunk.count == 64 * 1024 {
                data.append(contentsOf: chunk)
                chunk.removeAll(keepingCapacity: true)
                if Int64(data.count) > maxBytes { throw Failure.tooLarge(Int64(data.count)) }
            }
        }
        data.append(contentsOf: chunk)
        if Int64(data.count) > maxBytes { throw Failure.tooLarge(Int64(data.count)) }
        return (data, response.mimeType)
    }

    /// A redirect hop from `from` to `to` under the media policy: the new
    /// url must pass the media schemes / hosts (`policyMediaRequest` with
    /// the host's options), an https request never continues over http,
    /// and the hop's headers are REBUILT from the rules the new url matches
    /// (a header whose rule no longer matches is dropped). nil = refused.
    /// `keep` names request headers that are not policy headers (a probe's
    /// `Range`) and carry over.
    nonisolated static func policeRedirect(from: URLRequest, to: URLRequest, options: MediaOptions?, keep: [String] = []) -> URLRequest? {
        guard let url = to.url, let scheme = url.scheme?.lowercased() else { return nil }
        if from.url?.scheme?.lowercased() == "https", scheme != "https" { return nil }
        guard var next = policyMediaRequest(url.absoluteString, options: options), mediaAllowed(next, options: options) else { return nil }
        next.httpMethod = to.httpMethod
        next.timeoutInterval = to.timeoutInterval
        for name in keep {
            if let v = from.value(forHTTPHeaderField: name) { next.setValue(v, forHTTPHeaderField: name) }
        }
        return next
    }

    // MARK: - Video / AudioPlayer sources

    /// How a policed Video / AudioPlayer request plays (React's `<video
    /// src>`): an http(s) request STREAMS into the player with its headers
    /// (`catalog/host.json`: the byte limits do not apply to Video / Audio);
    /// a `data:` url is decoded into a temporary file first (bounded by the
    /// message size); any other scheme the host allowed opens as is.
    enum Playback: Equatable {
        case stream(URLRequest)
        case file(URLRequest)
    }

    nonisolated static func playback(_ request: URLRequest) -> Playback? {
        guard let scheme = request.url?.scheme?.lowercased() else { return nil }
        return scheme == "data" ? .file(request) : .stream(request)
    }

    /// What a player opens: the url, the headers its requests carry, and
    /// the fetched file's cache key (`release` it when the player goes).
    struct Playable: Equatable {
        let url: URL
        var headers: [String: String] = [:]
        var fileKey: String?
    }

    /// The player's source for a policed request, nil when it is refused
    /// or failed. An http(s) stream's redirect chain is resolved FIRST by a
    /// policed probe (`resolveStream`), so the player opens the final url
    /// with the final hop's headers; AVFoundation follows any LATER
    /// redirect of that url on its own (it has no redirect hook), so a
    /// server that redirects the probe and the player differently is not
    /// re-policed. A fetched file is retained until `release`.
    func playable(_ request: URLRequest, kind: MediaKind, options: MediaOptions?) async -> Playable? {
        // VAPP-271: an app file is an image src; a player opens nothing.
        if Self.appFileOf(request) != nil { return nil }
        switch Self.playback(request) {
        case .stream(let request):
            guard let scheme = request.url?.scheme?.lowercased(), scheme == "http" || scheme == "https" else {
                return request.url.map { Playable(url: $0) }
            }
            return await Self.resolveStream(request, session: session, limits: limits, options: options)
        case .file(let request):
            let key = Self.key(request)
            guard let url = await file(request, kind: kind) else { return nil }
            return Playable(url: url, fileKey: key)
        case nil:
            return nil
        }
    }

    /// The final url + headers of an http(s) stream: a `Range: bytes=0-0`
    /// GET under `timeoutMs` whose every redirect hop is policed; its body
    /// is never read. nil when a hop is refused or the server answers an
    /// error.
    nonisolated static func resolveStream(_ request: URLRequest, session: URLSession, limits: MediaLimits, options: MediaOptions?) async -> Playable? {
        let timeout = max(limits.timeoutMs, 1) / 1000
        let got = await bounded(timeout) { () -> Playable in
            var probe = request
            probe.timeoutInterval = timeout
            probe.setValue("bytes=0-0", forHTTPHeaderField: "Range")
            let police = RedirectPolice(probe, options: options, keep: ["Range"])
            let (bytes, response) = try await police.bytes(session, probe)
            bytes.task.cancel()
            if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode), http.statusCode != 416 { throw Failure.http(http.statusCode) }
            let last = police.current
            guard let url = response.url ?? last.url else { throw Failure.denied }
            var headers = last.allHTTPHeaderFields ?? [:]
            headers = headers.filter { $0.key.lowercased() != "range" }
            return Playable(url: url, headers: headers)
        }
        return try? got.get()
    }

    /// A player stopped using `playable`: its fetched file is deleted once
    /// no other player uses it.
    func release(_ playable: Playable?) {
        guard let key = playable?.fileKey else { return }
        let left = (fileUsers[key] ?? 1) - 1
        if left > 0 {
            fileUsers[key] = left
            return
        }
        fileUsers[key] = nil
        if let i = files.firstIndex(where: { $0.key == key }) {
            try? FileManager.default.removeItem(at: files[i].url)
            files.remove(at: i)
        }
    }

    /// The fetched files on disk (tests).
    var fileURLs: [URL] { files.map(\.url) }

    nonisolated static var mediaDirectory: URL {
        FileManager.default.temporaryDirectory.appendingPathComponent("exponential-ui-media", isDirectory: true)
    }

    /// The fetched file of `request`, retained for the caller (`release`).
    private func file(_ request: URLRequest, kind: MediaKind) async -> URL? {
        let key = Self.key(request)
        if let i = files.firstIndex(where: { $0.key == key }) {
            let hit = files.remove(at: i)
            if FileManager.default.fileExists(atPath: hit.url.path) {
                files.append(hit)
                fileUsers[key, default: 0] += 1
                return hit.url
            }
        }
        if let running = fileLoads[key] {
            guard let url = await running.value else { return nil }
            fileUsers[key, default: 0] += 1
            return url
        }
        let session = self.session
        let clear = !clearedDirectory
        clearedDirectory = true
        // A data: url is bounded by the message size, not media.limits.
        var limits = self.limits
        limits.maxBytes = .max
        let task = Task<URL?, Never>.detached {
            let dir = Self.mediaDirectory
            if clear { try? FileManager.default.removeItem(at: dir) }
            guard case .success(let (data, mime)) = await Self.fetchData(request, session: session, limits: limits) else { return nil }
            let url = dir.appendingPathComponent("\(UUID().uuidString).\(Self.fileExtension(mime: mime, data: data, kind: kind))")
            do {
                try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                try data.write(to: url)
                return url
            } catch {
                return nil
            }
        }
        fileLoads[key] = task
        let url = await task.value
        fileLoads[key] = nil
        if let url {
            files.append((key, url))
            fileUsers[key, default: 0] += 1
            evictFiles()
        }
        return url
    }

    /// Delete the least recently used files no player holds past `maxFiles`.
    private func evictFiles() {
        var excess = files.count - maxFiles
        var i = 0
        while excess > 0, i < files.count {
            if (fileUsers[files[i].key] ?? 0) == 0 {
                try? FileManager.default.removeItem(at: files[i].url)
                files.remove(at: i)
                excess -= 1
            } else {
                i += 1
            }
        }
    }

    /// The temporary file's extension AVFoundation reads the container
    /// from: the MIME type's when it names a known audio / video type, else
    /// sniffed from the leading bytes, else by the component (AudioPlayer
    /// `m4a`, Video `mp4`).
    nonisolated static func fileExtension(mime: String?, data: Data, kind: MediaKind) -> String {
        let known: [String: String] = [
            "audio/mpeg": "mp3", "audio/mp3": "mp3", "audio/mp4": "m4a", "audio/x-m4a": "m4a", "audio/m4a": "m4a", "audio/aac": "aac",
            "audio/wav": "wav", "audio/x-wav": "wav", "audio/wave": "wav", "audio/flac": "flac", "audio/x-flac": "flac",
            "audio/x-caf": "caf", "audio/aiff": "aiff", "audio/x-aiff": "aiff",
            "video/mp4": "mp4", "video/quicktime": "mov", "video/x-m4v": "m4v", "video/3gpp": "3gp",
        ]
        if let mime = mime?.lowercased().split(separator: ";").first.map({ $0.trimmingCharacters(in: .whitespaces) }), let ext = known[mime] { return ext }
        let b = [UInt8](data.prefix(16))
        func at(_ i: Int, _ s: String) -> Bool { b.count >= i + s.utf8.count && Array(b[i..<i + s.utf8.count]) == Array(s.utf8) }
        if at(0, "ID3") || (b.count >= 2 && b[0] == 0xFF && (b[1] & 0xE6) == 0xE2) { return "mp3" }
        if b.count >= 2, b[0] == 0xFF, (b[1] & 0xF6) == 0xF0 { return "aac" }
        if at(0, "RIFF"), at(8, "WAVE") { return "wav" }
        if at(0, "fLaC") { return "flac" }
        if at(0, "caff") { return "caf" }
        if at(0, "FORM"), at(8, "AIFF") { return "aiff" }
        if at(4, "ftyp") {
            if at(8, "M4A ") || at(8, "M4B ") { return "m4a" }
            if at(8, "qt  ") { return "mov" }
            if at(8, "M4V ") { return "m4v" }
            return kind == .audio ? "m4a" : "mp4"
        }
        return kind == .audio ? "m4a" : "mp4"
    }

    /// Width × height × frames before any decode, the core's ONE rule
    /// (`media_image_header`, as React and gpui): PNG, JPEG, GIF, WebP, BMP
    /// and SVG read by the core (an unreadable one = nil, refused; an
    /// animated GIF, APNG or WebP counts its frames); any other format from
    /// the ImageIO properties (one frame).
    nonisolated static func pixelSize(_ data: Data) -> (width: Int, height: Int, frames: Int)? {
        switch mediaImageHeader(bytes: data) {
        case .unreadable:
            return nil
        case let .size(width, height, frames):
            return (Int(width), Int(height), Int(max(frames, 1)))
        case .unknown:
            guard let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
                  CGImageSourceGetCount(source) > 0,
                  let props = CGImageSourceCopyPropertiesAtIndex(source, 0, [kCGImageSourceShouldCache: false] as CFDictionary) as? [CFString: Any],
                  let w = (props[kCGImagePropertyPixelWidth] as? NSNumber)?.intValue,
                  let h = (props[kCGImagePropertyPixelHeight] as? NSNumber)?.intValue else { return nil }
            return (w, h, 1)
        }
    }

    /// Decode `data` when it fits: the byte cap, then width × height ×
    /// frames against `maxPixels` BEFORE decoding (an unreadable header
    /// never decodes), then one decode at the full size.
    nonisolated static func decode(_ data: Data, limits: MediaLimits) -> Result<PlatformImage, Failure> {
        if Int64(data.count) > limits.maxBytes { return .failure(.tooLarge(Int64(data.count))) }
        guard let (w, h, frames) = pixelSize(data), w > 0, h > 0 else { return .failure(.undecodable) }
        if Int64(w) * Int64(h) * Int64(frames) > limits.maxPixels { return .failure(.tooManyPixels(w, h)) }
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return .failure(.undecodable) }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: max(w, h),
        ]
        guard let cg = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return .failure(.undecodable) }
        #if canImport(UIKit)
        return .success(UIImage(cgImage: cg))
        #else
        return .success(NSImage(cgImage: cg, size: NSSize(width: cg.width, height: cg.height)))
        #endif
    }
}

/// The decoded pictures of app files (`HostPlugin.appFile`) in memory.
public enum AppFilePictures {
    /// Drops them all: each is asked of its host again. For a host whose
    /// files went away.
    @MainActor
    public static func forget() { MediaLoader.shared.forgetAppFiles() }
}

/// An image loaded through the host's media request; `placeholder` while
/// loading, failed, or without a request.
struct MediaImage<Content: View, Placeholder: View>: View {
    let request: URLRequest?
    /// The media policy its redirects pass (`SurfaceModel.mediaPolicy`).
    let options: MediaOptions?
    /// VAPP-271: the host's app files (`SurfaceModel.appFile`).
    var appFile: AppFileLoader? = nil
    /// What a FAILED load shows; nil (or a nil view) = `placeholder`.
    var failed: (() -> AnyView?)? = nil
    @ViewBuilder let content: (Image) -> Content
    @ViewBuilder let placeholder: () -> Placeholder
    @State private var image: PlatformImage?
    @State private var loadedKey: String?

    var body: some View {
        let key = request.map(MediaLoader.key)
        Group {
            if let shown = (key != nil && loadedKey == key) ? image : request.flatMap({ MediaLoader.shared.cached($0) }) {
                content(Self.swiftUI(shown))
            } else if key != nil, loadedKey == key, let view = failed?() {
                view
            } else {
                placeholder()
            }
        }
        .task(id: key) {
            guard let request else {
                image = nil
                loadedKey = nil
                return
            }
            let loaded = await MediaLoader.shared.load(request, options: options, appFile: appFile)
            image = loaded
            loadedKey = key
        }
    }

    static func swiftUI(_ image: PlatformImage) -> Image {
        #if canImport(UIKit)
        Image(uiImage: image)
        #else
        Image(nsImage: image)
        #endif
    }
}

/// Which player a source opens in (its temporary file's fallback type).
enum MediaKind: Sendable {
    case video, audio
}

/// The per-request redirect check (`MediaLoader.policeRedirect`): a refused
/// hop ends the load (`denied`); `current` is the last request sent.
final class RedirectPolice: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private let options: MediaOptions?
    private let keep: [String]
    private var _current: URLRequest
    private var _denied = false

    init(_ request: URLRequest, options: MediaOptions?, keep: [String] = []) {
        self.options = options
        self.keep = keep
        _current = request
    }

    var current: URLRequest { lock.withLock { _current } }

    /// `session.bytes(for:)` with this check on every hop; a refused hop
    /// throws `denied` (a refused redirect would otherwise surface as its
    /// 3xx response).
    func bytes(_ session: URLSession, _ request: URLRequest) async throws -> (URLSession.AsyncBytes, URLResponse) {
        do {
            let got = try await session.bytes(for: request, delegate: self)
            if denied {
                got.0.task.cancel()
                throw MediaLoader.Failure.denied
            }
            return got
        } catch {
            if denied { throw MediaLoader.Failure.denied }
            throw error
        }
    }
    var denied: Bool { lock.withLock { _denied } }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        let next: URLRequest? = lock.withLock {
            let next = MediaLoader.policeRedirect(from: _current, to: request, options: options, keep: keep)
            if let next { _current = next } else { _denied = true }
            return next
        }
        if next == nil { task.cancel() }
        completionHandler(next)
    }
}
