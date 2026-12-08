import ExpCore
import ExpUI
import SwiftUI

// #EXP-2426 (device-sandbox.json THE BADGE, web `sandboxBadgeNode`, Android
// `CatalogBadge`, desktop `catalog_badge`): THE catalog Badge (`outline` +
// an icon), painted by the core catalog like the team-setup devices step's
// (#EXP-2349, `SetupDeviceNameLine`), sized to its own laid-out width so it
// never truncates or shrinks. ExpUI's `CatalogOutlineBadge` draws it once
// `register()` ran. #EXP-2582: the Saturated badge (`destructive`) and the
// Lanes rows' badges (`secondary` / `outline`, no icon) are the same Badge.

struct CatalogBadge: View {
    let text: String
    var icon: String? = nil
    var variant = "outline"

    @State private var handle = CiSurfaceHandle()
    @State private var laid: CGFloat = 0
    @State private var surfaceId = "catalog-badge-\(UUID().uuidString.prefix(8))"

    /// Laid-out widths per icon + text: a surface has no intrinsic width.
    @MainActor private static var widths: [String: CGFloat] = [:]
    /// The width before the first layout.
    private static let guess: CGFloat = 112

    private var key: String { "\(variant)|\(icon ?? "")|\(text)" }
    private var badgeId: String { "\(surfaceId)-badge" }

    static func register() {
        CatalogBadgeHost.paint = { text, icon in AnyView(CatalogBadge(text: text, icon: icon)) }
    }

    var body: some View {
        CiSurface(surfaceId: surfaceId, tree: tree, handle: handle) { _, _, _ in }
            .frame(width: laid > 0 ? laid : Self.widths[key] ?? Self.guess, alignment: .leading)
            .onGeometryChange(for: CGSize.self) { $0.size } action: { _ in measure() }
            .onChange(of: key) { _, _ in laid = 0 }
    }

    private func measure() {
        guard let width = handle.frame(of: badgeId)?.width, width > 0 else { return }
        let next = ceil(width)
        Self.widths[key] = next
        if next != laid { laid = next }
    }

    private var tree: CardJSON {
        .object([
            // A horizontal Stack, so the Badge hugs its text.
            "id": .string(surfaceId),
            "component": .string("Stack"),
            "props": .object(["direction": .string("horizontal"), "gap": .string("none")]),
            "children": .array([.object([
                "id": .string(badgeId),
                "component": .string("Badge"),
                "props": .object(
                    ["text": .string(text), "variant": .string(variant)]
                        .merging(icon.map { ["icon": .string($0)] } ?? [:]) { a, _ in a }
                ),
                "style": .object(["flexShrink": .number(0)]),
            ])]),
        ])
    }
}
