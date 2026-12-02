import SwiftUI

// #EXP-2303 (catalog/layout.json `touchTarget`, fixtures/touch-targets.json):
// on the PHONE form factor an interactive control smaller than the touch
// target keeps its painted box and gets an invisible hit area centred on it,
// grown to the target on each axis that is short. SwiftUI draws it as the
// control's CONTENT SHAPE (hit testing only: the frame, the layout and the
// paint never move); a wide surface keeps the box's own shape.

/// `catalog/layout.json` `touchTarget` (pt; mirrored, `TouchTargetTests`
/// checks it against the generated catalog).
let touchTargetSize: CGFloat = 44

/// Text entry is its own target: these components' fields never grow one
/// (`TOUCH_TARGET_EXEMPT`; `touchShape` skips every `isTextField`).
let touchTargetExempt: [String] = ["Input", "Textarea", "NumberField", "ChipInput"]

/// How far the hit area reaches past each edge of the painted box (pt, >= 0).
struct TouchOutsets: Equatable, Sendable {
    var horizontal: CGFloat
    var vertical: CGFloat
}

/// The hit area's outsets for a control of this box; nil = none (a wide
/// surface, or a box already at least the target on both axes). The twin
/// of src/touch-target.ts `touchHitArea`.
func touchHitArea(width: CGFloat, height: CGFloat, formFactor: SurfaceSettings.FormFactor, target: CGFloat = touchTargetSize) -> TouchOutsets? {
    guard formFactor == .phone else { return nil }
    let horizontal = max(0, (target - width) / 2)
    let vertical = max(0, (target - height) / 2)
    return horizontal == 0 && vertical == 0 ? nil : TouchOutsets(horizontal: horizontal, vertical: vertical)
}

/// A control's content shape: `base` (the box's own outline) when there is
/// no hit area, else the box grown by `outsets` (centred), less the
/// `exclusions` (other controls' painted boxes in the box's coordinates: a
/// direct hit on another control wins over the grown area), the box itself
/// always kept.
struct TouchTargetShape<Base: Shape>: Shape {
    var base: Base
    var outsets: TouchOutsets?
    var exclusions: [CGRect] = []

    func path(in rect: CGRect) -> Path {
        guard let o = outsets else { return base.path(in: rect) }
        var grown = Path(rect.insetBy(dx: -o.horizontal, dy: -o.vertical))
        guard !exclusions.isEmpty else { return grown }
        for e in exclusions { grown = grown.subtracting(Path(e)) }
        return grown.union(base.path(in: rect))
    }
}

extension SurfaceModel {
    /// #EXP-2303: the surface's form factor (src/style.ts `formFactorOf`):
    /// the host's when set, else `phone` below the theme's
    /// `$breakpoint.md` (768 by default), else `wide`.
    var formFactor: SurfaceSettings.FormFactor {
        if let f = settings.formFactor { return f }
        return Double(width) < (theme?.breakpoint("md") ?? 768) ? .phone : .wide
    }

    /// The content shape of the interactive node at `index` (`size` = its
    /// painted box): its grown hit area on a phone, less the boxes of the
    /// siblings it reaches over (web's `::after` sits under the parent's
    /// other children); a text field (the field is the target) or a wide
    /// surface keeps `base`.
    func touchShape<S: Shape>(_ index: Int, size: CGSize, base: S) -> TouchTargetShape<S> {
        // `isTextField` = the `touchTargetExempt` fields (plus the Composer
        // and the pickers' search fields, text entry too).
        guard let n = node(index), !n.isTextField,
              let o = touchHitArea(width: size.width, height: size.height, formFactor: formFactor)
        else { return TouchTargetShape(base: base, outsets: nil) }
        let own = frame(index)
        let reach = own.insetBy(dx: -o.horizontal, dy: -o.vertical)
        var exclusions: [CGRect] = []
        if let p = n.parent, let kids = children[safe: p], let at = kids.firstIndex(of: index) {
            // The neighbours in paint order (a windowed list holds many;
            // the boxes a 44 pt reach can touch sit next to the control).
            for k in kids[max(0, at - Self.touchNeighbours)..<min(kids.count, at + Self.touchNeighbours + 1)] where k != index {
                guard let s = node(k), !s.hidden, s.layer == n.layer else { continue }
                let st = style(k)
                guard !st.pointerNone, !st.invisible else { continue }
                let f = frame(k)
                guard f.width > 0, f.height > 0, f.intersects(reach) else { continue }
                exclusions.append(f.offsetBy(dx: -own.minX, dy: -own.minY))
            }
        }
        return TouchTargetShape(base: base, outsets: o, exclusions: exclusions)
    }

    /// How many siblings on each side `touchShape` checks.
    static let touchNeighbours = 32
}
