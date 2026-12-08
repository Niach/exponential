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

/// #EXP-2625 (capture only, `-uiTestingStyleguide board-scope-select`): New
/// issue's board Select open on its resolved default, the picked board
/// carrying its reason hint (`Last used`) as its description.
struct BoardScopeSelectSpecimen: View {
    @State private var value = ScopePicker.Value(teamId: "t1", boardId: "b1")
    @State private var open = true

    private static let world = ScopePicker.World(
        teams: [
            ScopePicker.Team(id: "t1", name: "Exponential"),
            ScopePicker.Team(id: "t2", name: "Feedback"),
        ],
        boards: [
            ScopePicker.Board(id: "b1", teamId: "t1", name: "Exponential", prefix: "EXP", sortOrder: 0, icon: "code"),
            ScopePicker.Board(id: "b2", teamId: "t1", name: "Desktop", prefix: "EDE", sortOrder: 1),
            ScopePicker.Board(id: "b3", teamId: "t2", name: "Feedback", prefix: "FEED", sortOrder: 0),
        ]
    )

    var body: some View {
        ScopePickerControl(
            world: Self.world,
            mode: .teamBoard,
            value: value,
            reason: value.boardId == "b1" ? "recent" : nil,
            open: $open
        ) { picked in value = picked }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(16)
    }
}
