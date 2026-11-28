import Foundation
import UIKit
internal import ExponentialUIPrimitives

/// Pure formatting operations behind the editor's formatting rail (EXP-568).
///
/// Everything here mutates an `NSMutableAttributedString` (or transforms a
/// typing-attributes dictionary) and nothing else — no text view, no UIKit
/// chrome — so the whole feature set is unit-testable by round-tripping
/// through `MarkdownConversion`.
///
/// Two invariants the callers must not have to think about:
/// - INLINE marks never enter code (`.markdownInlineCode` / `.markdownCodeBlock`)
///   runs: the serializer emits `` `code` `` exclusive of the emphasis
///   delimiters, so a half-marked code run would silently lose the mark on the
///   next save. Bold additionally skips HEADING runs — the serializer ignores
///   bold inside a heading (`InlineRun.isHeading`), and rewriting the heading
///   font here would flatten it.
/// - LINE formats (heading / list / quote / code block) are orthogonal
///   attribute keys, so switching one on strips the others; the list path bakes
///   its `• ` / `☐ ` / `1. ` prefix into the TEXT, which is deleted with it.
public enum MarkdownFormatOps {

    // MARK: - Attribute groups

    /// The paragraph-level keys that are mutually exclusive with one another.
    private static let lineFormatKeys: [NSAttributedString.Key] = [
        .markdownHeadingLevel,
        .markdownListType,
        .markdownListItemIndex,
        .markdownListDepth,
        .markdownBlockquote,
        .markdownCodeBlock,
        .markdownCodeBlockLang,
    ]

    /// The plain paragraph style the editor uses everywhere it has no block
    /// decoration to draw (matches `MarkdownStyle.baseAttributes`).
    private static var bodyParagraphStyle: NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = 4
        return style
    }

    // MARK: - Range helpers

    private static func clamped(_ range: NSRange, in text: NSAttributedString) -> NSRange {
        let location = max(0, min(range.location, text.length))
        let length = max(0, min(range.length, text.length - location))
        return NSRange(location: location, length: length)
    }

    /// Marks apply to the non-whitespace core of a selection: `**a **` is not
    /// bold in GFM (the closing delimiter is not left-flanking), so a selection
    /// that swept up a trailing space would serialize to something that no
    /// longer parses back.
    private static func trimmedForMarks(_ range: NSRange, in text: NSAttributedString) -> NSRange {
        var r = clamped(range, in: text)
        guard r.length > 0 else { return r }
        let ns = text.string as NSString
        let skip = CharacterSet.whitespacesAndNewlines
        while r.length > 0,
              let scalar = Unicode.Scalar(ns.character(at: r.location)),
              skip.contains(scalar) {
            r.location += 1
            r.length -= 1
        }
        while r.length > 0,
              let scalar = Unicode.Scalar(ns.character(at: NSMaxRange(r) - 1)),
              skip.contains(scalar) {
            r.length -= 1
        }
        return r
    }

    private static func isCodeRun(_ attrs: [NSAttributedString.Key: Any]) -> Bool {
        attrs[.markdownInlineCode] as? Bool == true || attrs[.markdownCodeBlock] as? Bool == true
    }

    private static func headingLevel(of attrs: [NSAttributedString.Key: Any]) -> Int {
        (attrs[.markdownHeadingLevel] as? Int) ?? 0
    }

    /// Attribute runs inside `range` that may carry inline marks.
    private static func enumerateMarkRuns(
        _ text: NSAttributedString,
        _ range: NSRange,
        skipHeadings: Bool,
        _ body: (NSRange, [NSAttributedString.Key: Any]) -> Void
    ) {
        let r = clamped(range, in: text)
        guard r.length > 0 else { return }
        text.enumerateAttributes(in: r, options: []) { attrs, runRange, _ in
            if isCodeRun(attrs) { return }
            if skipHeadings, headingLevel(of: attrs) > 0 { return }
            body(runRange, attrs)
        }
    }

    // MARK: - Queries

    /// True when EVERY eligible run in `range` already carries the mark — the
    /// tri-state tiptap uses to decide add-vs-remove.
    public static func isBold(_ text: NSAttributedString, range: NSRange) -> Bool {
        var sawRun = false
        var all = true
        enumerateMarkRuns(text, range, skipHeadings: true) { _, attrs in
            sawRun = true
            if !expFontHasBold(attrs[.font] as? PlatformFont) { all = false }
        }
        return sawRun && all
    }

    public static func isItalic(_ text: NSAttributedString, range: NSRange) -> Bool {
        var sawRun = false
        var all = true
        enumerateMarkRuns(text, range, skipHeadings: false) { _, attrs in
            sawRun = true
            if !expFontHasItalic(attrs[.font] as? PlatformFont) { all = false }
        }
        return sawRun && all
    }

    public static func isStrikethrough(_ text: NSAttributedString, range: NSRange) -> Bool {
        var sawRun = false
        var all = true
        enumerateMarkRuns(text, range, skipHeadings: false) { _, attrs in
            sawRun = true
            if attrs[.markdownStrikethrough] as? Bool != true { all = false }
        }
        return sawRun && all
    }

    /// Heading level of the paragraph containing `location` (0 = body).
    public static func headingLevel(_ text: NSAttributedString, at location: Int) -> Int {
        guard let attrs = text.attributesIfInBounds(at: location) else { return 0 }
        return headingLevel(of: attrs)
    }

    /// The href at (or immediately before) `range`, for prefilling the URL
    /// field.
    public static func linkURL(_ text: NSAttributedString, at range: NSRange) -> String? {
        let r = clamped(range, in: text)
        let probe = r.length > 0 ? r.location : max(0, r.location - 1)
        guard let attrs = text.attributesIfInBounds(at: probe) else { return nil }
        if let url = attrs[.link] as? URL { return url.absoluteString }
        return attrs[.link] as? String
    }

    /// The contiguous `.link` run covering `location`, so a collapsed caret
    /// inside a link retargets the WHOLE link instead of splitting it.
    public static func linkRange(_ text: NSAttributedString, at location: Int) -> NSRange? {
        let probe = min(max(0, location), max(0, text.length - 1))
        guard text.length > 0, text.attributesIfInBounds(at: probe)?[.link] != nil else { return nil }
        var effective = NSRange(location: 0, length: 0)
        _ = text.attribute(
            .link,
            at: probe,
            longestEffectiveRange: &effective,
            in: NSRange(location: 0, length: text.length)
        )
        return effective.length > 0 ? effective : nil
    }

    public static func hasLink(_ text: NSAttributedString, range: NSRange) -> Bool {
        let r = clamped(range, in: text)
        if r.length == 0 { return linkURL(text, at: r) != nil }
        var found = false
        text.enumerateAttribute(.link, in: r, options: []) { value, _, stop in
            if value != nil {
                found = true
                stop.pointee = true
            }
        }
        return found
    }

    // MARK: - Inline marks (selection)

    @discardableResult
    public static func toggleBold(in text: NSMutableAttributedString, range: NSRange) -> Bool {
        let add = !isBold(text, range: range)
        setBold(add, in: text, range: range)
        return add
    }

    public static func setBold(_ add: Bool, in text: NSMutableAttributedString, range: NSRange) {
        let target = add ? trimmedForMarks(range, in: text) : clamped(range, in: text)
        var edits: [(NSRange, PlatformFont)] = []
        enumerateMarkRuns(text, target, skipHeadings: true) { runRange, attrs in
            let font = (attrs[.font] as? PlatformFont) ?? MarkdownStyle.bodyFont
            edits.append((runRange, add ? expBoldFont(font) : fontRemovingBold(font)))
        }
        for (runRange, font) in edits { text.addAttribute(.font, value: font, range: runRange) }
    }

    @discardableResult
    public static func toggleItalic(in text: NSMutableAttributedString, range: NSRange) -> Bool {
        let add = !isItalic(text, range: range)
        setItalic(add, in: text, range: range)
        return add
    }

    public static func setItalic(_ add: Bool, in text: NSMutableAttributedString, range: NSRange) {
        let target = add ? trimmedForMarks(range, in: text) : clamped(range, in: text)
        var edits: [(NSRange, PlatformFont)] = []
        enumerateMarkRuns(text, target, skipHeadings: false) { runRange, attrs in
            let font = (attrs[.font] as? PlatformFont) ?? MarkdownStyle.bodyFont
            edits.append((runRange, add ? expItalicFont(font) : fontRemovingItalic(font)))
        }
        for (runRange, font) in edits { text.addAttribute(.font, value: font, range: runRange) }
    }

    @discardableResult
    public static func toggleStrikethrough(in text: NSMutableAttributedString, range: NSRange) -> Bool {
        let add = !isStrikethrough(text, range: range)
        setStrikethrough(add, in: text, range: range)
        return add
    }

    public static func setStrikethrough(_ add: Bool, in text: NSMutableAttributedString, range: NSRange) {
        let target = add ? trimmedForMarks(range, in: text) : clamped(range, in: text)
        var runs: [NSRange] = []
        enumerateMarkRuns(text, target, skipHeadings: false) { runRange, _ in runs.append(runRange) }
        for runRange in runs {
            if add {
                text.addAttributes([
                    .strikethroughStyle: NSUnderlineStyle.single.rawValue,
                    .markdownStrikethrough: true,
                ], range: runRange)
            } else {
                text.removeAttribute(.strikethroughStyle, range: runRange)
                text.removeAttribute(.markdownStrikethrough, range: runRange)
            }
        }
    }

    // MARK: - Inline marks (collapsed caret / typing attributes)

    public static func togglingBold(_ attrs: [NSAttributedString.Key: Any]) -> [NSAttributedString.Key: Any] {
        guard !isCodeRun(attrs), headingLevel(of: attrs) == 0 else { return attrs }
        var out = attrs
        let font = (attrs[.font] as? PlatformFont) ?? MarkdownStyle.bodyFont
        out[.font] = expFontHasBold(font) ? fontRemovingBold(font) : expBoldFont(font)
        return out
    }

    public static func togglingItalic(_ attrs: [NSAttributedString.Key: Any]) -> [NSAttributedString.Key: Any] {
        guard !isCodeRun(attrs) else { return attrs }
        var out = attrs
        let font = (attrs[.font] as? PlatformFont) ?? MarkdownStyle.bodyFont
        out[.font] = expFontHasItalic(font) ? fontRemovingItalic(font) : expItalicFont(font)
        return out
    }

    public static func togglingStrikethrough(_ attrs: [NSAttributedString.Key: Any]) -> [NSAttributedString.Key: Any] {
        guard !isCodeRun(attrs) else { return attrs }
        var out = attrs
        if attrs[.markdownStrikethrough] as? Bool == true {
            out[.strikethroughStyle] = nil
            out[.markdownStrikethrough] = nil
        } else {
            out[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
            out[.markdownStrikethrough] = true
        }
        return out
    }

    // MARK: - Headings / line format

    /// Applies `level` (1...3 here, 0 = body paragraph) to ONE paragraph,
    /// stripping every other line format on the way — including the baked
    /// list prefix, which is TEXT and would otherwise be serialized as literal
    /// heading content. Returns the number of UTF-16 units that prefix removal
    /// deleted from the front of the paragraph (0 when nothing was baked), so
    /// callers can shift a caret that sat behind it (EXP-571).
    ///
    /// Inline marks SURVIVE the rewrite: the paragraph font is swapped per run,
    /// carrying each run's bold/italic traits onto the new base font, and code
    /// runs keep their monospace font. Rewriting `.font` wholesale used to
    /// flatten `a **b** c` to `a b c` on every heading toggle (EXP-571).
    @discardableResult
    public static func setHeading(level: Int, in text: NSMutableAttributedString, paragraphRange: NSRange) -> Int {
        let original = clamped(paragraphRange, in: text)
        var range = removingBakedListPrefix(in: text, paragraphRange: original)
        let removed = original.length - range.length
        range = clamped(range, in: text)
        guard range.length > 0 else { return removed }

        let base = level > 0 ? MarkdownStyle.headingFont(level: level) : MarkdownStyle.bodyFont
        var fontEdits: [(NSRange, PlatformFont)] = []
        text.enumerateAttributes(in: range, options: []) { attrs, runRange, _ in
            if attrs[.markdownInlineCode] as? Bool == true { return }
            if attrs[.markdownChip] != nil || attrs[.attachment] != nil { return }
            let old = (attrs[.font] as? PlatformFont) ?? MarkdownStyle.bodyFont
            var font = base
            // The semibold heading font itself reports `.traitBold`, and the
            // serializer ignores bold inside headings anyway — so bold only
            // carries over from BODY runs.
            if headingLevel(of: attrs) == 0, expFontHasBold(old) { font = expBoldFont(font) }
            if expFontHasItalic(old) { font = expItalicFont(font) }
            fontEdits.append((runRange, font))
        }

        for key in lineFormatKeys { text.removeAttribute(key, range: range) }
        text.removeAttribute(.backgroundColor, range: range)

        var attrs: [NSAttributedString.Key: Any] = [
            .paragraphStyle: bodyParagraphStyle,
        ]
        if level > 0 { attrs[.markdownHeadingLevel] = level }
        text.addAttributes(attrs, range: range)
        for (runRange, font) in fontEdits { text.addAttribute(.font, value: font, range: runRange) }
        resetForegroundColor(in: text, range: range)
        return removed
    }

    /// `setHeading` over EVERY paragraph `range` touches (a collapsed caret =
    /// its own paragraph), matching web/Android, which apply a heading to all
    /// selected paragraphs. Returns `selection` shifted past whatever baked
    /// list prefixes were deleted, so the caller can restore it without drift.
    @discardableResult
    public static func setHeading(
        level: Int,
        in text: NSMutableAttributedString,
        range: NSRange,
        selection: NSRange
    ) -> NSRange {
        var start = selection.location
        var end = NSMaxRange(selection)
        // Back to front: dropping a prefix shifts every range after it.
        for paragraph in paragraphRanges(in: text, covering: clamped(range, in: text)).reversed() {
            let removed = setHeading(level: level, in: text, paragraphRange: paragraph)
            guard removed > 0 else { continue }
            // A position behind the prefix slides back by its length; one
            // inside the (now deleted) prefix lands at the paragraph start.
            func shifted(_ position: Int) -> Int {
                if position >= paragraph.location + removed { return position - removed }
                return position > paragraph.location ? paragraph.location : position
            }
            start = shifted(start)
            end = shifted(end)
        }
        let location = max(0, min(start, text.length))
        return NSRange(location: location, length: max(0, min(end, text.length) - location))
    }

    /// `setHeading(level: 0, …)` under the name the callers actually mean.
    /// Only the LINE format goes — inline marks stay (EXP-571).
    @discardableResult
    public static func clearLineFormatting(in text: NSMutableAttributedString, paragraphRange: NSRange) -> Int {
        setHeading(level: 0, in: text, paragraphRange: paragraphRange)
    }

    public static func headingTypingAttributes(
        level: Int,
        from attrs: [NSAttributedString.Key: Any]
    ) -> [NSAttributedString.Key: Any] {
        var out = attrs
        for key in lineFormatKeys { out[key] = nil }
        out[.backgroundColor] = nil
        out[.foregroundColor] = MarkdownStyle.textColor
        out[.paragraphStyle] = bodyParagraphStyle
        out[.font] = level > 0 ? MarkdownStyle.headingFont(level: level) : MarkdownStyle.bodyFont
        if level > 0 { out[.markdownHeadingLevel] = level }
        return out
    }

    // MARK: - Clear formatting

    /// Strips inline marks only — the run's line format (heading font, quote
    /// color) survives.
    public static func clearInlineFormatting(in text: NSMutableAttributedString, range: NSRange) {
        let target = clamped(range, in: text)
        guard target.length > 0 else { return }
        var fontEdits: [(NSRange, PlatformFont)] = []
        var colorEdits: [(NSRange, PlatformColor)] = []
        text.enumerateAttributes(in: target, options: []) { attrs, runRange, _ in
            let level = headingLevel(of: attrs)
            let font = (attrs[.font] as? PlatformFont) ?? MarkdownStyle.bodyFont
            if level > 0 {
                fontEdits.append((runRange, MarkdownStyle.headingFont(level: level)))
            } else if attrs[.markdownInlineCode] as? Bool == true {
                fontEdits.append((runRange, MarkdownStyle.bodyFont))
            } else if attrs[.markdownCodeBlock] as? Bool == true {
                // A fenced block keeps its monospace font; only the marks go.
                fontEdits.append((runRange, font))
            } else {
                fontEdits.append((runRange, fontRemovingItalic(fontRemovingBold(font))))
            }
            let isQuote = attrs[.markdownBlockquote] as? Bool == true
            colorEdits.append((runRange, isQuote ? MarkdownStyle.blockquoteTextColor : MarkdownStyle.textColor))
        }
        text.removeAttribute(.strikethroughStyle, range: target)
        text.removeAttribute(.markdownStrikethrough, range: target)
        text.removeAttribute(.markdownInlineCode, range: target)
        text.removeAttribute(.link, range: target)
        text.removeAttribute(.backgroundColor, range: target)
        for (runRange, font) in fontEdits { text.addAttribute(.font, value: font, range: runRange) }
        for (runRange, color) in colorEdits { text.addAttribute(.foregroundColor, value: color, range: runRange) }
    }

    /// Web's `unsetAllMarks() + clearNodes()`: every inline mark INSIDE the
    /// selection AND the line format of every paragraph it touches. Marks
    /// outside the selection (in the same paragraph) are untouched — the line
    /// rewrite preserves them (EXP-571). Returns the selection shifted past
    /// any deleted list prefixes.
    @discardableResult
    public static func clearFormatting(in text: NSMutableAttributedString, range: NSRange) -> NSRange {
        let target = clamped(range, in: text)
        guard target.length > 0 else { return target }
        clearInlineFormatting(in: text, range: target)
        return setHeading(level: 0, in: text, range: target, selection: target)
    }

    /// The typing attributes a caret gets after "clear formatting" — a plain
    /// body paragraph, exactly like the list-exit path in the editor.
    public static func clearedTypingAttributes() -> [NSAttributedString.Key: Any] {
        MarkdownStyle.baseAttributes
    }

    // MARK: - Links

    /// Applies `url` over `range`; a collapsed caret INSERTS the url as its own
    /// link text. Returns the range the link ended up covering.
    @discardableResult
    public static func applyLink(_ url: String, in text: NSMutableAttributedString, range: NSRange) -> NSRange {
        let value: Any = URL(string: url) ?? url
        let target = clamped(range, in: text)
        guard target.length == 0 else {
            text.addAttributes([.link: value, .foregroundColor: MarkdownStyle.linkColor], range: target)
            return target
        }
        var attrs = text.attributesIfInBounds(at: max(0, target.location - 1)) ?? MarkdownStyle.baseAttributes
        // The caret may sit right after a code span or a chip; neither may ride
        // along into the inserted link text.
        attrs[.markdownInlineCode] = nil
        attrs[.markdownChip] = nil
        attrs[.attachment] = nil
        attrs[.backgroundColor] = nil
        attrs[.font] = MarkdownStyle.bodyFont
        attrs[.link] = value
        attrs[.foregroundColor] = MarkdownStyle.linkColor
        text.insert(NSAttributedString(string: url, attributes: attrs), at: target.location)
        return NSRange(location: target.location, length: (url as NSString).length)
    }

    public static func removeLink(in text: NSMutableAttributedString, range: NSRange) {
        let target = clamped(range, in: text)
        guard target.length > 0 else { return }
        text.removeAttribute(.link, range: target)
        resetForegroundColor(in: text, range: target)
    }

    // MARK: - Internals

    /// Repaints the base text color over runs that no longer have a reason to
    /// deviate (links keep theirs, quotes keep their muted color).
    private static func resetForegroundColor(in text: NSMutableAttributedString, range: NSRange) {
        let target = clamped(range, in: text)
        guard target.length > 0 else { return }
        var edits: [(NSRange, PlatformColor)] = []
        text.enumerateAttributes(in: target, options: []) { attrs, runRange, _ in
            if attrs[.link] != nil { return }
            if attrs[.markdownChip] != nil { return }
            let isQuote = attrs[.markdownBlockquote] as? Bool == true
            edits.append((runRange, isQuote ? MarkdownStyle.blockquoteTextColor : MarkdownStyle.textColor))
        }
        for (runRange, color) in edits { text.addAttribute(.foregroundColor, value: color, range: runRange) }
    }

    /// Deletes the `• ` / `☐ ` / `1. ` prefix the list path baked into the
    /// paragraph's TEXT, returning the paragraph range that survives.
    private static func removingBakedListPrefix(
        in text: NSMutableAttributedString,
        paragraphRange: NSRange
    ) -> NSRange {
        guard paragraphRange.length > 0,
              let attrs = text.attributesIfInBounds(at: paragraphRange.location),
              attrs[.markdownListType] != nil else { return paragraphRange }
        let paragraph = (text.string as NSString).substring(with: paragraphRange)
        let prefixLength = bakedListPrefixLength(of: paragraph)
        guard prefixLength > 0 else { return paragraphRange }
        text.replaceCharacters(
            in: NSRange(location: paragraphRange.location, length: prefixLength),
            with: ""
        )
        return NSRange(location: paragraphRange.location, length: paragraphRange.length - prefixLength)
    }

    /// UTF-16 length of a baked list prefix at the start of `string`: `• `,
    /// `☐ `/`☑ `, or `<digits>. `, each with one optional trailing space.
    /// Mirrors the serializer's `bakedListPrefixUTF16Length`.
    private static func bakedListPrefixLength(of string: String) -> Int {
        let scalars = string.unicodeScalars
        var index = scalars.startIndex
        guard index < scalars.endIndex else { return 0 }
        var length: Int
        let first = scalars[index].value
        if first == 0x2022 || first == 0x2610 || first == 0x2611 { // • ☐ ☑
            length = 1
            index = scalars.index(after: index)
        } else {
            var digits = 0
            while index < scalars.endIndex, (0x30...0x39).contains(scalars[index].value) {
                digits += 1
                index = scalars.index(after: index)
            }
            guard digits > 0, index < scalars.endIndex, scalars[index] == "." else { return 0 }
            index = scalars.index(after: index)
            length = digits + 1
        }
        if index < scalars.endIndex, scalars[index] == " " { length += 1 }
        return length
    }

    /// Every paragraph range the (possibly multi-paragraph) `range` touches.
    private static func paragraphRanges(in text: NSAttributedString, covering range: NSRange) -> [NSRange] {
        let ns = text.string as NSString
        var out: [NSRange] = []
        var location = range.location
        while true {
            let paragraph = ns.safeParagraphRange(at: location)
            if paragraph.length == 0 { break }
            out.append(paragraph)
            let next = NSMaxRange(paragraph)
            if next <= location || next >= NSMaxRange(range) { break }
            location = next
        }
        return out
    }

    // MARK: - Thematic break shortcut (EXP-1018)

    /// The paragraph content a keystroke turns into a thematic break: typing
    /// the third `-` of a lone `---` on a plain paragraph (web's TipTap input
    /// rule). iOS smart punctuation folds `--` into `—`, so `—` + `-` counts
    /// too. Returns the content range (without its newline) or `nil`.
    public static func thematicBreakShortcutRange(
        in text: NSAttributedString,
        replacing range: NSRange,
        with replacement: String
    ) -> NSRange? {
        guard replacement == "-", range.length == 0, range.location <= text.length else { return nil }
        let ns = text.string as NSString
        let para = ns.safeParagraphRange(at: range.location)
        var end = NSMaxRange(para)
        while end > para.location, ns.character(at: end - 1) == 0x0A || ns.character(at: end - 1) == 0x0D {
            end -= 1
        }
        guard end == range.location else { return nil }
        let content = NSRange(location: para.location, length: end - para.location)
        let typed = ns.substring(with: content)
        guard typed == "--" || typed == "\u{2014}" else { return nil }
        let attrs = text.attributes(at: content.location, effectiveRange: nil)
        guard !lineFormatKeys.contains(where: { attrs[$0] != nil }),
              !isCodeRun(attrs),
              attrs[.markdownThematicBreak] == nil else { return nil }
        return content
    }

    /// Replaces `content` (from `thematicBreakShortcutRange`) with a thematic
    /// break and returns the caret location: the start of the next line, a
    /// fresh body line appended when the break ends the text.
    public static func applyThematicBreak(
        to text: NSMutableAttributedString,
        content: NSRange
    ) -> Int {
        let glyph = NSAttributedString(
            string: MarkdownStyle.thematicBreakGlyph, attributes: MarkdownStyle.thematicBreakAttributes)
        text.replaceCharacters(in: content, with: glyph)
        let after = content.location + glyph.length
        let ns = text.string as NSString
        if after < ns.length, ns.character(at: after) == 0x0A {
            return after + 1
        }
        text.insert(NSAttributedString(string: "\n", attributes: MarkdownStyle.baseAttributes), at: after)
        return after + 1
    }

    /// The span a deletion of `range` really removes when it touches a
    /// thematic break (a glyph char, or the newline joining the break to a
    /// neighbour): the glyph itself plus exactly ONE of its newlines, the
    /// one the deletion touched, else the one after it, else the one before.
    /// A partial `──` or a neighbour merged onto the glyph line would save as
    /// literal text. The atom is the GLYPH's own range, never the attribute
    /// run's: text that inherited the marker (typed with leaked typing
    /// attributes) is the paragraph below and stays. `nil` when no break is
    /// touched.
    public static func thematicBreakDeletionRange(
        in text: NSAttributedString,
        deleting range: NSRange
    ) -> NSRange? {
        guard range.length > 0, NSMaxRange(range) <= text.length else { return nil }
        let window = NSRange(
            location: max(0, range.location - 1),
            length: min(text.length, NSMaxRange(range) + 1) - max(0, range.location - 1))
        let ns = text.string as NSString
        let glyphLength = (MarkdownStyle.thematicBreakGlyph as NSString).length
        var found: NSRange?
        text.enumerateAttribute(.markdownThematicBreak, in: window) { value, run, stop in
            guard value as? Bool == true else { return }
            var full = NSRange()
            _ = text.attribute(.markdownThematicBreak, at: run.location,
                               longestEffectiveRange: &full,
                               in: NSRange(location: 0, length: text.length))
            // The rule = the glyph at the run's start; a run that grew past
            // it (a newline or text carrying the marker) is not the rule.
            var line = full
            if full.length > glyphLength,
               ns.substring(with: NSRange(location: full.location, length: glyphLength))
                == MarkdownStyle.thematicBreakGlyph {
                line = NSRange(location: full.location, length: glyphLength)
            }
            if range.location <= NSMaxRange(line), NSMaxRange(range) >= line.location {
                found = line
                stop.pointee = true
            }
        }
        guard let line = found else { return nil }
        // Text on the glyph line after the rule reads as the paragraph below:
        // only the rule goes, and a Backspace at the glyph's start keeps the
        // newline that separates that text from the paragraph above.
        if NSMaxRange(line) < ns.length, ns.character(at: NSMaxRange(line)) != 0x0A {
            // Deleting inside that text, even its first character, leaves the rule.
            guard range.location < NSMaxRange(line) else { return nil }
            if line.location > 0, range == NSRange(location: line.location - 1, length: 1) {
                return line
            }
            return NSUnionRange(line, range)
        }
        let atom: NSRange
        if NSMaxRange(range) <= line.location, line.location > 0 {
            atom = NSRange(location: line.location - 1, length: line.length + 1)
        } else if NSMaxRange(line) < ns.length, ns.character(at: NSMaxRange(line)) == 0x0A {
            atom = NSRange(location: line.location, length: line.length + 1)
        } else if line.location > 0 {
            atom = NSRange(location: line.location - 1, length: line.length + 1)
        } else {
            atom = line
        }
        return NSUnionRange(atom, range)
    }

    private static func fontRemovingBold(_ font: PlatformFont) -> PlatformFont {
        fontRemoving(.traitBold, from: font)
    }

    private static func fontRemovingItalic(_ font: PlatformFont) -> PlatformFont {
        fontRemoving(.traitItalic, from: font)
    }

    private static func fontRemoving(
        _ trait: UIFontDescriptor.SymbolicTraits,
        from font: PlatformFont
    ) -> PlatformFont {
        // #EXP-2221: Inter's marks are its face (and slant), not traits
        // CoreText can strip: rebuild the face without the one removed.
        if let inter = InterFont.style(of: font as CTFont) {
            let weight = trait == .traitBold && inter.weight >= 600 ? 400 : inter.weight
            let italic = trait == .traitItalic ? false : inter.italic
            if weight == inter.weight && italic == inter.italic { return font }
            return .inter(size: font.pointSize, cssWeight: weight, italic: italic)
        }
        let descriptor = font.fontDescriptor
        var traits = descriptor.symbolicTraits
        guard traits.contains(trait) else { return font }
        traits.remove(trait)
        // `withSymbolicTraits` returns nil for descriptors it cannot resolve;
        // rebuilding a plain face of the same size is the safe fallback
        // (the mark is gone either way, which is what the user asked for).
        guard let newDescriptor = descriptor.withSymbolicTraits(traits) else {
            return expFont(traits: traits, size: font.pointSize) ?? .inter(size: font.pointSize)
        }
        return PlatformFont(descriptor: newDescriptor, size: font.pointSize)
    }
}
