import SwiftUI

// The ONE bottom-sheet shell (EXP-687) — the iOS twin of Android's
// ui/components/GlassSheet.kt. Every `.sheet` in the app roots in
// `GlassSheetChrome`, so a sheet cannot drift: system drag indicator, opaque
// `glass.backgroundBottom` (#18181B), 24pt top radius, a left-aligned title,
// and — when there is a primary action — ONE full-width `GlassSubmitButton`
// pinned to the bottom. There is no ✕ and no Cancel anywhere: a swipe down
// dismisses, on both phones.
//
// Moved here from Exponential/UI/Issue/Sheets/GlassSheetChrome.swift by
// EXP-603, which retired the last stock `PickerSheet` call sites: a sheet is
// now the app's ONE answer to "pick one of these", so it belongs in ExpUI next
// to the glass controls (EXP-604) rather than under the issue feature folder.
//
// Absent twins, deliberately: Android's `GlassSheet` takes an `onDismiss`
// because a Compose bottom sheet is state-driven; here the caller's
// `.sheet(...)` owns presentation and the shell only paints.

/// How tall a sheet opens. `.fitted` measures its content and sizes to exactly
/// that (capped at `GlassSheetTokens.fittedMaxFraction` of the screen, inner
/// scroll past it); `.full` opens at `.large` and lets the caller's own
/// Form/List scroll.
public enum GlassSheetHeight {
    case fitted
    case full
}

/// The cross-platform sheet constants, pinned by `GlassSheetTokenTests` and
/// mirrored by Android's `GlassSheetDefaults` (`GlassSheetDefaultsTest.kt`).
public enum GlassSheetTokens {
    /// 24pt top corners — the `xl3` rung, matching web's `rounded-t-3xl`.
    public static let cornerRadius: CGFloat = 24
    /// A fitted sheet never claims more than 85 % of the screen.
    public static let fittedMaxFraction: CGFloat = 0.85
    /// Clears the system drag indicator, which paints in the top ~14pt.
    public static let headerTopPadding: CGFloat = 22
    public static let headerBottomPadding: CGFloat = 10
    public static let headerHPadding: CGFloat = 20
    public static let actionHPadding: CGFloat = 16
    public static let actionVPadding: CGFloat = 10
    /// Opaque #18181B — no blur. A sheet is a surface, not a scrim.
    public static var background: Color { DesignTokens.Glass.backgroundBottom }
}

/// The sheet shell: optional title header (+ a trailing slot for "Clear all" /
/// "+12 −4"), an optional pinned header (a search field that must not scroll
/// away), the caller's content, and an optional bottom-pinned primary action.
public struct GlassSheetChrome<Header: View, Pinned: View, Content: View, Action: View>: View {
    let title: String?
    /// #EXP-2998: the glyph before a title that is a thing's own name (a
    /// device's); such a title stays one line.
    let titleIcon: String?
    var height: GlassSheetHeight = .fitted
    @ViewBuilder let headerTrailing: () -> Header
    @ViewBuilder let pinnedHeader: () -> Pinned
    @ViewBuilder let content: () -> Content
    @ViewBuilder let primaryAction: () -> Action
    /// N-12: a full-width hairline above the pinned action slot (THE Dock
    /// sheet's footer, web `border-t`).
    var actionDivider = false
    /// N-12: whether the action slot draws at all. Unset = the slot's TYPE
    /// decides (`EmptyView` = none); a wrapper passing its own generic
    /// footer through modifiers states it, so a footer-less sheet never
    /// draws an empty strip and its divider.
    var actionVisible: Bool? = nil
    /// The sheet's ground: `GlassSheetTokens.background`, or (N-12, THE Dock
    /// sheet: ONE gray ×4) the card composite.
    var background: Color = GlassSheetTokens.background

    // The pieces of a fitted sheet's natural height. Each slot measures itself
    // AFTER its padding, so the sum is the detent.
    @State private var headerHeight: CGFloat = 0
    @State private var pinnedHeight: CGFloat = 0
    @State private var contentHeight: CGFloat = 0
    @State private var actionHeight: CGFloat = 0
    // The sheet's bottom safe-area inset (home indicator) — part of a
    // `.height` detent, so it must be added to the measured content. Values
    // from a raised keyboard are ignored (they'd inflate the detent).
    @State private var bottomInset: CGFloat = 0

    public init(
        title: String? = nil,
        titleIcon: String? = nil,
        height: GlassSheetHeight = .fitted,
        @ViewBuilder headerTrailing: @escaping () -> Header,
        @ViewBuilder pinnedHeader: @escaping () -> Pinned,
        @ViewBuilder content: @escaping () -> Content,
        @ViewBuilder primaryAction: @escaping () -> Action,
        actionDivider: Bool = false,
        actionVisible: Bool? = nil,
        background: Color = GlassSheetTokens.background
    ) {
        self.background = background
        self.actionVisible = actionVisible
        self.title = title
        self.titleIcon = titleIcon
        self.height = height
        self.headerTrailing = headerTrailing
        self.pinnedHeader = pinnedHeader
        self.content = content
        self.primaryAction = primaryAction
        self.actionDivider = actionDivider
    }

    private var hasAction: Bool { actionVisible ?? (Action.self != EmptyView.self) }

    private var resolvedDetents: Set<PresentationDetent> {
        guard height == .fitted else { return [.large] }
        guard contentHeight > 0 else { return [.medium] }
        let natural = headerHeight + pinnedHeight + contentHeight + actionHeight + bottomInset
        let cap = UIScreen.main.bounds.height * GlassSheetTokens.fittedMaxFraction
        return [.height(min(natural, cap))]
    }

    public var body: some View {
        VStack(spacing: 0) {
            if let title {
                HStack(spacing: 12) {
                    HStack(spacing: 10) {
                        if let titleIcon {
                            AppIcon(titleIcon, size: 20)
                                .foregroundStyle(.white)
                                .accessibilityHidden(true)
                        }
                        Text(title)
                            .font(.expHeadline)
                            .foregroundStyle(.white)
                            .lineLimit(titleIcon == nil ? nil : 1)
                    }
                    Spacer(minLength: 0)
                    headerTrailing()
                }
                .padding(.horizontal, GlassSheetTokens.headerHPadding)
                .padding(.top, GlassSheetTokens.headerTopPadding)
                .padding(.bottom, GlassSheetTokens.headerBottomPadding)
                .measuredHeight { headerHeight = $0 }
            }

            pinnedHeader()
                .measuredHeight { pinnedHeight = $0 }

            switch height {
            case .fitted:
                ScrollView {
                    content()
                        .measuredHeight { contentHeight = $0 }
                }
                .scrollDismissesKeyboard(.interactively)
            case .full:
                content()
                    .frame(maxHeight: .infinity)
            }

            if hasAction {
                primaryAction()
                    .padding(.horizontal, GlassSheetTokens.actionHPadding)
                    .padding(.vertical, GlassSheetTokens.actionVPadding)
                    // Opaque: the action is a floor, not a translucent strip
                    // over the last scrolled row. A `.height` detent excludes
                    // safe-area insets, so this is a VStack slot rather than a
                    // `safeAreaInset`.
                    .background(background)
                    .overlay(alignment: .top) {
                        if actionDivider { GlassSheetDivider() }
                    }
                    .measuredHeight { actionHeight = $0 }
            }
        }
        .frame(maxHeight: .infinity, alignment: .top)
        // EXP-1676: THE overlay scrim ×4 behind the sheet: dimmed AND blurred.
        .background(SheetBackdropInstaller().allowsHitTesting(false))
        // N-6: the host rule — a picker inside this sheet opens INLINE in
        // the sheet's flow, never as a second sheet (`PickerPresentationKey`).
        .environment(\.pickerPresentation, .inline)
        .onGeometryChange(for: CGFloat.self, of: { $0.safeAreaInsets.bottom }) { inset in
            if inset < 60 { bottomInset = inset }
        }
        .presentationDetents(resolvedDetents)
        .presentationBackground(background)
        .presentationCornerRadius(GlassSheetTokens.cornerRadius)
        .presentationDragIndicator(.visible)
        .presentationContentInteraction(.scrolls)
    }
}

/// The sheet's full-width card hairline (THE Dock sheet's footer edge).
public struct GlassSheetDivider: View {
    public init() {}

    public var body: some View {
        Rectangle()
            .fill(DesignTokens.Glass.strokeCard)
            .frame(height: 1)
    }
}

extension View {
    /// Report this view's laid-out height once it changes — the fitted sheet's
    /// measurement, factored out so every slot measures identically.
    fileprivate func measuredHeight(_ onChange: @escaping (CGFloat) -> Void) -> some View {
        onGeometryChange(for: CGFloat.self, of: { $0.size.height }, action: onChange)
    }
}

// MARK: - Convenience inits

extension GlassSheetChrome where Header == EmptyView, Pinned == EmptyView, Action == EmptyView {
    public init(
        title: String? = nil,
        titleIcon: String? = nil,
        height: GlassSheetHeight = .fitted,
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.init(
            title: title,
            titleIcon: titleIcon,
            height: height,
            headerTrailing: { EmptyView() },
            pinnedHeader: { EmptyView() },
            content: content,
            primaryAction: { EmptyView() }
        )
    }
}

extension GlassSheetChrome where Header == EmptyView, Pinned == EmptyView {
    public init(
        title: String? = nil,
        height: GlassSheetHeight = .fitted,
        @ViewBuilder content: @escaping () -> Content,
        @ViewBuilder primaryAction: @escaping () -> Action
    ) {
        self.init(
            title: title,
            height: height,
            headerTrailing: { EmptyView() },
            pinnedHeader: { EmptyView() },
            content: content,
            primaryAction: primaryAction
        )
    }
}

extension GlassSheetChrome where Header == EmptyView, Action == EmptyView {
    public init(
        title: String? = nil,
        height: GlassSheetHeight = .fitted,
        @ViewBuilder pinnedHeader: @escaping () -> Pinned,
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.init(
            title: title,
            height: height,
            headerTrailing: { EmptyView() },
            pinnedHeader: pinnedHeader,
            content: content,
            primaryAction: { EmptyView() }
        )
    }
}

extension GlassSheetChrome where Header == EmptyView {
    public init(
        title: String? = nil,
        height: GlassSheetHeight = .fitted,
        @ViewBuilder pinnedHeader: @escaping () -> Pinned,
        @ViewBuilder content: @escaping () -> Content,
        @ViewBuilder primaryAction: @escaping () -> Action
    ) {
        self.init(
            title: title,
            height: height,
            headerTrailing: { EmptyView() },
            pinnedHeader: pinnedHeader,
            content: content,
            primaryAction: primaryAction
        )
    }
}

extension GlassSheetChrome where Pinned == EmptyView, Action == EmptyView {
    public init(
        title: String? = nil,
        height: GlassSheetHeight = .fitted,
        @ViewBuilder headerTrailing: @escaping () -> Header,
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.init(
            title: title,
            height: height,
            headerTrailing: headerTrailing,
            pinnedHeader: { EmptyView() },
            content: content,
            primaryAction: { EmptyView() }
        )
    }
}

extension GlassSheetChrome where Pinned == EmptyView {
    public init(
        title: String? = nil,
        height: GlassSheetHeight = .fitted,
        @ViewBuilder headerTrailing: @escaping () -> Header,
        @ViewBuilder content: @escaping () -> Content,
        @ViewBuilder primaryAction: @escaping () -> Action
    ) {
        self.init(
            title: title,
            height: height,
            headerTrailing: headerTrailing,
            pinnedHeader: { EmptyView() },
            content: content,
            primaryAction: primaryAction
        )
    }
}
