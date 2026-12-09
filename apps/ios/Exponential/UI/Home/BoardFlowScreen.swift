import ExpCore
import ExpUI
import SwiftUI

// #EXP-2583 (fixtures/board-flow.json, view `board-flow`): a board's Flow
// page, pushed from the board's `…` (sidebar-menus.json `flow`): weekly
// created, closed and open as THE genUI tree (`BoardFlowView.tree`, web
// `boardFlowTree`) painted by the core catalog, read from tRPC `boards.flow`.
// header-actions.json `board-flow`: back only.

struct BoardFlowScreen: View {
    let boardId: String

    @Environment(AppDependencies.self) private var deps
    @Environment(TeamState.self) private var teamState
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @Environment(\.horizontalSizeClass) private var sizeClass

    @State private var weeks = BoardFlowView.defaultWeeks
    @State private var flow: (weeks: Int, rows: [BoardFlowView.Week])?

    private var board: BoardEntity? { teamState.boards.first { $0.id == boardId } }

    var body: some View {
        ZStack {
            AppBackground()
            if let flow, flow.weeks == weeks {
                BoardFlowPage(flow: flow.rows, weeks: weeks, phone: sizeClass != .regular) { next in weeks = next }
            } else {
                SkeletonRows(rows: 4)
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
        }
        .pageHeader(
            "\(BoardFlowView.Copy.title) · \(board?.name ?? "")", pushed: true,
            glyph: board.map { .icon(BoardTypeDisplay.iconName(for: $0), color: $0.color ?? BOARD_FALLBACK_COLOR) }
        )
        .task(id: weeks) { await load(weeks) }
    }

    private func load(_ weeks: Int) async {
        do {
            let result = try await deps.boardsApi.flow(accountId: accountId, boardId: boardId, weeks: weeks)
            guard !Task.isCancelled else { return }
            flow = (weeks, result.flow)
        } catch {
            guard !Task.isCancelled else { return }
            toaster.error(FeedbackStates.Errors.title(verb: "load", thing: "the board's flow"), description: error.userFacingMessage)
        }
    }
}

/// The stateless page (also the `board-flow` specimen): the tree; a weeks
/// pick calls `onWeeks`.
struct BoardFlowPage: View {
    let flow: [BoardFlowView.Week]
    let weeks: Int
    let phone: Bool
    var onWeeks: (Int) -> Void = { _ in }

    var body: some View {
        ScrollView {
            CiSurface(surfaceId: "board-flow", tree: BoardFlowView.tree(flow, weeks: weeks, phone: phone)) { name, _, payload in
                guard name == BoardFlowView.Events.weeks, let next = BoardFlowView.weeks(from: payload) else { return }
                onWeeks(next)
            }
            .padding(.horizontal, 16)
            .padding(.top, 8)
            .padding(.bottom, 24)
        }
        .accessibilityIdentifier("board-flow-page")
    }
}
