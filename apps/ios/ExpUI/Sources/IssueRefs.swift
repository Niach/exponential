import ExpCore
import Foundation
import UIKit

extension NSAttributedString.Key {
    /// Render-only marker on a `#IDENTIFIER` token that resolved to a local
    /// issue; the value is the issue id (String). The markdown serializer
    /// ignores unknown attributes, so decorating never changes the saved text —
    /// the round trip stays byte-identical (pills are display-only).
    public static let markdownIssueRef = NSAttributedString.Key("exp.markdownIssueRef")

    /// `true` over every chip run — the `#IDENTIFIER` token, its display-only
    /// title attachment, and resolved `@email` mentions. `MarkdownLayoutManager`
    /// paints one rounded capsule per line fragment of a run, which is why the
    /// chip carries no `.backgroundColor` (that would double-paint a square
    /// box under the pill).
    public static let markdownChip = NSAttributedString.Key("exp.markdownChip")

    /// The `.foregroundColor` a run had before it was chipped, so un-chipping
    /// restores the blockquote / body color instead of guessing (EXP-322).
    public static let markdownChipBaseColor = NSAttributedString.Key("exp.markdownChipBaseColor")

    /// The `.font` a mention ran in before it took the pill's 13pt medium, so
    /// un-chipping restores it (session e4a04d22).
    public static let markdownChipBaseFont = NSAttributedString.Key("exp.markdownChipBaseFont")

    /// Editor only: the character right BEFORE a mention pill, kerned by the
    /// pill's leading padding (the editor keeps every character, so the gap
    /// cannot be a character of its own). Un-chipping drops the kern with it.
    public static let markdownMentionLead = NSAttributedString.Key("exp.markdownMentionLead")

    /// The `IssueRefStatusInfo` of a resolved `#IDENTIFIER` chip — the glyph
    /// `MarkdownLayoutManager` paints over the token's `#` cell (EXP-423).
    /// Render-only like every other chip attribute.
    public static let markdownIssueRefStatus = NSAttributedString.Key("exp.markdownIssueRefStatus")
}

/// The status a resolved `#IDENTIFIER` chip shows: a shared-registry glyph name
/// (EXP-273) plus the tint the platform's status colors resolved to (EXP-423,
/// Linear parity). A reference type because it rides an attributed-string
/// attribute.
public final class IssueRefStatusInfo: NSObject {
    public let iconName: String
    public let color: PlatformColor

    public init(iconName: String, color: PlatformColor) {
        self.iconName = iconName
        self.color = color
    }

    /// Equality over BOTH fields, for the same reason
    /// `IssueRefTitleAttachment.isEqual` exists: `MarkdownChipDecorator`'s
    /// `changed` flag IS an `NSAttributedString.isEqual`, and two freshly built
    /// infos are otherwise never equal — the editor would rewrite its storage on
    /// every keystroke forever. Comparing both fields (not just the name) is
    /// what still lets a recolored status repaint.
    public override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? IssueRefStatusInfo else { return false }
        if other === self { return true }
        return other.iconName == iconName && other.color == color
    }

    public override var hash: Int {
        var hasher = Hasher()
        hasher.combine(iconName)
        hasher.combine(color)
        return hasher.finalize()
    }
}

/// The attributes every chip run carries (EXP-322). No `.backgroundColor`:
/// `MarkdownLayoutManager` paints a rounded capsule off `.markdownChip`
/// instead, which is what turns a flat highlight into a real pill.
public func expChipAttributes(baseColor: PlatformColor?) -> [NSAttributedString.Key: Any] {
    var attrs: [NSAttributedString.Key: Any] = [
        .markdownChip: true,
        .foregroundColor: MarkdownStyle.linkColor,
    ]
    if let baseColor, baseColor != MarkdownStyle.linkColor {
        attrs[.markdownChipBaseColor] = baseColor
    }
    return attrs
}

/// Inline issue references (`#MET-115`): plain GFM text, typeable by hand,
/// rendered as a tappable pill ONLY when the identifier resolves to an issue
/// in the local store. Unresolved tokens stay plain text. #EXP-2742: the
/// tokens are ExpCore `InlineRefs`' (inline-refs.json, THE tokenizer ×4).
public enum IssueRefs {
    /// The issue tokens of `text` (`bare` = EXP-760's bare `EXP-758` too,
    /// display-only, agent narration). No origin and no team: an URL is still
    /// a token (a ref inside it stays text) but `~/` never is.
    static func issueHits(_ text: String, bare: Bool) -> [(range: NSRange, text: String, identifier: String)] {
        InlineRefs.hits(text, origin: "", team: nil, bare: bare).compactMap { hit in
            guard case let .issue(token, identifier) = hit.token else { return nil }
            return (hit.range, token, identifier)
        }
    }

    public struct Match: Sendable {
        /// Full token range (includes the leading `#`) in NSString UTF-16 units.
        public let range: NSRange
        /// Uppercase-normalized identifier, e.g. `MET-115`.
        public let identifier: String
        /// The raw matched text including the leading `#`, original case. Carried
        /// from the masked string (which the range was produced on) so callers
        /// never re-substring a different string with this range.
        public let token: String
        /// True when the token was written WITHOUT a `#` (bare mode only).
        /// Callers that paint over the `#` cell must skip these — there is no
        /// `#` to hide, only the prefix's first letter.
        public let isBare: Bool
    }

    /// All `#IDENTIFIER` tokens in `text`, skipping fenced code blocks and
    /// inline code spans (mirrors how the web only decorates non-code text).
    /// `bare: true` additionally matches bare `EXP-758` tokens (EXP-760,
    /// steering feeds only — see `barePattern`).
    public static func matches(in text: String, bare: Bool = false) -> [Match] {
        let ns = text as NSString
        guard ns.length > 0 else { return [] }
        if !bare, ns.range(of: "#").location == NSNotFound { return [] }
        let masked = expMaskCodeRegions(text)
        // Masking is UTF-16-width preserving; if that ever broke, decorate
        // nothing rather than risk an uncatchable NSRangeException.
        guard (masked as NSString).length == ns.length else { return [] }
        return issueHits(masked, bare: bare).map {
            Match(range: $0.range, identifier: $0.identifier.uppercased(), token: $0.text, isBare: !$0.text.hasPrefix("#"))
        }
    }

    /// Decorate resolved `#IDENTIFIER` tokens in an already-rendered attributed
    /// string (the block editor's text) with `.markdownIssueRef` + link styling.
    /// Code runs (inline + block) and existing links are skipped via their
    /// attributes — the rendered text no longer carries backticks. The character
    /// content is untouched, so serialization is unaffected.
    public static func decorate(
        _ attributed: NSAttributedString,
        resolver: (String) -> String?,
        statusResolver: ((String) -> IssueRefStatusInfo?)? = nil
    ) -> NSAttributedString {
        guard attributed.length > 0 else { return attributed }
        let ns = attributed.string as NSString
        let found = issueHits(attributed.string, bare: false)
        guard !found.isEmpty else { return attributed }

        var mutable: NSMutableAttributedString?
        for match in found {
            // Only decorate tokens that sit inside ONE attribute run — a token
            // spanning style boundaries would need per-fragment handling and
            // could disturb serialization.
            var effective = NSRange(location: 0, length: 0)
            let attrs = attributed.attributes(
                at: match.range.location, longestEffectiveRange: &effective, in: match.range)
            guard effective.location == match.range.location, effective.length == match.range.length else {
                continue
            }
            if attrs[.markdownInlineCode] != nil || attrs[.markdownCodeBlock] != nil || attrs[.link] != nil {
                continue
            }
            // Skip refs inside bold/italic/strikethrough spans: decorating
            // splits the attribute run, and the serializer wraps each fragment
            // separately (`**a**` + `**#X-1**` + `**b**`), which would break
            // the byte-identical round trip. Plain runs serialize as raw text,
            // so splitting them is loss-free.
            let font = attrs[.font] as? PlatformFont
            if expFontHasBold(font) || expFontHasItalic(font)
                || attrs[.markdownStrikethrough] as? Bool == true {
                continue
            }
            let identifier = match.identifier.uppercased()
            guard let issueId = resolver(identifier) else { continue }
            let status = statusResolver?(identifier)
            var chipAttrs = expChipAttributes(baseColor: attrs[.foregroundColor] as? PlatformColor)
            chipAttrs[.markdownIssueRef] = issueId
            if let status { chipAttrs[.markdownIssueRefStatus] = status }
            // Issue chips override the shared chip foreground to the muted
            // token color (Linear look, EXP-423 cross-client parity) — the
            // base color for `unchip` was captured above, BEFORE the override,
            // so idempotence is unaffected. Mentions keep `linkColor`.
            chipAttrs[.foregroundColor] = MarkdownStyle.chipTokenColor
            let target = mutable ?? NSMutableAttributedString(attributedString: attributed)
            target.addAttributes(chipAttrs, range: match.range)
            if status != nil {
                // Hide the `#` UNDER the status glyph the layout manager paints
                // in its cell: a color change, so zero characters move and the
                // serializer, caret math and `chipAtomRange` are untouched by
                // construction (EXP-423). Deliberate divergence — web and the
                // desktop editor keep their `#` visible next to the icon, for
                // edit affordance and offset-map safety.
                let hashRange = NSRange(location: match.range.location, length: 1)
                target.addAttribute(.foregroundColor, value: PlatformColor.clear, range: hashRange)
                // Widen that one cell so the 13pt glyph painted in it no longer
                // crowds the identifier (EXP-655). Kerning is advance-only, so
                // still no character moves.
                target.addAttribute(
                    .kern, value: MarkdownStyle.chipStatusIconGap, range: hashRange)
            }
            mutable = target
        }
        return mutable ?? attributed
    }

    /// Keep chips readable (web parity: `MAX_CHIP_TITLE_LENGTH` = 60 chars,
    /// ellipsis beyond). The full title is one tap away — the chip opens the
    /// issue.
    public static func chipTitle(_ title: String) -> String {
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count > 60 else { return trimmed }
        let cut = String(trimmed.prefix(59)).trimmingCharacters(in: .whitespaces)
        return "\(cut)…"
    }

    /// Display-only markdown transform for read-mode renderers (e.g. the iOS
    /// comment `Markdown` view): wraps resolved tokens as
    /// `[#ID](<scheme>://<issueId>)` links, skipping code. NEVER persisted —
    /// edit paths always reseed from the raw stored markdown.
    /// `bare: true` (EXP-760) also links bare `EXP-758` tokens.
    public static func linkifyForDisplay(
        _ markdown: String,
        scheme: String = "exp-issue",
        resolver: (String) -> String?,
        bare: Bool = false
    ) -> String {
        let found = matches(in: markdown, bare: bare)
        guard !found.isEmpty else { return markdown }
        var result = markdown
        // Single coordinate space: replace back-to-front so earlier ranges stay
        // valid, converting each match range against `result` with the guarded
        // `Range(_:in:)` (nil on a surrogate-splitting or out-of-bounds range).
        // The token text comes from the match itself — no NSString.substring,
        // whose out-of-bounds behavior is an uncatchable NSRangeException.
        for match in found.reversed() {
            guard let issueId = resolver(match.identifier) else { continue }
            guard let range = Range(match.range, in: result) else { continue }
            result.replaceSubrange(range, with: "[\(match.token)](\(scheme)://\(issueId))")
        }
        return result
    }

    /// Spaces matching `s`'s UTF-16 width (keeps NSRange alignment).
    private static func blank(_ s: String) -> String {
        String(repeating: " ", count: s.utf16.count)
    }
}

/// Mask fenced code blocks and inline code spans with spaces so a token regex
/// can't match inside them. UTF-16-width preserving (each character is replaced
/// by as many spaces as its UTF-16 length), so the returned string's NSRange
/// indices map 1:1 onto the original text. Space is not a token character, so
/// masking can't manufacture new matches either. Shared by `IssueRefs` and
/// `MentionRefs` so the two token kinds agree on what "inside code" means.
func expMaskCodeRegions(_ text: String) -> String {
    func blank(_ s: String) -> String { String(repeating: " ", count: s.utf16.count) }
    var out = ""
    out.reserveCapacity(text.count)
    var inFence = false
    var first = true
    for lineSub in text.split(separator: "\n", omittingEmptySubsequences: false) {
        if !first { out.append("\n") }
        first = false
        let line = String(lineSub)
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
            inFence.toggle()
            out.append(blank(line))
            continue
        }
        if inFence {
            out.append(blank(line))
            continue
        }
        // Inline code spans: mask characters between backtick delimiters.
        var inSpan = false
        for ch in line {
            if ch == "`" {
                inSpan.toggle()
                out.append(" ")
            } else if inSpan {
                out.append(blank(String(ch)))
            } else {
                out.append(ch)
            }
        }
    }
    return out
}
