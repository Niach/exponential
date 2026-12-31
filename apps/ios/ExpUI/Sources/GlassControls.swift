import SwiftUI
internal import ExponentialUIPrimitives

// Shared glass controls (EXP-604) — the iOS twins of Android's
// ui/components/CircleIconButton.kt and GlassTextField.kt, which were
// themselves 1:1 ports of the ad-hoc styling these extract.
// Geometry (paddings, icon sizes, radii, hairlines) is byte-matched across the
// platforms, and since EXP-698 so are the fills and strokes: both sides read
// `GlassTokens`, which is nothing but `DesignTokens` reads. Fonts approximate:
// Android labelMedium ≈ `.caption.weight(.medium)`, bodyLarge ≈
// `.body.weight(.medium)`.
//
// The pill vocabulary moved OUT of this file in EXP-698 round 2: the three
// types that used to live here (`GlassPillLabel`, `GlassPillButton`,
// `GlassChip`) collapsed into the one `GlassPill` in GlassPill.swift, and the
// three hand-rolled composer cards into `GlassComposer`.
//
// Absent twins, deliberately: sheets have no close control at all since
// EXP-687 (swipe down, both platforms), and the 52pt `.ultraThinMaterial`
// floating-bar circles are a different chrome class.

// MARK: - Submit

/// The styled content of the full-width submit button — for `Link` hosts
/// (UpdateRequiredView). Everything else uses `GlassSubmitButton`.
///
/// EXP-694 (S1, Android `GlassSubmitButton` parity): a LIVE submit is the solid
/// `primary` fill with `primaryForeground` content and no hairline — the dark
/// white-alpha glass it used to be read as disabled next to the real disabled
/// state. Disabled is unchanged (white .06 + hairline, tertiary label), and the
/// geometry (radius 10, 14pt v-padding) is untouched on both.
public struct GlassSubmitLabel<Icon: View>: View {
    let label: String
    var enabled: Bool = true
    /// EXP-1275 (D8 PENDING): what the button started is running — after
    /// 150 ms the icon slot becomes the spinner and the label the
    /// progressive word (`pendingWord`, else the label); geometry unchanged.
    var loading: Bool = false
    var pendingWord: String?
    /// EXP-1554: the form's own submit under its last field (web `Button`
    /// size default, `justify-end`): hugs its label, never full width.
    var compact: Bool = false
    /// EXP-1676: web's `Button size="sm"` (h-8, px-3): the text button's shape
    /// at the control rung, hugging its label too.
    var small: Bool = false
    /// Web's `variant="outline"`: the hairline over the page, foreground ink.
    var outline: Bool = false
    let icon: Icon

    public init(
        _ label: String,
        enabled: Bool = true,
        loading: Bool = false,
        pendingWord: String? = nil,
        compact: Bool = false,
        small: Bool = false,
        outline: Bool = false,
        @ViewBuilder icon: () -> Icon
    ) {
        self.label = label
        self.enabled = enabled
        self.loading = loading
        self.pendingWord = pendingWord
        self.compact = compact
        self.small = small
        self.outline = outline
        self.icon = icon()
    }

    public var body: some View {
        PendingLabel(
            label,
            pendingWord: pendingWord,
            pending: loading,
            spinnerColor: outline ? .ink : DesignTokens.Palette.primaryForeground
        ) {
            icon
        }
        .font(compact || small ? .expSubheadline.weight(.medium) : .expBody.weight(.medium))
        .foregroundStyle(outline ? Color.ink : DesignTokens.Palette.primaryForeground)
        .frame(maxWidth: compact || small ? nil : .infinity)
        .frame(height: small ? GlassPillTokens.heightMd : nil)
        .padding(.horizontal, small ? GlassPillTokens.horizontalPaddingMd : compact ? 14 : 0)
        .padding(.vertical, small ? 0 : compact ? 8 : 14)
        .background(outline ? DesignTokens.Glass.fillCard : DesignTokens.Palette.primary)
        .clipShape(RoundedRectangle(cornerRadius: GlassTokens.rowRadius))
        .overlay {
            if outline {
                RoundedRectangle(cornerRadius: GlassTokens.rowRadius)
                    .strokeBorder(GlassTokens.strokeCard, lineWidth: GlassTokens.hairline)
            }
        }
        // EXP-1676: disabled = web's `disabled:opacity-50`, the whole button:
        // one group, so the label never fades twice over the fill.
        .compositingGroup()
        .opacity(enabled ? 1 : GlassPillTokens.disabledPrimaryOpacity)
    }
}

extension GlassSubmitLabel where Icon == EmptyView {
    public init(
        _ label: String, enabled: Bool = true, loading: Bool = false, pendingWord: String? = nil, compact: Bool = false,
        small: Bool = false, outline: Bool = false
    ) {
        self.init(
            label, enabled: enabled, loading: loading, pendingWord: pendingWord, compact: compact, small: small,
            outline: outline
        ) { EmptyView() }
    }
}

public struct GlassSubmitButton: View {
    let label: String
    var enabled: Bool = true
    var loading: Bool = false
    /// The progressive word while `loading` ("Starting", "Saving" —
    /// `FeedbackStates.Pending`); nil keeps the label.
    var pendingWord: String?
    var compact: Bool = false
    var small: Bool = false
    /// Web's `variant="outline"` (GlassSubmitLabel `outline`): a secondary
    /// action beside the screen's one primary (#EXP-2429).
    var outline: Bool = false
    let action: () -> Void

    public init(
        _ label: String,
        enabled: Bool = true,
        loading: Bool = false,
        pendingWord: String? = nil,
        compact: Bool = false,
        small: Bool = false,
        outline: Bool = false,
        action: @escaping () -> Void
    ) {
        self.label = label
        self.enabled = enabled
        self.loading = loading
        self.pendingWord = pendingWord
        self.compact = compact
        self.small = small
        self.outline = outline
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            GlassSubmitLabel(
                label, enabled: enabled, loading: loading, pendingWord: pendingWord, compact: compact, small: small,
                outline: outline
            )
                .contentShape(Rectangle())
        }
        // EXP-1243: the face presses to 0.97.
        .buttonStyle(.pressScale)
        .disabled(!enabled || loading)
    }
}

// MARK: - Destructive

/// The pinned geometry of THE destructive button: the shared `xs` button
/// rung (web `Button variant="destructive" size="xs"`: h-6, px-1.5 beside a
/// glyph, gap-1, text-xs, a 12px glyph, rounded-md; Android
/// `SubmitSize.XSmall`). #EXP-2428: the corner is the button ladder's md
/// rung (10) like every other button, no longer a private 6.
public enum DestructiveButtonTokens {
    public static let height: CGFloat = DesignTokens.Size.controlSm
    public static let horizontalPadding: CGFloat = 6
    public static let spacing: CGFloat = DesignTokens.Spacing.xs
    public static let glyph: CGFloat = 12
    public static let radius: CGFloat = DesignTokens.Radius.md
    /// #EXP-2303: the 24pt face answers taps over 44pt (10 either side),
    /// without growing its look.
    public static let hitOutset: CGFloat = 10
    /// `bg-destructive dark:bg-destructive/60`.
    public static let fill = Color(
        dark: DesignTokens.Palette.destructive.opacity(0.6), light: DesignTokens.Palette.destructive
    )
}

/// EXP-1554: THE destructive action (Delete agent / app / team / account),
/// one recipe ×4: the filled `destructive` fill at 60 %, white label, a
/// leading `ui-delete` glyph, small, hugging its label. Never full-width,
/// never a red text row, never a tinted chip. The host places it (under the
/// form left-aligned, or trailing in a Danger zone row).
public struct DestructiveButton: View {
    let label: String
    var icon: String = AppIcons.uiDelete
    var enabled: Bool = true
    var loading: Bool = false
    let action: () -> Void

    public init(
        _ label: String,
        icon: String = AppIcons.uiDelete,
        enabled: Bool = true,
        loading: Bool = false,
        action: @escaping () -> Void
    ) {
        self.label = label
        self.icon = icon
        self.enabled = enabled
        self.loading = loading
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            HStack(spacing: DestructiveButtonTokens.spacing) {
                if loading {
                    InlineSpinner(size: InlineSpinner.compact, color: .white)
                        .frame(width: DestructiveButtonTokens.glyph, height: DestructiveButtonTokens.glyph)
                } else {
                    AppIcon(icon, size: DestructiveButtonTokens.glyph)
                }
                Text(label)
                    .lineLimit(1)
            }
            .font(.expCaption.weight(.medium))
            .foregroundStyle(Color.white)
            .padding(.horizontal, DestructiveButtonTokens.horizontalPadding)
            .frame(height: DestructiveButtonTokens.height)
            .background(
                DestructiveButtonTokens.fill,
                in: RoundedRectangle(cornerRadius: DestructiveButtonTokens.radius)
            )
            .contentShape(Rectangle().inset(by: -DestructiveButtonTokens.hitOutset))
            .opacity(enabled ? 1 : 0.5)
        }
        .buttonStyle(.pressScale)
        .disabled(!enabled || loading)
        .fixedSize()
    }
}

// MARK: - OAuth

/// The full-width provider button: dimmer fill, brighter hairline, pure white
/// content, required icon slot (`EmptyView` for OIDC providers with no mark).
public struct GlassOAuthButton<Icon: View>: View {
    let label: String
    let action: () -> Void
    let icon: Icon

    public init(_ label: String, action: @escaping () -> Void, @ViewBuilder icon: () -> Icon) {
        self.label = label
        self.action = action
        self.icon = icon()
    }

    public var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                icon
                Text(label)
            }
            .font(.expBody.weight(.medium))
            .foregroundStyle(.ink)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 14)
            .background(GlassTokens.fillCard)
            .clipShape(RoundedRectangle(cornerRadius: GlassTokens.rowRadius))
            .overlay(
                RoundedRectangle(cornerRadius: GlassTokens.rowRadius)
                    .stroke(GlassTokens.strokeStrong, lineWidth: GlassTokens.hairline)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

// MARK: - Toggle

private struct GlassToggleDimsLabelKey: EnvironmentKey {
    static let defaultValue = true
}

extension EnvironmentValues {
    /// Whether a disabled `GlassToggleStyle` dims its label (default) or only
    /// its track.
    public var glassToggleDimsLabel: Bool {
        get { self[GlassToggleDimsLabelKey.self] }
        set { self[GlassToggleDimsLabelKey.self] = newValue }
    }
}

/// A button that draws its label as is: no pressed or disabled alpha.
private struct UndimmedButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
    }
}

/// The ONE switch (EXP-643): Android `Switch` parity under the dark M3 scheme
/// — an on switch is a `primaryForeground` (near-black) thumb on a `primary`
/// (near-white) track. The system `.switch` style can only tint the TRACK and
/// always paints a white thumb, so tinting it `primary` gave white-on-white
/// with no contrast. Off is the glass fill + hairline with a white thumb (EXP-1554, web parity).
/// Geometry matches UISwitch (51×31, 27pt thumb). Applied app-wide from the
/// root (`.toggleStyle(.glass)`), so `Toggle` call sites stay stock; a hidden
/// label host adds `.fixedSize()` to keep the toggle from claiming row width.
public struct GlassToggleStyle: ToggleStyle {
    @Environment(\.isEnabled) private var isEnabled
    /// #EXP-2425: off where the label sets its own disabled text levels
    /// (`GlassToggleRow`), so a reason under a disabled switch stays AA.
    @Environment(\.glassToggleDimsLabel) private var dimsLabel
    @Environment(\.motion) private var motion

    /// `compact` = the eUI `Switch size=compact` (28×16, a 12pt thumb): the
    /// in-row switch a trigger row carries on every platform.
    let compact: Bool

    public init(compact: Bool = false) {
        self.compact = compact
    }

    public func makeBody(configuration: Configuration) -> some View {
        Button {
            withAnimation(motion.fast) {
                configuration.isOn.toggle()
            }
        } label: {
            HStack(spacing: 8) {
                configuration.label
                    .opacity(isEnabled || !dimsLabel ? 1 : 0.4)
                Spacer(minLength: 0)
                track(isOn: configuration.isOn)
                    .opacity(isEnabled ? 1 : 0.4)
            }
            .contentShape(Rectangle())
        }
        // #EXP-2425: `.plain` dims a disabled label on its own; this style
        // owns the disabled dimming (track always, label unless opted out).
        .buttonStyle(UndimmedButtonStyle())
        .accessibilityAddTraits(.isToggle)
        .accessibilityValue(configuration.isOn ? "On" : "Off")
    }

    /// SLOP-18 / VAPP-88: the track is the SDK's `DrawnSwitchStyle`; this
    /// style keeps only the interaction shell (whole-row tap, motion,
    /// disabled dimming, accessibility).
    private func track(isOn: Bool) -> some View {
        (compact ? Self.drawnCompact : Self.drawn).track(isOn: isOn)
    }

    /// The UISwitch geometry (51×31, 27pt thumb, 2pt inset) in the glass
    /// paint. No animation of its own: `makeBody` toggles inside
    /// `withAnimation(motion.fast)`, which a track animation would override.
    static var drawn: DrawnSwitchStyle { paint(trackWidth: 51, trackHeight: 31, thumbSize: 27) }

    /// The compact switch: the same paint at 28×16 with a 12pt thumb.
    static var drawnCompact: DrawnSwitchStyle { paint(trackWidth: 28, trackHeight: 16, thumbSize: 12) }

    private static func paint(trackWidth: CGFloat, trackHeight: CGFloat, thumbSize: CGFloat) -> DrawnSwitchStyle {
        DrawnSwitchStyle(
            trackWidth: trackWidth,
            trackHeight: trackHeight,
            thumbSize: thumbSize,
            trackOn: DesignTokens.Palette.primary,
            // Light: web's white thumb on the grey track.
            trackOff: Color(dark: GlassTokens.fillCard, light: DesignTokens.Palette.input),
            thumb: Color(dark: DesignTokens.Palette.foreground, light: DesignTokens.Palette.background),
            thumbOn: DesignTokens.Palette.primaryForeground,
            trackStroke: GlassTokens.strokeCard,
            trackStrokeOn: nil,
            trackStrokeWidth: GlassTokens.hairline,
            trackStrokeCentered: true,
            animation: nil
        )
    }
}

extension ToggleStyle where Self == GlassToggleStyle {
    public static var glass: GlassToggleStyle { GlassToggleStyle() }
}

// MARK: - Circle icon button

/// A drawn glass circle around a single glyph — the ONE chrome for a trailing
/// action on a surface WE paint: a list row, a section header, the Login page's
/// header (EXP-698). `controlMd` (32pt) with a 17pt glyph at 70 % white is the
/// default on both mobile clients (Android matches 17dp); web and desktop use a
/// 16px glyph in the same 32px circle. The explicit sizes that survive here are
/// the deliberately smaller in-row ones.
///
/// NOT for a `ToolbarItem` (EXP-698 r4): iOS 26 paints its own Liquid Glass
/// capsule behind every toolbar item, so a drawn circle on top reads as two
/// concentric rings. A toolbar button is BARE content — the glyph (or a plain
/// text `Button`) in a 32pt frame, no fill, no stroke.
public struct CircleIconButton: View {
    let icon: String
    let accessibilityLabel: String
    var size: CGFloat = GlassTokens.controlSize
    var glyphSize: CGFloat = AppIcon.Size.medium
    var tint: Color? = nil
    var enabled: Bool = true
    let action: () -> Void

    public init(
        _ icon: String,
        accessibilityLabel: String,
        size: CGFloat = GlassTokens.controlSize,
        glyphSize: CGFloat = AppIcon.Size.medium,
        tint: Color? = nil,
        enabled: Bool = true,
        action: @escaping () -> Void
    ) {
        self.icon = icon
        self.accessibilityLabel = accessibilityLabel
        self.size = size
        self.glyphSize = glyphSize
        self.tint = tint
        self.enabled = enabled
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            CircleIconLabel(
                icon,
                size: size,
                glyphSize: glyphSize,
                tint: tint,
                enabled: enabled
            )
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityLabel(accessibilityLabel)
    }
}

/// The styled content of a `CircleIconButton` — for the hosts that are not a
/// `Button` (a `GlassMenu` label, which owns its own tap handling). Everything
/// else uses `CircleIconButton`.
public struct CircleIconLabel: View {
    let icon: String
    var size: CGFloat = GlassTokens.controlSize
    var glyphSize: CGFloat = AppIcon.Size.medium
    var tint: Color? = nil
    var enabled: Bool = true

    public init(
        _ icon: String,
        size: CGFloat = GlassTokens.controlSize,
        glyphSize: CGFloat = AppIcon.Size.medium,
        tint: Color? = nil,
        enabled: Bool = true
    ) {
        self.icon = icon
        self.size = size
        self.glyphSize = glyphSize
        self.tint = tint
        self.enabled = enabled
    }

    public var body: some View {
        AppIcon(icon, size: glyphSize, weight: .medium)
            .foregroundStyle(
                tint ?? .ink(enabled ? TextOpacity.secondary : TextOpacity.quaternary)
            )
            .frame(width: size, height: size)
            .background(GlassTokens.fillCard, in: Circle())
            .overlay(
                Circle()
                    .stroke(GlassTokens.strokeCard, lineWidth: GlassTokens.hairline)
            )
            // The 32pt circle rides inside a 44pt hit area (Android's
            // minimumInteractiveComponentSize twin) without growing the layout.
            .contentShape(Circle().inset(by: min(0, (size - 44) / 2)))
    }
}

// MARK: - Ghost icon button (EXP-862)

/// The SECONDARY icon button: the bare glyph in the same 32pt frame, with no
/// circle and no hairline — what every "…", close, chevron, trash/remove and
/// refresh-class control wears now (×4: web `Button variant="ghost"
/// size="icon-sm"`, desktop `controls::ghost_icon_button`, Android
/// `CircleIconButton(borderless = true)`). The drawn `CircleIconButton` stays
/// for PRIMARY actions only: play/start, send, the mobile FAB, "+".
///
/// Geometry is `CircleIconButton`'s so the two are swappable 1:1 in a row, and
/// the glyph sits at 70 % white like the circle's does.
public struct GhostIconButton: View {
    let icon: String
    let accessibilityLabel: String
    var size: CGFloat = GlassTokens.controlSize
    var glyphSize: CGFloat = AppIcon.Size.medium
    var tint: Color? = nil
    var enabled: Bool = true
    let action: () -> Void

    public init(
        _ icon: String,
        accessibilityLabel: String,
        size: CGFloat = GlassTokens.controlSize,
        glyphSize: CGFloat = AppIcon.Size.medium,
        tint: Color? = nil,
        enabled: Bool = true,
        action: @escaping () -> Void
    ) {
        self.icon = icon
        self.accessibilityLabel = accessibilityLabel
        self.size = size
        self.glyphSize = glyphSize
        self.tint = tint
        self.enabled = enabled
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            GhostIconLabel(
                icon,
                size: size,
                glyphSize: glyphSize,
                tint: tint,
                enabled: enabled
            )
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityLabel(accessibilityLabel)
    }
}

/// The styled content of a `GhostIconButton` — for the hosts that own their
/// own tap handling (a `GlassMenu` label). Everything else uses the button.
public struct GhostIconLabel: View {
    let icon: String
    var size: CGFloat = GlassTokens.controlSize
    var glyphSize: CGFloat = AppIcon.Size.medium
    var tint: Color? = nil
    var enabled: Bool = true

    public init(
        _ icon: String,
        size: CGFloat = GlassTokens.controlSize,
        glyphSize: CGFloat = AppIcon.Size.medium,
        tint: Color? = nil,
        enabled: Bool = true
    ) {
        self.icon = icon
        self.size = size
        self.glyphSize = glyphSize
        self.tint = tint
        self.enabled = enabled
    }

    public var body: some View {
        AppIcon(icon, size: glyphSize, weight: .medium)
            .foregroundStyle(
                tint ?? .ink(enabled ? TextOpacity.secondary : TextOpacity.quaternary)
            )
            .frame(width: size, height: size)
            // No fill, no stroke — but the same 44pt hit area the circle has.
            .contentShape(Rectangle().inset(by: min(0, (size - 44) / 2)))
    }
}

// `TopBarBackButton` is gone (EXP-698 r4): its one call site (New issue, the
// page that hides the system chevron to run its discard confirmation) is a
// plain toolbar `Button` around the `ui-back` glyph now, because the system's
// own toolbar glass already draws the circle this type used to.

// MARK: - Text field

/// The ONE glass text input (Android GlassTextField parity): `fieldRadius`
/// corners, `fillCard`, a hairline that brightens to `strokeActive` while
/// focused. Behavior modifiers
/// (`.keyboardType`, `.submitLabel`, `.font`, autocapitalization/correction,
/// `.focused`, `.onSubmit`) are applied by the CALLER — they propagate to the
/// inner field, which is why there is no `font:` parameter: a prompt box keeps
/// its `.expMono(.footnote)` with a plain modifier.
///
/// `bordered: false` drops the chrome and padding for fields living inside an
/// already-chromed row (a `GlassSection` row, a `Form`, a `GlassComposer`).
///
/// `lines:` makes it a TEXT AREA (EXP-698 round 2): the field grows on the
/// vertical axis within that many lines. It replaces the nine hand-rolled
/// `TextField(axis: .vertical)` boxes that each drew their own fill, radius and
/// padding — the multi-line input is the same control as the single-line one.
public struct GlassTextField<Leading: View, Trailing: View>: View {
    let placeholder: String
    @Binding var text: String
    var isSecure: Bool = false
    /// The growth range of a multi-line field; nil = a single-line field.
    var lines: ClosedRange<Int>? = nil
    var bordered: Bool = true
    var horizontalPadding: CGFloat = 12
    var verticalPadding: CGFloat = 12
    /// The box's minimum height (padding included); nil = the content's.
    var minHeight: CGFloat? = nil
    /// Applied directly to the field so XCUITest `textFields[id]` queries keep
    /// resolving (an identifier on the container lands on the wrong element).
    var accessibilityIdentifier: String = ""
    /// The typed text's colour; a Settings row's trailing value field passes
    /// the value colour (an outer `.foregroundStyle` never reaches the field).
    var foreground: Color = .ink
    let leading: Leading
    let trailing: Trailing

    @FocusState private var focused: Bool

    public init(
        _ placeholder: String,
        text: Binding<String>,
        isSecure: Bool = false,
        lines: ClosedRange<Int>? = nil,
        bordered: Bool = true,
        horizontalPadding: CGFloat = 12,
        verticalPadding: CGFloat = 12,
        minHeight: CGFloat? = nil,
        accessibilityIdentifier: String = "",
        foreground: Color = .ink,
        @ViewBuilder leading: () -> Leading,
        @ViewBuilder trailing: () -> Trailing
    ) {
        self.placeholder = placeholder
        self._text = text
        self.isSecure = isSecure
        self.lines = lines
        self.bordered = bordered
        self.horizontalPadding = horizontalPadding
        self.verticalPadding = verticalPadding
        self.minHeight = minHeight
        self.accessibilityIdentifier = accessibilityIdentifier
        self.foreground = foreground
        self.leading = leading()
        self.trailing = trailing()
    }

    public var body: some View {
        HStack(alignment: lines == nil ? .center : .top, spacing: 8) {
            leading
            field
                .accessibilityIdentifier(accessibilityIdentifier)
                .textFieldStyle(.plain)
                .foregroundStyle(foreground)
                .focused($focused)
            trailing
        }
        .modifier(Chrome(
            shows: bordered,
            horizontalPadding: horizontalPadding,
            verticalPadding: verticalPadding,
            minHeight: minHeight,
            alignment: lines == nil ? .leading : .topLeading,
            focused: focused
        ))
    }

    @ViewBuilder
    private var field: some View {
        if isSecure {
            // Under -uiTesting (fastlane snapshot), use a PLAIN field: the
            // system "Save Password?" sheet only triggers on secure text
            // entry, appears seconds later at an unbeatable moment, and is
            // hosted outside the app so XCUITest cannot reliably dismiss
            // it (it photobombed the store shots repeatedly). No secure
            // field ⇒ no sheet. Real users always get the SecureField.
            if ProcessInfo.processInfo.arguments.contains("-uiTesting") {
                TextField(placeholder, text: $text)
            } else {
                SecureField(placeholder, text: $text)
            }
        } else if let lines {
            TextField(placeholder, text: $text, axis: .vertical)
                .lineLimit(lines)
        } else {
            TextField(placeholder, text: $text)
        }
    }

    private struct Chrome: ViewModifier {
        let shows: Bool
        let horizontalPadding: CGFloat
        let verticalPadding: CGFloat
        let minHeight: CGFloat?
        let alignment: Alignment
        let focused: Bool

        func body(content: Content) -> some View {
            if shows {
                // SLOP-18 / VAPP-88: the box is the SDK's `fieldChrome`.
                content
                    .padding(.horizontal, horizontalPadding)
                    .padding(.vertical, verticalPadding)
                    .frame(minHeight: minHeight, alignment: alignment)
                    .fieldChrome(
                        fill: GlassTokens.fillCard,
                        stroke: GlassTokens.strokeCard,
                        focusedStroke: GlassTokens.strokeActive,
                        strokeWidth: GlassTokens.hairline,
                        radius: GlassTokens.fieldRadius,
                        focused: focused,
                        strokeCentered: true
                    )
            } else {
                content
            }
        }
    }
}

extension GlassTextField where Leading == EmptyView, Trailing == EmptyView {
    public init(
        _ placeholder: String,
        text: Binding<String>,
        isSecure: Bool = false,
        lines: ClosedRange<Int>? = nil,
        bordered: Bool = true,
        horizontalPadding: CGFloat = 12,
        verticalPadding: CGFloat = 12,
        minHeight: CGFloat? = nil,
        accessibilityIdentifier: String = "",
        foreground: Color = .ink
    ) {
        self.init(
            placeholder,
            text: text,
            isSecure: isSecure,
            lines: lines,
            bordered: bordered,
            horizontalPadding: horizontalPadding,
            verticalPadding: verticalPadding,
            minHeight: minHeight,
            accessibilityIdentifier: accessibilityIdentifier,
            foreground: foreground
        ) { EmptyView() } trailing: { EmptyView() }
    }
}

// MARK: - Search field

/// Inline search field for the searchable sheets — deliberately NOT system
/// `.searchable` (iOS 26 renders that as a bottom-edge glass bar; see
/// DuplicateIssuePicker, whose styling this extracts). Layout margins are the
/// caller's. `bordered: false` for bare Form rows (the Agent page composer's
/// pickers).
public struct GlassSheetSearchField: View {
    let placeholder: String
    @Binding var text: String
    var bordered: Bool = true
    var accessibilityIdentifier: String = ""

    public init(
        placeholder: String,
        text: Binding<String>,
        bordered: Bool = true,
        accessibilityIdentifier: String = ""
    ) {
        self.placeholder = placeholder
        self._text = text
        self.bordered = bordered
        self.accessibilityIdentifier = accessibilityIdentifier
    }

    public var body: some View {
        GlassTextField(
            placeholder,
            text: $text,
            bordered: bordered,
            horizontalPadding: 12,
            verticalPadding: 9,
            accessibilityIdentifier: accessibilityIdentifier
        ) {
            AppIcon(AppIcons.navSearch, size: AppIcon.Size.small)
                .foregroundStyle(.secondary)
        } trailing: {
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    AppIcon(AppIcons.uiClear, size: AppIcon.Size.small)
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
            }
        }
        .submitLabel(.search)
    }
}
