internal import ExponentialUIPrimitives
import ExpUI
import ExpCore
import SwiftUI

/// EXP-1270 (EXP-1259 D6, `getting-started.json`): Getting started ×4 = ONE
/// block in the list language: a group band (the title, `N of M`, the meter,
/// Docs as an icon button) over flat hairline-divided ROWS. #EXP-2973: the
/// work row (the first session or issue), the open path steps, the ONE next
/// of them expanded (the glass-active fill, `why` and ONE outline `cta`
/// button), the other open steps under Optional setup, plain with a quiet
/// chevron, then the done ones folded, still tappable. No numbers, no locked
/// state, no descriptions on the others (web `@exp/ui` `GettingStartedList`,
/// desktop `getting_started.rs`, Android `GettingStartedList.kt`).
///
/// Shown on an EMPTY board (under "No issues yet"), on the Agent home while
/// the team has NO board, and in the bottom sheet behind Settings' "Getting
/// started" row (`GettingStartedSheet`). It hides while the signals load and
/// once every step is done.
struct GettingStartedList: View {
    let progress: GettingStartedProgress
    let accountId: String
    let teamId: String
    /// Opens the host's create-board sheet; nil = this block presents
    /// `CreateBoardSheet` itself.
    var onCreateBoard: (() -> Void)?
    /// Runs "Start a session" on a host that IS the Agent page (focus its
    /// composer); nil = push the Agent page.
    var onStartRun: (() -> Void)?
    /// The phone sheet: fill its width instead of stopping at `maxWidth`.
    var fullWidth = false

    @Environment(AppDependencies.self) private var deps
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var scenePhase

    @State private var showAddDevice = false
    @State private var showPush = false
    @State private var showInvite = false
    @State private var showCreateBoard = false

    var body: some View {
        if !progress.loading, !progress.complete, let state = progress.state, !state.entries.isEmpty {
            GettingStartedListFace(
                state: state, workTitle: progress.work?.title, fullWidth: fullWidth,
                onOpenWork: openWork, onSelect: run
            )
                .sheet(isPresented: $showAddDevice) {
                    AddDeviceSheet(accountId: accountId, teamId: teamId)
                }
                .sheet(isPresented: $showInvite) {
                    GlassSheetChrome(title: GettingStarted.title(.invite)) {
                        InviteLinkCreator(accountId: accountId, teamId: teamId)
                            .padding(16)
                    }
                    .accessibilityIdentifier("getting-started-invite-sheet")
                }
                .sheet(isPresented: $showCreateBoard) {
                    CreateBoardSheet(accountId: accountId, teamId: teamId)
                }
                .sheet(isPresented: $showPush) {
                    // #EXP-2175 (`push`): ONE copyable block, the remote and the push.
                    GlassSheetChrome(title: GettingStarted.Push.title) {
                        CodeBlockView(pushCommands, title: GettingStarted.Push.language, scrollToEnd: false)
                            .accessibilityIdentifier("getting-started-push")
                            .padding(16)
                    }
                }
                // `hasCode` and the GitHub install are server-only reads: a
                // push lands from a terminal elsewhere, so re-ask on return.
                .onAppear { progress.refresh() }
                .onChange(of: scenePhase) { _, phase in
                    if phase == .active { progress.refresh() }
                }
        }
    }

    /// A row's target (the model already turned a device-needing step
    /// without a device into `add-device`).
    private func run(_ entry: GettingStarted.Entry) {
        switch entry.target {
        case .createBoard:
            if let onCreateBoard { onCreateBoard() } else { showCreateBoard = true }
        case .newIssue:
            pushRoute(.agent(
                accountId: accountId,
                seed: AgentComposerSeed(tab: NewComposer.issueValue, boardId: progress.firstBoardId)
            ))
        case .newRepository:
            pushRoute(.newRepository(accountId: accountId, teamId: teamId))
        case .push:
            showPush = true
        case .ci:
            pushRoute(.ci(accountId: accountId))
        case .github:
            // Phones open the ONE guided web page (SLOP-7).
            if let url = githubPageUrl { openURL(url) }
        case .addDevice, .addServer:
            // ONE device-setup block: both cards (the desktop app and the
            // server one-liner) are always there.
            showAddDevice = true
        case .agent:
            if let onStartRun {
                onStartRun()
            } else {
                pushRoute(.agent(accountId: accountId, seed: .empty))
            }
        case .invite:
            showInvite = true
        case .mcp, .widget:
            // Web + IDE only (`phones: false`): never listed here.
            break
        }
    }

    /// #EXP-2973: the first session or issue.
    private func openWork() {
        guard let work = progress.state?.work, let item = progress.work else { return }
        switch work {
        case .session: pushRoute(.chat(accountId: accountId, chatId: item.id))
        case .issue: pushRoute(.issue(accountId: accountId, id: item.id))
        }
    }

    /// The team's first hosted repository's commands (empty until one syncs).
    private var pushCommands: String {
        guard let push = progress.push else { return "" }
        return GettingStarted.pushCommands(team: push.team, fullName: push.fullName, branch: push.branch)
    }

    private var githubPageUrl: URL? {
        guard let instance = deps.auth.accounts.first(where: { $0.id == accountId })?.instanceUrl else {
            return nil
        }
        let base = instance.hasSuffix("/") ? String(instance.dropLast()) : instance
        return URL(string: "\(base)/integrations/github")
    }
}

/// The block's face: the band and the rows, drawn from a derived state.
/// Pure presentation, so a styleguide surface can draw the same one.
struct GettingStartedListFace: View {
    let state: GettingStarted.State
    /// The first session's or issue's title (nil = not known: the label alone).
    var workTitle: String?
    var fullWidth = false
    var onOpenWork: () -> Void = {}
    let onSelect: (GettingStarted.Entry) -> Void

    @Environment(\.openURL) private var openURL
    @State private var completedOpen = false

    private func entries(_ group: GettingStarted.Group) -> [GettingStarted.Entry] {
        state.entries.filter { $0.group == group }
    }

    var body: some View {
        let path = entries(.path)
        let optional = entries(.optional)
        let completed = entries(.done)
        VStack(alignment: .leading, spacing: 0) {
            band
            if let work = state.work {
                GettingStartedWorkRow(work: work, title: workTitle, action: onOpenWork)
            }
            rows(path)
            if !optional.isEmpty {
                GlassSectionBand(GettingStarted.optionalLabel) { EmptyView() }
                    .padding(.top, 4)
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier(GettingStarted.TestId.optional)
                rows(optional)
            }
            if !completed.isEmpty {
                GlassDivider()
                DisclosureHeader(isExpanded: $completedOpen) {
                    Text(GettingStarted.completed(completed.count))
                        .font(.expBody)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .frame(minHeight: CGFloat(GettingStarted.Row.heightPhone))
                }
                .primitiveTokens(PrimitiveTokens(mutedForeground: .white.opacity(TextOpacity.tertiary)))
                .padding(.horizontal, CGFloat(GettingStarted.Row.padding))
                .accessibilityIdentifier(GettingStarted.TestId.completed)
                if completedOpen {
                    GlassDivider()
                    rows(completed)
                }
            }
        }
        .frame(maxWidth: fullWidth ? .infinity : CGFloat(GettingStarted.maxWidth), alignment: .leading)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(GettingStarted.TestId.block)
    }

    @ViewBuilder
    private func rows(_ entries: [GettingStarted.Entry]) -> some View {
        ForEach(Array(entries.enumerated()), id: \.element.id) { index, entry in
            // Hairlines between plain rows; the expanded row draws its
            // own top and bottom, so no divider doubles it.
            if index > 0, !entry.next, !entries[index - 1].next {
                GlassDivider()
            }
            GettingStartedRow(entry: entry) { onSelect(entry) }
        }
    }

    /// The group band: title, `N of M`, the meter, Docs as an icon button.
    private var band: some View {
        GlassSectionBand(GettingStarted.title) {
            HStack(spacing: 12) {
                // #EXP-2973: no count and no meter without a path.
                if state.total > 0 {
                    Text(state.progress)
                        .font(.expSubheadline.monospacedDigit())
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .fixedSize()
                    meter
                }
                Spacer(minLength: 0)
                CircleIconButton(
                    AppIcons.uiDocs,
                    accessibilityLabel: GettingStarted.docsLabel
                ) { openURL(GettingStarted.docsUrl) }
                .accessibilityIdentifier(GettingStarted.TestId.docs)
            }
            .padding(.leading, 6)
        }
    }

    /// The progress meter: `meterWidth` wide at most, shrinking first.
    private var meter: some View {
        let fraction = state.total > 0 ? Double(state.done) / Double(state.total) : 0
        return GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Capsule().fill(GlassTokens.fillActive)
                Capsule()
                    .fill(.white.opacity(TextOpacity.secondary))
                    .frame(width: proxy.size.width * fraction)
            }
        }
        .frame(maxWidth: CGFloat(GettingStarted.meterWidth))
        .frame(height: 4)
        .accessibilityHidden(true)
    }
}

/// #EXP-2973: the first session or issue: the green check, its title, the
/// muted label and the ONE button that opens it (the expanded row's geometry).
struct GettingStartedWorkRow: View {
    let work: GettingStarted.Work
    let title: String?
    let action: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            AppIcon(AppIcons.uiCheck, size: CGFloat(GettingStarted.Row.iconSize))
                .foregroundStyle(DesignTokens.Semantic.green)
                .padding(.top, 2)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(title ?? work.label)
                    .font(.expBody.weight(.medium))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                if title != nil {
                    Text(work.label)
                        .font(.exp(size: 13))
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
                GlassSubmitButton(work.cta, small: true, outline: true, action: action)
                    .accessibilityIdentifier(GettingStarted.TestId.cta)
                    .padding(.top, 8)
            }
        }
        .padding(.horizontal, CGFloat(GettingStarted.Row.padding))
        .padding(.vertical, CGFloat(GettingStarted.Row.expandedPadding))
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .onTapGesture(perform: action)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(GettingStarted.TestId.work)
    }
}

/// One step's row: done (muted + check), the expanded next one, or plain
/// with a quiet chevron. Every row runs the step's target.
struct GettingStartedRow: View {
    let entry: GettingStarted.Entry
    let action: () -> Void

    private static let iconSize = CGFloat(GettingStarted.Row.iconSize)

    var body: some View {
        if entry.next {
            expanded
        } else {
            Button(action: action) {
                HStack(spacing: 12) {
                    AppIcon(Self.icon(entry.key), size: Self.iconSize)
                        .foregroundStyle(.white.opacity(entry.done ? TextOpacity.tertiary : TextOpacity.secondary))
                    Text(GettingStarted.title(entry.key))
                        .font(.expBody)
                        .foregroundStyle(.white.opacity(entry.done ? TextOpacity.tertiary : TextOpacity.primary))
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    if entry.done {
                        AppIcon(AppIcons.uiCheck, size: Self.iconSize)
                            .foregroundStyle(DesignTokens.Semantic.green)
                            .accessibilityLabel("Done")
                    } else {
                        // The quiet chevron: muted at 45%.
                        AppIcon(AppIcons.uiChevronRight, size: 14)
                            .foregroundStyle(.white.opacity(TextOpacity.secondary * 0.45))
                    }
                }
                .padding(.horizontal, CGFloat(GettingStarted.Row.padding))
                .frame(minHeight: CGFloat(GettingStarted.Row.heightPhone))
                .contentShape(Rectangle())
                .flatRow()
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier(GettingStarted.TestId.row(entry.key))
        }
    }

    /// The ONE next row: the glass-active fill between two hairlines, the
    /// title (medium) with `Next` trailing, the step's `why` and ONE outline
    /// button. The row and the button both run the target.
    private var expanded: some View {
        HStack(alignment: .top, spacing: 12) {
            AppIcon(Self.icon(entry.key), size: Self.iconSize)
                .foregroundStyle(.white)
                .padding(.top, 2)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Text(GettingStarted.title(entry.key))
                        .font(.expBody.weight(.medium))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    GlassPill(GettingStarted.nextLabel)
                }
                Text(GettingStarted.why(entry.key))
                    .font(.exp(size: 13))
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .fixedSize(horizontal: false, vertical: true)
                // EXP-1676: web's `Button size="sm"`, the text button's shape.
                // #EXP-2429: outline; the screen's one primary is its own.
                GlassSubmitButton(GettingStarted.cta(entry.key), small: true, outline: true, action: action)
                .accessibilityIdentifier(GettingStarted.TestId.cta)
                .padding(.top, 8)
            }
        }
        .padding(.horizontal, CGFloat(GettingStarted.Row.padding))
        .padding(.vertical, CGFloat(GettingStarted.Row.expandedPadding))
        .frame(minHeight: CGFloat(GettingStarted.Row.heightPhone), alignment: .topLeading)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(GlassTokens.fillActive)
        .overlay(alignment: .top) { GlassDivider() }
        .overlay(alignment: .bottom) { GlassDivider() }
        .contentShape(Rectangle())
        .onTapGesture(perform: action)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier(GettingStarted.TestId.row(entry.key))
    }

    /// The fixture's concept ids → this client's generated icon names.
    static func icon(_ key: GettingStarted.Key) -> String {
        switch key {
        case .board: AppIcons.uiFolder
        case .issue: AppIcons.uiAdd
        case .repository: AppIcons.uiRepository
        case .github: AppIcons.uiGithub
        case .device: AppIcons.uiDevice
        case .push: AppIcons.scPush
        case .run: AppIcons.actionRun
        case .ci: AppIcons.navCi
        case .invite: AppIcons.uiInvite
        case .server: AppIcons.uiServer
        case .mcp: AppIcons.uiMcp
        case .widget: AppIcons.uiWidget
        }
    }
}

/// Settings' "Getting started" row (the phones' entry, web's sidebar entry):
/// the same block in a bottom sheet, bound to one team.
struct GettingStartedSheet: View {
    let progress: GettingStartedProgress
    let accountId: String
    let teamId: String

    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.dismiss) private var dismiss
    /// A page opens under the sheet, so a row that pushes one closes it first.
    @State private var closeAndPush = PushRouteAction()

    var body: some View {
        GlassSheetChrome(title: nil) {
            // Full width: the rows run edge to edge like the sheet's other
            // lists (getting-started.json, Android's sheet).
            GettingStartedList(progress: progress, accountId: accountId, teamId: teamId, fullWidth: true)
                .padding(.top, GlassSheetTokens.headerTopPadding)
                .padding(.bottom, 24)
        }
        .environment(\.pushRoute, closeAndPush)
        .onAppear {
            closeAndPush.setHandler { [pushRoute, dismiss] route in
                dismiss()
                pushRoute(route)
            }
        }
        .accessibilityIdentifier("getting-started-sheet")
    }
}

// MARK: - Environment

/// What a screen needs to render the block: the live progress, the team it
/// is scoped to, and the host's create-board entry point (the board step opens
/// the very same `CreateBoardSheet` the empty-team state does).
///
/// `BoardPageView` owns it and publishes it into the environment, so the
/// Issues ROOT list renders the block under its empty state while a pushed
/// `.board` — a second board on a team that already has one — does not.
/// Like `PushRouteAction`, it owns its progress model and takes its handler
/// after construction, so the host holds ONE instance in `@State` and hands
/// the same object to the environment on every body pass — a fresh box per
/// pass would invalidate every reader of `\.gettingStarted` on every render.
@MainActor
final class GettingStartedContext {
    let progress = GettingStartedProgress()
    /// Opens the host's `CreateBoardSheet`; a no-op until the host wires it.
    var onCreateBoard: () -> Void = {}

    init() {}
}

private struct GettingStartedContextKey: EnvironmentKey {
    static let defaultValue: GettingStartedContext? = nil
}

extension EnvironmentValues {
    /// nil on every surface that does not host the block.
    var gettingStarted: GettingStartedContext? {
        get { self[GettingStartedContextKey.self] }
        set { self[GettingStartedContextKey.self] = newValue }
    }
}
