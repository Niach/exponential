import ExpCore
import ExpUI
import SwiftUI
import UIKit

/// #EXP-2900 (capture only, `sg_composer-attachments`, `-uiTestingStyleguide
/// composer-attachments`): the `sg_session-composer` box holding the most one
/// message carries (`SteerImageMessage.maxAttachments`, 25): 23 pictures then
/// 2 files in THE pending strip, which scrolls sideways inside the box while
/// the field and Send keep their place.
struct ComposerAttachmentsSpecimen: View {
    @State private var draft = Self.makeDraft()
    @State private var attach = SessionComposerAttach()

    private static let login = AccountOption(id: "p1", agent: "claude", email: "alex@acme.dev", isLastUsed: true)

    private static func makeDraft() -> SpecimenComposerDraft {
        let draft = SpecimenComposerDraft(text: "Compare these screenshots with the designs")
        let files = [("spec.pdf", "application/pdf"), ("logs.txt", "text/plain")]
        let imageCount = SteerImageMessage.maxAttachments - files.count
        draft.pendingImages = (0..<imageCount).map { index in
            PendingSteerImage(data: placeholder(index), filename: "screenshot-\(index + 1).png", contentType: "image/png")
        }
        draft.pendingFiles = files.map { name, type in
            PendingSteerFile(data: Data(name.utf8), filename: name, contentType: type)
        }
        return draft
    }

    /// A solid tile per picture, hues walking the wheel.
    private static func placeholder(_ index: Int) -> Data {
        let color = UIColor(hue: CGFloat(index) / 23, saturation: 0.45, brightness: 0.7, alpha: 1)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsImageRenderer(size: CGSize(width: 64, height: 64), format: format).pngData { context in
            color.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 64, height: 64))
        }
    }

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
