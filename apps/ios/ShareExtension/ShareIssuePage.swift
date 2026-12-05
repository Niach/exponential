#if !SHARE_EXTENSION
import ExpCore
import ExpUI
#endif
import SwiftUI
import UIKit

/// #EXP-2263 (share-targets.json `issuePage`, scope-picker.json mode
/// `teamBoard`, surface `share`): the share's ONE New issue page. Top to
/// bottom: the `Create in` group (Team row + Board row, each opening THE
/// ScopePicker sheet), up to `recentChips` recent destinations as one-tap
/// chips, the shared images, title, description, then the full-width submit
/// naming the board ("Create FEED issue"). The default = `resolveDefault`
/// (cues: the shared link, an #IDENT in the text; else the account's share
/// recents); none = `Choose board` and the submit stays disabled. The
/// extension links no ExpUI picker: the sheet is its own Form list in the
/// picker's shape (search, Suggested, a section per team). #EXP-2275 (LIVE
/// CUES): the title and description are read again on every change; a cue
/// moves the board until a hand pick, and the Create in values flash.
struct ShareComposeView: View {
    let scope: ShareScope
    let payload: SharedPayload
    /// Creates the issue on the picked board (the extension's
    /// `ShareSubmitter`, retained by the host across retries).
    let onSubmit: (_ board: MirroredBoard, _ title: String, _ description: String) async throws -> Void
    let onComplete: () -> Void
    /// Capture only: the sheet starts open (the `share-issue-picker` specimen).
    var openPicker = false

    @State private var title: String
    @State private var descriptionText: String
    /// The picked composite board (`MirroredBoard.id`: account + board).
    @State private var value: ScopePicker.Value
    @State private var pickerOpen = false
    @State private var submitting = false
    @State private var error: String?
    /// What shows while the cues change, and whether the viewer picked.
    @State private var live: ScopePicker.LiveScope
    @State private var handPicked = false
    @State private var flashing = false

    private let resolved: ScopePicker.Default

    init(
        scope: ShareScope,
        payload: SharedPayload,
        onSubmit: @escaping (_ board: MirroredBoard, _ title: String, _ description: String) async throws -> Void,
        onComplete: @escaping () -> Void,
        openPicker: Bool = false
    ) {
        self.openPicker = openPicker
        self.scope = scope
        self.payload = payload
        self.onSubmit = onSubmit
        self.onComplete = onComplete
        let resolved = ScopePicker.resolveDefault(
            world: scope.world,
            mode: .teamBoard,
            cues: ScopePicker.Cues(
                issueRefs: ShareScope.issueRefs(in: [payload.title, payload.descriptionText, payload.text]),
                url: payload.url
            ),
            recents: scope.recents
        )
        self.resolved = resolved
        _live = State(initialValue: ScopePicker.LiveScope(scope: resolved))
        _value = State(initialValue: ScopePicker.Value(teamId: resolved.teamId, boardId: resolved.boardId))
        _title = State(initialValue: payload.title)
        _descriptionText = State(initialValue: payload.descriptionText)
    }

    private var board: MirroredBoard? { value.boardId.flatMap { id in scope.boards.first { $0.id == id } } }

    /// The reason shows while the pick is still the default.
    private var hint: String? {
        guard !handPicked, let shown = live.scope, let reason = shown.reason, shown.boardId == value.boardId else { return nil }
        return ScopePicker.reasonHints[reason] ?? nil
    }

    private var cueText: String { "\(title)\n\(descriptionText)\n\(payload.url ?? "")" }

    private var cueKey: String {
        let cues = ScopePicker.textCues(cueText)
        return "\(cues.issueRefs)|\(cues.url ?? "")"
    }

    private func pickByHand(_ picked: ScopePicker.Value) {
        handPicked = true
        value = picked
    }

    /// The cues of right now resolve again (`follow`).
    private func followCues() async {
        let cues = ScopePicker.textCues(cueText)
        let fresh = cues.issueRefs.isEmpty && cues.url == nil ? resolved : ScopePicker.resolveDefault(
            world: scope.world,
            mode: .teamBoard,
            cues: ScopePicker.Cues(issueRefs: cues.issueRefs, url: cues.url),
            recents: scope.recents
        )
        let held = handPicked || submitting
        live.update(opened: resolved, fresh: fresh, picked: held)
        if !held, let shown = live.scope, shown.boardId != value.boardId, shown.boardId != nil {
            value = ScopePicker.Value(teamId: shown.teamId, boardId: shown.boardId)
        }
    }

    var body: some View {
        content
            .navigationTitle(ShareTargets.Copy.newIssue)
            .navigationBarTitleDisplayMode(.inline)
            .sheet(isPresented: $pickerOpen) {
                ShareScopeSheet(scope: scope, resolved: live.scope ?? resolved, value: value, hint: hint) { picked in
                    pickByHand(picked)
                    pickerOpen = false
                }
                .presentationDetents([.medium, .large])
                .preferredColorScheme(.dark)
            }
            .task(id: cueKey) { await followCues() }
            .task(id: live.flash) {
                guard live.flash > 0 else { return }
                withAnimation(.easeOut(duration: 0.2)) { flashing = true }
                try? await Task.sleep(for: .milliseconds(ScopePicker.flashMs))
                withAnimation(.easeOut(duration: 0.4)) { flashing = false }
            }
            .task {
                guard openPicker else { return }
                try? await Task.sleep(for: .milliseconds(400))
                pickerOpen = true
            }
    }

    private var content: some View {
        Form {
            Section(ShareTargets.IssuePage.createIn) {
                scopeRow(
                    label: ShareTargets.IssuePage.team,
                    value: board?.teamName ?? ScopePicker.Copy.chooseTeam,
                    id: "share-issue-team"
                )
                scopeRow(
                    label: ShareTargets.IssuePage.board,
                    value: board?.boardName ?? ScopePicker.Copy.chooseBoard,
                    id: "share-issue-board"
                )
            }
            .listRowBackground(GlassTokens.opaqueCardFill)
            let chips = recentChips
            if !chips.isEmpty {
                Section {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(chips, id: \.id) { option in chip(option) }
                        }
                    }
                }
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0))
            }
            if !payload.images.isEmpty {
                Section {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(Array(payload.images.enumerated()), id: \.offset) { _, image in
                                if let uiImage = UIImage(data: image.data) {
                                    Image(uiImage: uiImage)
                                        .resizable()
                                        .scaledToFill()
                                        .frame(width: 64, height: 64)
                                        .clipShape(RoundedRectangle(cornerRadius: 8))
                                }
                            }
                        }
                        .padding(.vertical, 4)
                    }
                    .accessibilityIdentifier(ShareTargets.TestIds.preview)
                }
                .listRowBackground(GlassTokens.opaqueCardFill)
            }
            Section {
                TextField("Issue title", text: $title)
                    .accessibilityIdentifier("share-issue-title")
                // NOT a GlassTextField: the extension links no ExpUI. EXP-698.
                TextField("Description", text: $descriptionText, axis: .vertical)
                    .lineLimit(2...8)
                    .accessibilityIdentifier("share-issue-description")
            }
            .listRowBackground(GlassTokens.opaqueCardFill)
            if let error {
                Section {
                    Text(error).foregroundStyle(DesignTokens.Semantic.red).font(.expFootnote)
                }
                .listRowBackground(GlassTokens.opaqueCardFill)
            }
            Section {
                submitButton
            }
            .listRowBackground(Color.clear)
            .listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0))
        }
        .scrollContentBackground(.hidden)
        .background(DesignTokens.Palette.background)
        .accessibilityIdentifier("share-issue-page")
    }

    private func scopeRow(label: String, value: String, id: String) -> some View {
        Button {
            pickerOpen = true
        } label: {
            HStack(spacing: 12) {
                Text(label).foregroundStyle(.white)
                Spacer(minLength: 8)
                Text(value)
                    // #EXP-2275: a cue moved the pick: the values flash.
                    .foregroundStyle(
                        flashing ? DesignTokens.Palette.primary
                            : .white.opacity(board == nil ? TextOpacity.tertiary : TextOpacity.secondary)
                    )
                    .lineLimit(1)
                AppIcon(AppIcons.uiChevronRight, size: 12)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(submitting)
        .accessibilityIdentifier(id)
    }

    /// The share surface's Suggested section (scope-picker.json): the cue's
    /// destination and the recents, at most `recentChips`.
    private var recentChips: [ScopePicker.Option] {
        let suggested = ScopePicker.options(world: scope.world, mode: .teamBoard, recents: scope.recents, resolved: live.scope ?? resolved)
            .first { $0.id == "suggested" }?.options ?? []
        return Array(suggested.prefix(ShareTargets.IssuePage.recentChips))
    }

    private func chip(_ option: ScopePicker.Option) -> some View {
        let selected = option.board == value.boardId
        return Button {
            pickByHand(ScopePicker.Value(teamId: option.team, boardId: option.board))
        } label: {
            HStack(spacing: 6) {
                if let board = option.board.flatMap({ id in scope.boards.first { $0.id == id } }) {
                    AppIcon(ShareScope.iconName(board), size: 12)
                        .foregroundStyle(board.color.flatMap { Color(hex: $0) } ?? .white.opacity(TextOpacity.secondary))
                }
                Text(option.prefix ?? option.label)
                    .font(.expFootnote.weight(.medium))
                    .foregroundStyle(.white.opacity(selected ? TextOpacity.primary : TextOpacity.secondary))
            }
            .padding(.horizontal, DesignTokens.Size.pillPaddingSm)
            .frame(height: DesignTokens.Size.controlSm)
            .background(selected ? GlassTokens.fillActive : GlassTokens.fillCard, in: Capsule())
            .overlay(Capsule().strokeBorder(selected ? GlassTokens.strokeActive : GlassTokens.strokeCard, lineWidth: GlassTokens.hairline))
        }
        .buttonStyle(.plain)
        .disabled(submitting)
        .accessibilityLabel("\(option.hint ?? "") \(option.label)")
        .accessibilityIdentifier("share-issue-recent-\(option.id)")
    }

    private var submitButton: some View {
        Button(action: post) {
            Group {
                if submitting {
                    InlineSpinner(size: InlineSpinner.regular, color: DesignTokens.Palette.primaryForeground)
                } else {
                    // No board yet: it says what is missing (disabled).
                    Text(board.map { ShareTargets.IssuePage.submit(prefix: $0.prefix) } ?? ScopePicker.Copy.chooseBoard)
                        .font(.expBody.weight(.semibold))
                }
            }
            .foregroundStyle(DesignTokens.Palette.primaryForeground)
            .frame(maxWidth: .infinity)
            .frame(height: DesignTokens.Size.controlLg)
            .background(DesignTokens.Palette.primary, in: RoundedRectangle(cornerRadius: GlassTokens.rowRadius))
            .opacity(canPost || submitting ? 1 : 0.5)
        }
        .buttonStyle(.plain)
        .disabled(!canPost)
        .accessibilityIdentifier("share-issue-submit")
    }

    private var canPost: Bool {
        !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && board != nil && !submitting
    }

    private func post() {
        guard let board else { return }
        submitting = true
        error = nil
        let title = title
        let description = descriptionText
        Task {
            do {
                try await onSubmit(board, title, description)
                onComplete()
            } catch {
                self.error = error.trpcUserMessage
                submitting = false
            }
        }
    }
}

/// The share's ScopePicker world: every signed-in account's mirrored boards
/// (ids composite `account:id`, the mirror's sidebar order), and the share
/// recents (the active account's first).
struct ShareScope {
    let boards: [MirroredBoard]
    let world: ScopePicker.World
    let recents: [ScopePicker.Entry]

    /// `boards` = the signed-in accounts' mirror rows in sidebar order;
    /// `recents(account)` = that account's share recents; the active
    /// account's lead.
    init(boards: [MirroredBoard], activeAccountId: String?, recents: (String) -> [ScopePicker.Entry]) {
        self.boards = boards
        var teams: [ScopePicker.Team] = []
        var seen = Set<String>()
        for board in boards where seen.insert(Self.teamKey(board)).inserted {
            teams.append(ScopePicker.Team(id: Self.teamKey(board), name: board.teamName))
        }
        world = ScopePicker.World(
            teams: teams,
            boards: boards.enumerated().map { index, board in
                ScopePicker.Board(
                    id: board.id, teamId: Self.teamKey(board), name: board.boardName, prefix: board.prefix,
                    sortOrder: Double(index), icon: board.icon
                )
            }
        )
        let accounts = Array(Set(boards.map(\.accountId))).sorted { a, b in
            a == activeAccountId ? true : b == activeAccountId ? false : a < b
        }
        self.recents = accounts.flatMap { account in
            recents(account).map { entry in
                ScopePicker.Entry(teamId: "\(account):\(entry.teamId)", boardId: entry.boardId.map { "\(account):\($0)" })
            }
        }
    }

    static func teamKey(_ board: MirroredBoard) -> String { "\(board.accountId):\(board.teamId)" }

    /// The board's glyph: its curated icon, else the kanban grid.
    static func iconName(_ board: MirroredBoard) -> String {
        if let icon = board.icon, AppIcons.allNames.contains(icon) { return icon }
        return "square-kanban"
    }

    /// The `#IDENT` / `IDENT-12` references in the shared text, in order.
    static func issueRefs(in texts: [String]) -> [String] {
        guard let regex = try? NSRegularExpression(pattern: "(?<![A-Za-z0-9])#?([A-Za-z][A-Za-z0-9]*-[0-9]+)(?![A-Za-z0-9])") else {
            return []
        }
        var out: [String] = []
        for text in texts {
            let range = NSRange(text.startIndex..., in: text)
            for match in regex.matches(in: text, range: range) {
                guard let r = Range(match.range(at: 1), in: text) else { continue }
                let ref = String(text[r]).uppercased()
                if !out.contains(ref) { out.append(ref) }
            }
        }
        return out
    }
}

/// THE ScopePicker sheet inside the extension: a search field, Suggested
/// (the cue's destination + the share recents), then a section per team of
/// its boards; the picked row's check trails, the board prefix muted; the
/// reason hint is the caption.
struct ShareScopeSheet: View {
    let scope: ShareScope
    let resolved: ScopePicker.Default
    let value: ScopePicker.Value
    let hint: String?
    let onPick: (ScopePicker.Value) -> Void

    @State private var query = ""

    var body: some View {
        NavigationStack {
            List {
                if let hint, query.isEmpty {
                    Section { EmptyView() } footer: {
                        Text(hint).font(.expFootnote).foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    }
                }
                let sections = ScopePicker.options(
                    world: scope.world, mode: .teamBoard, recents: scope.recents, resolved: resolved, query: query
                )
                if sections.isEmpty {
                    Text("No results").foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .listRowBackground(GlassTokens.opaqueCardFill)
                }
                ForEach(sections, id: \.id) { section in
                    Section(section.title) {
                        ForEach(section.options, id: \.id) { option in row(option) }
                    }
                    .listRowBackground(GlassTokens.opaqueCardFill)
                    .accessibilityIdentifier(ScopePicker.TestIds.section(section.id))
                }
            }
            .scrollContentBackground(.hidden)
            .background(DesignTokens.Palette.background)
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Search boards")
            .navigationTitle(ShareTargets.IssuePage.board)
            .navigationBarTitleDisplayMode(.inline)
        }
        .accessibilityIdentifier("scope-picker")
    }

    private func row(_ option: ScopePicker.Option) -> some View {
        let board = option.board.flatMap { id in scope.boards.first { $0.id == id } }
        return Button {
            onPick(ScopePicker.Value(teamId: option.team, boardId: option.board))
        } label: {
            HStack(spacing: 10) {
                if let board {
                    AppIcon(ShareScope.iconName(board), size: 16)
                        .foregroundStyle(board.color.flatMap { Color(hex: $0) } ?? .white.opacity(TextOpacity.secondary))
                        .frame(width: 24)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(option.label).foregroundStyle(.white).lineLimit(1)
                    if let hint = option.hint {
                        Text(hint).font(.expCaption).foregroundStyle(.white.opacity(TextOpacity.tertiary)).lineLimit(1)
                    }
                }
                Spacer(minLength: 8)
                if let prefix = option.prefix {
                    Text(prefix).font(.expCaption.monospaced()).foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
                if option.board == value.boardId {
                    AppIcon(AppIcons.uiCheck, size: 12).foregroundStyle(.white.opacity(TextOpacity.secondary))
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(ScopePicker.TestIds.option(option.id))
    }
}
