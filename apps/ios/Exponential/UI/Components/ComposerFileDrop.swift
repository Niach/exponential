import ExpUI
internal import ExponentialUIPrimitives
import SwiftUI

// #EXP-2253 (composer-attachments.json DROP STATE): files dragged onto a
// composer card — iPad split screen / Stage Manager, Files or Photos on the
// iPhone — attach like a pick. ONE modifier for every app composer (the
// Assistant's and a new chat's `AgentComposerCard`, a chat's
// `SessionComposerCard`, the issue comment composer): a drag carrying files
// paints the card's drop state (`GlassComposer` reads
// `composerDropTargeted`); a drop copies every file out of the drop session
// (`FileDrop`, the genUI Composer's reader) and hands the URLs, in drop
// order, to the composer's Files-pick path (its caps, sizes and toasts).
// A text drag stays the field's own.

extension View {
    /// Make this composer card a file drop target; `onFiles` gets the dropped
    /// files as local URLs, in drop order.
    func composerFileDrop(enabled: Bool = true, onFiles: @escaping ([URL]) async -> Void) -> some View {
        modifier(ComposerFileDropModifier(enabled: enabled, onFiles: onFiles))
    }
}

private struct ComposerFileDropModifier: ViewModifier {
    let enabled: Bool
    let onFiles: ([URL]) async -> Void
    @State private var targeted = false

    func body(content: Content) -> some View {
        content
            .environment(\.composerDropTargeted, enabled && (targeted || Self.forced))
            .onDrop(of: FileDrop.types, delegate: FileDropDelegate(targeted: { on in
                targeted = enabled && on
            }, perform: { providers in
                guard enabled else { return }
                Task { @MainActor in
                    let urls = await FileDrop.load(providers)
                    guard !urls.isEmpty else { return }
                    await onFiles(urls)
                }
            }))
    }

    /// DEBUG captures only: paint the drop state without a drag
    /// (`EXP_FORCE_COMPOSER_DROP=1`), where no drop session can be driven.
    private static var forced: Bool {
        #if DEBUG
        ProcessInfo.processInfo.environment["EXP_FORCE_COMPOSER_DROP"] == "1"
        #else
        false
        #endif
    }
}
