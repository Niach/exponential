import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the session view's sheets — Usage and the Dock's.

extension AgentSessionView {
    /// The Usage sheet (EXP-688): every window the machine reported, grouped.
    func withSheets(_ content: some View) -> some View {
        content
            .sheet(isPresented: $showUsageSheet) {
                if hasUsage, let model {
                    AgentUsageSheet(
                        agent: model.session?.cli,
                        // EXP-909: the login the session SPENDS, and ITS
                        // windows — not the machine's active login's.
                        runAccount: model.runAccount,
                        account: model.agentAccount,
                        usage: model.runUsage,
                        sessionUsage: model.sessionUsage,
                        // EXP-1051: and where that window went.
                        contextLayout: model.sessionContextLayout,
                        // #EXP-2370: the weekly limit, first.
                        weekly: model.weeklyView,
                        // EXP-909: one refresh of the session's login per open.
                        onOpen: {
                            model.requestUsageRefresh()
                            Task { await model.refreshWeeklyUsage() }
                        }
                    )
                }
            }
    }

    /// A DockCard's sheet: THE Queue / the queued messages their lists.
    func dockSheet(_ row: Dock.Row, model: AgentSessionModel, close: @escaping () -> Void) -> AnyView? {
        suggestionsSheet(row, close: close)
            ?? watchesSheet(row, model: model, close: close)
            ?? SessionDock.sheet(row, model: model, close: close)
    }

    /// #EXP-2443 (waits.json): the watches DockCard's sheet, THE waits view
    /// as ONE genUI surface (Sections by kind, live rows, a ⋯ Menu per row).
    private func watchesSheet(_ row: Dock.Row, model: AgentSessionModel, close: @escaping () -> Void) -> AnyView? {
        guard row.kind == .watches else { return nil }
        let now = Date()
        guard let view = waits.view(now: now) else { return nil }
        let sessionId = (model.session ?? session).id
        return AnyView(SessionWaitsSheet(
            row: row,
            sessionId: sessionId,
            view: view,
            surface: Waits.surface(view, options: waits.surfaceOptions(view, now: now)),
            query: waits.query,
            onEvent: { name, context, payload in waitsEvent(name, context: context, payload: payload, sessionId: sessionId) },
            onClose: close
        ))
    }

    /// The suggestions DockCard's sheet (N-12).
    private func suggestionsSheet(_ row: Dock.Row, close: @escaping () -> Void) -> AnyView? {
        guard case let .suggestions(id, _, _, startAll, items)? = suggestionRows.first(where: { $0.id == row.id })
        else { return nil }
        return AnyView(ChatSuggestionsSheet(
            row: row,
            rowId: id,
            startAll: startAll,
            items: items,
            actions: suggestionActions,
            onOpenSession: { sessionId in
                close()
                openSuggestionSession(sessionId)
            },
            onOpenIssue: { [deps, accountId, chatIssueOutlet] issueId in
                close()
                openIssueInnermost(issueId, outlet: chatIssueOutlet, deps: deps, accountId: accountId)
            },
            onClose: close
        ))
    }
}
