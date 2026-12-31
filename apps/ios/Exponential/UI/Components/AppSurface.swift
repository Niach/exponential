import ExponentialUI
import ExpUI
import SwiftUI

/// #EXP-2976: the mode a genUI surface of the app starts in.
extension Mode {
    @MainActor static var app: Mode { AppearanceStore.shared.isLight ? .light : .dark }

    init(_ scheme: ColorScheme) { self = scheme == .light ? .light : .dark }
}

/// A genUI surface that is part of the app: it follows a light/dark switch
/// while it shows (and stays dark where its subtree does).
struct AppSurface: View {
    let model: SurfaceModel
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ExponentialSurface(model: model)
            .onChange(of: scheme, initial: true) { _, scheme in
                if model.mode != Mode(scheme) { model.setMode(Mode(scheme)) }
            }
    }
}

/// The same for the surfaces a host's transport feeds.
struct AppHostSurface: View {
    let host: ExponentialHost
    let surfaceId: String
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HostSurface(host: host, surfaceId: surfaceId)
            .onChange(of: scheme, initial: true) { _, scheme in
                if host.mode != Mode(scheme) { host.setMode(Mode(scheme)) }
            }
    }
}
