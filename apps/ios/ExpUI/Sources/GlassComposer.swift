#if !SHARE_EXTENSION
import ExpCore
#endif
import SwiftUI

// The ONE composer card (EXP-698 round 2). iOS grew three of them — the issue
// comment composer, the steer composer and the support reply box — and they
// had drifted onto three different chromes: one `opaqueCardFill` at radius 20
// with `strokeStrong`, one `.ultraThinMaterial` at radius 20 with a hand-typed
// `white.opacity(0.12)` hairline, and one `white.opacity(0.06)` at radius 18
// inside an `.ultraThinMaterial` bar. All three carried the same drop shadow,
// the one thing the flat glass language does not have.
//
// `GlassComposer` is that card: `Radius.xl` corners, `opaqueCardFill` + the
// `strokeCard` hairline, no material and no shadow. N-12 (ONE gray ×4): the
// floating composer and the inline one wear the same fill; `isOpaque` stays
// for its call sites.
//
// The card owns the chrome and the tool row; the slots keep their own inner
// padding, because a `MarkdownEditor` pads itself and a bare `TextField` does
// not. Slot ORDER is leading · field · strip · tools: the attachment strip
// sits BELOW the text and above the action row on every client, so a queued
// image reads as something the message you are typing carries, not as a
// banner over it.

/// The pinned geometry of a composer card, so the three composers cannot drift
/// apart again.
public enum GlassComposerTokens {
    public static let cornerRadius: CGFloat = DesignTokens.Radius.xl
    /// The glyph inside a tool button.
    public static let toolGlyphSize: CGFloat = AppIcon.Size.medium
    /// A tool button's TAP TARGET. Deliberately much larger than the glyph:
    /// these sit in a row of five, a thumb-width apart, above the keyboard —
    /// sizing the frame to the 17pt mark would leave five 17pt targets and a
    /// composer you cannot hit. The glyphs still read as small ghost marks.
    public static let toolHitSize: CGFloat = 36
    /// The submit glyph — a round mark, drawn ghost (no capsule behind it).
    public static let submitSize: CGFloat = 28
    /// Gap between two tool buttons — tight, because `toolHitSize` already
    /// carries the visual pitch.
    public static let toolSpacing: CGFloat = 2
    public static let horizontalPadding: CGFloat = 12
    public static let bottomPadding: CGFloat = 10
    /// #EXP-1762: the flat card's inset around its one row (web `px-1.5`).
    public static let flatPadding: CGFloat = 6
}

// MARK: - Tool + submit buttons

/// A ghost glyph button in a composer's tool row (photo, attach, @, #, emoji).
public struct GlassComposerToolButton: View {
    let icon: String
    let accessibilityLabel: String
    var enabled: Bool = true
    let action: () -> Void

    public init(
        _ icon: String,
        accessibilityLabel: String,
        enabled: Bool = true,
        action: @escaping () -> Void
    ) {
        self.icon = icon
        self.accessibilityLabel = accessibilityLabel
        self.enabled = enabled
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            AppIcon(icon, size: GlassComposerTokens.toolGlyphSize)
                .foregroundStyle(
                    .white.opacity(enabled ? TextOpacity.secondary : TextOpacity.quaternary)
                )
                .frame(
                    width: GlassComposerTokens.toolHitSize,
                    height: GlassComposerTokens.toolHitSize
                )
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityLabel(accessibilityLabel)
    }
}

/// The round ghost submit at the trailing end of a composer's tool row.
/// `tint` is the LIVE color (white by default; the support composer tints an
/// internal note); disabled drops to the quaternary white.
public struct GlassComposerSubmitButton: View {
    let icon: String
    let accessibilityLabel: String
    var enabled: Bool = true
    var tint: Color = .white
    /// EXP-1275 (D8 PENDING): what the send started is running — after
    /// 150 ms the glyph becomes the spinner; the button stays put and inert.
    var pending: Bool = false
    let action: () -> Void

    @State private var showsSpinner = false

    public init(
        _ icon: String,
        accessibilityLabel: String,
        enabled: Bool = true,
        tint: Color = .white,
        pending: Bool = false,
        action: @escaping () -> Void
    ) {
        self.icon = icon
        self.accessibilityLabel = accessibilityLabel
        self.enabled = enabled
        self.tint = tint
        self.pending = pending
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            AppIcon(icon, size: GlassComposerTokens.submitSize)
                .foregroundStyle(enabled ? tint : .white.opacity(TextOpacity.quaternary))
                .opacity(showsSpinner ? 0 : 1)
                .overlay {
                    if showsSpinner {
                        InlineSpinner(size: GlassComposerTokens.submitSize * 0.5, color: .white.opacity(TextOpacity.secondary))
                            .accessibilityIdentifier(FeedbackStates.TestId.pending)
                    }
                }
                .contentShape(Circle())
                // #EXP-3011: it grows with the text size up to the row's
                // `toolHitSize`; past it the card cuts its edge off.
                .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        }
        .buttonStyle(.plain)
        .disabled(!enabled || pending)
        .accessibilityLabel(accessibilityLabel)
        .pendingDelay(pending, shown: $showsSpinner)
    }
}

// MARK: - The card

public struct GlassComposer<
    Leading: View,
    Strip: View,
    Field: View,
    Tools: View,
    Submit: View
>: View {
    /// Lays the opaque card surface beneath the glass tint — for a composer
    /// that floats over a scrolling feed.
    var isOpaque: Bool = false
    /// #EXP-1762: THE flat one-line card (the session screen's reply box,
    /// web `Composer flat`): `tools` sit LEFT of the field, `submit` RIGHT,
    /// all bottom-aligned on the field's row, so the card starts as one line
    /// and grows upward with the input. The strip rides above that row.
    var isFlat: Bool = false
    let leading: Leading
    let strip: Strip
    let field: Field
    let tools: Tools
    let submit: Submit
    /// #EXP-2253 (composer-attachments.json DROP STATE): files hover the card.
    @Environment(\.composerDropTargeted) private var dropTargeted

    /// Slots are declared in the order they RENDER.
    public init(
        isOpaque: Bool = false,
        isFlat: Bool = false,
        @ViewBuilder leading: () -> Leading,
        @ViewBuilder field: () -> Field,
        @ViewBuilder strip: () -> Strip,
        @ViewBuilder tools: () -> Tools,
        @ViewBuilder submit: () -> Submit
    ) {
        self.isOpaque = isOpaque
        self.isFlat = isFlat
        self.leading = leading()
        self.field = field()
        self.strip = strip()
        self.tools = tools()
        self.submit = submit()
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            leading
            if isFlat {
                strip
                HStack(alignment: .bottom, spacing: GlassComposerTokens.toolSpacing) {
                    HStack(spacing: GlassComposerTokens.toolSpacing) { tools }
                    field.frame(maxWidth: .infinity, alignment: .leading)
                    HStack(spacing: GlassComposerTokens.toolSpacing) { submit }
                        .frame(height: GlassComposerTokens.toolHitSize)
                }
                .padding(.horizontal, GlassComposerTokens.flatPadding)
                .padding(.vertical, GlassComposerTokens.flatPadding)
            } else {
                field
                strip
                HStack(spacing: GlassComposerTokens.toolSpacing) {
                    tools
                    Spacer(minLength: 0)
                    submit
                }
                .padding(.horizontal, GlassComposerTokens.horizontalPadding)
                .padding(.bottom, GlassComposerTokens.bottomPadding)
            }
        }
        // N-12: ONE gray ×4 — the card composite under the card hairline,
        // floating or not (`isOpaque` keeps its API; the look is one).
        // #EXP-2253: while files hover it, the drop state: the hairline in
        // `ring` over the `accent` fill (genUI Composer `dragover`).
        .background(dropTargeted ? DesignTokens.Palette.accent : GlassTokens.opaqueCardFill)
        .clipShape(RoundedRectangle(cornerRadius: GlassComposerTokens.cornerRadius))
        .overlay(
            RoundedRectangle(cornerRadius: GlassComposerTokens.cornerRadius)
                .stroke(dropTargeted ? DesignTokens.Palette.ring : GlassTokens.strokeCard, lineWidth: GlassTokens.hairline)
        )
    }
}

extension EnvironmentValues {
    /// #EXP-2253: a drag carrying files hovers the composer card
    /// (`composerFileDrop` sets it; `GlassComposer` paints the drop state).
    @Entry public var composerDropTargeted: Bool = false
}

// MARK: - Slot-omitting inits

extension GlassComposer where Leading == EmptyView {
    /// No leading row — the issue and steer composers.
    public init(
        isOpaque: Bool = false,
        isFlat: Bool = false,
        @ViewBuilder field: () -> Field,
        @ViewBuilder strip: () -> Strip,
        @ViewBuilder tools: () -> Tools,
        @ViewBuilder submit: () -> Submit
    ) {
        self.init(
            isOpaque: isOpaque,
            isFlat: isFlat,
            leading: { EmptyView() },
            field: field,
            strip: strip,
            tools: tools,
            submit: submit
        )
    }
}

extension GlassComposer where Strip == EmptyView, Tools == EmptyView {
    /// A leading row and no tools — the support reply box.
    public init(
        isOpaque: Bool = false,
        @ViewBuilder leading: () -> Leading,
        @ViewBuilder field: () -> Field,
        @ViewBuilder submit: () -> Submit
    ) {
        self.init(
            isOpaque: isOpaque,
            leading: leading,
            field: field,
            strip: { EmptyView() },
            tools: { EmptyView() },
            submit: submit
        )
    }
}
