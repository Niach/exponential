import ExpCore
import ExpUI
import ExponentialUI
import ExponentialUICore
import SwiftUI

// #EXP-1804 (web `components/ci/ci-surface.tsx`, Android `CiSurface`): a
// genUI tree the app rebuilds from live data (the CI run page, the CI runner
// section), painted by the core catalog like every other surface ×4. `tree`
// replaces the painted tree whenever it changes; `data` seeds the data model
// (bound fields); `onAction` gets every event (name, context, the
// component's payload).

/// The surface's data model, for a host writing back into it (a ChipInput's
/// bound `values`), and the latest action handler.
@MainActor
final class CiSurfaceHandle {
    fileprivate var model: SurfaceModel?
    fileprivate var onAction: (String, [String: CardJSON]?, [String: CardJSON]?) -> Void = { _, _, _ in }

    /// A painted node's frame in the surface (nil before the first layout).
    func frame(of id: String) -> CGRect? {
        guard let model, let index = model.index(of: id) else { return nil }
        return model.frame(index)
    }

    func setData(_ path: String, _ value: CardJSON) {
        model?.setData(path: path, value: JSONValue.parse(value.compactString))
    }
}

private extension JSONValue {
    var cardObject: [String: CardJSON]? { CardJSON(any: any)?.objectValue }
}

struct CiSurface: View {
    let surfaceId: String
    let tree: CardJSON
    var data: [String: CardJSON] = [:]
    var handle: CiSurfaceHandle?
    /// #EXP-2227: the request a picture loads with (the Code tab's `rawUrl`
    /// with the session's auth); nil = the default media policy.
    var media: ((String) -> URLRequest?)? = nil
    /// The media policy `media`'s requests pass (the instance's own host).
    var mediaOptions: MediaOptions? = nil
    /// #EXP-2235: a field focused each time it appears in the tree (Go to
    /// file opens typing).
    var focus: String? = nil
    /// #EXP-2329: the theme, mode and settings the surface paints with (a
    /// design system's stamped theme, `DesignSystemSurface`); nil = the
    /// built-in `exponential` theme in the app's look, the default settings.
    /// Read once when the model is built: a host changing them re-keys the
    /// view; without a `mode` the surface follows the look.
    var theme: ThemeHandle? = nil
    var mode: Mode? = nil
    var settings: SurfaceSettings? = nil
    /// #AOS-4: a Select's sheet spans the window (as `GenUISelectSurface`),
    /// not this surface: for one shorter than its options, in the app's
    /// look (no `mode`). Read once.
    var liftsLayers = false
    let onAction: (String, [String: CardJSON]?, [String: CardJSON]?) -> Void

    @State private var own = CiSurfaceHandle()
    @State private var model: SurfaceModel?
    /// `focus` is in the painted tree (it was asked for when it appeared).
    @State private var focusShown = false

    private var box: CiSurfaceHandle { handle ?? own }

    var body: some View {
        // The latest handler, read when an event fires.
        let _ = { box.onAction = onAction }()
        Group {
            if let model {
                if mode != nil {
                    ExponentialSurface(model: model)
                } else if liftsLayers {
                    AppSurface(model: model).modifier(LiftedLayersCover(model: model))
                } else {
                    AppSurface(model: model)
                }
            } else {
                Color.clear.frame(height: 1)
            }
        }
        .task {
            build()
            focusIfShown()
        }
        .onChange(of: tree) { _, next in
            guard let model else { return }
            // #EXP-2227: a rebuild remounts the fields; the one being typed in
            // (Go to file re-ranks per keystroke) takes its focus back once
            // the old one has ended editing.
            let typing = model.focusedId
            _ = try? model.setNested(json: next.compactString)
            if let typing {
                DispatchQueue.main.async { model.requestFocus(typing, keyboard: model.keyboardFocus) }
            }
            focusIfShown()
        }
    }

    private func focusIfShown() {
        guard let model, let focus else { return }
        let shown = model.index(of: focus) != nil
        if shown, !focusShown {
            DispatchQueue.main.async { model.requestFocus(focus, keyboard: model.keyboardFocus) }
        }
        focusShown = shown
    }

    private func build() {
        guard model == nil else { return }
        let target = box
        let icons: (String, CGFloat) -> AnyView? = { name, size in
            guard let resolved = AppIcons.conceptOrName(name) else { return nil }
            return AnyView(AppIcon(resolved, size: size))
        }
        let actions: (SurfaceActionEvent) -> Void = { event in
            target.onAction(event.name, event.context.cardObject, event.payload?.cardObject)
        }
        let host: HostPlugin = if let media {
            MediaSurfaceHost(icons: icons, actions: actions, media: media, mediaOptions: mediaOptions)
        } else {
            ClosureHost(icons: icons, actions: actions)
        }
        var options = SurfaceOptions(theme: theme ?? ThemeHandle.builtin("exponential"), mode: mode ?? .app, settings: settings)
        options.liftsLayers = liftsLayers
        guard let next = try? SurfaceModel(id: surfaceId, options: options, host: host) else { return }
        _ = try? next.setNested(json: tree.compactString)
        for (key, value) in data {
            next.setData(path: "/" + key, value: JSONValue.parse(value.compactString))
        }
        target.model = next
        model = next
    }
}

/// The lifted layers of `model` in a clear cover over the window.
private struct LiftedLayersCover: ViewModifier {
    let model: SurfaceModel
    @State private var shown = false

    func body(content: Content) -> some View {
        content
            .onChange(of: model.liftedLayersOpen) { _, isOpen in
                if isOpen { return setShown(true) }
                // The cover stays for the layers' exit.
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(140))
                    if !model.liftedLayersOpen { setShown(false) }
                }
            }
            .fullScreenCover(isPresented: Binding(get: { shown }, set: { setShown($0) })) {
                ExponentialSurfaceLayers(model: model)
                    .presentationBackground(.clear)
            }
            .transaction(value: shown) { $0.disablesAnimations = true }
    }

    private func setShown(_ value: Bool) {
        var transaction = Transaction()
        transaction.disablesAnimations = true
        withTransaction(transaction) { shown = value }
    }
}

/// #EXP-2227: a surface host whose pictures load through `media` (an
/// authed request for the instance's own raw endpoint).
@MainActor
private final class MediaSurfaceHost: HostPlugin {
    let icons: (String, CGFloat) -> AnyView?
    let actions: (SurfaceActionEvent) -> Void
    let media: (String) -> URLRequest?
    let mediaOptions: MediaOptions?

    init(
        icons: @escaping (String, CGFloat) -> AnyView?, actions: @escaping (SurfaceActionEvent) -> Void,
        media: @escaping (String) -> URLRequest?, mediaOptions: MediaOptions?
    ) {
        self.icons = icons
        self.actions = actions
        self.media = media
        self.mediaOptions = mediaOptions
    }

    func icon(_ name: String, size: CGFloat) -> AnyView? { icons(name, size) }
    func onAction(_ event: SurfaceActionEvent) { actions(event) }
    func mediaRequest(_ src: String) -> URLRequest? { media(src) }
}
