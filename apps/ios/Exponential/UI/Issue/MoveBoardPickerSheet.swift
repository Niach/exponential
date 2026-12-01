import ExpCore
import ExpUI
import SwiftUI

/// Move to board (EXP-57): pick a target, then confirm — the issue is
/// renumbered in the target board, so the move deserves an explicit yes
/// before it fires. The pick is parked by the caller and promoted once this
/// picker finished dismissing (a sheet cannot present while its sibling is
/// still animating away). EXP-893: its own file — the Work screen's `…` menu
/// and the Properties sheet's stacked child both open it.
///
/// #EXP-2265 (scope-picker.json, mode `teamBoard`): it IS THE ScopePicker
/// now, host-DRIVEN (both entry points are a menu item rather than a chip
/// the picker could wrap), over every board of every team the caller offers
/// (the issue's move: all of them, #EXP-2255), the current one checked.
struct MoveBoardPicker: View {
    @Environment(TeamState.self) private var teamState: TeamState?

    let boards: [BoardEntity]
    let selectedId: String
    let open: Binding<Bool>
    var onDismiss: (() -> Void)?
    /// The sheet's caption — the `…` item's words by default (the sheet must
    /// not read as a plain board switch); the New issue page (EXP-1170)
    /// picks its draft's board, not a move.
    var title: String = "Move to board"
    let onSelect: (BoardEntity) -> Void

    private var teams: [TeamEntity] {
        let ids = Set(boards.map(\.teamId))
        return (teamState?.teams ?? []).filter { ids.contains($0.id) }
    }

    var body: some View {
        let selected = boards.first { $0.id == selectedId }
        ScopePickerControl(
            world: ScopeWorld.world(teams: teams, boards: boards),
            mode: .teamBoard,
            value: ScopePicker.Value(teamId: selected?.teamId, boardId: selected?.id),
            hint: title,
            teamIcons: Dictionary(
                teams.compactMap { team in team.iconUrl.map { (team.id, $0) } },
                uniquingKeysWith: { first, _ in first }
            ),
            boardColors: Dictionary(
                boards.compactMap { board in board.color.map { (board.id, $0) } },
                uniquingKeysWith: { first, _ in first }
            ),
            open: open,
            hideTrigger: true,
            onDismiss: onDismiss
        ) { picked in
            guard picked.boardId != selectedId,
                  let board = boards.first(where: { $0.id == picked.boardId }) else { return }
            onSelect(board)
        }
    }
}

/// The "Move issue" confirmation (EXP-57), reusable so BOTH paths — the `…`
/// menu's picker and the one Properties stacks over itself — confirm with the
/// exact same words on their own host node (EXP-687). A same-team pick keeps
/// the plain prompt; a CROSS-TEAM pick (#EXP-2265, issue-move.json) opens the
/// move dialog fed by `issues.movePreview`: To = Team › Board, the "What
/// changes" rows, the server's refusal inline (live session / open PR) with
/// the submit disabled. A failed move is the view model's toast.
private struct MoveBoardConfirm: ViewModifier {
    @Environment(TeamState.self) private var teamState: TeamState?
    @Binding var target: BoardEntity?
    let identifier: String?
    let vm: IssueDetailViewModel?
    let onConfirm: (BoardEntity) -> Void

    @State private var preview: IssueMovePreview?
    @State private var failure: String?

    private var teamId: String? { vm?.board?.teamId }

    private func crosses(_ board: BoardEntity) -> Bool {
        teamId != nil && board.teamId != teamId
    }

    private var sameTeam: Binding<BoardEntity?> {
        Binding(get: { target.flatMap { crosses($0) ? nil : $0 } }, set: { target = $0 })
    }

    private var crossTeam: Binding<BoardEntity?> {
        Binding(get: { target.flatMap { crosses($0) ? $0 : nil } }, set: { target = $0 })
    }

    func body(content: Content) -> some View {
        // EXP-1215: the app's own alert card (`GlassAlert`), ×4.
        content
            .glassAlert(item: sameTeam) { board in
                GlassAlert(
                    prompt: Prompts.MoveIssue.copy(identifier: identifier ?? "this issue", board: board.name),
                    handlers: ["move": { onConfirm(board) }]
                )
            }
            // Each presentation on its own node (EXP-240).
            .background {
                Color.clear
                    .frame(width: 0, height: 0)
                    .allowsHitTesting(false)
                    .glassAlert(item: crossTeam) { board in moveDialog(board) }
            }
            .task(id: target?.id) { await loadPreview() }
    }

    private func moveDialog(_ board: BoardEntity) -> GlassAlert<IssueMoveChanges> {
        let team = teamState?.team(board.teamId)?.name ?? board.name
        return GlassAlert(
            title: IssueMove.title(identifier: identifier ?? "issue"),
            actions: [
                GlassAlertAction("Cancel", isCancel: true, id: "cancel") {},
                GlassAlertAction(
                    IssueMove.submit(team: team),
                    role: .primary,
                    enabled: preview?.allowed == true,
                    id: "move"
                ) { onConfirm(board) },
            ]
        ) {
            IssueMoveChanges(
                to: "\(team) › \(board.name)",
                rows: preview.map { IssueMove.rows($0, userName: { vm?.userName($0) }, agentName: { vm?.agentName($0) }) },
                refusal: preview?.message ?? failure
            )
        }
    }

    private func loadPreview() async {
        preview = nil
        failure = nil
        guard let board = target, crosses(board), let vm else { return }
        do {
            let next = try await vm.movePreview(boardId: board.id)
            guard !Task.isCancelled else { return }
            preview = next
        } catch {
            guard !Task.isCancelled else { return }
            failure = error.userFacingMessage
        }
    }
}

/// The move dialog's body: the To row, the "What changes" rows (skeletons
/// while the preview loads) and the refusal, a warning line.
struct IssueMoveChanges: View {
    let to: String
    let rows: [IssueMove.Row]?
    let refusal: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            row(label: IssueMove.to, value: to)
                .accessibilityIdentifier("issue-move-to")
            VStack(alignment: .leading, spacing: 8) {
                Text(IssueMove.whatChanges)
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                if let rows {
                    ForEach(rows) { change in
                        row(label: change.label, value: change.value)
                            .accessibilityIdentifier("issue-move-row-\(change.id)")
                    }
                } else if refusal == nil {
                    SkeletonRows(rows: 4, rowHeight: 22, dot: false, dividers: false)
                }
            }
            if let refusal {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    AppIcon(AppIcons.uiWarning, size: AppIcon.Size.small)
                    Text(refusal)
                        .font(.expSubheadline)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .foregroundStyle(DesignTokens.Semantic.yellow)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityIdentifier("issue-move-refusal")
            }
        }
    }

    private func row(label: String, value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(.expSubheadline)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
            Spacer(minLength: 8)
            Text(value)
                .font(.expSubheadline)
                .foregroundStyle(.white.opacity(TextOpacity.primary))
                .multilineTextAlignment(.trailing)
                .lineLimit(2)
        }
        .accessibilityElement(children: .combine)
    }
}

extension View {
    func moveBoardConfirm(
        target: Binding<BoardEntity?>,
        identifier: String?,
        vm: IssueDetailViewModel?,
        onConfirm: @escaping (BoardEntity) -> Void
    ) -> some View {
        modifier(MoveBoardConfirm(target: target, identifier: identifier, vm: vm, onConfirm: onConfirm))
    }
}
