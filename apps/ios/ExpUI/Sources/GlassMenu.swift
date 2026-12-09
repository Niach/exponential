import SwiftUI

// The one glass menu treatment (EXP-603) — the iOS twin of Android's
// ui/components/GlassMenu.kt (`GlassMenuDefaults`, pinned by
// GlassMenuDefaultsTest). Android could restyle material3's `DropdownMenu`
// through parameters; SwiftUI's `Menu` renders a UIKit `UIMenu` that takes no
// styling at all, so the anchored popup itself is hand-rolled here. Geometry
// and colors are byte-matched to Android's: 12pt radius, 1pt white-.10
// hairline, 48pt rows with 12pt horizontal padding, white-.9 labels, white-.7
// icons, white-.06 dividers, and the fill composited as white .06 over
// `DesignTokens.Palette.card` (#171717) — the opaque #252525 Android spells as
// `GlassTokens.OpaqueCardFill`. Never hard-code that hex: a token change has to
// move both platforms at once.
//
// No shadow and no material blur, deliberately: separation comes from the
// opaque fill plus a hairline everywhere else in this app, and a menu floating
// over arbitrary content lets a low-alpha/blurred fill bleed through.
//
// Absent twins, deliberately:
//   - `PopupProperties` / `offset`: positioning here is automatic (trailing
//     edge of the anchor, flipping above when it would not fit below), so
//     there is nothing for a call site to tune.
//   - MarkdownToolbar's `UIMenu`s stay system: they hang off a UIKit keyboard
//     accessory view, which has no SwiftUI presentation host to anchor to.
//   - Long-press menus are NOT system any more: every `.contextMenu` is gone,
//     a press-and-hold floats this same popup from the row through
//     `glassLongPressMenu` (GlassLongPressMenu.swift; a stack member's "Merge
//     through here", the issue relation rows, …).

// MARK: - Tokens

public enum GlassMenuTokens {
    /// 12pt — the CARD rung of the glass ladder, Android's `SectionRadius`.
    public static let radius: CGFloat = 12
    public static let hairline: CGFloat = GlassTokens.hairline
    /// White .10 — the card stroke.
    public static let strokeOpacity: Double = 0.10
    /// Android/material pins menu rows at 48dp; already past the 44pt target.
    public static let itemMinHeight: CGFloat = 48
    public static let itemHPadding: CGFloat = 12
    public static let textOpacity: Double = 0.9
    /// The same white .06 hairline every other divider in the app uses.
    /// No menu draws one since EXP-687 (a destructive item is red, never
    /// fenced off), but the rung stays: it is the app's divider value.
    public static let dividerOpacity: Double = 0.06
    /// 44pt — the minimum tap target around a menu's trigger glyph, the
    /// cross-platform constant EXP-687 pins on both phones. No trigger is
    /// LAID OUT at this size (EXP-698 r4 shrank the toolbar ink to a bare 32pt
    /// glyph so the system's own toolbar glass wraps it); it is the target the
    /// `triggerHitInset` below grows every trigger's hit shape out to.
    public static let triggerHitSize: CGFloat = 44
    /// Added around every trigger's hit shape (not its frame): as a padding on
    /// a `GlassMenu` label, as a negative `contentShape` inset on the 32pt
    /// toolbar glyphs. Either way the ink stays small and the target is 44pt.
    public static let triggerHitInset: CGFloat = 12
    public static let minWidth: CGFloat = 180
    public static let maxWidth: CGFloat = 280
    /// White .06 over the opaque card fill == #252525 (EXP-357 parity).
    public static let tintOpacity: Double = 0.06
    /// EXP-892 — the ACTIVE row's fill: the autocomplete menu's keyboard
    /// selection and the issue pickers' highlighted row, one rung brighter than
    /// the surface tint so the top row reads as selected while typing.
    public static let activeFillOpacity: Double = 0.10
    /// The active row's inset fill radius (its surface is already clipped).
    public static let activeFillRadius: CGFloat = 8
    /// Gap between the anchor and the menu, and the minimum screen margin.
    public static let anchorGap: CGFloat = 8
    public static let screenMargin: CGFloat = 12
}

// MARK: - Surface

/// The menu container chrome on its own — for popups that must hand-roll their
/// own positioning (the markdown editor's `@`/`#` autocomplete tracks the caret
/// rect above/below the IME). Same fill, stroke and radius, so the two menu
/// families cannot drift apart.
public struct GlassMenuSurface<Content: View>: View {
    @ViewBuilder let content: () -> Content

    public init(@ViewBuilder content: @escaping () -> Content) {
        self.content = content
    }

    public var body: some View {
        content()
            .background(Color.white.opacity(GlassMenuTokens.tintOpacity))
            .background(DesignTokens.Palette.card)
            .clipShape(RoundedRectangle(cornerRadius: GlassMenuTokens.radius))
            .overlay(
                RoundedRectangle(cornerRadius: GlassMenuTokens.radius)
                    .stroke(
                        Color.white.opacity(GlassMenuTokens.strokeOpacity),
                        lineWidth: GlassMenuTokens.hairline
                    )
            )
    }
}

// MARK: - Rows

/// The styled content of a menu row — for the rare host that is not a `Button`.
/// Everything else uses `GlassMenuItem`.
public struct GlassMenuItemLabel: View {
    let title: String
    var icon: String? = nil
    /// EXP-862: a BRAND mark instead of a registry glyph — the agent picker's
    /// rows wear the same mark their trigger does. Hand-maintained assets are
    /// images, not concepts, so they cannot ride `icon`; when both are given
    /// the image wins (the caller asked for a mark).
    var image: Image? = nil
    var destructive: Bool = false
    var enabled: Bool = true
    /// #EXP-1611: the glyph's TONE (a check's red / green), over the muted
    /// default; a disabled row stays muted.
    var iconTint: Color? = nil
    /// #EXP-1611: THE spinner in the glyph's slot (a running check).
    var spinner: Bool = false
    /// The value column (a submenu's summary, a check's duration).
    var value: String? = nil
    /// A submenu row: the chevron after the value.
    var chevron: Bool = false

    public init(
        _ title: String,
        icon: String? = nil,
        image: Image? = nil,
        destructive: Bool = false,
        enabled: Bool = true,
        iconTint: Color? = nil,
        spinner: Bool = false,
        value: String? = nil,
        chevron: Bool = false
    ) {
        self.title = title
        self.icon = icon
        self.image = image
        self.destructive = destructive
        self.enabled = enabled
        self.iconTint = iconTint
        self.spinner = spinner
        self.value = value
        self.chevron = chevron
    }

    /// #EXP-2425: a disabled row (a check without logs) reads at the muted
    /// text level (`TextOpacity.tertiary`, AA on the sheet), never quaternary.
    private var titleColor: Color {
        guard enabled else { return .white.opacity(TextOpacity.tertiary) }
        return destructive ? DesignTokens.Palette.destructive : .white.opacity(GlassMenuTokens.textOpacity)
    }

    private var iconColor: Color {
        // A disabled row keeps its tone, dimmed (a red check without logs).
        if let iconTint { return enabled ? iconTint : iconTint.opacity(0.5) }
        guard enabled else { return .white.opacity(TextOpacity.tertiary) }
        return destructive ? DesignTokens.Palette.destructive : .white.opacity(TextOpacity.secondary)
    }

    public var body: some View {
        HStack(spacing: DesignTokens.Menu.Touch.itemGap) {
            if spinner {
                InlineSpinner(size: 16)
                    .frame(width: 16, height: 16)
            } else if let image {
                image
                    .resizable()
                    .scaledToFit()
                    .frame(width: 16, height: 16)
                    .foregroundStyle(iconColor)
            } else if let icon {
                AppIcon(icon, size: 16)
                    .foregroundStyle(iconColor)
            }
            // The tokens' small type (14pt, web `text-sm`, Android labelLarge),
            // not `.subheadline` (15pt).
            Text(title)
                .font(.exp(size: DesignTokens.Typography.Size.sm))
                .foregroundStyle(titleColor)
                .lineLimit(1)
            Spacer(minLength: 0)
            if let value, !value.isEmpty {
                Text(value)
                    .font(.exp(size: DesignTokens.Typography.Size.sm))
                    .monospacedDigit()
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .lineLimit(1)
            }
            if chevron {
                AppIcon(AppIcons.uiChevronRight, size: 12)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            }
        }
        .padding(.horizontal, GlassMenuTokens.itemHPadding)
        .frame(maxWidth: .infinity, minHeight: GlassMenuTokens.itemMinHeight, alignment: .leading)
        .contentShape(Rectangle())
    }
}

/// One row of a `GlassMenu`. Runs `action` and then closes the enclosing menu —
/// the system `Menu` did that for free, so call sites keep reading as a list of
/// actions rather than a list of actions plus dismissals.
public struct GlassMenuItem: View {
    let title: String
    var icon: String? = nil
    /// EXP-862: the brand-mark slot (see `GlassMenuItemLabel`).
    var image: Image? = nil
    var destructive: Bool = false
    var enabled: Bool = true
    /// #EXP-2628: the current value at the trailing edge (an item that opens
    /// a Select: Status, Priority, Estimate).
    var value: String? = nil
    let action: () -> Void

    @Environment(\.glassMenuDismiss) private var dismissMenu

    public init(
        _ title: String,
        icon: String? = nil,
        image: Image? = nil,
        destructive: Bool = false,
        enabled: Bool = true,
        value: String? = nil,
        action: @escaping () -> Void
    ) {
        self.title = title
        self.icon = icon
        self.image = image
        self.destructive = destructive
        self.enabled = enabled
        self.value = value
        self.action = action
    }

    public var body: some View {
        Button {
            dismissMenu()
            action()
        } label: {
            GlassMenuItemLabel(
                title, icon: icon, image: image, destructive: destructive, enabled: enabled, value: value
            )
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
    }
}

// MARK: - Agent picker (EXP-862)

/// The ONE agent picker (EXP-862, ×4: web `components/agent-picker.tsx`,
/// desktop `coding_selects::agent_picker`, Android `AgentPickerPill`): an
/// ICON-ONLY trigger — the picked agent's brand mark plus a chevron — over a
/// menu whose rows carry that same mark beside the agent's name. The text
/// "Claude Code" / "Codex" appears in the menu and in the accessibility label,
/// never on the trigger: a row of pills that each spell out their agent buries
/// the option that matters.
///
/// Marks and labels are resolved by the CALLER (`AgentBrandMark` lives in the
/// app target, `LaunchVocabulary` in ExpCore), so an id with no asset falls
/// back exactly as it does everywhere else.
public struct AgentPickerMenu: View {
    let agents: [String]
    let selection: String
    let label: (String) -> String
    let mark: (String) -> Image?
    let onSelect: (String) -> Void

    public init(
        agents: [String],
        selection: String,
        label: @escaping (String) -> String,
        mark: @escaping (String) -> Image?,
        onSelect: @escaping (String) -> Void
    ) {
        self.agents = agents
        self.selection = selection
        self.label = label
        self.mark = mark
        self.onSelect = onSelect
    }

    public var body: some View {
        GlassMenu {
            ForEach(agents, id: \.self) { agent in
                GlassMenuItem(label(agent), image: mark(agent)) {
                    onSelect(agent)
                }
            }
        } label: {
            AgentPickerTriggerLabel(mark: mark(selection))
        }
        .accessibilityLabel(label(selection))
    }
}

/// The picker's trigger content — also what a LONE agent renders (no menu to
/// open), so the two read identically.
public struct AgentPickerTriggerLabel: View {
    let mark: Image?

    public init(mark: Image?) {
        self.mark = mark
    }

    public var body: some View {
        HStack(spacing: 4) {
            if let mark {
                mark
                    .resizable()
                    .scaledToFit()
                    .frame(width: 14, height: 14)
            }
            AppIcon(AppIcons.uiChevronDown, size: 10)
                .foregroundStyle(.white.opacity(TextOpacity.tertiary))
        }
        .padding(.horizontal, 8)
        .frame(height: 28)
        .background(GlassTokens.fillRow, in: Capsule())
        .overlay(Capsule().stroke(GlassTokens.strokeCard, lineWidth: GlassTokens.hairline))
        .contentShape(Capsule())
    }
}

// MARK: - Dismissal environment

/// Reference box around the dismissal closure. A bare `() -> Void` cannot be an
/// `EnvironmentKey.defaultValue` under strict concurrency (a non-Sendable
/// static), and the closure it carries captures view state that is main-actor
/// bound by construction — the same shape SwiftUI's own `DismissAction` has.
public final class GlassMenuDismissAction: @unchecked Sendable {
    private let handler: () -> Void

    init(_ handler: @escaping () -> Void) {
        self.handler = handler
    }

    public func callAsFunction() {
        handler()
    }
}

private struct GlassMenuDismissKey: EnvironmentKey {
    static let defaultValue = GlassMenuDismissAction {}
}

extension EnvironmentValues {
    /// Closes the enclosing `GlassMenu`. Read by `GlassMenuItem`; a call site
    /// with a hand-rolled row can read it too.
    /// A-16: public so a row that is not a `GlassMenuItem` (the Devices
    /// page's attention card, whose actions are pills) closes the menu too.
    public internal(set) var glassMenuDismiss: GlassMenuDismissAction {
        get { self[GlassMenuDismissKey.self] }
        set { self[GlassMenuDismissKey.self] = newValue }
    }
}

// MARK: - Menu

/// Drop-in for `Menu(content:label:)` in the glass idiom: the label is a plain
/// button, and tapping it floats `content` from the label's trailing edge.
///
/// The popup rides a `.fullScreenCover` with a clear presentation background —
/// the only SwiftUI surface that reliably paints over a navigation bar and the
/// keyboard from INSIDE a scroller. (A menu triggered from a toolbar item takes
/// `GlassMenuPresentation.inline` instead — see there.) Both the present and
/// the dismiss run inside a transaction with
/// `disablesAnimations`, so the system's full-screen slide never shows; the
/// menu supplies its own fade + scale from the anchor corner instead.
public struct GlassMenu<Label: View, Content: View>: View {
    @ViewBuilder let content: () -> Content
    let label: Label

    @State private var anchor: CGRect = .zero
    @State private var isPresented = false

    public init(@ViewBuilder content: @escaping () -> Content, @ViewBuilder label: () -> Label) {
        self.content = content
        self.label = label()
    }

    public var body: some View {
        Button {
            present()
        } label: {
            // EXP-687: a `…` glyph is 16–20pt of ink; the TRIGGER is 44pt on
            // every client, so the taps that used to miss it cannot.
            // Grow the hit test, not the layout: a row menu's `…` keeps its
            // 30–32pt footprint (and its place in the row) while the tappable
            // region becomes 44pt for a bare glyph.
            label
                .padding(GlassMenuTokens.triggerHitInset)
                .contentShape(Rectangle())
                .padding(-GlassMenuTokens.triggerHitInset)
        }
        .buttonStyle(.plain)
        .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { frame in
            anchor = frame
        }
        .glassMenuOverlay(isPresented: $isPresented, anchor: anchor, content: content)
    }

    private func present() {
        var transaction = Transaction()
        transaction.disablesAnimations = true
        withTransaction(transaction) { isPresented = true }
    }
}

/// Where a `GlassMenu` popup is hosted.
public enum GlassMenuPresentation {
    /// A `.fullScreenCover` — the only surface that paints over a keyboard and
    /// a tab bar, so row menus living inside scrollers use it.
    case cover
    /// An in-view overlay on the screen's root. The ONE answer for a menu
    /// triggered from a toolbar item (EXP-687): a presentation launched from
    /// inside a UIKit bar item ignored the transaction (slide-in), carried a
    /// stale anchor (menu landed off the button) and sometimes had no host to
    /// present from at all (dead tap). An overlay has none of those failure
    /// modes. Trade-off: its outside-tap catcher cannot cover the nav bar.
    case inline
}

public extension View {
    /// The `GlassMenu` popup as a standalone modifier, for hosts that cannot
    /// own the trigger — a toolbar item whose presentation has to hang off the
    /// screen content instead. The caller captures the trigger's global frame
    /// (`GlassMenuBarButton` does it) and flips `isPresented` inside a
    /// `disablesAnimations` transaction.
    func glassMenuOverlay<Content: View>(
        isPresented: Binding<Bool>,
        anchor: CGRect,
        presentation: GlassMenuPresentation = .cover,
        @ViewBuilder content: @escaping () -> Content
    ) -> some View {
        modifier(
            GlassMenuOverlay(
                isPresented: isPresented,
                anchor: anchor,
                presentation: presentation,
                menuContent: content
            )
        )
    }
}

/// The toolbar trigger for a toolbar-hosted `GlassMenu` (EXP-687): it captures
/// its own global frame into `anchor` and flips `isPresented` animation-free.
/// The popup itself is a `.glassMenuOverlay(…, presentation: .inline)` on the
/// screen's root.
///
/// EXP-698 r4: the ink is the BARE glyph in a 32pt frame — no drawn circle. A
/// toolbar item on iOS 26 already sits in the system's own Liquid Glass capsule,
/// so our chrome on top read as two concentric rings ("double round"). Every
/// toolbar-hosted control in the app is bare content for that reason (the board
/// header's search/filter glyphs are the reference); the drawn `CircleIconLabel`
/// chrome stays where WE own the surface — list rows, section headers.
public struct GlassMenuBarButton: View {
    let icon: String
    let accessibilityLabel: String
    @Binding var anchor: CGRect
    @Binding var isPresented: Bool

    public init(
        icon: String,
        accessibilityLabel: String,
        anchor: Binding<CGRect>,
        isPresented: Binding<Bool>
    ) {
        self.icon = icon
        self.accessibilityLabel = accessibilityLabel
        self._anchor = anchor
        self._isPresented = isPresented
    }

    public var body: some View {
        Button {
            var transaction = Transaction()
            transaction.disablesAnimations = true
            withTransaction(transaction) { isPresented.toggle() }
        } label: {
            AppIcon(icon, size: AppIcon.Size.medium, weight: .medium)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .frame(width: GlassTokens.controlSize, height: GlassTokens.controlSize)
                // 32pt of ink, a 44pt target: the `…` used to drop taps that
                // landed beside the glyph (EXP-687), and a bare glyph is
                // smaller than the circle that used to catch them.
                .contentShape(Circle().inset(by: -GlassMenuTokens.triggerHitInset))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(accessibilityLabel)
        .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { frame in
            anchor = frame
        }
    }
}

private struct GlassMenuOverlay<MenuContent: View>: ViewModifier {
    @Binding var isPresented: Bool
    let anchor: CGRect
    let presentation: GlassMenuPresentation
    @ViewBuilder let menuContent: () -> MenuContent

    /// Every write to the presentation flag — ours and the system's — is
    /// animation-free, so the cover never slides in or out.
    private var coverBinding: Binding<Bool> {
        Binding(
            get: { isPresented },
            set: { newValue in
                var transaction = Transaction()
                transaction.disablesAnimations = true
                withTransaction(transaction) { isPresented = newValue }
            }
        )
    }

    func body(content: Content) -> some View {
        switch presentation {
        case .cover:
            content
                .fullScreenCover(isPresented: coverBinding) {
                    GlassMenuPopup(anchor: anchor, dismiss: { coverBinding.wrappedValue = false }) {
                        menuContent()
                    }
                    .presentationBackground(.clear)
                }
        case .inline:
            content
                .overlay {
                    if isPresented {
                        GlassMenuPopup(anchor: anchor, dismiss: { coverBinding.wrappedValue = false }) {
                            menuContent()
                        }
                    }
                }
        }
    }
}

/// The popup: a screen-filling outside-tap catcher plus the menu surface,
/// positioned from the trigger's GLOBAL frame. It measures its own place in
/// the window, so a host never converts coordinates for it.
private struct GlassMenuPopup<Content: View>: View {
    /// The trigger's frame in `.global` coordinates.
    let anchor: CGRect
    let dismiss: () -> Void
    @ViewBuilder let content: () -> Content

    @Environment(\.motion) private var motion
    @State private var menuSize: CGSize = .zero
    @State private var appeared = false
    /// EXP-1243: an outside tap fades the menu out (opacity only, the faster
    /// `accelerate` exit) before the cover goes.
    @State private var closing = false

    /// EXP-1243 exit: opacity only, `accelerate` at the fast duration; an
    /// item's own tap still closes at once (its action may present next).
    private func fadeOut() {
        guard !closing else { return }
        guard let exit = motion.accelerate() else { return dismiss() }
        withAnimation(exit) { closing = true }
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(DesignTokens.Motion.Duration.fast))
            dismiss()
        }
    }

    var body: some View {
        // The outer reader is laid out INSIDE the host's safe area, so its top
        // edge is the first row a menu may occupy: the navigation bar's bottom
        // on a pushed screen, the status bar's on a cover. The inner reader
        // ignores it so the tap catcher still spans the whole window.
        GeometryReader { host in
            let hostTop = host.frame(in: .global).minY
            GeometryReader { proxy in
                let frame = proxy.frame(in: .global)
                let placement = GlassMenuPlacement(
                    anchor: anchor.offsetBy(dx: -frame.minX, dy: -frame.minY),
                    top: hostTop - frame.minY,
                    screen: proxy.size,
                    menuSize: menuSize
                )
                ZStack(alignment: .topLeading) {
                    // No scrim (Android parity) — just a tap-through-proof layer
                    // that closes the menu, exactly like a dropdown's outside tap.
                    Color.clear
                        .contentShape(Rectangle())
                        .onTapGesture { fadeOut() }

                    menu(placement)
                }
                .frame(width: proxy.size.width, height: proxy.size.height)
            }
            .ignoresSafeArea()
        }
    }

    @ViewBuilder
    private func menu(_ placement: GlassMenuPlacement) -> some View {
        let point = placement.origin
        GlassMenuSurface {
            VStack(spacing: 0) {
                content()
            }
            .frame(
                minWidth: GlassMenuTokens.minWidth,
                maxWidth: GlassMenuTokens.maxWidth,
                alignment: .leading
            )
            .fixedSize(horizontal: true, vertical: true)
        }
        .environment(\.glassMenuDismiss, GlassMenuDismissAction(dismiss))
        .onGeometryChange(for: CGSize.self, of: { $0.size }) { size in
            guard size.height > 0 else { return }
            if menuSize != size { menuSize = size }
            if !appeared {
                withAnimation(motion.decelerate()) { appeared = true }
            }
        }
        // Until the menu has measured itself its position is a guess, so the
        // first frame is drawn transparent rather than in the wrong place.
        // EXP-1243: enters from `popoverFrom` (never from 0) at its trigger's
        // corner, decelerating; Reduce Motion = the fade alone.
        .opacity(appeared && !closing ? 1 : 0)
        .scaleEffect(
            appeared || motion.reduceMotion ? 1 : DesignTokens.Motion.Scale.popoverFrom,
            anchor: placement.opensBelow ? .topTrailing : .bottomTrailing
        )
        .offset(x: point.x, y: point.y)
    }
}

/// Where a glass menu lands, as pure geometry (unit-tested in
/// GlassMenuPlacementTests): trailing-aligned to its anchor, below it unless
/// the measured menu would run off the bottom, and never above `top`.
///
/// `top` is the first row a menu may occupy — the host's safe-area edge. A
/// menu hanging off a toolbar item used to be placed 8pt under the item's
/// 32pt glyph, which on a bar taller than the glyph's capsule (the steering
/// screen's two-line title, EXP-744) put its head under the bar's material.
public struct GlassMenuPlacement: Equatable {
    /// The trigger's frame, in the popup's own coordinate space.
    public let anchor: CGRect
    /// The lowest y a menu may start at (inclusive of the anchor gap).
    public let top: CGFloat
    public let screen: CGSize
    public let menuSize: CGSize

    public init(anchor: CGRect, top: CGFloat, screen: CGSize, menuSize: CGSize) {
        self.anchor = anchor
        self.top = top
        self.screen = screen
        self.menuSize = menuSize
    }

    /// Below the anchor unless the measured menu would run off the bottom.
    public var opensBelow: Bool {
        let below = belowY + menuSize.height
        return below + GlassMenuTokens.screenMargin <= screen.height || anchor.minY < menuSize.height
    }

    /// The below-anchor top edge, pushed down to clear the host's top edge.
    private var belowY: CGFloat {
        max(anchor.maxY, top) + GlassMenuTokens.anchorGap
    }

    public var origin: CGPoint {
        let width = max(menuSize.width, GlassMenuTokens.minWidth)
        let maxX = max(GlassMenuTokens.screenMargin, screen.width - width - GlassMenuTokens.screenMargin)
        let x = min(max(GlassMenuTokens.screenMargin, anchor.maxX - width), maxX)
        let y: CGFloat
        if opensBelow {
            y = belowY
        } else {
            y = max(
                top + GlassMenuTokens.screenMargin,
                anchor.minY - GlassMenuTokens.anchorGap - menuSize.height
            )
        }
        return CGPoint(x: x, y: y)
    }
}
