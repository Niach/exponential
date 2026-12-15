import ExpCore
import ExpUI
import GRDB
import SwiftUI

/// #EXP-2767 (renames.json): one board's settings page (web
/// `BoardSettingsPage`), opened from a Boards row: its Name, its URL (the
/// slug draft following the name until typed into) and its Prefix, each
/// saving itself on blur and Enter; read-only for members. Invalid and taken
/// read inline under the group.
struct BoardSettingsPage: View {
    let teamId: String
    let boardId: String

    private struct Data: Equatable, Sendable {
        var board: BoardEntity?
        var isOwner = false
    }

    private enum Field: Hashable { case name, slug, prefix }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @State private var data = Data()
    @FocusState private var focused: Field?
    @State private var name = ""
    @State private var slug = ""
    @State private var slugEdited = false
    @State private var slugError: String?
    @State private var prefix = ""
    @State private var prefixError: String?
    @State private var saving = false

    var body: some View {
        SettingsPageScaffold(title: data.board?.name ?? "", description: "") {
            if let board = data.board {
                VStack(alignment: .leading, spacing: 4) {
                    GlassSectionBand("General")
                    VStack(spacing: 0) {
                        nameRow(board)
                        divider
                        SlugSettingsRow(
                            label: Renames.Copy.slugLabel,
                            text: Binding(
                                get: { slug },
                                set: { next in
                                    slug = String(next.prefix(Renames.slugMax))
                                    slugEdited = true
                                    slugError = nil
                                }
                            ),
                            saving: false,
                            enabled: data.isOwner,
                            accessibilityIdentifier: "board-slug",
                            focus: $focused,
                            field: .slug,
                            onSubmit: { saveSlug() }
                        )
                        .settingsRow(Renames.Copy.slugLabel)
                        divider
                        SlugSettingsRow(
                            label: Renames.Copy.prefixLabel,
                            text: Binding(
                                get: { prefix },
                                set: { next in
                                    prefix = String(next.prefix(8))
                                    prefixError = nil
                                }
                            ),
                            saving: false,
                            enabled: data.isOwner,
                            accessibilityIdentifier: "board-prefix",
                            focus: $focused,
                            field: .prefix,
                            autocapitalization: .characters,
                            onSubmit: { savePrefix() }
                        )
                        .settingsRow(Renames.Copy.prefixLabel)
                    }
                    .glassSection()
                    RenameErrorLine(text: slugError, accessibilityIdentifier: "board-slug-error")
                    RenameErrorLine(text: prefixError, accessibilityIdentifier: "board-prefix-error")
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("board-settings-general")
                .settingsBand()
            }
        }
        .accessibilityIdentifier(SettingsNav.pageTestId)
        .task(id: "\(accountId)/\(boardId)") {
            let teamId = teamId
            let boardId = boardId
            let userId = deps.auth.userId(forAccountId: accountId)
            guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
            let observation = ValueObservation.tracking { db in
                Data(
                    board: try BoardEntity.fetchOne(db, key: boardId),
                    isOwner: try TeamPageQueries.isOwner(db, teamId: teamId, userId: userId)
                )
            }.removeDuplicates()
            do {
                for try await next in observation.values(in: pool) { apply(next) }
            } catch {}
        }
        .onChange(of: focused) { old, new in
            if old == .name, new != .name { saveName() }
            if old == .slug, new != .slug { saveSlug() }
            if old == .prefix, new != .prefix { savePrefix() }
        }
    }

    private var divider: some View {
        Rectangle()
            .fill(GlassTokens.strokeCard)
            .frame(height: GlassTokens.hairline)
            .settingsChrome()
    }

    private func apply(_ next: Data) {
        let previous = data.board
        if focused != .name, !saving, next.board?.name != previous?.name { name = next.board?.name ?? "" }
        if focused != .slug, !saving, next.board?.slug != previous?.slug {
            slug = next.board?.slug ?? ""
            slugEdited = false
            slugError = nil
        }
        if focused != .prefix, !saving, next.board?.prefix != previous?.prefix {
            prefix = next.board?.prefix ?? ""
            prefixError = nil
        }
        data = next
    }

    private func nameRow(_ board: BoardEntity) -> some View {
        HStack(spacing: 8) {
            Text("Name")
                .foregroundStyle(.white.opacity(TextOpacity.primary))
            Spacer(minLength: 8)
            GlassTextField("Name", text: Binding(
                get: { name },
                set: { next in
                    name = String(next.prefix(255))
                    // renames.json `slugDraft`: the URL follows the name
                    // until it is typed into.
                    slug = Renames.slugDraft(
                        savedName: board.name, savedSlug: board.slug, name: name, slug: slug, edited: slugEdited
                    )
                    slugError = nil
                }
            ), bordered: false, accessibilityIdentifier: "board-name", foreground: .white.opacity(TextOpacity.secondary)) {
                EmptyView()
            } trailing: {
                if saving { InlineStatus(FeedbackStates.Inline.saving) }
            }
            .multilineTextAlignment(.trailing)
            .submitLabel(.done)
            .focused($focused, equals: .name)
            .onSubmit { saveName() }
            .disabled(!data.isOwner)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .settingsRow("Name")
    }

    /// The name saves the draft slug with it when it differs.
    private func saveName() {
        guard let board = data.board, data.isOwner, !saving else { return }
        let draft = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !draft.isEmpty else {
            name = board.name
            return
        }
        guard draft != board.name else { return }
        let nextSlug = slug.trimmingCharacters(in: .whitespacesAndNewlines)
        let sendSlug = nextSlug != board.slug ? nextSlug : nil
        if let sendSlug, !Renames.validSlug(sendSlug) {
            slugError = Renames.Copy.slugInvalid
            return
        }
        send(UpdateBoardInput(boardId: boardId, name: draft, slug: sendSlug), thing: "the board name")
    }

    private func saveSlug() {
        guard let board = data.board, data.isOwner, !saving else { return }
        let draft = slug.trimmingCharacters(in: .whitespacesAndNewlines)
        guard draft != board.slug else { return }
        guard Renames.validSlug(draft) else {
            slugError = Renames.Copy.slugInvalid
            return
        }
        send(UpdateBoardInput(boardId: boardId, slug: draft), thing: "the board URL")
    }

    private func savePrefix() {
        guard let board = data.board, data.isOwner, !saving else { return }
        guard let next = Renames.normalizePrefix(prefix) else {
            prefixError = Renames.Copy.prefixInvalid
            return
        }
        prefix = next
        guard next != board.prefix else { return }
        send(UpdateBoardInput(boardId: boardId, prefix: next), thing: "the board prefix")
    }

    /// One `boards.update`: CONFLICT = the slug or prefix is taken (inline),
    /// anything else a toast.
    private func send(_ input: UpdateBoardInput, thing: String) {
        saving = true
        Task {
            defer { saving = false }
            do {
                try await deps.boardsApi.update(accountId: accountId, input)
                if input.slug != nil { slugEdited = false }
            } catch let error where error.trpcErrorCode == "CONFLICT" && (input.slug != nil || input.prefix != nil) {
                if input.prefix != nil { prefixError = Renames.Copy.prefixTaken } else { slugError = Renames.Copy.slugTaken }
            } catch {
                toaster.error(
                    FeedbackStates.Errors.title(verb: "save", thing: thing),
                    description: error.trpcUserMessage
                )
            }
        }
    }
}
