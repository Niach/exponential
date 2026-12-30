import SwiftUI
import ExponentialUICore
import ExponentialUIPrimitives

/// A user action: a node's `on.<event>` with an `event` action, resolved.
public struct SurfaceActionEvent: Sendable, Equatable {
    public let surfaceId: String
    /// The catalog event (`press`, `change`, `select`, `submit`…).
    public let event: String
    /// The action's `event.name`.
    public let name: String
    public let componentId: String
    public let context: JSONValue
    /// What the component adds (a Select's `value`, a Tabs' `value`…).
    public let payload: JSONValue?
    /// The Action's resolved `event.userMessage` (nil = none or not a string).
    public var userMessage: String? = nil
}

/// A host-owned input edit. `change` fires debounced (150 ms) while typing
/// with a monotonically increasing `revision`; `commit` on blur / Enter.
public struct SurfaceInputEvent: Sendable, Equatable {
    public enum Kind: String, Sendable { case change, commit }
    public let surfaceId: String
    public let componentId: String
    /// The input's `name` prop.
    public let name: String
    /// The bound data model pointer, when `value` is a binding.
    public let path: String?
    public let value: JSONValue
    public let revision: Int
    public let kind: Kind
}

/// An `on.<event> = {functionCall: {call, args}}` to a host function (a
/// name outside the catalog's built-ins; `openUrl` goes to `openUrl`).
public struct SurfaceFunctionCall: Sendable, Equatable {
    public let surfaceId: String
    public let componentId: String
    /// The function name (`call`).
    public let name: String
    /// The resolved `args` (bindings read from the data model).
    public let args: Props

    public init(surfaceId: String, componentId: String, name: String, args: Props) {
        self.surfaceId = surfaceId
        self.componentId = componentId
        self.name = name
        self.args = args
    }
}

/// One file picked for (or dropped on) a FileUpload: its name, size and
/// MIME type (what the surface's `upload` event carries) plus the bytes and
/// the URL the host uploads from.
public struct SurfaceUploadFile: Sendable, Equatable {
    public let name: String
    public let size: Int
    /// The MIME type (`image/png`; `application/octet-stream` when unknown).
    public let type: String
    public let url: URL?
    public let data: Data?

    public init(name: String, size: Int, type: String, url: URL? = nil, data: Data? = nil) {
        self.name = name
        self.size = size
        self.type = type
        self.url = url
        self.data = data
    }
}

/// Files for a FileUpload (gpui `UploadEvent`): the host uploads them; the
/// surface already got `upload {files: [{name, size, type}]}`.
public struct SurfaceUploadEvent: Sendable, Equatable {
    public let surfaceId: String
    /// The FileUpload's id.
    public let componentId: String
    /// Its `name` prop (the form field).
    public let name: String
    public let files: [SurfaceUploadFile]
}

/// A component whose painter failed (`catalog/host.json` `paint`): it
/// painted an empty box; the host forwards this as an A2UI `RENDER_FAILED`
/// error. Reported once per surface + component + message.
public struct SurfacePaintError: Sendable, Equatable, Hashable {
    public let surfaceId: String
    public let componentId: String
    public let message: String

    public init(surfaceId: String, componentId: String, message: String) {
        self.surfaceId = surfaceId
        self.componentId = componentId
        self.message = message
    }
}

/// What an EMBEDDING APP provides. The SDK knows no transport: actions and
/// input edits are plain values the host forwards wherever it likes. Every
/// requirement has a default (the `NoHost` behaviour), so a host implements
/// what it needs. Called on the main actor.
/// One piece of a host's `textLinks` answer (`catalog/host.json` urls).
public struct TextLinkSegment: Equatable, Sendable {
    public var text: String
    public var href: String?
    /// #VAPP-258: in a Markdown, the segment paints as an inline Chip (when
    /// its href is allowed and the chip valid); a `hostLinks` Text paints it
    /// as its plain link.
    public var chip: TextLinkChip?

    public init(text: String, href: String? = nil, chip: TextLinkChip? = nil) {
        self.text = text
        self.href = href
        self.chip = chip
    }
}

/// #VAPP-258 (`catalog/host.json` markdown): a text link's inline chip:
/// `kind` in `issue | mention | entity`, a non-empty `label`, an optional
/// icon registry name. An unknown kind or an empty label drops the chip
/// (the link stays).
public struct TextLinkChip: Equatable, Sendable {
    public var kind: String
    public var label: String
    public var icon: String?
    /// #VAPP-258: an identifier (`ABC-1`) painted mono before the label.
    public var ident: String?

    public init(kind: String, label: String, icon: String? = nil, ident: String? = nil) {
        self.kind = kind
        self.label = label
        self.icon = icon
        self.ident = ident
    }
}

/// #VAPP-258: the host's `attachment(href)` answer: `kind` in `video |
/// audio | file`, a non-empty `name`.
public struct MarkdownAttachmentInfo: Equatable, Sendable {
    public var kind: String
    public var name: String

    public init(kind: String, name: String) {
        self.kind = kind
        self.name = name
    }
}

/// #VAPP-258 step 5 (`catalog/host.json` markdown.options): how this host's
/// Markdowns render; the default = what a Markdown painted before them.
/// `hardBreaks` = `breaks: hard` (every newline inside a paragraph, list
/// item or quote paragraph breaks the line); `chat` = `density: chat` (the
/// `Markdown/*` recipes resolved with `density: chat`, the theme's chat
/// rhythm); `selectable` = whether the text selects and copies (nil = no,
/// as before: a `userSelect: text` style still opts in on macOS);
/// `streaming` = the text is a growing prefix (its stable blocks memoized,
/// its unfinished tail held back). Read by the measurer and the painter.
public struct MarkdownOptions: Equatable, Sendable {
    public var hardBreaks: Bool
    public var chat: Bool
    public var selectable: Bool?
    public var streaming: Bool
    /// #VAPP-258: a block image's height cap (pt); nil = none (the width at
    /// the image's aspect, at most the viewport's height). Default 160.
    public var imageMaxHeight: CGFloat?

    /// catalog/host.json `markdown.imageMaxHeight`.
    public static let defaultImageMaxHeight: CGFloat = 160

    public init(hardBreaks: Bool = false, chat: Bool = false, selectable: Bool? = nil, streaming: Bool = false, imageMaxHeight: CGFloat? = MarkdownOptions.defaultImageMaxHeight) {
        self.hardBreaks = hardBreaks
        self.chat = chat
        self.selectable = selectable
        self.streaming = streaming
        self.imageMaxHeight = imageMaxHeight
    }

    /// `imageMaxHeight` as applied: nil = none, an invalid number = the default.
    public var imageCap: CGFloat? {
        guard let v = imageMaxHeight else { return nil }
        return v.isFinite && v > 0 ? v : MarkdownOptions.defaultImageMaxHeight
    }
}

/// #EXP-1926: a rendered content picture a host's `imageMenu` acts on: its
/// RAW `src`, `alt` and `bytes()` = the ORIGINAL picture's bytes through the
/// host's media policy (the thumbnail `w` dropped; thrown = failed).
public struct ImageTarget: Sendable {
    public let src: String
    public let alt: String
    private let load: @MainActor @Sendable () async throws -> Data

    public init(src: String, alt: String, bytes: @escaping @MainActor @Sendable () async throws -> Data) {
        self.src = src
        self.alt = alt
        self.load = bytes
    }

    @MainActor
    public func bytes() async throws -> Data { try await load() }
}

@MainActor
public protocol HostPlugin: AnyObject {
    /// The icon registry: a catalog icon NAME (a registry concept such as
    /// `nav-inbox`) → a view drawn at `size` in the current foreground
    /// colour. nil = the placeholder circle.
    func icon(_ name: String, size: CGFloat) -> AnyView?
    /// Round 9 §5.2, §6.8: a layout ran; the host sends what it left.
    func afterLayout(surfaceId: String)
    /// Every A2UI action.
    func onAction(_ event: SurfaceActionEvent)
    /// Host-owned text edits (debounced `change`, `commit` on blur / Enter).
    func onInput(_ event: SurfaceInputEvent)
    /// `openUrl`, `Link` and markdown links: only hrefs `urlPolicy`
    /// allowed reach it, absolute. Default: the system opener.
    func openUrl(_ url: String)
    /// #EXP-1674: the text of a `hostLinks` Text (the `Row` subtitle) as
    /// segments that concatenate back to it; nil = no links. eUI knows nothing
    /// of what they mean.
    func textLinks(_ text: String) -> [TextLinkSegment]?
    /// #VAPP-258: a Markdown block image's natural size (asked with the raw
    /// src, by the measurer and the painter: answer purely): its box keeps
    /// the aspect ratio. nil (or a non-positive size) = the fixed box.
    func imageSize(_ src: String) -> CGSize?
    /// #VAPP-258: called with the raw src when a Markdown block image is
    /// pressed (a lightbox). nil (the default) = block images are not
    /// pressable.
    var onImagePress: (@MainActor (String) -> Void)? { get }
    /// #EXP-1926 (image-actions.json `imageSource`): a content picture's
    /// source rule (genUI `Image` + Carousel / Mosaic slides, ZoomableImage,
    /// Markdown block images), asked with the RAW src and its alt BEFORE the
    /// media policy: `.link` paints a link in the picture's place (never
    /// fetched; a press opens it through the URL policy and `openUrl`),
    /// `.text` its text. nil (the default) = the media policy alone decides.
    /// Avatars and video posters are never asked. Must be pure.
    func imageSource(_ src: String, alt: String) -> ImageSource?
    /// #EXP-1926: this host wraps every rendered content picture in its
    /// image menu (`imageMenu`).
    var hasImageMenu: Bool { get }
    /// #EXP-1926: `content` (a RENDERED content picture) under the host's
    /// image menu for `target` (a long press: Copy image, Share). `onTap` =
    /// the picture's own tap (nil = none: taps, drags and pinches pass
    /// through to what is around it). Only asked when `hasImageMenu`.
    /// Default: `content` as it is.
    func imageMenu(_ target: ImageTarget, onTap: (() -> Void)?, content: AnyView) -> AnyView
    /// What a Markdown block image whose load FAILED shows, filling the
    /// image's box (asked with the src and alt as written; it names itself to
    /// VoiceOver). nil (the default) = the alt text.
    func imageFailed(_ src: String, alt: String) -> AnyView?
    /// #VAPP-258: a top-level Markdown paragraph that is exactly one link
    /// (asked with the raw destination): a video / audio / file attachment
    /// paints the media natives' look instead. nil = a paragraph.
    func attachment(_ href: String) -> MarkdownAttachmentInfo?
    /// #VAPP-258 step 5: the Markdown render options (`MarkdownOptions`).
    var markdownOptions: MarkdownOptions { get }
    /// The URL policy every href passes (Link, markdown links, openUrl).
    /// nil = the contract defaults (https, http, mailto, tel; relative urls
    /// resolve against `mediaOptions.baseUrl`, else are denied).
    var urlPolicy: UrlPolicy? { get }
    /// The media policy every src passes (Image, Avatar, Video + poster,
    /// Audio, markdown images). nil = the contract defaults.
    var mediaOptions: MediaOptions? { get }
    /// Rewrites a media src BEFORE the media policy (relative attachment
    /// paths, signed URLs); its result never bypasses the policy.
    func resolveUrl(_ src: String) -> String
    /// A host function call (VAPP-91). `ExponentialHost` gates and runs it;
    /// a bare plugin ignores it.
    func onFunctionCall(_ call: SurfaceFunctionCall)
    /// Round 9 §6.8: an action with both: the function first, `then` (its
    /// event) only when the function did not fail.
    func onFunctionCallThen(_ call: SurfaceFunctionCall, then: @escaping @MainActor () -> Void)
    /// The request an image / avatar / video poster loads with (auth
    /// headers). Default: `resolveUrl(src)` through the media policy
    /// (`mediaOptions`). The surface re-checks the result's url against the
    /// media schemes / hosts.
    func mediaRequest(_ src: String) -> URLRequest?
    /// VAPP-271 (catalog/host.json `media.appFile`): the bytes of an app
    /// file for an `app-file:<fileId>` src (the Engine's runners: their
    /// BlobStore), loaded once under the image limits and cached like any
    /// image. nil (the default) = such a src loads nothing (the fallback).
    var appFile: AppFileLoader? { get }
    /// A component's painter failed (it painted an empty box). Called once
    /// per surface + component + message.
    func onPaintError(_ error: SurfacePaintError)
    /// Called once per structure version for each `Unknown` placeholder.
    func onUnknown(component: String, catalogId: String?, id: String)
    /// A font family NAME a theme asks for → the platform font family to
    /// use (nil = the family as named, falling back to the system font).
    func fontFamily(_ name: String) -> String?
    /// A richer markdown renderer than the built-in one (nil = built-in).
    func markdown(_ text: String, width: CGFloat) -> AnyView?
    /// Files picked for / dropped on a FileUpload (read, with their bytes).
    func onUpload(_ event: SurfaceUploadEvent)
    /// A FileUpload asked for files. `true` = the host presents its own
    /// picker (and later calls `SurfaceModel.filesPicked`); default `false`
    /// = the surface presents `.fileImporter`.
    func pickFiles(_ request: FilePickRequest) -> Bool
    /// Something was announced (the model already posted it to VoiceOver):
    /// a Form's `invalidFields`, CodeBlock's `copied`, an `announce` command.
    func announce(text: String, live: String)
    /// Text for the clipboard (a CodeBlock copy). `true` = the host wrote
    /// it; default `false` = the general pasteboard.
    func copy(_ text: String) -> Bool
}

public extension HostPlugin {
    func icon(_ name: String, size: CGFloat) -> AnyView? { nil }
    func afterLayout(surfaceId: String) {}
    func onAction(_ event: SurfaceActionEvent) {}
    func onInput(_ event: SurfaceInputEvent) {}
    func openUrl(_ url: String) {
        guard let href = effectiveHref(url), let u = URL(string: href) else { return }
        systemOpen(u)
    }
    func textLinks(_ text: String) -> [TextLinkSegment]? { nil }
    func imageSize(_ src: String) -> CGSize? { nil }
    var onImagePress: (@MainActor (String) -> Void)? { nil }
    func imageSource(_ src: String, alt: String) -> ImageSource? { nil }
    var hasImageMenu: Bool { false }
    func imageMenu(_ target: ImageTarget, onTap: (() -> Void)?, content: AnyView) -> AnyView { content }
    func imageFailed(_ src: String, alt: String) -> AnyView? { nil }
    func attachment(_ href: String) -> MarkdownAttachmentInfo? { nil }
    var markdownOptions: MarkdownOptions { MarkdownOptions() }
    var urlPolicy: UrlPolicy? { nil }
    var mediaOptions: MediaOptions? { nil }
    func resolveUrl(_ src: String) -> String { src }
    func onFunctionCall(_ call: SurfaceFunctionCall) {}
    func onFunctionCallThen(_ call: SurfaceFunctionCall, then: @escaping @MainActor () -> Void) {
        onFunctionCall(call)
        then()
    }
    func mediaRequest(_ src: String) -> URLRequest? {
        policyMediaRequest(resolveUrl(src), options: mediaOptions)
    }
    var appFile: AppFileLoader? { nil }
    func onPaintError(_ error: SurfacePaintError) {}

    /// The URL policy with its `baseUrl` defaulting to the media one.
    var effectiveUrlPolicy: UrlPolicy {
        var policy = urlPolicy ?? UrlPolicy()
        if policy.baseUrl == nil { policy.baseUrl = mediaOptions?.baseUrl }
        return policy
    }

    /// `url` as the absolute href the URL policy allows, or nil.
    func effectiveHref(_ url: String) -> String? {
        safeHref(url, policy: effectiveUrlPolicy)
    }
    func onUnknown(component: String, catalogId: String?, id: String) {}
    func fontFamily(_ name: String) -> String? { nil }
    func markdown(_ text: String, width: CGFloat) -> AnyView? { nil }
    func onUpload(_ event: SurfaceUploadEvent) {}
    func pickFiles(_ request: FilePickRequest) -> Bool { false }
    func announce(text: String, live: String) {}
    func copy(_ text: String) -> Bool { false }
}

/// The platform opener (an href that already passed the URL policy).
@MainActor
func systemOpen(_ u: URL) {
    #if canImport(UIKit)
    UIApplication.shared.open(u)
    #elseif canImport(AppKit)
    NSWorkspace.shared.open(u)
    #endif
}

/// The host that does nothing (previews, tests).
@MainActor
public final class NoHost: HostPlugin {
    public init() {}
}

/// A host built from closures (the kitchen sink, quick embeddings).
@MainActor
public final class ClosureHost: HostPlugin {
    public var icons: (String, CGFloat) -> AnyView?
    public var actions: (SurfaceActionEvent) -> Void
    public var inputs: (SurfaceInputEvent) -> Void
    public var urls: ((String) -> Void)?
    public var unknowns: (String, String?, String) -> Void
    /// Picked / dropped files (with their bytes).
    public var uploads: (SurfaceUploadEvent) -> Void
    public var announcements: (String, String) -> Void
    public var paintErrors: (SurfacePaintError) -> Void
    public var urlPolicy: UrlPolicy?
    public var mediaOptions: MediaOptions?
    /// VAPP-271: `app-file:<fileId>` bytes (nil = such a src loads nothing).
    public var appFile: AppFileLoader?

    public init(
        icons: @escaping (String, CGFloat) -> AnyView? = { _, _ in nil },
        actions: @escaping (SurfaceActionEvent) -> Void = { _ in },
        inputs: @escaping (SurfaceInputEvent) -> Void = { _ in },
        urls: ((String) -> Void)? = nil,
        unknowns: @escaping (String, String?, String) -> Void = { _, _, _ in },
        uploads: @escaping (SurfaceUploadEvent) -> Void = { _ in },
        announcements: @escaping (String, String) -> Void = { _, _ in },
        paintErrors: @escaping (SurfacePaintError) -> Void = { _ in },
        urlPolicy: UrlPolicy? = nil,
        mediaOptions: MediaOptions? = nil,
        appFile: AppFileLoader? = nil
    ) {
        self.appFile = appFile
        self.paintErrors = paintErrors
        self.urlPolicy = urlPolicy
        self.mediaOptions = mediaOptions
        self.icons = icons
        self.actions = actions
        self.inputs = inputs
        self.urls = urls
        self.unknowns = unknowns
        self.uploads = uploads
        self.announcements = announcements
    }

    public func onUpload(_ event: SurfaceUploadEvent) { uploads(event) }
    public func announce(text: String, live: String) { announcements(text, live) }

    public func icon(_ name: String, size: CGFloat) -> AnyView? { icons(name, size) }
    public func onAction(_ event: SurfaceActionEvent) { actions(event) }
    public func onInput(_ event: SurfaceInputEvent) { inputs(event) }
    public func openUrl(_ url: String) {
        guard let href = effectiveHref(url) else { return }
        if let urls { urls(href) } else if let u = URL(string: href) { systemOpen(u) }
    }
    public func onPaintError(_ error: SurfacePaintError) { paintErrors(error) }
    public func onUnknown(component: String, catalogId: String?, id: String) { unknowns(component, catalogId, id) }
}
