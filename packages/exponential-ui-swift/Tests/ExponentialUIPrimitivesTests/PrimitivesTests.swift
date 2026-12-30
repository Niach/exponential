import XCTest
import SwiftUI
@testable import ExponentialUIPrimitives

final class MarkdownParseTests: XCTestCase {
    func testParsesBlocks() {
        let blocks = Markdown.parse("# Title\n\nHello **bold** and `code`.\n\n- a\n- [x] b\n\n| a | b |\n| --- | --- |\n| 1 | 2 |")
        XCTAssertEqual(blocks.count, 5)
        XCTAssertEqual(blocks[0].kind, .heading(1))
        XCTAssertEqual(blocks[1].inlines.map(\.text), ["Hello ", "bold", " and ", "code", "."])
        XCTAssertTrue(blocks[1].inlines[1].bold)
        XCTAssertTrue(blocks[1].inlines[3].code)
        XCTAssertEqual(blocks[3].kind, .listItem(marker: "•", task: true))
        XCTAssertEqual(blocks[2].listGroup, blocks[3].listGroup)
        if case let .table(header, rows) = blocks[4].kind {
            XCTAssertEqual(header.count, 2)
            XCTAssertEqual(rows.count, 1)
        } else {
            XCTFail("expected a table")
        }
    }

    /// VAPP-103 round 4: hostile inputs stay linear and bounded: unclosed
    /// destinations (`[a](` × n), unclosed labels (`[` × 100k) and labels
    /// nested past `maxNesting` (deeper `[` = text). The budgets are loose
    /// (a debug build on a loaded machine); the quadratic scan took minutes.
    func testHostileLinkInputsStayLinearAndBounded() {
        func timed(_ text: String) -> (TimeInterval, [MarkdownInline]) {
            let t0 = Date()
            let out = Markdown.parseInline(text)
            return (Date().timeIntervalSince(t0), out)
        }
        let (t1, a) = timed(String(repeating: "[a](", count: 50_000))
        XCTAssertLessThan(t1, 10)
        XCTAssertEqual(Markdown.plain(a).count, 200_000)
        XCTAssertTrue(a.allSatisfy { $0.link == nil })
        let (t2, b) = timed(String(repeating: "[", count: 100_000))
        XCTAssertLessThan(t2, 10)
        XCTAssertEqual(Markdown.plain(b).count, 100_000)
        let (t3, c) = timed(String(repeating: "[", count: 100_000) + "x" + String(repeating: "](u)", count: 100_000))
        XCTAssertLessThan(t3, 10)
        XCTAssertEqual(c.first?.link, "u", "the outer links still link")
        let (t4, d) = timed(String(repeating: "(", count: 50_000) + String(repeating: "[a](b", count: 20_000))
        XCTAssertLessThan(t4, 10)
        XCTAssertTrue(d.allSatisfy { $0.link == nil })
        // Nesting: 40 levels → the inner 8 stay text.
        let nested = String(repeating: "[", count: 40) + "x" + String(repeating: "](u)", count: 40)
        let spans = Markdown.parseInline(nested)
        XCTAssertTrue(spans.allSatisfy { $0.link == "u" })
        XCTAssertEqual(Markdown.plain(spans), String(repeating: "[", count: 8) + "x" + String(repeating: "](u)", count: 8))
        // Ordinary links are unchanged; an escaped `[` is literal (#VAPP-258).
        let ok = Markdown.parseInline("a [b [c]](https://x/A_(b)) \\[d](e) [f](g h) [i](\\(j)")
        XCTAssertEqual(ok.compactMap(\.link), ["https://x/A_(b)", "(j"])
        XCTAssertEqual(Markdown.plain(ok), "a b [c] [d](e) [f](g h) i")
    }

    func testInlineRules() {
        XCTAssertEqual(Markdown.parseInline("snake_case_name").map(\.text), ["snake_case_name"])
        let link = Markdown.parseInline("see [docs](https://x.y) now")
        XCTAssertEqual(link[1].link, "https://x.y")
        XCTAssertEqual(Markdown.plainText("# A\n\nb *c*"), "A\nb c")
    }

    /// VAPP-103: destinations balance parentheses like CommonMark and hold
    /// no whitespace.
    func testLinkDestinationsBalanceParentheses() {
        XCTAssertEqual(Markdown.parseInline("[a](https://x/A_(b))").first?.link, "https://x/A_(b)")
        XCTAssertEqual(Markdown.parseInline("[a](https://x/A_(b)) tail").map(\.text), ["a", " tail"])
        XCTAssertEqual(Markdown.parseInline("[a](https://x/\\(y) z").first?.link, "https://x/(y")
        XCTAssertEqual(Markdown.parseInline("[a](https://x y)").compactMap(\.link), [])
        XCTAssertEqual(Markdown.parseInline("[a](https://x/(open").compactMap(\.link), [], "unbalanced = no link")
        XCTAssertEqual(Markdown.parseInline("[a [b] c](u)").first?.text, "a [b] c")
        let blocks = Markdown.parse("![i](javascript:alert(3))")
        XCTAssertEqual(blocks.map(\.kind), [.image(src: "javascript:alert(3)", alt: "i")])
        // The inline parser paints an image as its alt text.
        XCTAssertEqual(Markdown.plain(Markdown.parseInline("x ![pic](https://a/(b)) y")), "x pic y")
        // #FEED-208: an image directly in a paragraph's text splits it (edges trimmed).
        let split = Markdown.parse("x ![pic](https://a/(b)) y")
        XCTAssertEqual(split.map(\.kind), [.paragraph, .image(src: "https://a/(b)", alt: "pic"), .paragraph])
        XCTAssertEqual([split[0], split[2]].map { Markdown.plain($0.inlines) }, ["x", "y"])
        // Inside a span or a list item it stays its alt text.
        XCTAssertEqual(Markdown.parse("**bold ![x](1.png)**").map { Markdown.plain($0.inlines) }, ["bold x"])
        XCTAssertEqual(Markdown.parse("- item ![x](1.png)").map { Markdown.plain($0.inlines) }, ["item x"])
    }

    func testNestedListsAndTasks() {
        let blocks = Markdown.parse("- a\n  - b\n    1. c\n    2. [ ] d\n  - [x] e\n- f\n\n1. g")
        XCTAssertEqual(blocks.map(\.depth), [0, 1, 2, 2, 1, 0, 0])
        XCTAssertEqual(blocks[2].kind, .listItem(marker: "1.", task: nil))
        XCTAssertEqual(blocks[3].kind, .listItem(marker: "2.", task: false))
        XCTAssertEqual(blocks[4].kind, .listItem(marker: "•", task: true))
        XCTAssertEqual(Markdown.plain(blocks[4].inlines), "e")
        XCTAssertEqual(Set(blocks[0...5].map(\.listGroup)).count, 1, "one list, no gaps inside")
        XCTAssertNotEqual(blocks[6].listGroup, blocks[5].listGroup)
        // One column more is no nesting.
        XCTAssertEqual(Markdown.parse("- a\n - b").map(\.depth), [0, 0])
        // Nested items indent one listIndent per level.
        let s = MarkdownStyles(body: MarkdownTextSpec(size: 14, lineHeight: 20, weight: 400, family: nil))
        XCTAssertEqual(s.listInset(blocks[2]), s.listIndent * 3)
    }

    func testImagesResolveAgainstThePolicy() {
        let blocks = Markdown.parse("![ok](https://a/p.png)\n\n![no](file:///etc/passwd)\n\n![](javascript:x)")
        let resolved = Markdown.resolveImages(blocks) { $0.hasPrefix("https:") }
        XCTAssertEqual(resolved.map(\.kind), [.image(src: "https://a/p.png", alt: "ok"), .paragraph])
        XCTAssertEqual(Markdown.plain(resolved[1].inlines), "no")
        let linked = Markdown.mapLinks(Markdown.parse("[a](https://ok) [b](javascript:x)")) { $0.hasPrefix("https:") ? $0 : nil }
        XCTAssertEqual(linked[0].inlines.compactMap(\.link), ["https://ok"])
        XCTAssertEqual(Markdown.plain(linked[0].inlines), "a b")
    }

    /// #EXP-1629: `fixtures/avatar.json` replayed: the palette, the fill
    /// alpha, the FNV-1a hue per seed and the initials per name.
    func testAvatarRule() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()  // Tests/ExponentialUIPrimitivesTests/
            .deletingLastPathComponent()  // Tests/
            .deletingLastPathComponent()  // packages/exponential-ui-swift/
            .deletingLastPathComponent()  // packages/
            .appendingPathComponent("exponential-ui/fixtures/avatar.json")
        let json = try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any])
        let palette = try XCTUnwrap(json["palette"] as? [String])
        XCTAssertEqual(AvatarFallback.palette, palette.map { RGBA(hex: $0)! })
        XCTAssertEqual(AvatarFallback.paletteLight, try XCTUnwrap(json["paletteLight"] as? [String]).map { RGBA(hex: $0)! })
        XCTAssertEqual(AvatarFallback.fillAlpha, try XCTUnwrap(json["fillAlpha"] as? Double))
        let hues = try XCTUnwrap(json["hues"] as? [[Any]])
        XCTAssertFalse(hues.isEmpty)
        for row in hues {
            let seed = try XCTUnwrap(row[0] as? String), want = try XCTUnwrap(row[1] as? Int)
            XCTAssertEqual(AvatarFallback.hueIndex(seed), want, "hue of `\(seed)`")
            let tint = AvatarFallback.tint(seed: seed)
            XCTAssertEqual(tint.ink, AvatarFallback.palette[want])
            XCTAssertEqual(tint.fill.a, AvatarFallback.fillAlpha)
        }
        let keys = try XCTUnwrap(json["keys"] as? [[String: Any]])
        XCTAssertFalse(keys.isEmpty)
        for row in keys {
            let label = try XCTUnwrap(row["case"] as? String)
            let key = AvatarFallback.hueKey(id: row["id"] as? String, name: row["name"] as? String, email: row["email"] as? String)
            XCTAssertEqual(key, row["key"] as? String, label)
            XCTAssertEqual(key.map(AvatarFallback.hueIndex), row["hue"] as? Int, label)
        }
        let initials = try XCTUnwrap(json["initials"] as? [[String]])
        XCTAssertFalse(initials.isEmpty)
        for row in initials {
            XCTAssertEqual(AvatarFallback.initials(row[0]), row[1], "initials of `\(row[0])`")
        }
        XCTAssertEqual(RGBA(hex: "#ff0000")?.r, 1)
        XCTAssertEqual(RGBA(hex: "#0f0")?.g, 1)
        XCTAssertNil(RGBA(hex: "red"))
    }
}

/// EXP-1274: the two empty-state sizes match `empty-state.json` `sizes`.
final class EmptyStateSizeTests: XCTestCase {
    private func fixtureSizes() throws -> [String: [String: Double]] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()  // Tests/ExponentialUIPrimitivesTests/
            .deletingLastPathComponent()  // Tests/
            .deletingLastPathComponent()  // packages/exponential-ui-swift/
            .deletingLastPathComponent()  // packages/
            .appendingPathComponent("domain-contract/fixtures/empty-state.json")
        let json = try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any])
        return try XCTUnwrap(json["sizes"] as? [String: [String: Double]])
    }

    func testPageSizeMatchesTheFixture() throws {
        let page = try XCTUnwrap(try fixtureSizes()["page"])
        XCTAssertEqual(EmptyStateSize.page.disc.map(Double.init), page["disc"])
        XCTAssertEqual(Double(EmptyStateSize.page.glyph), page["glyph"])
        XCTAssertEqual(Double(EmptyStateSize.page.paddingY), page["paddingY"])
        XCTAssertEqual(EmptyStateSize.page.maxWidth.map(Double.init), page["maxWidth"])
        XCTAssertEqual(Double(EmptyStateSize.page.gap), page["gap"])
    }

    func testListSizeMatchesTheFixture() throws {
        let list = try XCTUnwrap(try fixtureSizes()["list"])
        XCTAssertNil(EmptyStateSize.list.disc, "a list state draws the bare glyph")
        XCTAssertNil(EmptyStateSize.list.maxWidth)
        XCTAssertEqual(Double(EmptyStateSize.list.glyph), list["glyph"])
        XCTAssertEqual(Double(EmptyStateSize.list.paddingY), list["paddingY"])
        XCTAssertEqual(Double(EmptyStateSize.list.gap), list["gap"])
        XCTAssertEqual(Set(EmptyStateSize.allCases.map(\.rawValue)), Set(try fixtureSizes().keys))
    }
}

/// EXP-1280: the ChoiceTiles primitive's geometry IS plan-card.json `tiles`
/// (the app's picture tiles and the painter's recipe share it ×4).
final class ChoiceTilesStyleTests: XCTestCase {
    func testDefaultsMatchThePlanCardTiles() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()   // Tests/ExponentialUIPrimitivesTests/
            .deletingLastPathComponent()   // Tests/
            .deletingLastPathComponent()   // packages/exponential-ui-swift/
            .deletingLastPathComponent()   // packages/
            .appendingPathComponent("domain-contract/fixtures/plan-card.json")
        let fixture = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let tiles = try XCTUnwrap(fixture["tiles"] as? [String: Double])
        let style = ChoiceTilesStyle()
        XCTAssertEqual(Double(style.columns), tiles["columns"])
        XCTAssertEqual(Double(style.gap), tiles["gap"])
        XCTAssertEqual(Double(style.radius), tiles["radius"])
        XCTAssertEqual(Double(style.padding), tiles["padding"])
        XCTAssertEqual(Double(style.pictureAspect), tiles["pictureAspect"])
        XCTAssertEqual(Double(style.selectedRing), tiles["selectedRing"])
        XCTAssertEqual(Double(style.pictureRadius), tiles["pictureRadius"])
        XCTAssertEqual(Double(style.strokeWidth), tiles["stroke"])
        XCTAssertEqual(Double(style.placeholderGlyph), tiles["placeholderGlyph"])
        XCTAssertEqual(Double(style.labelGap), tiles["labelGap"])
        XCTAssertEqual(Double(style.descriptionGap), tiles["labelGap"])
        XCTAssertEqual(style.inertOpacity, tiles["inertOpacity"])
        XCTAssertEqual(style.placeholderOpacity, 0.6)
        // #EXP-2421: Inter at the theme's type scale (recipe label 14 / 500, description 12 / 400).
        XCTAssertEqual(style.labelFont, .inter(size: 14, weight: .medium))
        XCTAssertEqual(style.descriptionFont, .inter(size: 12))
        // The recipe's fills ride the theme tokens.
        let tokens = PrimitiveTokens(card: .red, accent: .green, secondary: .blue)
        let themed = ChoiceTilesStyle.default(tokens)
        XCTAssertEqual(themed.tileFill, .red)
        XCTAssertEqual(themed.tileFillSelected, .green)
        XCTAssertEqual(themed.tileFillHover, .blue)
        XCTAssertEqual(ChoiceTilesStyle.default(PrimitiveTokens()).radius, style.radius)
        var serif = PrimitiveTokens(sansFamily: nil)
        serif.type.sm = 15
        XCTAssertEqual(ChoiceTilesStyle.default(serif).labelFont, .system(size: 15, weight: .medium))
    }
}

/// #EXP-2421: the primitives set text in the tokens' sans at the theme's
/// type scale (EmptyState, Kbd, ChoiceTiles), never a fixed system font.
final class PrimitiveTypeTests: XCTestCase {
    func testDefaultsAreTheExponentialThemesType() {
        let t = PrimitiveTokens.system
        XCTAssertEqual(t.sansFamily, InterFont.family)
        XCTAssertEqual([t.type.xs, t.type.sm, t.type.base, t.type.lg, t.type.xl], [12, 14, 16, 18, 20])
        XCTAssertEqual([t.type.regular, t.type.medium, t.type.semibold, t.type.bold], [400, 500, 600, 700])
        XCTAssertEqual(PrimitiveType.fontWeight(500), .medium)
        XCTAssertEqual(PrimitiveType.fontWeight(600), .semibold)
    }

    func testEmptyStateFontsRideTheScale() {
        let fonts = EmptyStateFonts.standard
        XCTAssertEqual(fonts.title, .inter(size: 18, weight: .semibold))
        XCTAssertEqual(fonts.description, .inter(size: 14))
        XCTAssertEqual(fonts.listTitle, .inter(size: 14))
        var big = PrimitiveTokens()
        big.type.lg = 20
        XCTAssertEqual(EmptyStateFonts(big).title, .inter(size: 20, weight: .semibold))
    }
}

/// The DisclosureHeader content slot matches web's `DisclosureHeader`
/// (`chevron: leading | trailing`, right when folded, down when open); the
/// title form keeps its trailing chevron.
final class DisclosureHeaderTests: XCTestCase {
    func testChevronSidesMatchTheWebPrimitive() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()   // Tests/ExponentialUIPrimitivesTests/
            .deletingLastPathComponent()   // Tests/
            .deletingLastPathComponent()   // packages/exponential-ui-swift/
            .deletingLastPathComponent()   // packages/
            .appendingPathComponent("exponential-ui-react/src/primitives/disclosure-header.tsx")
        let source = try String(contentsOf: url, encoding: .utf8)
        XCTAssertTrue(source.contains("chevron?: `leading` | `trailing`"))
        XCTAssertTrue(source.contains("chevron = `leading`"))
        XCTAssertEqual(DisclosureChevron.allCases.map(\.rawValue), ["leading", "trailing"])
    }

    func testContentSlotDefaultsLeadingAndTurnsRightToDown() {
        var open = false
        let binding = Binding(get: { open }, set: { open = $0 })
        let header = DisclosureHeader(isExpanded: binding) { Text("Exponential") }
        XCTAssertEqual(header.chevron, .leading)
        XCTAssertFalse(header.titled)
        XCTAssertEqual(DisclosureHeader(isExpanded: binding, chevron: .trailing) { EmptyView() }.chevron, .trailing)
        XCTAssertEqual(DisclosureHeader<Text>.glyphPaths, ["M 9 18 L 15 12 L 9 6"], "lucide chevron-right")
        XCTAssertEqual(DisclosureHeader<Text>.glyphSize, 12)
        XCTAssertEqual(DisclosureHeader<Text>.rotation(isExpanded: false), 0)
        XCTAssertEqual(DisclosureHeader<Text>.rotation(isExpanded: true), 90)
    }

    func testTitleFormIsUnchanged() {
        let header = DisclosureHeader("Tools", count: 3, isExpanded: .constant(true))
        XCTAssertTrue(header.titled)
        XCTAssertEqual(header.chevron, .trailing)
        XCTAssertEqual(header.label.title, "Tools")
        XCTAssertEqual(header.label.count, 3)
    }
}
