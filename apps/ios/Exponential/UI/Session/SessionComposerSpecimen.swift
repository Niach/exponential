import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2763 (capture only, `sg_session-composer`, `-uiTestingStyleguide
/// session-composer`): an EXISTING chat's composer, the viewer's Assistant
/// chat in three teams, a draft typed: the box holds the text, `+` and send;
/// #EXP-2782 no row under it (the login is the + menu's Account row). The
/// Teams pick is bound (as the live chat binds it) and still draws no scope
/// pill.
struct SessionComposerSpecimen: View {
    @State private var draft = SpecimenComposerDraft(text: "Is the iOS release ready to go out today?")
    @State private var attach = SessionComposerAttach()

    private static let login = AccountOption(id: "p1", agent: "claude", email: "alex@acme.dev", isLastUsed: true)

    private var controls: SessionComposerFooter.Controls {
        SessionComposerFooter.Controls(
            modelValue: "opus",
            agent: "claude",
            onPickModel: { _ in },
            usageFraction: 0.12,
            usageSeverity: .normal,
            onUsage: {},
            surface: .agent,
            account: SessionComposerFooter.AccountMenu(
                options: [Self.login], current: Self.login, disabledKeys: [], onPick: { _ in }
            ),
            teams: ComposerTeamsBinding(
                owner: .assistant,
                teams: [
                    ComposerMenu.PickTeam(id: "t1", name: "Acme"),
                    ComposerMenu.PickTeam(id: "t2", name: "Exponential"),
                    ComposerMenu.PickTeam(id: "t3", name: "Nova"),
                ],
                picked: nil,
                onChange: { _ in }
            )
        )
    }

    var body: some View {
        NavigationStack {
            AppBackground()
                .pageHeader("Assistant")
                .safeAreaInset(edge: .bottom) {
                    SessionComposerCard(
                        draft: draft,
                        placeholder: "Message the Assistant",
                        controls: controls,
                        attach: $attach,
                        sendEnabled: true,
                        onSend: {}
                    )
                    .padding(.horizontal, 12)
                    .padding(.bottom, 16)
                }
        }
        .preferredColorScheme(.dark)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat-cards-screen")
    }
}

/// The specimen's draft: a typed text, nothing sends or uploads.
@MainActor
@Observable
final class SpecimenComposerDraft: SessionComposerDraft {
    let draftEditor = IssueEditorModel()
    var pendingImages: [PendingSteerImage] = []
    var pendingFiles: [PendingSteerFile] = []
    var steerImageError: String?
    var steerSending = false

    init(text: String) {
        draftEditor.setPlainText(text)
    }

    func uploadAttachment(data: Data, filename: String, contentType: String) async throws -> UploadedAttachment {
        throw CancellationError()
    }

    func sendMessage(_ text: String, attachmentIds: [String]?) async -> Bool { false }
}
