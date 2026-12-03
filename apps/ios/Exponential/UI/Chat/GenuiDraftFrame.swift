import ExpCore
import ExpUI
import SwiftUI

// #EXP-2331 GENUI STEP ×iOS (decision-card.json, plan-card.json GENUI
// PAGES): a genui page's inline draft, drawn by `DecisionStepBody` (the
// band's card and THE plan page) under the page's text and above its
// question: THE plan-card surface frame under the caption
// `PlanCard.genuiLabel(pin)`, the page's surface painted READ-ONLY through
// `DesignSystemSurface` with the stamped theme of the pinned version.

/// The pinned versions' stamped themes, fetched on demand by id + number
/// (`designSystems.get`) and kept: a published version is immutable.
@MainActor
@Observable
final class GenuiThemeCache {
    static let shared = GenuiThemeCache()

    enum Entry: Equatable {
        case loading
        /// The stamped theme (nil = the default) + the document's density.
        case loaded(theme: CardJSON?, density: String)
    }

    private(set) var entries: [GenuiPin: Entry] = [:]

    /// The pin's entry (not asked for yet = loading).
    func entry(_ pin: GenuiPin) -> Entry { entries[pin] ?? .loading }

    /// Fetches the pin's version once; a failed fetch = the default theme.
    func load(_ pin: GenuiPin, accountId: String, api: DesignSystemsApi) async {
        guard entries[pin] == nil else { return }
        entries[pin] = .loading
        let result = try? await api.get(accountId: accountId, id: pin.id, version: .number(pin.version))
        // A frame that left mid-fetch asks again when it shows.
        if Task.isCancelled, result == nil {
            entries[pin] = nil
            return
        }
        entries[pin] = .loaded(theme: result?.theme, density: DesignSystems.density(result?.document))
    }
}

/// THE draft frame: the caption, then the frame holding the themed surface
/// (a skeleton while the pinned version loads); an unreadable surface (not
/// A2UI 1.0) = THE inline marker.
struct GenuiDraftFrame: View {
    let genui: GenuiPage
    /// Unique per card + page (the painter's surface id).
    let surfaceKey: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.colorScheme) private var colorScheme

    private var mode: DesignSystems.Mode { colorScheme == .light ? .light : .dark }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: PlanCard.Card.surfaceRadius)
        let entry = genui.designSystem.map(GenuiThemeCache.shared.entry) ?? .loaded(theme: nil, density: "default")
        if !genui.surface.readable {
            // plan-card.json `surfaceReadableCases`: not A2UI 1.0.
            TranscriptMarkerRow(label: ChatExpress.Copy.blockFailed)
        } else {
            VStack(alignment: .leading, spacing: PlanCard.Card.surfaceLabelGap) {
                Text(PlanCard.genuiLabel(genui.designSystem))
                    .font(.expCaption2.weight(.medium))
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                Group {
                    switch entry {
                    case .loading:
                        SkeletonRows(rows: 3, rowHeight: 28, dot: false, dividers: false)
                            .padding(PlanCard.Card.surfacePadding)
                    case let .loaded(theme, density):
                        DesignSystemSurface(
                            root: genui.surface.root, data: genui.surface.data, theme: theme, mode: mode,
                            density: density, surfaceKey: surfaceKey
                        )
                        .padding(PlanCard.Card.surfacePadding)
                        .background(DesignSystemSurface.background(theme, mode: mode))
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(GlassTokens.fillRow, in: shape)
                .clipShape(shape)
                .overlay(shape.strokeBorder(GlassTokens.strokeCard, lineWidth: PlanCard.Card.pictureStroke))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(PlanCard.TestIds.genui)
            .task(id: genui.designSystem) {
                guard let pin = genui.designSystem else { return }
                await GenuiThemeCache.shared.load(pin, accountId: accountId, api: deps.designSystemsApi)
            }
        }
    }
}
