import ExpCore
import Foundation
import SwiftUI
import UIKit
internal import ExponentialUIPrimitives

extension NSAttributedString.Key {
    public static let markdownHeadingLevel = NSAttributedString.Key("exp.markdownHeadingLevel")
    public static let markdownListType = NSAttributedString.Key("exp.markdownListType")
    public static let markdownListItemIndex = NSAttributedString.Key("exp.markdownListItemIndex")
    public static let markdownListDepth = NSAttributedString.Key("exp.markdownListDepth")
    public static let markdownCodeBlock = NSAttributedString.Key("exp.markdownCodeBlock")
    public static let markdownCodeBlockLang = NSAttributedString.Key("exp.markdownCodeBlockLang")
    public static let markdownBlockquote = NSAttributedString.Key("exp.markdownBlockquote")
    public static let markdownInlineCode = NSAttributedString.Key("exp.markdownInlineCode")
    public static let markdownImageURL = NSAttributedString.Key("exp.markdownImageURL")
    public static let markdownImageAlt = NSAttributedString.Key("exp.markdownImageAlt")
    public static let markdownStrikethrough = NSAttributedString.Key("exp.markdownStrikethrough")
    /// EXP-1018: a `---` thematic break, drawn as `MarkdownStyle.thematicBreakGlyph`
    /// and written back as `---`.
    public static let markdownThematicBreak = NSAttributedString.Key("exp.markdownThematicBreak")
}

public enum MarkdownStyle {
    // `nonisolated(unsafe)`: these are immutable font/color constants that
    // never mutate, so opting out of strict-concurrency checking is safe.
    /// EXP-1676: web's `.tiptap-content` 14px ×4 (Android `MdStyle.bodySize`),
    /// through `UIFontMetrics` so it keeps Dynamic Type.
    public nonisolated(unsafe) static let bodyFont: PlatformFont = {
        #if canImport(UIKit)
        UIFontMetrics(forTextStyle: .body).scaledFont(for: .inter(size: 14))
        #else
        PlatformFont.systemFont(ofSize: 14)
        #endif
    }()
    /// EXP-1676: the leading that makes web's 1.625 line box at 14pt.
    public static let editorLeading: CGFloat = 6
    /// EXP-1676: web's `.tiptap-content p` / task `li` 0.5rem rhythm.
    public static let paragraphGap: CGFloat = 8
    public nonisolated(unsafe) static let textColor = PlatformColor.white.withAlphaComponent(0.9)
    public nonisolated(unsafe) static let linkColor = PlatformColor(red: 0.42, green: 0.64, blue: 1.0, alpha: 1.0)
    public nonisolated(unsafe) static let codeBackground = PlatformColor.white.withAlphaComponent(0.08)
    public nonisolated(unsafe) static let codeBlockBackground = PlatformColor.white.withAlphaComponent(0.06)
    /// Chip capsule fill + hairline border (EXP-423, Linear parity): a bordered
    /// rounded rect, not the flat highlight the pill used to borrow from
    /// `codeBackground`. Painted by `MarkdownLayoutManager`, never as a
    /// `.backgroundColor` run.
    public nonisolated(unsafe) static let chipBackground = PlatformColor.white.withAlphaComponent(0.08)
    public nonisolated(unsafe) static let chipBorder = PlatformColor.white.withAlphaComponent(0.16)
    /// The mention pill (session e4a04d22, web `.mention-pill` ×4): the
    /// `--accent` fill, the `--border` hairline, `--accent-foreground` text
    /// at 13pt medium, fully round, 0.05rem × 0.4rem padding. Straight off
    /// the shared design tokens so it can never drift from web.
    public nonisolated(unsafe) static let mentionBackground = PlatformColor(DesignTokens.Palette.accent)
    public nonisolated(unsafe) static let mentionBorder = PlatformColor(DesignTokens.Palette.border)
    public nonisolated(unsafe) static let mentionForeground = PlatformColor(DesignTokens.Palette.accentForeground)
    public static let mentionFontSize: CGFloat = 13
    /// Web `padding: 0.05rem 0.4rem` at a 16px root.
    public static let mentionPaddingX: CGFloat = 6.4
    public static let mentionPaddingY: CGFloat = 0.8
    public static let mentionBorderWidth: CGFloat = 1
    /// 13pt medium, scaled with Dynamic Type like the body it sits in.
    public static var mentionFont: PlatformFont {
        UIFontMetrics(forTextStyle: .body)
            .scaledFont(for: PlatformFont.inter(size: mentionFontSize, weight: .medium))
    }
    /// The muted `#IDENT` identifier inside an issue chip (Linear look —
    /// Android's `MdStyle.ChipToken`, web's `--muted-foreground`). Mention
    /// pills paint `mentionForeground` via `expMentionAttributes`.
    public nonisolated(unsafe) static let chipTokenColor = PlatformColor.white.withAlphaComponent(0.55)
    /// Issue chips are rounded RECTS (web 6px / desktop 4 / Android 5dp);
    /// mention pills stay fully round on every platform.
    public static let chipCornerRadius: CGFloat = 5
    /// Extra advance kerned onto a status chip's hidden `#` so the painted
    /// glyph clears the identifier next to it (EXP-655).
    public static let chipStatusIconGap: CGFloat = 6
    /// Point size of a chip's status glyph — slightly wider than a `#` in the
    /// body font, which the Lucide art's own 24-grid padding absorbs. Shared
    /// (EXP-885) by the two things that draw an issue chip: `MarkdownLayoutManager`,
    /// which paints it over the hidden `#` cell, and `IssueChip`, the view every
    /// chip outside the text painter is.
    public static let chipStatusIconSize: CGFloat = 13
    /// EXP-726 — GFM table chrome. The hairline matches `chipBorder` and the
    /// header tint `codeBlockBackground`, so a table reads as the same family
    /// of surfaces as a fence or a chip (web `--border` / `--foreground 4%`,
    /// Android `MdStyle.TableBorder`/`TableHeaderBg`).
    public nonisolated(unsafe) static let tableBorder = PlatformColor.white.withAlphaComponent(0.16)
    public nonisolated(unsafe) static let tableHeaderBackground = PlatformColor.white.withAlphaComponent(0.06)
    /// EXP-1676: web's `th` weight as a text stroke: a bold FONT would serialize
    /// as `**cell**` (the wire reads the bold off the font's traits).
    public static let tableHeaderStroke: CGFloat = -2.5
    /// Cell width bounds. A cell hugs its content between these — narrower
    /// would make one-character columns unreadable, wider would push the row
    /// off a phone before the horizontal scroller earns its keep.
    public static let tableCellMinWidth: CGFloat = 56
    public static let tableCellMaxWidth: CGFloat = 280
    /// Web's `th, td` padding (0.3rem 0.6rem), Android
    /// `MdStyle.tableCellPad*` (EXP-1676).
    public static let tableCellPadX: CGFloat = 9.6
    public static let tableCellPadY: CGFloat = 4.8
    public nonisolated(unsafe) static let blockquoteTextColor = PlatformColor.white.withAlphaComponent(0.6)
    public nonisolated(unsafe) static let blockquoteBarColor = PlatformColor.white.withAlphaComponent(0.25)
    /// #EXP-2425: the muted text level (`TextOpacity.tertiary`, AA), never 0.3.
    public nonisolated(unsafe) static let placeholderColor = PlatformColor.white.withAlphaComponent(TextOpacity.tertiary)

    /// The body font one render uses (EXP-787): the interchange default, or
    /// the point size a display-only render asked for — SCALED by the reader's
    /// Dynamic Type setting, exactly like `bodyFont` (a `preferredFont`) is.
    /// The token is the default-size value, never a fixed point.
    public static func resolvedBodyFont(_ bodySize: CGFloat?) -> PlatformFont {
        guard let bodySize else { return bodyFont }
        #if canImport(UIKit)
        return UIFontMetrics(forTextStyle: .body)
            .scaledFont(for: PlatformFont.inter(size: bodySize))
        #else
        return PlatformFont.systemFont(ofSize: bodySize)
        #endif
    }

    /// EXP-787: `lineSpacing` is LEADING, but the tokens describe a LINE BOX —
    /// and both the box and the font grow with Dynamic Type, at rates that are
    /// not identical. So the leading is the difference of the two SCALED
    /// values, resolved per render, and never precomputed. `nil` line height =
    /// no deviation from the editors' 4pt.
    public static func resolvedLineSpacing(bodySize: CGFloat?, lineHeight: CGFloat?) -> CGFloat? {
        guard let lineHeight else { return nil }
        #if canImport(UIKit)
        let box = UIFontMetrics(forTextStyle: .body).scaledValue(for: lineHeight)
        #else
        let box = lineHeight
        #endif
        return max(0, box - resolvedBodyFont(bodySize).lineHeight)
    }

    /// The body style at the DEFAULT content size (17pt). The denominator for
    /// display-only scales: `bodyFont.pointSize` moves with Dynamic Type, so a
    /// ratio taken against it would silently change with the reader's setting.
    private static var defaultBodyPointSize: CGFloat {
        #if canImport(UIKit)
        return PlatformFont.preferredFont(
            forTextStyle: .body,
            compatibleWith: UITraitCollection(preferredContentSizeCategory: .large)
        ).pointSize
        #else
        return bodyFont.pointSize
        #endif
    }

    /// EXP-787: `bodySize` scales the ladder with the body, so a
    /// transcript heading stays proportional instead of towering over 14pt
    /// prose — and the result then goes through `UIFontMetrics` like the body
    /// does, so headings keep Dynamic Type too.
    public static func headingFont(level: Int, bodySize: CGFloat? = nil) -> PlatformFont {
        let sizes: [CGFloat] = [0, 24, 20, 18, 16, 15, 14]
        guard let bodySize else {
            // EXP-1676: web `.tiptap-content h1/h2/h3` (1.25rem, 1.1rem, 1rem).
            let document: [CGFloat] = [0, 20, 17.6, 16]
            let size = level >= 1 && level <= 3 ? document[level] : bodyFont.pointSize
            return PlatformFont.inter(size: size, weight: .semibold)
        }
        // EXP-1280 (plan-card.json `card.headingScale`, ×4): the display
        // render's h1 = 1.2 × its body at weight 600; the rest of the ladder
        // keeps its proportion to the body.
        let scale = bodySize / defaultBodyPointSize
        let size: CGFloat = level == 1
            ? bodySize * CGFloat(PlanCard.Card.headingScale)
            : (level >= 2 && level <= 6 ? sizes[level] * scale : bodySize)
        let font = PlatformFont.inter(size: size, weight: .semibold)
        #if canImport(UIKit)
        return UIFontMetrics(forTextStyle: .body).scaledFont(for: font)
        #else
        return font
        #endif
    }

    public static func monospaceFont(bodySize: CGFloat? = nil) -> PlatformFont {
        PlatformFont.expMono(size: resolvedBodyFont(bodySize).pointSize * 0.9)
    }

    /// The markdown text view's vertical inset (`MarkdownEditor`'s
    /// `textContainerInset` top and bottom): where the FIRST line's box starts
    /// below the view's top. EXP-1553: a clamp that counts lines adds it.
    public static let textInsetY: CGFloat = 4

    /// The paragraph style a plain run gets. `lineSpacing` nil is the editors'
    /// leading; the transcript passes what its line-height token needs.
    public static func paragraphStyle(lineSpacing: CGFloat? = nil) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = lineSpacing ?? editorLeading
        style.paragraphSpacing = paragraphGap
        return style
    }

    /// A code fence's lines pack: the leading, never the paragraph gap.
    public static func codeBlockParagraphStyle(lineSpacing: CGFloat? = nil) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = lineSpacing ?? editorLeading
        return style
    }

    /// Paragraph style for blockquote paragraphs (EXP-246, Linear-style): the
    /// head indents clear the gutter where MarkdownLayoutManager draws the
    /// vertical quote bar. Serialization is untouched — the serializer keys
    /// off `.markdownBlockquote` only.
    public static func blockquoteParagraphStyle(lineSpacing: CGFloat? = nil) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = lineSpacing ?? editorLeading
        style.headIndent = 14
        style.firstLineHeadIndent = 14
        return style
    }

    /// EXP-1018: how a `---` thematic break draws in a text run.
    public static let thematicBreakGlyph = "───"

    public static var thematicBreakAttributes: [NSAttributedString.Key: Any] {
        var attrs = baseAttributes
        attrs[.foregroundColor] = PlatformColor.white.withAlphaComponent(0.3)
        attrs[.markdownThematicBreak] = true
        return attrs
    }

    public static var baseAttributes: [NSAttributedString.Key: Any] {
        let paragraphStyle = NSMutableParagraphStyle()
        paragraphStyle.lineSpacing = editorLeading
        paragraphStyle.paragraphSpacing = paragraphGap
        return [
            .font: bodyFont,
            .foregroundColor: textColor,
            .paragraphStyle: paragraphStyle,
        ]
    }
}

// MARK: - Font-trait helpers

/// Returns `font` with the bold trait added.
public func expBoldFont(_ font: PlatformFont) -> PlatformFont {
    // #EXP-2221: Inter's bold keeps the run's italic (a slanted bold).
    if let inter = InterFont.style(of: font as CTFont) { return .inter(size: font.pointSize, weight: .bold, italic: inter.italic) }
    let descriptor = font.fontDescriptor
    var traits = descriptor.symbolicTraits
    traits.insert(.traitBold)
    guard let newDescriptor = descriptor.withSymbolicTraits(traits) else { return expFont(traits: traits, size: font.pointSize) ?? font }
    return PlatformFont(descriptor: newDescriptor, size: font.pointSize)
}

/// Returns `font` with the italic trait added.
public func expItalicFont(_ font: PlatformFont) -> PlatformFont {
    // #EXP-2221: Inter's italic = Inter-Italic, a heavier run its face slanted.
    if let inter = InterFont.style(of: font as CTFont) { return .inter(size: font.pointSize, cssWeight: inter.weight, italic: true) }
    let descriptor = font.fontDescriptor
    var traits = descriptor.symbolicTraits
    traits.insert(.traitItalic)
    guard let newDescriptor = descriptor.withSymbolicTraits(traits) else { return expFont(traits: traits, size: font.pointSize) ?? font }
    return PlatformFont(descriptor: newDescriptor, size: font.pointSize)
}

/// #EXP-2215: Inter with exactly `traits`' bold / italic marks at `size`
/// (#EXP-2221: the bundled italic, a bold italic the bold face slanted), so
/// the serializer, which reads `*` / `**` off the font, never loses a mark.
public func expFont(traits: UIFontDescriptor.SymbolicTraits, size: CGFloat) -> PlatformFont? {
    .inter(size: size, weight: traits.contains(.traitBold) ? .bold : .regular, italic: traits.contains(.traitItalic))
}

public func expFontHasBold(_ font: PlatformFont?) -> Bool {
    guard let font else { return false }
    return font.fontDescriptor.symbolicTraits.contains(.traitBold)
}

public func expFontHasItalic(_ font: PlatformFont?) -> Bool {
    guard let font else { return false }
    // #EXP-2221: a slanted Inter face carries no italic trait.
    return InterFont.isItalic(font as CTFont)
}
