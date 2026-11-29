import CoreText
import SwiftUI

#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

/// #EXP-2215: Inter, the `exponential` theme's `type.family.sans` and the
/// face web and desktop draw. The package bundles the five faces
/// (`Resources/Fonts`, the same files as apps/desktop/assets/fonts, SIL OFL
/// 1.1: `OFL-Inter.txt` beside them) ONCE: genUI resolves `Inter` to them
/// when the host registered none, and an app draws its own text through
/// `Font.inter` / `PlatformInter.font`, never a second copy.
///
/// #EXP-2221 italic: `Inter-Italic` (400, desktop's only italic) draws every
/// italic under 500; a heavier italic is that weight's upright face slanted
/// at Inter-Italic's own angle (`slant`), the way web, which loads no Inter
/// italic, slants each weight, so a bold italic stays bold and keeps the
/// bold advances.
public enum InterFont {
    /// The family name themes ask for.
    public static let family = "Inter"
    /// The bundled faces (400, 500, 600, 700, then the 400 italic).
    public static let files = ["Inter-Regular", "Inter-Medium", "Inter-SemiBold", "Inter-Bold", italicFace]
    /// The italic face's PostScript name (CSS weight 400).
    public static let italicFace = "Inter-Italic"

    /// The bundled files' URLs.
    public static var urls: [URL] {
        files.compactMap { Bundle.module.url(forResource: $0, withExtension: "ttf", subdirectory: "Fonts") }
    }

    private static let registered: Bool = {
        var ok = true
        for url in urls {
            var error: Unmanaged<CFError>?
            if CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error) { continue }
            if let e = error?.takeRetainedValue(), CFErrorGetCode(e) == CTFontManagerError.alreadyRegistered.rawValue { continue }
            ok = false
        }
        return ok
    }()

    /// Register the bundled faces with the process (once; every `Font.inter`
    /// call does it). False when CoreText refused a file.
    @discardableResult
    public static func register() -> Bool { registered }

    /// The PostScript name of the bundled face for a CSS weight (CSS font
    /// matching over 400 / 500 / 600 / 700).
    public static func postScriptName(weight: Int) -> String {
        switch weight {
        case ..<500: "Inter-Regular"
        case ..<600: "Inter-Medium"
        case ..<700: "Inter-SemiBold"
        default: "Inter-Bold"
        }
    }

    /// A SwiftUI weight as a CSS weight.
    public static func cssWeight(_ weight: Font.Weight) -> Int {
        switch weight {
        case .ultraLight: 200
        case .thin: 100
        case .light: 300
        case .medium: 500
        case .semibold: 600
        case .bold: 700
        case .heavy: 800
        case .black: 900
        default: 400
        }
    }

    /// The face for a CSS weight and style, and whether it is slanted:
    /// italic under 500 = `Inter-Italic`, heavier = the weight's face slanted.
    public static func face(weight: Int, italic: Bool) -> (postScriptName: String, slanted: Bool) {
        guard italic else { return (postScriptName(weight: weight), false) }
        return weight < 500 ? (italicFace, false) : (postScriptName(weight: weight), true)
    }

    /// The shear a slanted face draws with: `Inter-Italic`'s `post`
    /// italicAngle (-9.4°), as a text matrix (x += c·y).
    public static let slant: CGAffineTransform = {
        register()
        let angle = CTFontGetSlantAngle(CTFontCreateWithName(italicFace as CFString, 12, nil))
        return CGAffineTransform(a: 1, b: 0, c: CGFloat(tan(-angle * .pi / 180)), d: 1, tx: 0, ty: 0)
    }()

    /// The CoreText font for a CSS weight, size and style (`face`). A
    /// slanted face carries no italic trait (CoreText derives traits from
    /// the file): `isItalic` reads the slant too.
    public static func ctFont(weight: Int, size: CGFloat, italic: Bool) -> CTFont {
        register()
        let (name, slanted) = face(weight: weight, italic: italic)
        let descriptor = CTFontDescriptorCreateWithNameAndSize(name as CFString, 0)
        guard slanted else { return CTFontCreateWithFontDescriptor(descriptor, size, nil) }
        var matrix = slant
        return CTFontCreateWithFontDescriptor(descriptor, size, &matrix)
    }

    /// A bundled face's CSS weight and style (a slanted one italic), nil
    /// for any other font.
    public static func style(of font: CTFont) -> (weight: Int, italic: Bool)? {
        let slanted = CTFontGetMatrix(font).c != 0
        switch CTFontCopyPostScriptName(font) as String {
        case "Inter-Regular": return (400, slanted)
        case "Inter-Medium": return (500, slanted)
        case "Inter-SemiBold": return (600, slanted)
        case "Inter-Bold": return (700, slanted)
        case italicFace: return (400, true)
        default: return nil
        }
    }

    /// Whether a font draws italic: an italic face, or one slanted by `ctFont`.
    public static func isItalic(_ font: CTFont) -> Bool {
        CTFontGetSymbolicTraits(font).contains(.traitItalic) || CTFontGetMatrix(font).c != 0
    }
}

extension Font {
    /// Inter at `size` pt and `weight`. With `relativeTo`, the size scales
    /// with Dynamic Type like that text style. `.weight(_:)`, `.bold()` and
    /// `.fontWeight(_:)` pick the family's other faces; `.italic()` on a
    /// regular one picks `Inter-Italic`. A heavier italic is `italic: true`
    /// here (SwiftUI's `.italic()` finds no bold italic face and stays
    /// upright): the weight's face slanted like `InterFont.face`.
    public static func inter(size: CGFloat, weight: Font.Weight = .regular, italic: Bool = false, relativeTo style: Font.TextStyle? = nil) -> Font {
        InterFont.register()
        let css = InterFont.cssWeight(weight)
        if italic, InterFont.face(weight: css, italic: true).slanted {
            #if canImport(UIKit)
            let scaled = style.map { UIFontMetrics(forTextStyle: PlatformInter.uiStyle($0)).scaledValue(for: size) } ?? size
            #else
            let scaled = size
            #endif
            return Font(InterFont.ctFont(weight: css, size: scaled, italic: true))
        }
        let base: Font = style.map { .custom(InterFont.family, size: size, relativeTo: $0) } ?? .custom(InterFont.family, fixedSize: size)
        let weighted = weight == .regular ? base : base.weight(weight)
        return italic ? weighted.italic() : weighted
    }
}

#if canImport(UIKit)
/// Inter as a platform font (TextKit runs, UIKit appearances).
public enum PlatformInter {
    /// Inter at `size` and a UIKit weight; with `relativeTo`, scaled by
    /// that text style's `UIFontMetrics` (Dynamic Type).
    public static func font(size: CGFloat, weight: UIFont.Weight = .regular, italic: Bool = false, relativeTo style: UIFont.TextStyle? = nil) -> UIFont {
        InterFont.register()
        let css = weight.rawValue >= UIFont.Weight.bold.rawValue ? 700 : weight.rawValue >= UIFont.Weight.semibold.rawValue ? 600 : weight.rawValue >= UIFont.Weight.medium.rawValue ? 500 : 400
        let (name, slanted) = InterFont.face(weight: css, italic: italic)
        var attributes: [UIFontDescriptor.AttributeName: Any] = [.name: name]
        if slanted { attributes[.matrix] = NSValue(cgAffineTransform: InterFont.slant) }
        let font = UIFont(descriptor: UIFontDescriptor(fontAttributes: attributes), size: size)
        return style.map { UIFontMetrics(forTextStyle: $0).scaledFont(for: font) } ?? font
    }

    static func uiStyle(_ style: Font.TextStyle) -> UIFont.TextStyle {
        switch style {
        case .largeTitle: .largeTitle
        case .title: .title1
        case .title2: .title2
        case .title3: .title3
        case .headline: .headline
        case .body: .body
        case .callout: .callout
        case .subheadline: .subheadline
        case .footnote: .footnote
        case .caption: .caption1
        case .caption2: .caption2
        @unknown default: .body
        }
    }
}
#elseif canImport(AppKit)
/// Inter as a platform font (TextKit runs).
public enum PlatformInter {
    public static func font(size: CGFloat, weight: NSFont.Weight = .regular, italic: Bool = false) -> NSFont {
        InterFont.register()
        let css = weight.rawValue >= NSFont.Weight.bold.rawValue ? 700 : weight.rawValue >= NSFont.Weight.semibold.rawValue ? 600 : weight.rawValue >= NSFont.Weight.medium.rawValue ? 500 : 400
        let (name, slanted) = InterFont.face(weight: css, italic: italic)
        var attributes: [NSFontDescriptor.AttributeName: Any] = [.name: name]
        if slanted { attributes[.matrix] = AffineTransform(m11: 1, m12: 0, m21: InterFont.slant.c, m22: 1, tX: 0, tY: 0) }
        return NSFont(descriptor: NSFontDescriptor(fontAttributes: attributes), size: size) ?? .systemFont(ofSize: size, weight: weight)
    }
}
#endif
