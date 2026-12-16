import CoreGraphics

/// #EDE-301: THE keyboard-focus recipe every genUI renderer paints
/// (`packages/exponential-ui/src/focus-recipe.ts`, locked by
/// `fixtures/focus-ring.json`, the `focus-ring` suite). The outline is
/// `width` pt solid, `offset` pt OUTSIDE the box, following its corners
/// (outer radius = box radius + offset + width; a square box stays square),
/// for KEYBOARD focus only: a press, a programmatic focus or an autofocused
/// field never rings. A list row (a Row root, inside a scroller that clips
/// outside paint) draws the same stroke INSIDE its edge. Colour = the theme's `ring` (a destructive Button:
/// `destructive`); under high contrast `contrastWidth` pt of `foreground`.
/// A selected Row's active marker is separate: a `markerWidth` pt bar of
/// `primary` on its leading edge (the right in rtl), full height. Widths
/// and the offset are the recipe's, never a theme's.
public enum FocusRecipe {
    public static let width: CGFloat = 1
    public static let offset: CGFloat = 1
    public static let contrastWidth: CGFloat = 2
    public static let markerWidth: CGFloat = 3
    public static let color = "ring"
    public static let destructiveColor = "destructive"
    public static let contrastColor = "foreground"
    public static let markerColor = "primary"

    public enum Target: String, Sendable { case box, button, buttonDestructive, field, row }
    public enum Origin: String, Sendable { case keyboard, pointer, autofocus, program }

    /// The outline's OUTER edge (frame + corner radius), its stroke and token.
    public struct Outline: Equatable, Sendable {
        public var frame: CGRect
        public var radius: CGFloat
        public var strokeWidth: CGFloat
        public var token: String
    }

    public struct Marker: Equatable, Sendable {
        public var frame: CGRect
        public var token: String
    }

    /// How far the outline's outer edge sits outside the box (a row: 0,
    /// its outline is inside).
    public static func reach(highContrast: Bool, target: Target = .box) -> CGFloat {
        target == .row ? 0 : offset + (highContrast ? contrastWidth : width)
    }

    /// The outer corner radius over a box corner of `radius` (0 stays 0).
    public static func outerRadius(_ radius: CGFloat, highContrast: Bool, target: Target = .box) -> CGFloat {
        radius > 0 ? radius + reach(highContrast: highContrast, target: target) : 0
    }

    /// The outline a focused control paints; nil = none (`focusOutline`).
    public static func outline(target: Target, origin: Origin?, highContrast: Bool, frame: CGRect, radius: CGFloat) -> Outline? {
        guard origin == .keyboard else { return nil }
        let r = reach(highContrast: highContrast, target: target)
        return Outline(
            frame: frame.insetBy(dx: -r, dy: -r),
            radius: outerRadius(radius, highContrast: highContrast, target: target),
            strokeWidth: highContrast ? contrastWidth : width,
            token: highContrast ? contrastColor : target == .buttonDestructive ? destructiveColor : color
        )
    }

    /// A selected row's leading bar; nil = none (`activeMarker`).
    public static func marker(target: Target, selected: Bool, rtl: Bool, frame: CGRect) -> Marker? {
        guard target == .row, selected else { return nil }
        return Marker(frame: CGRect(x: rtl ? frame.maxX - markerWidth : frame.minX, y: frame.minY, width: markerWidth, height: frame.height), token: markerColor)
    }
}
