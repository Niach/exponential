import SwiftUI
import UIKit
#if !SHARE_EXTENSION
import ExpCore
#endif

/// #EXP-2976 (`appearance.json`): the look this app draws in. The choice is the
/// device's (`Appearance.stored`); every window wears it as its interface
/// style (`appearanceWindow()`), so a pick, or iOS switching under System,
/// redraws whatever is on screen.
@MainActor
@Observable
public final class AppearanceStore {
    public static let shared = AppearanceStore()

    public private(set) var choice: Appearance
    /// The look on screen, for what does not resolve a colour by its trait
    /// (a genUI surface's mode).
    public private(set) var isLight: Bool

    /// What lies dark under the status bar in the light look: a scrim over the
    /// page, the picture viewer, a call.
    private var darkGrounds: Set<UUID> = []

    /// The status bar's ink: white, but dark ink on a light page.
    var statusBarStyle: UIStatusBarStyle { isLight && darkGrounds.isEmpty ? .darkContent : .lightContent }

    func darkGround(_ id: UUID, shown: Bool) {
        if shown { darkGrounds.insert(id) } else { darkGrounds.remove(id) }
    }

    private init() {
        let choice = Appearance.stored
        self.choice = choice
        // The screen's own style: iOS' look, whatever the windows wear.
        isLight = choice.isLight(systemDark: UIScreen.main.traitCollection.userInterfaceStyle != .light)
    }

    public func choose(_ picked: Appearance) {
        Appearance.stored = picked
        choice = picked
    }

    /// The windows' style; System leaves it to iOS.
    public var interfaceStyle: UIUserInterfaceStyle {
        switch choice {
        case .light: .light
        case .dark: .dark
        case .system: .unspecified
        }
    }

    fileprivate func drawn(light: Bool) {
        if isLight != light { isLight = light }
    }
}

extension View {
    /// On the root of every window the app owns: the window draws in the
    /// chosen look, from its first frame on. Not `preferredColorScheme`: that
    /// one does not hand the look back to iOS once it has set one.
    public func appearanceWindow() -> some View { modifier(AppearanceWindow()) }

    /// While this shows, what is under the status bar is dark in both looks.
    public func darkStatusBarGround(_ dark: Bool = true) -> some View { modifier(DarkStatusBarGround(dark: dark)) }
}

private struct AppearanceWindow: ViewModifier {
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        content
            .background(WindowStyle(style: AppearanceStore.shared.interfaceStyle).allowsHitTesting(false))
            .onChange(of: scheme, initial: true) { _, scheme in
                AppearanceStore.shared.drawn(light: scheme == .light)
            }
    }
}

private struct DarkStatusBarGround: ViewModifier {
    let dark: Bool
    @State private var id = UUID()

    func body(content: Content) -> some View {
        content
            .onAppear { AppearanceStore.shared.darkGround(id, shown: dark) }
            .onChange(of: dark) { _, dark in AppearanceStore.shared.darkGround(id, shown: dark) }
            .onDisappear { AppearanceStore.shared.darkGround(id, shown: false) }
    }
}

/// Puts `style` on the window it sits in, as soon as it is in one.
private struct WindowStyle: UIViewRepresentable {
    let style: UIUserInterfaceStyle

    func makeUIView(context: Context) -> Probe { Probe() }
    func updateUIView(_ probe: Probe, context: Context) { probe.style = style }

    final class Probe: UIView {
        var style: UIUserInterfaceStyle = .unspecified {
            didSet { apply() }
        }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            apply()
        }

        private func apply() {
            guard let window, window.overrideUserInterfaceStyle != style else { return }
            window.overrideUserInterfaceStyle = style
        }
    }
}
