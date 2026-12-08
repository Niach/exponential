import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2625 (capture only, `-uiTestingStyleguide composer-scope-select`):
/// THE composer card with its team scope (the Assistant's multi pick) and
/// the genUI Select's sheet open over it.
struct ScopeSelectSpecimen: View {
    @State private var teamIds: [String]? = ["t1", "t3"]
    @State private var open = true

    private static let world = ScopePicker.World(
        teams: [
            ScopePicker.Team(id: "t1", name: "Exponential"),
            ScopePicker.Team(id: "t2", name: "Feedback"),
            ScopePicker.Team(id: "t3", name: "Ops"),
        ],
        boards: []
    )

    var body: some View {
        GlassComposer(isOpaque: true, isFlat: true) {
            Text("Ask the Assistant")
                .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                .frame(minHeight: GlassComposerTokens.toolHitSize)
        } strip: {
            EmptyView()
        } tools: {
            ScopePickerControl(
                world: Self.world,
                mode: .team,
                multi: true,
                value: ScopePicker.Value(teamIds: teamIds),
                currentTeamId: "t1",
                open: $open
            ) { picked in teamIds = picked.teamIds }
        } submit: {
            GlassComposerSubmitButton(AppIcons.uiSubmit, accessibilityLabel: "Send", action: {})
        }
    }
}
